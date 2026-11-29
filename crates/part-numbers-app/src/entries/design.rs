//! Design entries (Stage 4, §7.1–§7.3): checks between the open design and the registry.
//!
//! Reserved entry names: check-design, fix-from-registry.

use super::panel::{self, Known};
use super::records::{DesignInfo, design_info, plugin_data, text};
use super::{Effect, EntrySpec};
use crate::host::{Host, HostError, Level};
use crate::owner::{self, Access};
use crate::store::Store;
use part_numbers_core::record::{Record, RecordId, Status};
use part_numbers_core::{METADATA_NAMESPACE, strings as s, supersession};
use serde_json::{Value, json};

pub const ENTRIES: &[EntrySpec] = &[
    EntrySpec {
        name: "check-design",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "fix-from-registry",
        effect: Effect::Edit,
    },
];

pub fn run(host: &mut impl Host, entry: &str, params: &Value) -> Option<Result<Value, HostError>> {
    match entry {
        "check-design" => Some(check_design(host, params)),
        "fix-from-registry" => Some(fix_from_registry(host, params)),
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

/// What is checked: the open design itself, or one of its components.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Subject {
    Design,
    Component,
}

/// A design or component's own number, revision and record link.
#[derive(Debug, Clone, Default)]
pub(super) struct Item {
    pub pn: Option<String>,
    pub revision: Option<String>,
    pub record_id: Option<RecordId>,
}

/// What a check found for one item.
#[derive(Debug, Clone, Default)]
pub(super) struct Outcome {
    pub pn: Option<String>,
    pub record: Option<Record>,
    pub warnings: Vec<Value>,
}

/// Checks one item against the registry (§7.1): the number, its record's status and the
/// revision. Only reads.
pub(super) fn check_item<H: Host>(store: &Store<'_, H>, item: &Item, subject: Subject) -> Result<Outcome, HostError> {
    let design = subject == Subject::Design;
    let mut warnings = Vec::new();
    let linked = match item.record_id {
        Some(id) => store.record(id).map_err(|e| store.error(e))?,
        None => None,
    };
    let record: Option<Record> = match (&item.pn, linked) {
        (None, linked) => {
            let message = if design { s::CHECK_NO_NUMBER } else { s::PART_NO_NUMBER };
            warnings.push(warning("no_number", message.into()));
            linked
        }
        (Some(pn), Some(record)) => {
            if record.pn != *pn {
                let message = if design {
                    s::check_mismatch(pn, &record.pn)
                } else {
                    s::part_mismatch(&record.pn)
                };
                warnings.push(warning("mismatch", message));
            }
            Some(record)
        }
        (Some(pn), None) => match store.find(pn).map_err(|e| store.error(e))? {
            Some(record) => {
                let message = if design {
                    s::CHECK_NOT_LINKED
                } else {
                    s::PART_NOT_LINKED
                };
                warnings.push(warning("not_linked", message.into()));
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
                let replacements: Vec<String> = supersession::resolve(store, record.id)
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
        if item.revision != record.revision {
            let registry = record.revision.as_deref().unwrap_or(s::CHECK_NONE);
            let message = if design {
                s::check_revision(item.revision.as_deref().unwrap_or(s::CHECK_NONE), registry)
            } else {
                s::part_revision(registry)
            };
            warnings.push(warning("revision", message));
        }
    }

    let pn = record.as_ref().map(|r| r.pn.clone()).or_else(|| item.pn.clone());
    Ok(Outcome { pn, record, warnings })
}

/// The This design tab's rows for a check result. Without a registry (`outcome` is `None`) the
/// tab shows only the design's own number and revision.
fn design_rows(item: &Item, outcome: Option<&Outcome>) -> Vec<(String, String)> {
    let record = outcome.and_then(|o| o.record.as_ref());
    let pn = outcome.and_then(|o| o.pn.as_deref()).or(item.pn.as_deref());
    let revision = match outcome {
        Some(_) => record.and_then(|r| r.revision.as_deref()).or(item.revision.as_deref()),
        None => item.revision.as_deref(),
    };
    let mut rows = vec![
        (s::COLUMN_NUMBER.to_owned(), pn.unwrap_or(s::STATUS_NOT_SET).to_owned()),
        (
            s::COLUMN_REVISION.to_owned(),
            revision.unwrap_or(s::CHECK_NO_REVISION).to_owned(),
        ),
    ];
    let Some(outcome) = outcome else {
        return rows;
    };
    if let Some(record) = record {
        rows.push((
            s::COLUMN_STATUS.to_owned(),
            panel::status_label(record.status).to_owned(),
        ));
    }
    for w in &outcome.warnings {
        let message = w["message"].as_str().unwrap_or_default();
        rows.push((s::DESIGN_WARNING.to_owned(), message.to_owned()));
    }
    if outcome.warnings.is_empty() {
        rows.push((s::DESIGN_RESULT.to_owned(), s::DESIGN_OK.to_owned()));
    }
    rows
}

/// The open design's own number, revision and record link, or `None` when no design is open.
fn design_item(host: &mut impl Host) -> Result<Option<Item>, HostError> {
    Ok(design_info(host)?.map(|info| Item {
        pn: info.pn,
        revision: info.revision,
        record_id: info.record_id,
    }))
}

/// The This design tab's rows, checked afresh. Called on every panel update, so it never fails:
/// a host or registry error leaves the tab with what could be read. `registry` is false when
/// the registry cannot be read (not set up, offline or unreachable).
pub(super) fn auto_rows<H: Host>(store: &mut Store<'_, H>, registry: bool) -> Vec<(String, String)> {
    let item = match design_item(store.host()) {
        Ok(Some(item)) => item,
        Ok(None) => return vec![(s::COLUMN_ITEM.to_owned(), s::DESIGN_NONE_OPEN.to_owned())],
        Err(_) => return Vec::new(),
    };
    let outcome = if registry {
        check_item(store, &item, Subject::Design).ok()
    } else {
        None
    };
    design_rows(&item, outcome.as_ref())
}

/// Components checked on one panel update; a larger assembly shows the rest as a count.
pub const MAX_PARTS_CHECKED: usize = 100;
/// Component rows shown on the Components tab, problems first.
pub const MAX_PART_ROWS: usize = 20;

/// One row of the Components tab: `(name, number, revision, result)`.
pub(super) type PartRow = [String; 4];

/// The open design's components (§7.1), each checked like the design, problems first. Never
/// fails: a host error leaves the list empty.
pub(super) fn part_rows<H: Host>(store: &mut Store<'_, H>, registry: bool) -> Vec<PartRow> {
    if !matches!(store.host().design_token(), Ok(token) if !token.is_null()) {
        return Vec::new();
    }
    let Ok(list) = store.host().command("component.list", &json!({"compact": true})) else {
        return Vec::new();
    };
    let ids: Vec<(u64, String)> = list["components"]
        .as_array()
        .map(|nodes| {
            nodes
                .iter()
                .filter_map(|n| Some((n["id"].as_u64()?, n["name"].as_str().unwrap_or_default().to_owned())))
                .filter(|(id, _)| *id != 0)
                .collect()
        })
        .unwrap_or_default();
    let total = ids.len();
    let mut problems = Vec::new();
    let mut fine = Vec::new();
    for (id, name) in ids.into_iter().take(MAX_PARTS_CHECKED) {
        let Ok(reply) = store.host().command("component.metadata", &json!({"component": id})) else {
            continue;
        };
        let item = Item {
            pn: text(&reply["part_number"]),
            revision: text(&reply["revision"]),
            record_id: reply["metadata"][METADATA_NAMESPACE]["record_id"].as_u64(),
        };
        let name = text(&reply["name"]).unwrap_or(name);
        let outcome = if registry {
            check_item(store, &item, Subject::Component).ok()
        } else {
            None
        };
        let pn = outcome
            .as_ref()
            .and_then(|o| o.pn.clone())
            .or_else(|| item.pn.clone())
            .unwrap_or_default();
        let revision = item.revision.clone().unwrap_or_default();
        let (result, bad) = match &outcome {
            Some(o) if o.warnings.is_empty() => (s::DESIGN_OK.to_owned(), false),
            Some(o) => {
                let messages: Vec<&str> = o.warnings.iter().filter_map(|w| w["message"].as_str()).collect();
                (messages.join("; "), true)
            }
            None => (String::new(), false),
        };
        let row = [name, pn, revision, result];
        if bad { problems.push(row) } else { fine.push(row) }
    }
    let mut rows: Vec<PartRow> = problems.into_iter().chain(fine).collect();
    if rows.len() > MAX_PART_ROWS || total > rows.len() {
        let shown = rows.len().min(MAX_PART_ROWS - 1);
        rows.truncate(shown);
        rows.push([
            s::parts_more(total - shown),
            String::new(),
            String::new(),
            String::new(),
        ]);
    }
    rows
}

/// Edit entry that changes nothing in the design: what is wrong between the open design and its
/// registry record (§7.1). Works on a read-only install too, since it only reads. Shows the result
/// on the This design tab and a one-line summary in the status bar, never a result window;
/// every other panel update checks the design again.
fn check_design(host: &mut impl Host, _params: &Value) -> Result<Value, HostError> {
    if panel::previewing(host)? {
        return Ok(Value::Null);
    }
    if owner::access(host)? == Access::NotSetUp {
        return Err(HostError::invalid("registry", s::ERROR_NOT_SET_UP));
    }
    let item = design_item(host)?.ok_or_else(|| HostError::invalid("design", s::ERROR_NO_DESIGN))?;
    let mut store = Store::new(host);
    let outcome = check_item(&store, &item, Subject::Design)?;
    let design = design_rows(&item, Some(&outcome));
    panel::render(
        &mut store,
        Known {
            design: Some(design),
            ..Known::default()
        },
    )?;
    let host = store.host();
    host.show_panel(true)?;
    // The status bar shows the last warning logged, so the summary goes last.
    if outcome.warnings.is_empty() {
        host.log(Level::Info, s::CHECK_DESIGN_FINE);
    } else {
        for warning in &outcome.warnings {
            host.log(Level::Warn, warning["message"].as_str().unwrap_or_default());
        }
        host.log(Level::Warn, &s::check_design_summary(outcome.warnings.len()));
    }
    let record = outcome.record.as_ref();
    Ok(json!({
        "pn": outcome.pn,
        "revision": record.and_then(|r| r.revision.clone()),
        "status": record.map(|r| r.status),
        "warnings": outcome.warnings,
    }))
}

// ---------------------------------------------------------------------------------------------
// Fix from registry (§9.3).

/// What fix-from-registry does to one design or component.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Fix {
    /// It already matches the registry, or has no number to fix.
    Keep,
    /// Write this record's number, revision, description and link.
    Write(Box<Record>),
    /// Left as it is, with the reason.
    NotFixable(String),
}

fn trimmed(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|t| !t.is_empty())
}

/// Plans the fix for one item. Its number finds the record; a superseded or obsolete record
/// gives way to the end of its replacement chain. Only reads.
pub(super) fn plan_fix<H: Host>(store: &Store<'_, H>, item: &DesignInfo) -> Result<Fix, HostError> {
    let Some(pn) = &item.pn else {
        return Ok(Fix::Keep);
    };
    let Some(record) = store.find(pn).map_err(|e| store.error(e))? else {
        return Ok(Fix::NotFixable(s::check_unknown(pn)));
    };
    let target = if record.status == Status::Active {
        record
    } else {
        let word = status_word(record.status);
        let mut replacements: Vec<Record> = supersession::resolve(store, record.id)
            .map_err(|e| store.error(e))?
            .into_iter()
            .filter(|r| r.id != record.id)
            .collect();
        match (replacements.pop(), replacements.is_empty()) {
            (Some(only), true) => only,
            (Some(_), false) => return Ok(Fix::NotFixable(s::fix_several_replacements(&record.pn, word))),
            (None, _) => return Ok(Fix::NotFixable(s::fix_no_replacement(&record.pn, word))),
        }
    };
    let same = item.pn.as_deref() == Some(target.pn.as_str())
        && trimmed(&item.revision) == trimmed(&target.revision)
        && trimmed(&item.description) == trimmed(&target.description)
        && item.record_id == Some(target.id);
    Ok(if same { Fix::Keep } else { Fix::Write(Box::new(target)) })
}

/// The open design's components with their own values, the first [`MAX_PARTS_CHECKED`] like
/// the Components tab.
fn component_infos(host: &mut impl Host) -> Result<Vec<(u64, DesignInfo)>, HostError> {
    let list = host.command("component.list", &json!({"compact": true}))?;
    let ids: Vec<u64> = list["components"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| n["id"].as_u64())
        .filter(|id| *id != 0)
        .take(MAX_PARTS_CHECKED)
        .collect();
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let reply = host.command("component.metadata", &json!({"component": id}))?;
        let info = DesignInfo {
            pn: text(&reply["part_number"]),
            revision: text(&reply["revision"]),
            description: text(&reply["description"]),
            record_id: reply["metadata"][METADATA_NAMESPACE]["record_id"].as_u64(),
        };
        out.push((id, info));
    }
    Ok(out)
}

