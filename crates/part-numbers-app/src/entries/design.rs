//! Design entries (Stage 4, §7.1–§7.3): checks between the open design and the registry.
//!
//! Reserved entry names: check-design.

use super::records::design_info;
use super::{Effect, EntrySpec};
use crate::host::{Host, HostError};
use crate::owner::{self, Access};
use crate::store::Store;
use part_numbers_core::record::{Record, Status};
use part_numbers_core::{strings as s, supersession};
use serde_json::{Value, json};

pub const ENTRIES: &[EntrySpec] = &[EntrySpec {
    name: "check-design",
    effect: Effect::Read,
}];

pub fn run(host: &mut impl Host, entry: &str, params: &Value) -> Option<Result<Value, HostError>> {
    match entry {
        "check-design" => Some(check_design(host, params)),
        _ => None,
    }
}

fn warning(code: &str, message: String) -> Value {
    json!({"code": code, "message": message})
}

fn status_word(status: Status) -> &'static str {
    match status {
        Status::Active => "",
        Status::Superseded => s::STATUS_WORD_SUPERSEDED,
        Status::Obsolete => s::STATUS_WORD_OBSOLETE,
        Status::Void => s::STATUS_WORD_VOID,
    }
}

/// Read entry: what is wrong between the open design and its registry record (§7.1). Works on a
/// read-only install too, since it only reads.
fn check_design(host: &mut impl Host, _params: &Value) -> Result<Value, HostError> {
    if owner::access(host)? == Access::NotSetUp {
        return Err(HostError::invalid("registry", s::ERROR_NOT_SET_UP));
    }
    let info = design_info(host)?.ok_or_else(|| HostError::invalid("design", s::ERROR_NO_DESIGN))?;
    let store = Store::new(host);
    let mut warnings = Vec::new();

    let linked = match info.record_id {
        Some(id) => store.record(id).map_err(|e| store.error(e))?,
        None => None,
    };
    let record: Option<Record> = match (&info.pn, linked) {
        (None, linked) => {
            warnings.push(warning("no_number", s::CHECK_NO_NUMBER.into()));
            linked
        }
        (Some(pn), Some(record)) => {
            if record.pn != *pn {
                warnings.push(warning("mismatch", s::check_mismatch(pn, &record.pn)));
            }
            Some(record)
        }
        (Some(pn), None) => match store.find(pn).map_err(|e| store.error(e))? {
            Some(record) => {
                warnings.push(warning("not_linked", s::CHECK_NOT_LINKED.into()));
                Some(record)
            }
            None => {
                warnings.push(warning("unknown", s::check_unknown(pn)));
                None
            }
        },
    };

    if let Some(record) = &record {
        match record.status {
            Status::Active => {}
            Status::Void => warnings.push(warning("void", s::check_status(&record.pn, s::STATUS_WORD_VOID))),
            status => {
                let word = status_word(status);
                let replacements: Vec<String> = supersession::resolve(&store, record.id)
                    .map_err(|e| store.error(e))?
                    .into_iter()
                    .filter(|r| r.id != record.id)
                    .map(|r| r.pn)
                    .collect();
                if replacements.is_empty() {
                    warnings.push(warning("status", s::check_status(&record.pn, word)));
                } else {
                    warnings.push(warning(
                        "use_instead",
                        s::check_use_instead(&record.pn, word, &replacements.join(", ")),
                    ));
                }
            }
        }
        if info.revision != record.revision {
            warnings.push(warning(
                "revision",
                s::check_revision(
                    info.revision.as_deref().unwrap_or(s::CHECK_NONE),
                    record.revision.as_deref().unwrap_or(s::CHECK_NONE),
                ),
            ));
        }
    }

    Ok(json!({
        "pn": record.as_ref().map(|r| r.pn.clone()).or(info.pn),
        "revision": record.as_ref().and_then(|r| r.revision.clone()),
        "status": record.as_ref().map(|r| r.status),
        "warnings": warnings,
    }))
}
