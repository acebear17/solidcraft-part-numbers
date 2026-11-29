//! Record entries (Stage 4, §5, §7): issuing, revising, releasing, superseding and fixing records.
//!
//! Reserved entry names: assign, assign-all, revise, release, supersede, obsolete, void, take-over, edit-record.

use std::collections::BTreeSet;

use super::{Effect, EntrySpec};
use crate::host::{Host, HostError, Level};
use crate::owner::{self, Access};
use crate::store::Store;
use part_numbers_core::record::{
    Action, Interchangeability, LinkMeta, Record, RecordId, RecordType, Stamp, Status, check_text, find_type,
};
use part_numbers_core::registry::{Config, Placement};
use part_numbers_core::revision::{self, Revision};
use part_numbers_core::scheme::{Built, Inputs};
use part_numbers_core::{Error, METADATA_NAMESPACE, strings as s, time};
use part_numbers_core::{similar, supersession};
use serde_json::{Map, Value, json};

pub const ENTRIES: &[EntrySpec] = &[
    EntrySpec {
        name: "assign",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "assign-all",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "revise",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "release",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "supersede",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "obsolete",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "void",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "take-over",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "edit-record",
        effect: Effect::Edit,
    },
];

pub fn run(host: &mut impl Host, entry: &str, params: &Value) -> Option<Result<Value, HostError>> {
    Some(match entry {
        "assign" => assign(host, params),
        "assign-all" => assign_all(host, params),
        "revise" => revise(host, params, false),
        "release" => revise(host, params, true),
        "supersede" => supersede(host, params),
        "obsolete" => obsolete(host, params),
        "void" => void(host, params),
        "take-over" => take_over(host, params),
        "edit-record" => edit_record(host, params),
        _ => return None,
    })
}

/// The default Save As file name (§7.2) when the registry has no template of its own.
pub const DEFAULT_SAVE_AS: &str = "{pn}_{rev}_{description}";
/// The design file extension Save As writes.
const DESIGN_EXTENSION: &str = ".solidcraft";
/// The longest file name Save As builds, before the extension.
const MAX_FILE_NAME: usize = 120;

// ---------------------------------------------------------------------------------------------
// Shared helpers (also used by the design entries).

fn display_name(host: &mut impl Host) -> Result<Option<String>, HostError> {
    Ok(host
        .user_get(owner::DISPLAY_NAME_KEY)?
        .and_then(|v| v.as_str().map(str::trim).map(str::to_owned))
        .filter(|n| !n.is_empty()))
}

/// Only the install that owns the registry writes (§6.4), and the members of a shared registry,
/// each to its own slot (§6.5). Returns who is writing and when, and the slot written to.
pub(super) fn writer(host: &mut impl Host) -> Result<(Stamp, u64), HostError> {
    let slot = match owner::access(host)? {
        Access::NotSetUp => return Err(HostError::invalid("registry", s::ERROR_NOT_SET_UP)),
        Access::ReadOnly { .. } => return Err(HostError::invalid("registry", s::ERROR_OWNED_ELSEWHERE)),
        Access::Owner => 0,
        Access::Member { slot, .. } => slot,
    };
    let by = display_name(host)?.ok_or_else(|| HostError::invalid("display_name", s::ERROR_DISPLAY_NAME))?;
    let stamp = Stamp {
        at_ms: host.now_ms(),
        by,
    };
    Ok((stamp, slot))
}

/// What the open design says about itself (§7.1).
#[derive(Debug, Default)]
pub(super) struct DesignInfo {
    pub pn: Option<String>,
    pub revision: Option<String>,
    pub description: Option<String>,
    /// The record id in the plugin's own data, when the plugin assigned the number.
    pub record_id: Option<RecordId>,
}

pub(super) fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

