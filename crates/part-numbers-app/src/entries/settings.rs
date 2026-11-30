//! Settings entries (Stage 5, §9.4): schemes, code lists, types and revision rules.
//!
//! Shop settings live in the registry's `config.json`, so only the owner install may change
//! them, and never from the offline cache. Each entry changes one thing, saves the whole config
//! through [`Store::save_config`] (which checks it) and redraws the panel. The personal settings
//! (the display name) are per user: see `set-display-name` in the panel entries.

use super::panel::{self, Known};
use super::{Effect, EntrySpec};
use crate::host::{Host, HostError};
use crate::owner::{self, Access};
use crate::store::Store;
use part_numbers_core::codes::{Code, CodeList, CodeStatus};
use part_numbers_core::record::RecordType;
use part_numbers_core::registry::Config;
use part_numbers_core::scheme::{self, CounterScope, Scheme, Segment};
use part_numbers_core::strings as s;
use serde_json::Value;

pub const ENTRIES: &[EntrySpec] = &[
    EntrySpec {
        name: "save-settings",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "edit-scheme",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "edit-code-list",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "edit-types",
        effect: Effect::Edit,
    },
];

pub fn run(host: &mut impl Host, entry: &str, params: &Value) -> Option<Result<Value, HostError>> {
    let change: fn(&mut Config, &Value) -> Result<(), HostError> = match entry {
        "save-settings" => save_settings,
        "edit-scheme" => edit_scheme,
        "edit-code-list" => edit_code_list,
        "edit-types" => edit_types,
        _ => return None,
    };
    Some(apply(host, params, change))
}

/// Checks that this install owns a reachable registry, changes a copy of the config, saves it
/// and redraws the panel.
fn apply(
    host: &mut impl Host,
    params: &Value,
    change: fn(&mut Config, &Value) -> Result<(), HostError>,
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
    let mut config = config.map_err(|e| store.error(e))?;
    change(&mut config, params)?;
    store.save_config(config).map_err(|e| store.error(e))?;
    let shown = panel::render(
        &mut store,
        Known {
            access: Some(Access::Owner),
            ..Known::default()
        },
    )?;
    Ok(shown.value)
}

fn text(params: &Value, key: &str) -> Option<String> {
    params[key].as_str().map(|t| t.trim().to_owned())
}

fn flag(params: &Value, key: &str) -> Result<Option<bool>, HostError> {
    match &params[key] {
        Value::Null => Ok(None),
        Value::Bool(b) => Ok(Some(*b)),
        _ => Err(HostError::invalid(key, "must be true or false")),
    }
}

/// `skip_letters` (letters never used in release labels) and `save_as_template` (empty turns
/// it off).
fn save_settings(config: &mut Config, params: &Value) -> Result<(), HostError> {
    let skip = text(params, "skip_letters");
    let template = text(params, "save_as_template");
    if skip.is_none() && template.is_none() {
        return Err(HostError::invalid("request", s::ERROR_NOTHING_TO_CHANGE));
    }
    if let Some(skip) = skip {
        config.revisions.skip = skip.to_uppercase();
    }
    if let Some(template) = template {
        config.save_as_template = Some(template).filter(|t| !t.is_empty());
    }
    Ok(())
}

/// Adds a new version of scheme `name` (§3.6): old versions never change. `segments` replaces
/// the segment list (and creates a new scheme), `digits` resizes every running number and
/// `counter` is `shared` or `per_code`.
fn edit_scheme(config: &mut Config, params: &Value) -> Result<(), HostError> {
    let name = text(params, "name").unwrap_or_default();
    let latest = config.book.latest(&name).ok().cloned();
    let mut next = match (&params["segments"], latest) {
        (Value::Null, Some(old)) => old,
        (Value::Null, None) => return Err(HostError::invalid("name", s::ERROR_UNKNOWN_SCHEME)),
        (segments, old) => Scheme {
            name: name.clone(),
            version: 0,
            segments: serde_json::from_value::<Vec<Segment>>(segments.clone())
                .map_err(|e| HostError::invalid("segments", e))?,
            counter: old.map(|o| o.counter).unwrap_or_default(),
        },
    };
    let mut changed = !params["segments"].is_null();
    if let Some(digits) = params["digits"].as_u64() {
        let digits = u8::try_from(digits).map_err(|e| HostError::invalid("digits", e))?;
        let mut found = false;
        for segment in &mut next.segments {
            if let Segment::Seq { digits: d } = segment {
                *d = digits;
                found = true;
            }
        }
        if !found {
            return Err(HostError::invalid("digits", s::ERROR_DIGITS));
        }
        changed = true;
    }
    if let Some(counter) = text(params, "counter") {
        next.counter = match counter.as_str() {
            "shared" => CounterScope::Shared,
            "per_code" => CounterScope::PerCode,
            _ => return Err(HostError::invalid("counter", s::ERROR_COUNTER)),
        };
        changed = true;
    }
    if !changed {
        return Err(HostError::invalid("request", s::ERROR_NOTHING_TO_CHANGE));
    }
    next.version = config.book.latest(&name).map_or(1, |o| o.version.saturating_add(1));
    config.book.add_version(next).map_err(HostError::from)
}

