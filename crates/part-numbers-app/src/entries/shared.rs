//! Shared-registry entries (§6.5): the owner shares the registry, adds and retires members, and
//! every install can show the ID the owner needs to add it.
//!
//! Only the owner changes the `shared` section of `config.json`, so these entries use the same
//! checks as the settings entries. A member's own numbers come from its share of each range and
//! its records live under `slots/<slot>/`, so no file has two writers.

use super::panel::{self, Known};
use super::{Effect, EntrySpec};
use crate::host::{Host, HostError, Level};
use crate::owner::{self, Access};
use crate::store::Store;
use crate::ui;
use part_numbers_core::Error;
use part_numbers_core::registry::{self, Config, SHARED_CONFIG_VERSION, Shared};
use part_numbers_core::strings as s;
use serde_json::{Value, json};

pub const ENTRIES: &[EntrySpec] = &[
    EntrySpec {
        name: "share-registry",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "add-member",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "retire-member",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "install-id",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: ui::SELECT_MEMBER_ENTRY,
        effect: Effect::Edit,
    },
];

pub fn run(host: &mut impl Host, entry: &str, params: &Value) -> Option<Result<Value, HostError>> {
    let change: fn(&mut Config, &mut Store<'_, _>, &Value) -> Result<(), HostError> = match entry {
        "share-registry" => share_registry,
        "add-member" => add_member,
        "retire-member" => retire_member,
        "install-id" => return Some(show_install_id(host)),
        ui::SELECT_MEMBER_ENTRY => return Some(select_member(host, params)),
        _ => return None,
    };
    Some(apply(host, params, change))
}