/// The open design's properties, or `None` when no design is open.
pub(super) fn design_info(host: &mut impl Host) -> Result<Option<DesignInfo>, HostError> {
    if host.design_token()?.is_null() {
        return Ok(None);
    }
    // `document.inspect` is a read command, so check-design (a read entry) may call it too; its
    // `metadata` holds the design properties by key, beside other tools' namespaced keys.
    let args = json!({"timeline": false, "bodies": false});
    let reply = host.command("document.inspect", &args)?;
    let metadata = &reply["metadata"];
    Ok(Some(DesignInfo {
        pn: text(&metadata["part_number"]),
        revision: text(&metadata["revision"]),
        description: text(&metadata["description"]),
        record_id: metadata[METADATA_NAMESPACE]["record_id"].as_u64(),
    }))
}

/// The plugin's own data for a record, as written into designs and components (§7.1). The
/// registry id is left out until shared-folder mode needs one (§6.5).
pub(super) fn plugin_data(record: &Record) -> Value {
    json!({
        "record_id": record.id,
        "scheme": {"name": record.scheme.name, "version": record.scheme.version},
    })
}

fn param_text(params: &Value, key: &str) -> Option<String> {
    text(&params[key])
}

fn param_texts(params: &Value, key: &str) -> Vec<String> {
    match &params[key] {
        Value::Array(items) => items
            .iter()
            .filter_map(|v| v.as_str().map(|t| t.trim().to_owned()))
            .collect(),
        Value::String(one) => vec![one.trim().to_owned()],
        _ => Vec::new(),
    }
}

fn checked(field: &str, value: Option<String>) -> Result<Option<String>, HostError> {
    if let Some(v) = &value {
        check_text(v).map_err(|e| HostError::invalid(field, e))?;
    }
    Ok(value)
}

/// The record a request is about: the part number in `pn`, else the open design's record.
fn target<H: Host>(store: &mut Store<'_, H>, params: &Value) -> Result<Record, HostError> {
    if let Some(pn) = param_text(params, "pn") {
        return find_pn(store, &pn, "pn");
    }
    let info = design_info(store.host())?.ok_or_else(|| HostError::invalid("pn", s::ERROR_NO_TARGET))?;
    if let Some(id) = info.record_id
        && let Some(record) = store.record(id).map_err(|e| store.error(e))?
    {
        return Ok(record);
    }
    match info.pn {
        Some(pn) => find_pn(store, &pn, "pn"),
        None => Err(HostError::invalid("pn", s::ERROR_NO_TARGET)),
    }
}

fn find_pn<H: Host>(store: &Store<'_, H>, pn: &str, field: &str) -> Result<Record, HostError> {
    store
        .find(pn)
        .map_err(|e| store.error(e))?
        .ok_or_else(|| HostError::invalid(field, s::unknown_number(pn)))
}

fn config<H: Host>(store: &mut Store<'_, H>) -> Result<Config, HostError> {
    match store.config() {
        Ok(c) => Ok(c.clone()),
        Err(e) => Err(store.error(e)),
    }
}

fn record_type(config: &Config, key: &str) -> Result<RecordType, Error> {
    find_type(&config.types, key).cloned()
}

/// Saves changed records and moves them to the front of the offline cache.
fn save<H: Host>(store: &mut Store<'_, H>, records: &[Record]) -> Result<(), HostError> {
    store.save_records(records).map_err(|e| store.error(e))?;
    store.remember(records)
}

/// Whether the open design holds `record`, so its properties follow the registry.
fn design_holds<H: Host>(store: &mut Store<'_, H>, record: &Record) -> Result<bool, HostError> {
    Ok(design_info(store.host())?.is_some_and(|i| i.record_id == Some(record.id)))
}

fn reply(record: &Record) -> Value {
    json!({
        "pn": record.pn,
        "revision": record.revision,
        "status": record.status,
        "description": record.description,
    })
}

// ---------------------------------------------------------------------------------------------
// Issuing numbers (§3, §7.2, §7.3).

/// What a new number is built from: a record type, a scheme and the user's choices.
struct Request {
    rtype: RecordType,
    inputs: Inputs,
    manual: Option<String>,
    scheme: Option<String>,
}