/// Adds or changes one code (§3.7). `parent` is the path of the code it sits under, such as
/// `ME` or `ME/10`; codes are never removed, only retired (`status`).
fn edit_code_list(config: &mut Config, params: &Value) -> Result<(), HostError> {
    let list_name = text(params, "list").unwrap_or_default();
    let value = text(params, "code").unwrap_or_default().to_uppercase();
    let mut list = config
        .book
        .code_lists
        .iter()
        .find(|l| l.name == list_name)
        .cloned()
        .unwrap_or_else(|| CodeList {
            name: list_name.clone(),
            codes: Vec::new(),
        });
    let mut level = &mut list.codes;
    if let Some(parent) = text(params, "parent").filter(|p| !p.is_empty()) {
        for step in parent.split('/') {
            let step = step.trim().to_uppercase();
            level = match level.iter_mut().find(|c| c.value == step) {
                Some(code) => &mut code.children,
                None => return Err(HostError::invalid("parent", s::ERROR_NO_PARENT)),
            };
        }
    }
    let description = text(params, "description");
    let notes = text(params, "notes");
    let status = match text(params, "status").as_deref() {
        None => None,
        Some("active") => Some(CodeStatus::Active),
        Some("retired") => Some(CodeStatus::Retired),
        Some(_) => return Err(HostError::invalid("status", s::ERROR_CODE_STATUS)),
    };
    let index = match level.iter().position(|c| c.value == value) {
        Some(i) => i,
        None => {
            level.push(Code::new(&value, ""));
            level.len().saturating_sub(1)
        }
    };
    let Some(code) = level.get_mut(index) else {
        return Err(HostError::invalid("code", s::ERROR_NOTHING_TO_CHANGE));
    };
    let before = code.clone();
    if let Some(d) = description {
        code.description = d;
    }
    if let Some(n) = notes {
        code.notes = Some(n).filter(|n| !n.is_empty());
    }
    if let Some(st) = status {
        code.status = st;
    }
    if *code == before {
        return Err(HostError::invalid("request", s::ERROR_NOTHING_TO_CHANGE));
    }
    config.book.set_code_list(list).map_err(HostError::from)
}

/// Adds or changes one record type (§2.1). A new type needs `name` and `prefix`; types are
/// disabled, never removed, because records refer to them by `key`.
fn edit_types(config: &mut Config, params: &Value) -> Result<(), HostError> {
    let key = text(params, "key").unwrap_or_default();
    let name = text(params, "name");
    let prefix = text(params, "prefix").map(|p| p.to_uppercase());
    let found = config.types.iter().position(|t| t.key == key);
    let is_new = found.is_none();
    let index = match found {
        Some(i) => i,
        None => {
            let (Some(name), Some(prefix)) = (name.clone(), prefix.clone()) else {
                return Err(HostError::invalid("key", s::ERROR_NEW_TYPE));
            };
            config.types.push(RecordType {
                key: key.clone(),
                name,
                prefix,
                has_file: true,
                revisions: true,
                enabled: true,
                scheme: scheme::SIMPLE.into(),
            });
            config.types.len().saturating_sub(1)
        }
    };
    let enabled = flag(params, "enabled")?;
    let has_file = flag(params, "has_file")?;
    let revisions = flag(params, "revisions")?;
    let scheme = text(params, "scheme");
    let Some(t) = config.types.get_mut(index) else {
        return Err(HostError::invalid("key", s::ERROR_NEW_TYPE));
    };
    let before = t.clone();
    if let Some(n) = name {
        t.name = n;
    }
    if let Some(p) = prefix {
        t.prefix = p;
    }
    if let Some(e) = enabled {
        t.enabled = e;
    }
    if let Some(h) = has_file {
        t.has_file = h;
    }
    if let Some(r) = revisions {
        t.revisions = r;
    }
    if let Some(sc) = scheme {
        t.scheme = sc;
    }
    if *t == before && !is_new {
        return Err(HostError::invalid("request", s::ERROR_NOTHING_TO_CHANGE));
    }
    Ok(())
}
