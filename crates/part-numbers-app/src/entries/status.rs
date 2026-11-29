//! Status entries: the registry's state and setting it up (Stage 1).

use super::{Effect, EntrySpec};
use crate::host::{Cell, Datum, Host, HostError};
use crate::owner::{self, Access};
use crate::ui::STATUS_BIND;
use part_numbers_core::registry as reg;
use part_numbers_core::strings as s;
use serde_json::{Value, json};

pub const ENTRIES: &[EntrySpec] = &[
    EntrySpec {
        name: "refresh",
        effect: Effect::Read,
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

fn display_name(host: &mut impl Host) -> Result<Option<String>, HostError> {
    Ok(host
        .user_get(owner::DISPLAY_NAME_KEY)?
        .and_then(|v| v.as_str().map(str::to_owned)))
}

fn access_label(access: &Access) -> &'static str {
    match access {
        Access::NotSetUp => s::STATUS_NOT_SET_UP,
        Access::Owner => s::STATUS_READY,
        Access::ReadOnly { .. } => s::STATUS_READ_ONLY,
    }
}

fn access_code(access: &Access) -> &'static str {
    match access {
        Access::NotSetUp => "not_set_up",
        Access::Owner => "owner",
        Access::ReadOnly { .. } => "read_only",
    }
}

fn status_rows(access: &Access, name: Option<&str>) -> Vec<Datum> {
    let rows = [
        (s::STATUS_REGISTRY, access_label(access)),
        (s::STATUS_DISPLAY_NAME, name.unwrap_or(s::STATUS_NOT_SET)),
    ];
    let mut cells = Vec::new();
    for (i, (item, value)) in rows.iter().enumerate() {
        let path = |key: &str| format!("{STATUS_BIND}/{i}/{key}");
        cells.push(Datum {
            path: path("id"),
            value: Cell::Text(format!("s{i}")),
        });
        cells.push(Datum {
            path: path("item"),
            value: Cell::Text((*item).into()),
        });
        cells.push(Datum {
            path: path("value"),
            value: Cell::Text((*value).into()),
        });
    }
    cells
}

/// Read entry: shows whether the registry is set up and who owns it.
fn refresh(host: &mut impl Host) -> Result<Value, HostError> {
    let access = owner::access(host)?;
    let name = display_name(host)?;
    host.set_panel(status_rows(&access, name.as_deref()))?;
    Ok(json!({"registry": access_code(&access), "display_name": name}))
}

/// Edit entry: claims an empty registry folder for this install.
fn set_up(host: &mut impl Host, params: &Value) -> Result<Value, HostError> {
    let name = params["display_name"].as_str().map(str::trim).unwrap_or_default();
    if name.is_empty() {
        return Err(HostError::invalid("display_name", s::ERROR_DISPLAY_NAME));
    }
    match owner::access(host)? {
        Access::NotSetUp => {}
        Access::Owner => return Err(HostError::invalid("registry", s::ERROR_ALREADY_SET_UP)),
        Access::ReadOnly { .. } => {
            return Err(HostError::invalid("registry", s::ERROR_OWNED_ELSEWHERE));
        }
    }
    host.user_set(owner::DISPLAY_NAME_KEY, &json!(name))?;
    let id = owner::ensure_install_id(host, name)?;
    let now = host.now_ms();
    owner::write_owner(host, &id, now)?;
    // A new registry gets the default settings; an existing config.json must be one we can read.
    match host.read_file(reg::CONFIG_FILE)? {
        Some(bytes) => {
            reg::decode_config(&bytes)?;
        }
        None => host.write_file(reg::CONFIG_FILE, &reg::encode(reg::CONFIG_FILE, &reg::Config::new())?)?,
    }
    let access = Access::Owner;
    host.set_panel(status_rows(&access, Some(name)))?;
    host.show_panel(true)?;
    Ok(json!({"registry": access_code(&access), "display_name": name}))
}