impl Request {
    fn from_params(config: &Config, params: &Value, now_ms: u64) -> Result<Self, HostError> {
        let key = param_text(params, "type").unwrap_or_else(|| "part".into());
        let rtype = record_type(config, &key)?;
        if !rtype.enabled {
            return Err(Error::TypeDisabled(key).into());
        }
        let project = checked("project", param_text(params, "project"))?;
        Ok(Self {
            inputs: Inputs {
                codes: param_texts(params, "codes"),
                free: param_texts(params, "free"),
                project,
                type_prefix: rtype.prefix.clone(),
                now_ms,
            },
            rtype,
            manual: param_text(params, "pn"),
            scheme: param_text(params, "scheme"),
        })
    }
}

/// Builds and takes a number and a record id; the caller saves the record and the counters.
fn issue<H: Host>(
    store: &mut Store<'_, H>,
    config: &Config,
    request: &Request,
    description: Option<String>,
    stamp: &Stamp,
) -> Result<Record, HostError> {
    let scheme_name = request.scheme.as_deref().unwrap_or(&request.rtype.scheme);
    let scheme = config.book.latest(scheme_name)?;
    let lists = &config.book.code_lists;
    let block = store.block().map_err(|e| store.error(e))?;
    let built: Built = match &request.manual {
        Some(pn) => {
            if store.slot() != 0 {
                // A member's numbers all come from its own counter (§6.5).
                return Err(Error::MemberTyped.into());
            }
            let built = scheme.parse_manual(lists, &request.rtype.prefix, pn)?;
            if store.find(&built.pn).map_err(|e| store.error(e))?.is_some() {
                return Err(Error::DuplicateNumber(built.pn).into());
            }
            let place = match (&config.shared, &built.seq, scheme.seq_digits()) {
                (Some(shared), Some((_, seq)), Some(digits)) => shared.place(*seq, digits),
                _ => Placement::Owner,
            };
            match place {
                Placement::Owner => {
                    let counters = match store.counters() {
                        Ok(c) => c,
                        Err(e) => return Err(store.error(e)),
                    };
                    if let Some((key, seq)) = &built.seq {
                        counters.counters.observe(key, *seq);
                    }
                }
                Placement::Member => return Err(Error::InMemberRange(built.pn).into()),
                Placement::Tail(part) => store.reserve(part + 1).map_err(|e| store.error(e))?,
            }
            built
        }
        None => {
            if config.shared.is_some() && scheme.seq_digits().is_none() {
                return Err(Error::SharedNeedsSeq.into());
            }
            let counters = match store.counters() {
                Ok(c) => c,
                Err(e) => return Err(store.error(e)),
            };
            scheme.issue_in(lists, &request.inputs, &mut counters.counters, block)?
        }
    };
    let id = match store.counters().and_then(|c| c.take_id_in(block)) {
        Ok(id) => id,
        Err(e) => return Err(store.error(e)),
    };
    let mut record = Record {
        id,
        pn: built.pn,
        record_type: request.rtype.key.clone(),
        scheme: scheme.reference(),
        segments: built.segments,
        description: checked("description", description)?,
        project: request.inputs.project.clone(),
        revision: request.rtype.revisions.then(|| Revision::first().to_string()),
        status: Status::Active,
        manufacturer: None,
        mpn: None,
        supplier: None,
        file_ref: None,
        supersession: Default::default(),
        history: Vec::new(),
    };
    record.log(Action::Issued, stamp, "");
    Ok(record)
}

/// The most likely duplicates the Assign all refusal names before "N more".
const SIMILAR_LIST_MAX: usize = 5;

/// Whether the user ticked Assign anyway, so a likely duplicate is assigned without asking.
fn confirmed(params: &Value) -> bool {
    params["confirm"].as_bool() == Some(true)
}

