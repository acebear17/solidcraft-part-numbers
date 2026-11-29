//! Status entries: the registry's state and setting it up (Stage 1).

use super::panel::{self, Known};
use super::{Effect, EntrySpec};
use crate::host::{Host, HostError};
use crate::owner::{self, Access};
use crate::store::{CACHE_KEY, Store};
use part_numbers_core::registry as reg;
use part_numbers_core::strings as s;
use serde_json::{Value, json};

pub const ENTRIES: &[EntrySpec] = &[
    EntrySpec {
        name: "refresh",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "set-up",
        effect: Effect::Edit,
    },
];

pub fn run(host: &mut impl Host, entry: &str, params: &Value) -> Option<Result<Value, HostError>> {
    Some(match entry {
        "refresh" => refresh(host),
        "set-up" => set_up(host, params),
        _ => return None,
    })
}

/// Edit entry that changes nothing in the design: shows whether the registry is set up, who owns
/// it and the registry tab, and opens the panel (the Manage tab's Records button runs this). An
/// edit entry so SolidCraft shows no result window (spec §9.2).
fn refresh(host: &mut impl Host) -> Result<Value, HostError> {
    if panel::previewing(host)? {
        return Ok(Value::Null);
    }
    let mut store = Store::new(host);
    let shown = panel::render(&mut store, Known::default())?;
    store.host().show_panel(true)?;
    Ok(shown.value)
}

/// Edit entry: claims an empty registry folder for this install.
fn set_up(host: &mut impl Host, params: &Value) -> Result<Value, HostError> {
    let name = params["display_name"].as_str().map(str::trim).unwrap_or_default();
    if name.is_empty() {
        return Err(HostError::invalid("display_name", s::ERROR_DISPLAY_NAME));
    }
    match owner::folder_access(host)? {
        Access::NotSetUp => {}
        Access::Owner => return Err(HostError::invalid("registry", s::ERROR_ALREADY_SET_UP)),
        Access::ReadOnly { .. } | Access::Member { .. } => {
            return Err(HostError::invalid("registry", s::ERROR_OWNED_ELSEWHERE));
        }
    }
    // An empty folder on a computer that has used a registry is most likely a drive that is
    // not connected: starting a new registry there needs a tick.
    let cached = owner::has_cache(host)?;
    if cached && params["new_registry"].as_bool() != Some(true) {
        return Err(HostError::invalid("new_registry", s::ERROR_CONFIRM_NEW_REGISTRY));
    }
    host.user_set(owner::DISPLAY_NAME_KEY, &json!(name))?;
    let id = owner::ensure_install_id(host, name)?;
    let now = host.now_ms();
    owner::write_owner(host, &id, now)?;
    if cached {
        // The cached rows belong to the other registry.
        host.user_remove(CACHE_KEY)?;
    }
    // A new registry gets the default settings; an existing config.json must be one we can read.
    match host.read_file(reg::CONFIG_FILE)? {
        Some(bytes) => {
            reg::decode_config(&bytes)?;
        }
        None => host.write_file(reg::CONFIG_FILE, &reg::encode(reg::CONFIG_FILE, &reg::Config::new())?)?,
    }
    let mut store = Store::new(host);
    let shown = panel::render(
        &mut store,
        Known {
            display_name: Some(name.to_owned()),
            access: Some(Access::Owner),
            ..Known::default()
        },
    )?;
    store.host().show_panel(true)?;
    Ok(shown.value)
}