/// Checks that this install owns a reachable registry, changes a copy of the config, saves it
/// (which checks the shares against the saved ones) and redraws the panel.
fn apply<H: Host>(
    host: &mut H,
    params: &Value,
    change: fn(&mut Config, &mut Store<'_, H>, &Value) -> Result<(), HostError>,
) -> Result<Value, HostError> {
    match owner::access(host) {
        Ok(Access::Owner) => {}
        Ok(Access::NotSetUp) => return Err(HostError::invalid("registry", s::ERROR_NOT_SET_UP)),
        Ok(Access::ReadOnly { .. }) => return Err(HostError::invalid("registry", s::ERROR_OWNED_ELSEWHERE)),
        Ok(Access::Member { .. }) => return Err(HostError::invalid("registry", s::ERROR_OWNER_ONLY)),
        Err(e) if panel::unreachable(&e) => return Err(HostError::invalid("registry", s::ERROR_OFFLINE)),
        Err(e) => return Err(e),
    }
    let mut store = Store::new(host);
    let config = store.config().cloned();
    let before = config.map_err(|e| store.error(e))?;
    let mut config = before.clone();
    change(&mut config, &mut store, params)?;
    // A member picked in the Members table and now retired is no longer picked.
    let mut view = panel::load_view(store.host());
    if view
        .member
        .is_some_and(|slot| panel::active_member(&config, slot).is_none())
    {
        view.member = None;
        view.confirm_retire = None;
        store.host().user_set(panel::VIEW_KEY, &json!(view))?;
    }
    // A first Retire member press only asks for the second one, so the config is unchanged.
    if config != before {
        store.save_config(config).map_err(|e| store.error(e))?;
    }
    let shown = panel::render(
        &mut store,
        Known {
            view: Some(view),
            access: Some(Access::Owner),
            ..Known::default()
        },
    )?;
    Ok(shown.value)
}

/// A share in whole percent (1 to 99), as thousandths of every range.
fn share(params: &Value) -> Result<u64, HostError> {
    let percent = params["share"].as_u64().unwrap_or(0);
    if !(1..=99).contains(&percent) {
        return Err(Error::ShareSize(percent).into());
    }
    Ok(percent * 10)
}

/// `share`: the owner's percent of every range. Refused when the registry already uses ids or
/// running numbers past it.
fn share_registry<H: Host>(config: &mut Config, store: &mut Store<'_, H>, params: &Value) -> Result<(), HostError> {
    if config.shared.is_some() {
        return Err(Error::AlreadyShared.into());
    }
    let owner_end = share(params)?;
    let counters = store.counters().map(|c| c.clone());
    let counters = counters.map_err(|e| store.error(e))?;
    registry::check_owner_share(owner_end, &counters, &config.book)?;
    config.shared = Some(Shared::new(owner_end));
    config.schema_version = SHARED_CONFIG_VERSION;
    Ok(())
}

/// `install_id` (from Show install ID on the member's computer), `name` and `share` (percent).
fn add_member<H: Host>(config: &mut Config, store: &mut Store<'_, H>, params: &Value) -> Result<(), HostError> {
    let shared = config.shared.as_mut().ok_or(Error::NotShared)?;
    let install_id = params["install_id"].as_str().unwrap_or_default().trim();
    if !part_numbers_core::ids::is_install_id(install_id) {
        return Err(HostError::invalid("install_id", s::ERROR_MEMBER_INSTALL_ID));
    }
    let name = params["name"].as_str().unwrap_or_default().trim();
    if name.is_empty() {
        return Err(HostError::invalid("name", s::ERROR_MEMBER_NAME));
    }
    let share = share(params)?;
    let own = owner::install_id(store.host())?;
    if own.as_deref() == Some(install_id) {
        return Err(Error::MemberExists(install_id.into()).into());
    }
    shared.add(install_id, name, share)?;
    Ok(())
}

/// `slot` and `confirm`: the member stops writing, and its share is never given again. From the
/// Members tab, the Retire member button acts on the picked row: the first press marks the row
/// "Press Retire member again", and a second press on the same row retires it.
fn retire_member<H: Host>(config: &mut Config, store: &mut Store<'_, H>, params: &Value) -> Result<(), HostError> {
    if config.shared.is_none() {
        return Err(Error::NotShared.into());
    }
    let pressed = params["event"] == "press" && params["path"] == ui::RETIRE_MEMBER_ENTRY;
    let slot = if pressed {
        let mut view = panel::load_view(store.host());
        let slot = view
            .member
            .filter(|&slot| panel::active_member(config, slot).is_some())
            .ok_or_else(|| HostError::invalid("slot", s::ERROR_PICK_MEMBER))?;
        if view.confirm_retire != Some(slot) {
            view.confirm_retire = Some(slot);
            store.host().user_set(panel::VIEW_KEY, &json!(view))?;
            return Ok(());
        }
        slot
    } else {
        let slot = params["slot"]
            .as_u64()
            .filter(|&slot| slot > 0)
            .ok_or_else(|| HostError::invalid("slot", s::ERROR_SLOT))?;
        if params["confirm"].as_bool() != Some(true) {
            return Err(HostError::invalid("confirm", s::ERROR_CONFIRM_RETIRE));
        }
        slot
    };
    config.shared.as_mut().ok_or(Error::NotShared)?.retire(slot)?;
    Ok(())
}

/// Edit entry: picks the member that Retire member acts on. Takes a Members table event (`row`)
/// or `slot`. No row, the owner's or a retired member's row, or the picked row again clears the
/// pick; a `slot` that is not an active member is refused.
fn select_member(host: &mut impl Host, params: &Value) -> Result<Value, HostError> {
    let mut view = panel::load_view(host);
    let mut store = Store::new(host);
    let access = owner::access(store.host());
    match &access {
        Ok(Access::NotSetUp) => return Err(HostError::invalid("registry", s::ERROR_NOT_SET_UP)),
        Ok(_) => {}
        Err(e) if panel::unreachable(e) => return Err(HostError::invalid("registry", s::ERROR_OFFLINE)),
        Err(e) => return Err(e.clone()),
    }
    let config = store.config().cloned();
    let config = config.map_err(|e| store.error(e))?;
    if config.shared.is_none() {
        return Err(Error::NotShared.into());
    }
    let active = |slot: u64| panel::active_member(&config, slot).is_some();
    view.member = if params["path"] == ui::MEMBERS_BIND {
        params["row"]
            .as_str()
            .and_then(|row| row.trim().parse::<u64>().ok())
            .filter(|&slot| active(slot) && view.member != Some(slot))
    } else {
        match params["slot"].as_u64() {
            None => None,
            Some(slot) if active(slot) => Some(slot),
            Some(slot) => return Err(Error::UnknownMember(slot).into()),
        }
    };
    // A new pick needs its own two presses.
    view.confirm_retire = None;
    store.host().user_set(panel::VIEW_KEY, &json!(view))?;
    let shown = panel::render(
        &mut store,
        Known {
            view: Some(view),
            access: access.ok(),
            ..Known::default()
        },
    )?;
    Ok(shown.value)
}

/// Shows this install's ID (made on first use), for the owner to add it as a member.
fn show_install_id(host: &mut impl Host) -> Result<Value, HostError> {
    let name = host
        .user_get(owner::DISPLAY_NAME_KEY)?
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    let id = owner::ensure_install_id(host, &name)?;
    host.log(Level::Info, &s::install_id_line(&id));
    Ok(json!({ "install_id": id }))
}