/// Every record in the registry, over every slot, to look for likely duplicates (§7.2).
fn all_records<H: Host>(store: &mut Store<'_, H>) -> Result<Vec<Record>, HostError> {
    let shards = store.shard_numbers().map_err(|e| store.error(e))?;
    let mut records = Vec::new();
    for shard in shards {
        records.extend(store.shard(shard).map_err(|e| store.error(e))?);
    }
    Ok(records)
}

/// The file name Save As uses (§7.2): the template filled in, made safe for any file system.
pub fn save_as_name(template: &str, record: &Record) -> Result<String, HostError> {
    let filled = template
        .replace("{pn}", &record.pn)
        .replace("{rev}", record.revision.as_deref().unwrap_or_default())
        .replace("{description}", record.description.as_deref().unwrap_or_default());
    let mut name = String::new();
    for c in filled.chars() {
        let c = if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            '_'
        } else {
            c
        };
        // One `_` for a run of them, so an empty field leaves no `__`.
        if c == '_' && name.ends_with('_') {
            continue;
        }
        name.push(c);
    }
    let name: String = name.chars().take(MAX_FILE_NAME).collect();
    let name = name.trim_matches(|c: char| c == '_' || c == '.' || c.is_whitespace());
    if name.is_empty() {
        return Err(HostError::invalid("save_as", s::ERROR_FILE_NAME));
    }
    Ok(format!("{name}{DESIGN_EXTENSION}"))
}

/// Edit entry: gives the open design a new number (§7.2) and writes it into the design.
fn assign(host: &mut impl Host, params: &Value) -> Result<Value, HostError> {
    let (stamp, slot) = writer(host)?;
    let info = design_info(host)?.ok_or_else(|| HostError::invalid("design", s::ERROR_NO_DESIGN))?;
    let mut store = Store::for_slot(host, slot);
    if let Some(id) = info.record_id
        && let Some(record) = store.record(id).map_err(|e| store.error(e))?
        && info.pn.as_deref() == Some(record.pn.as_str())
    {
        let mut out = reply(&record);
        out["already"] = json!(true);
        return Ok(out);
    }
    let config = config(&mut store)?;
    let request = Request::from_params(&config, params, stamp.at_ms)?;
    let description = param_text(params, "description").or(info.description);
    if !confirmed(params)
        && let Some(wanted) = &description
    {
        let records = all_records(&mut store)?;
        if let Some(like) = similar::find(wanted, &request.rtype.key, &records) {
            let text = s::similar_record(&like.pn, like.description.as_deref().unwrap_or_default());
            return Err(HostError::invalid("confirm", text));
        }
    }
    let record = issue(&mut store, &config, &request, description, &stamp)?;
    save(&mut store, std::slice::from_ref(&record))?;
    store.save_counters().map_err(|e| store.error(e))?;

    let mut values = Map::new();
    values.insert("part_number".into(), json!(record.pn));
    values.insert("revision".into(), json!(record.revision));
    values.insert("description".into(), json!(record.description));
    values.insert(METADATA_NAMESPACE.into(), plugin_data(&record));
    store
        .host()
        .command("document.metadata.set", &json!({"values": values}))?;

    let mut out = reply(&record);
    let save_as = params["save_as"].as_bool().unwrap_or(config.save_as_template.is_some());
    if save_as {
        let template = config.save_as_template.as_deref().unwrap_or(DEFAULT_SAVE_AS);
        let name = save_as_name(template, &record)?;
        let path = format!("grant:{}/{name}", crate::host::REGISTRY_GRANT);
        let saved = store.host().command("file.save_as", &json!({"path": path}))?;
        out["saved_as"] = saved.get("path").cloned().unwrap_or(json!(path));
    }
    Ok(out)
}