/// Edit entry: writes the registry's number, revision and description back into the open
/// design and its components wherever they differ, as one undoable step, then checks again.
/// Writes nothing to the registry, but needs an install that may write to it.
fn fix_from_registry(host: &mut impl Host, _params: &Value) -> Result<Value, HostError> {
    match owner::access(host)? {
        Access::NotSetUp => return Err(HostError::invalid("registry", s::ERROR_NOT_SET_UP)),
        Access::ReadOnly { .. } => return Err(HostError::invalid("registry", s::ERROR_OWNED_ELSEWHERE)),
        Access::Owner | Access::Member { .. } => {}
    }
    let design = design_info(host)?.ok_or_else(|| HostError::invalid("design", s::ERROR_NO_DESIGN))?;
    let components = component_infos(host)?;
    let mut store = Store::new(host);
    let mut fixed = Vec::new();
    let mut not_fixable = Vec::new();

    match plan_fix(&store, &design)? {
        Fix::Keep => {}
        Fix::NotFixable(why) => not_fixable.push(why),
        Fix::Write(record) => {
            let values = json!({
                "part_number": record.pn,
                "revision": record.revision,
                "description": record.description,
                (METADATA_NAMESPACE): plugin_data(&record),
            });
            store
                .host()
                .command("document.metadata.set", &json!({"values": values}))?;
            fixed.push(record.pn);
        }
    }
    for (component, info) in &components {
        if store.host().cancelled() {
            return Err(HostError::Cancelled);
        }
        match plan_fix(&store, info)? {
            Fix::Keep => {}
            Fix::NotFixable(why) => not_fixable.push(why),
            Fix::Write(record) => {
                store.host().command(
                    "component.metadata.set",
                    &json!({
                        "component": component,
                        "part_number": record.pn,
                        "description": record.description,
                        "revision": record.revision,
                        "values": {(METADATA_NAMESPACE): plugin_data(&record)},
                    }),
                )?;
                fixed.push(record.pn);
            }
        }
    }

    // Reads later in the run see its writes, so this is the check after the fix.
    let item = design_item(store.host())?.ok_or_else(|| HostError::invalid("design", s::ERROR_NO_DESIGN))?;
    let outcome = check_item(&store, &item, Subject::Design)?;
    let summary = s::fix_summary(fixed.len(), &not_fixable);
    let mut rows = design_rows(&item, Some(&outcome));
    rows.push((s::DESIGN_FIXED.to_owned(), summary.clone()));
    panel::render(
        &mut store,
        Known {
            design: Some(rows),
            ..Known::default()
        },
    )?;
    Ok(json!({"fixed": fixed, "not_fixable": not_fixable, "summary": summary}))
}

#[cfg(test)]
mod fix_tests {
    use super::*;
    use crate::fake::FakeHost;

    #[test]
    fn the_summary_names_what_was_not_fixed() {
        let void = s::fix_no_replacement("PRT-00007", s::STATUS_WORD_VOID);
        assert_eq!(
            s::fix_summary(3, &[void]),
            "Fixed 3 parts. PRT-00007 is void and has no replacement."
        );
        assert_eq!(s::fix_summary(1, &[]), "Fixed 1 part.");
        assert_eq!(s::fix_summary(0, &[]), "Nothing to fix.");
        let many: Vec<String> = (0..5).map(|i| s::check_unknown(&format!("X-{i}"))).collect();
        assert!(s::fix_summary(0, &many).ends_with(" 2 more not fixed."));
    }

    #[test]
    fn an_item_without_a_number_is_kept() {
        let mut host = FakeHost::new();
        let store = Store::new(&mut host);
        assert_eq!(plan_fix(&store, &DesignInfo::default()), Ok(Fix::Keep));
    }
}
