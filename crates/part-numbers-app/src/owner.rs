//! Single-workstation ownership of the registry (§6.4), and the members the owner lets write
//! to their own share of a shared registry (§6.5).

use crate::host::{Host, HostError};
use part_numbers_core::ids;
use part_numbers_core::strings as s;
use serde_json::{Value, json};

pub const OWNER_FILE: &str = "owner.json";
pub const OWNER_SCHEMA: u64 = 1;
/// Per-user storage key of this install's ID.
pub const INSTALL_ID_KEY: &str = "install_id";
/// Per-user storage key of the display name (§8).
pub const DISPLAY_NAME_KEY: &str = "display_name";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    /// No `owner.json` in the folder yet.
    NotSetUp,
    /// This install owns the registry.
    Owner,
    /// Another install owns it: read-only here.
    ReadOnly { owner: String },
    /// Another install owns it and has made this install a member of the shared registry: it
    /// writes only to `slot`.
    Member { owner: String, slot: u64 },
}

/// Reads `owner.json`, or `None` when there is none. Like every registry file it goes through
/// the size, `schema_version` and migration checks, so a newer owner file is refused.
pub fn read_owner(host: &mut impl Host) -> Result<Option<String>, HostError> {
    let Some(bytes) = host.read_file(OWNER_FILE)? else {
        return Ok(None);
    };
    let value: Value = part_numbers_core::registry::decode(OWNER_FILE, &bytes)?;
    let id = value["install_id"].as_str().unwrap_or_default();
    if !ids::is_install_id(id) {
        return Err(HostError::invalid(OWNER_FILE, "install_id is missing or malformed"));
    }
    Ok(Some(id.to_owned()))
}

/// This install's ID, if it has one.
pub fn install_id(host: &mut impl Host) -> Result<Option<String>, HostError> {
    Ok(host
        .user_get(INSTALL_ID_KEY)?
        .and_then(|v| v.as_str().map(str::to_owned)))
}

/// The registry's access as the folder shows it. An empty folder on a computer that has
/// cached rows from a registry is most likely a network drive that is not connected, so it
/// counts as unreachable (offline) rather than not set up. Only set-up looks past that, with
/// [`folder_access`].
pub fn access(host: &mut impl Host) -> Result<Access, HostError> {
    let access = folder_access(host)?;
    if access == Access::NotSetUp && has_cache(host)? {
        // Counted as unreachable, like a refused folder read.
        return Err(HostError::invalid("path", s::ERROR_REGISTRY_EMPTY));
    }
    Ok(access)
}

/// True when this computer has cached rows from a registry (§6.6).
pub fn has_cache(host: &mut impl Host) -> Result<bool, HostError> {
    Ok(!crate::store::cached_rows(host).is_empty())
}

/// The registry's access from `owner.json` alone.
pub fn folder_access(host: &mut impl Host) -> Result<Access, HostError> {
    let Some(owner) = read_owner(host)? else {
        return Ok(Access::NotSetUp);
    };
    match install_id(host)? {
        Some(mine) if mine == owner => Ok(Access::Owner),
        Some(mine) => match member_slot(host, &mine) {
            Some(slot) => Ok(Access::Member { owner, slot }),
            None => Ok(Access::ReadOnly { owner }),
        },
        None => Ok(Access::ReadOnly { owner }),
    }
}

/// The slot of `install_id` when the folder's settings make it an active member. Settings that
/// cannot be read give no slot: the install is then read-only, never a writer by guess.
fn member_slot(host: &mut impl Host, install_id: &str) -> Option<u64> {
    let bytes = host.read_file(part_numbers_core::registry::CONFIG_FILE).ok()??;
    let config = part_numbers_core::registry::decode_config(&bytes).ok()?;
    config.shared?.member(install_id).map(|m| m.slot)
}

/// This install's ID, made and stored on first use.
pub fn ensure_install_id(host: &mut impl Host, display_name: &str) -> Result<String, HostError> {
    if let Some(id) = install_id(host)? {
        return Ok(id);
    }
    let token = host.design_token()?.to_string();
    let now = host.now_ms();
    let id = ids::install_id(now, &token, display_name);
    host.user_set(INSTALL_ID_KEY, &json!(id))?;
    Ok(id)
}

/// Writes `owner.json` naming `install_id`.
pub fn write_owner(host: &mut impl Host, install_id: &str, now_ms: u64) -> Result<(), HostError> {
    let body = json!({"schema_version": OWNER_SCHEMA, "install_id": install_id, "since_ms": now_ms});
    host.write_file(OWNER_FILE, body.to_string().as_bytes())
}