/// Job entry: numbers every component of the open assembly that has no part number (§7.3).
fn assign_all(host: &mut impl Host, params: &Value) -> Result<Value, HostError> {
    let (stamp, slot) = writer(host)?;
    if host.design_token()?.is_null() {
        return Err(HostError::invalid("design", s::ERROR_NO_DESIGN));
    }
    let bom = host.command("assembly.bom", &json!({}))?;
    let only: BTreeSet<u64> = match &params["components"] {
        Value::Array(ids) => ids.iter().filter_map(Value::as_u64).collect(),
        _ => BTreeSet::new(),
    };
    let mut seen = BTreeSet::new();
    let mut todo: Vec<(u64, Option<String>)> = Vec::new();
    for row in bom["rows"].as_array().into_iter().flatten() {
        if text(&row["part_number"]).is_some() {
            continue;
        }
        for id in row["components"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_u64)
        {
            if (only.is_empty() || only.contains(&id)) && seen.insert(id) {
                todo.push((id, text(&row["description"])));
            }
        }
    }
    if todo.is_empty() {
        return Ok(json!({"assigned": []}));
    }
    // One number per component, so a typed number makes no sense here.
    let mut params = params.clone();
    if let Some(p) = params.as_object_mut() {
        p.remove("pn");
    }
    let mut store = Store::for_slot(host, slot);
    let config = config(&mut store)?;
    let request = Request::from_params(&config, &params, stamp.at_ms)?;
    if !confirmed(&params) {
        // One refusal lists every component that looks like a record already in the registry.
        let existing = all_records(&mut store)?;
        let mut asked = BTreeSet::new();
        let mut hits = Vec::new();
        for wanted in todo.iter().filter_map(|(_, d)| d.as_deref()) {
            if asked.insert(wanted)
                && let Some(like) = similar::find(wanted, &request.rtype.key, &existing)
            {
                hits.push(s::similar_component(wanted, &like.pn));
            }
        }
        if !hits.is_empty() {
            let more = hits.len().saturating_sub(SIMILAR_LIST_MAX);
            hits.truncate(SIMILAR_LIST_MAX);
            if more > 0 {
                hits.push(s::parts_more(more));
            }
            return Err(HostError::invalid("confirm", s::similar_components(&hits.join(", "))));
        }
    }
    let mut records = Vec::with_capacity(todo.len());
    for (_, description) in &todo {
        records.push(issue(&mut store, &config, &request, description.clone(), &stamp)?);
    }
    save(&mut store, &records)?;
    store.save_counters().map_err(|e| store.error(e))?;

    let host = store.host();
    let total = todo.len();
    let mut assigned = Vec::with_capacity(total);
    for (i, ((component, _), record)) in todo.iter().zip(&records).enumerate() {
        if host.cancelled() {
            return Err(HostError::Cancelled);
        }
        host.progress(i as f32 / total as f32, s::BULK_PROGRESS);
        host.command(
            "component.metadata.set",
            &json!({
                "component": component,
                "part_number": record.pn,
                "description": record.description,
                "revision": record.revision,
                "values": {(METADATA_NAMESPACE): plugin_data(record)},
            }),
        )?;
        assigned.push(json!({"component": component, "pn": record.pn}));
    }
    host.progress(1.0, s::BULK_PROGRESS);
    Ok(json!({"assigned": assigned}))
}

// ---------------------------------------------------------------------------------------------
// Revisions (§4, §7.4).

/// Edit entries `revise` and `release`: the next draft, or the release of the latest draft.
fn revise(host: &mut impl Host, params: &Value, release: bool) -> Result<Value, HostError> {
    let (stamp, slot) = writer(host)?;
    let mut store = Store::for_slot(host, slot);
    let mut record = target(&mut store, params)?;
    let config = config(&mut store)?;
    let rtype = record_type(&config, &record.record_type)?;
    if record.status != Status::Active {
        return Err(Error::NotActive(record.pn).into());
    }
    if release {
        revision::release_record(&mut record, &rtype, &config.revisions, &stamp)?;
    } else {
        revision::edit_record(&mut record, &rtype, &config.revisions, &stamp)?;
    }
    save(&mut store, std::slice::from_ref(&record))?;
    if design_holds(&mut store, &record)? {
        store.host().command(
            "document.metadata.set",
            &json!({"values": {"revision": record.revision}}),
        )?;
    }
    if release && let Some(sheet) = params.get("sheet").filter(|v| v.is_string() || v.is_u64()) {
        let note = checked("note", param_text(params, "note"))?.unwrap_or_else(|| s::RELEASE_NOTE.into());
        let date = time::iso_date(stamp.at_ms)?;
        let host = store.host();
        host.command(
            "drawing.sheet.set",
            &json!({
                "sheet": sheet,
                "title_block_overrides": {
                    "identification_number": record.pn,
                    "revision": record.revision,
                    "title": record.description,
                },
            }),
        )?;
        host.command(
            "drawing.revision.add",
            &json!({"set": {
                "revision": record.revision,
                "description": note,
                "designer": stamp.by,
                "date": date,
            }}),
        )?;
    }
    Ok(reply(&record))
}

// ---------------------------------------------------------------------------------------------
// Supersession and the end of a number's life (§2.3, §5).

fn ids_of<H: Host>(store: &Store<'_, H>, params: &Value, key: &str) -> Result<Vec<RecordId>, HostError> {
    param_texts(params, key)
        .iter()
        .filter(|pn| !pn.is_empty())
        .map(|pn| find_pn(store, pn, key).map(|r| r.id))
        .collect()
}

/// Edit entry: links old records to their replacements (1→1, 1→many, many→1).
fn supersede(host: &mut impl Host, params: &Value) -> Result<Value, HostError> {
    let (stamp, slot) = writer(host)?;
    let mut store = Store::for_slot(host, slot);
    let olds = ids_of(&store, params, "old")?;
    let news = ids_of(&store, params, "new")?;
    let interchangeability = match params["interchangeability"].as_str() {
        None => Interchangeability::default(),
        Some(v) => serde_json::from_value(json!(v)).map_err(|e| HostError::invalid("interchangeability", e))?,
    };
    let meta = LinkMeta {
        interchangeability,
        reason: param_text(params, "reason").unwrap_or_default(),
        at_ms: stamp.at_ms,
        by: stamp.by.clone(),
        use_old_stock_first: params["use_old_stock_first"].as_bool().unwrap_or(false),
    };
    let changed = supersession::supersede(&store, &olds, &news, &meta).map_err(|e| store.error(e))?;
    save(&mut store, &changed)?;
    Ok(json!({"changed": changed.iter().map(reply).collect::<Vec<_>>()}))
}

/// Edit entry: marks a record Obsolete, with or without a replacement.
fn obsolete(host: &mut impl Host, params: &Value) -> Result<Value, HostError> {
    let (stamp, slot) = writer(host)?;
    let mut store = Store::for_slot(host, slot);
    let mut record = target(&mut store, params)?;
    supersession::make_obsolete(&mut record, &stamp, &param_text(params, "note").unwrap_or_default())?;
    save(&mut store, std::slice::from_ref(&record))?;
    Ok(reply(&record))
}

/// Edit entry: voids a number issued by mistake. The number stays taken.
fn void(host: &mut impl Host, params: &Value) -> Result<Value, HostError> {
    let (stamp, slot) = writer(host)?;
    let mut store = Store::for_slot(host, slot);
    let mut record = target(&mut store, params)?;
    supersession::void(&mut record, &stamp, &param_text(params, "reason").unwrap_or_default())?;
    save(&mut store, std::slice::from_ref(&record))?;
    Ok(reply(&record))
}

// ---------------------------------------------------------------------------------------------
// Ownership (§6.4) and record fields (§2.2).

/// Edit entry: makes this install the registry's owner after the old PC was replaced.
fn take_over(host: &mut impl Host, params: &Value) -> Result<Value, HostError> {
    let previous = match owner::access(host)? {
        Access::NotSetUp => return Err(HostError::invalid("registry", s::ERROR_NOT_SET_UP)),
        Access::Owner => return Err(HostError::invalid("registry", s::ERROR_ALREADY_OWNER)),
        Access::ReadOnly { owner } => (owner, None),
        Access::Member { owner, slot } => (owner, Some(slot)),
    };
    let (previous, member_slot) = previous;
    if params["confirm"].as_bool() != Some(true) {
        return Err(HostError::invalid("confirm", s::ERROR_CONFIRM_TAKE_OVER));
    }
    let name = match param_text(params, "display_name") {
        Some(name) => {
            host.user_set(owner::DISPLAY_NAME_KEY, &json!(name))?;
            name
        }
        None => display_name(host)?.ok_or_else(|| HostError::invalid("display_name", s::ERROR_DISPLAY_NAME))?,
    };
    let id = owner::ensure_install_id(host, &name)?;
    if let Some(slot) = member_slot {
        // The new owner writes slot 0 from now on; its member share is never written again.
        let mut store = Store::new(host);
        let config = store.config().cloned();
        let mut config = config.map_err(|e| store.error(e))?;
        if let Some(shared) = config.shared.as_mut() {
            shared.retire(slot)?;
        }
        store.save_config(config).map_err(|e| store.error(e))?;
    }
    let now = host.now_ms();
    owner::write_owner(host, &id, now)?;
    host.log(Level::Warn, &s::took_over(&previous));
    Ok(json!({"registry": "owner", "display_name": name}))
}

/// A plain relative path inside the registry folder (§2.2 `file_ref`).
fn check_file_ref(path: &str) -> Result<(), HostError> {
    let bad = path.starts_with(['/', '\\'])
        || path.contains(':')
        || path.chars().any(char::is_control)
        || path
            .split(['/', '\\'])
            .any(|part| part.is_empty() || part == "." || part == "..");
    if bad {
        return Err(HostError::invalid("file_ref", s::ERROR_FILE_REF));
    }
    Ok(())
}

/// Edit entry: changes a record's free fields. A key that is absent stays; "" or null clears.
fn edit_record(host: &mut impl Host, params: &Value) -> Result<Value, HostError> {
    let (stamp, slot) = writer(host)?;
    let mut store = Store::for_slot(host, slot);
    let mut record = target(&mut store, params)?;
    let fields = ["description", "project", "manufacturer", "mpn", "supplier", "file_ref"];
    let mut changed = Vec::new();
    for field in fields {
        let Some(value) = params.get(field) else { continue };
        if !value.is_null() && !value.is_string() {
            return Err(HostError::invalid(field, s::ERROR_TEXT_FIELD));
        }
        let value = checked(field, text(value))?;
        match field {
            "manufacturer" | "mpn" | "supplier" if record.record_type != "purchased" && value.is_some() => {
                return Err(HostError::invalid(field, s::ERROR_PURCHASED_ONLY));
            }
            "file_ref" if record.record_type != "document" && value.is_some() => {
                return Err(HostError::invalid(field, s::ERROR_DOCUMENT_ONLY));
            }
            "file_ref" => {
                if let Some(v) = &value {
                    check_file_ref(v)?;
                }
            }
            _ => {}
        }
        let slot = match field {
            "description" => &mut record.description,
            "project" => &mut record.project,
            "manufacturer" => &mut record.manufacturer,
            "mpn" => &mut record.mpn,
            "supplier" => &mut record.supplier,
            _ => &mut record.file_ref,
        };
        if *slot != value {
            *slot = value;
            changed.push(field);
        }
    }
    if changed.is_empty() {
        return Ok(reply(&record));
    }
    record.log(Action::Edited, &stamp, &changed.join(", "));
    save(&mut store, std::slice::from_ref(&record))?;
    if changed.contains(&"description") && design_holds(&mut store, &record)? {
        store.host().command(
            "document.metadata.set",
            &json!({"values": {"description": record.description}}),
        )?;
    }
    let mut out = reply(&record);
    out["changed"] = json!(changed);
    Ok(out)
}
