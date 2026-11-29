//! Panel entries (Stage 5, §9): search, selection and the offline view.
//!
//! [`render`] fills every table and form of the docked panel from the registry. It only reads,
//! so `refresh` uses it too. When the registry folder cannot be read, it shows the
//! per-user cache of recently used rows read-only with an Offline badge (§6.6), or "Registry
//! unreachable" when nothing is cached.

use std::collections::BTreeSet;

use super::design;
use super::{Effect, EntrySpec};
use crate::host::{Cell, Datum, Host, HostError};
use crate::owner::{self, Access};
use crate::store::Store;
use crate::ui;
use part_numbers_core::codes::{self, Code, CodeStatus};
use part_numbers_core::record::{Action, Record, RecordId, Status};
use part_numbers_core::registry::{self, CachedRow, Config, Member};
use part_numbers_core::scheme::{CounterScope, FieldKind, Scheme, Segment};
use part_numbers_core::strings as s;
use part_numbers_core::time;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const ENTRIES: &[EntrySpec] = &[
    EntrySpec {
        name: "search",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "select-record",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "set-display-name",
        effect: Effect::Edit,
    },
];

/// Per-user storage key of the search form and the selected record.
pub const VIEW_KEY: &str = "panel_view";
/// Most rows in the results table.
pub const MAX_RESULTS: usize = 200;
/// How many search results go into the offline cache.
pub const REMEMBER_RESULTS: usize = 20;
/// Most rows in the replacement chain and the code-list table.
const MAX_CHAIN: usize = 50;
const MAX_CODE_ROWS: usize = 500;
/// Options shown in one filter pick list, after "Any".
pub const MAX_FILTER_ROWS: usize = 100;
/// The row id of a pick list's "Any" option.
pub const FILTER_ANY: &str = "*";

pub fn run(host: &mut impl Host, entry: &str, params: &Value) -> Option<Result<Value, HostError>> {
    Some(match entry {
        "search" => search(host, params),
        "select-record" => select_record(host, params),
        "set-display-name" => set_display_name(host, params),
        _ => return None,
    })
}

/// The search form and the selected record, kept between runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    pub query: String,
    #[serde(rename = "type")]
    pub record_type: String,
    pub status: String,
    pub project: String,
    pub selected: Option<RecordId>,
    /// The member slot picked in the Members table, for Retire member.
    pub member: Option<u64>,
    /// The picked slot after a first Retire member press; a second press on it retires it.
    pub confirm_retire: Option<u64>,
}

/// What the calling entry already knows, so the panel does not read back a value it has just
/// changed: the host publishes file writes only when the run ends.
#[derive(Debug, Clone, Default)]
pub struct Known {
    pub view: Option<View>,
    pub display_name: Option<String>,
    pub access: Option<Access>,
    /// Rows for the This design tab, from check-design; other entries leave it empty.
    pub design: Option<Vec<(String, String)>>,
}

/// What [`render`] showed.
#[derive(Debug, Clone, Default)]
pub struct Shown {
    pub value: Value,
    /// The first results, newest first, when the registry was read.
    pub results: Vec<Record>,
    /// The selected record, when the registry was read.
    pub selected: Option<Record>,
    /// The type filter's display name, when the filter names a type key.
    pub type_name: Option<String>,
    /// Status-table warnings for members close to the end of their share.
    pub warnings: Vec<String>,
}

/// True while the host runs the entry as a dialog's live preview (`plugin.preview`). The checks
/// and Refresh panel only report, so they do nothing then: the preview has no registry folder
/// and its panel and log are dropped.
pub fn previewing(host: &mut impl Host) -> Result<bool, HostError> {
    let reply = host.command("plugin.preview", &serde_json::json!({}))?;
    Ok(reply["preview"].as_bool() == Some(true))
}

/// True when an error means the registry folder cannot be reached, not that a file in it is bad.
pub fn unreachable(e: &HostError) -> bool {
    match e {
        HostError::PermissionDenied(_) | HostError::Other(_) => true,
        HostError::InvalidInput { field, .. } => field == "path",
        _ => false,
    }
}

pub fn load_view(host: &mut impl Host) -> View {
    match host.user_get(VIEW_KEY) {
        Ok(Some(value)) => serde_json::from_value(value).unwrap_or_default(),
        _ => View::default(),
    }
}

fn display_name(host: &mut impl Host) -> Result<Option<String>, HostError> {
    Ok(host
        .user_get(owner::DISPLAY_NAME_KEY)?
        .and_then(|v| v.as_str().map(str::to_owned)))
}

const STATUSES: [Status; 4] = [Status::Active, Status::Superseded, Status::Obsolete, Status::Void];

pub fn status_label(status: Status) -> &'static str {
    match status {
        Status::Active => s::STATUS_ACTIVE,
        Status::Superseded => s::STATUS_SUPERSEDED,
        Status::Obsolete => s::STATUS_OBSOLETE,
        Status::Void => s::STATUS_VOID,
    }
}

/// A status filter: `None` for "Any" or empty. Takes the label or the stored name, any case.
pub fn parse_status(text: &str) -> Result<Option<Status>, HostError> {
    let text = text.trim();
    if text.is_empty() || text.eq_ignore_ascii_case(s::STATUS_ANY) {
        return Ok(None);
    }
    STATUSES
        .into_iter()
        .find(|st| text.eq_ignore_ascii_case(status_label(*st)))
        .map(Some)
        .ok_or_else(|| HostError::invalid("status", s::ERROR_UNKNOWN_STATUS))
}

fn action_label(action: Action) -> &'static str {
    match action {
        Action::Issued => s::ACTION_ISSUED,
        Action::Edited => s::ACTION_EDITED,
        Action::Revised => s::ACTION_REVISED,
        Action::Released => s::ACTION_RELEASED,
        Action::Superseded => s::ACTION_SUPERSEDED,
        Action::Supersedes => s::ACTION_SUPERSEDES,
        Action::Obsoleted => s::ACTION_OBSOLETED,
        Action::Voided => s::ACTION_VOIDED,
    }
}

/// The panel data being built.
#[derive(Default)]
struct Cells(Vec<Datum>);

impl Cells {
    fn text(&mut self, path: String, text: impl Into<String>) {
        self.0.push(Datum {
            path,
            value: Cell::Text(text.into()),
        });
    }

    /// Row `i` of the table at `bind`, with its `id` and the given columns.
    fn row(&mut self, bind: &str, i: usize, id: impl Into<String>, columns: &[(&str, &str)]) {
        self.text(format!("{bind}/{i}/id"), id);
        for (key, value) in columns {
            self.text(format!("{bind}/{i}/{key}"), *value);
        }
    }

    fn item_values(&mut self, bind: &str, rows: &[(&str, &str)]) {
        for (i, (item, value)) in rows.iter().enumerate() {
            self.row(bind, i, format!("r{i}"), &[("item", item), ("value", value)]);
        }
    }

    /// A filter pick list: "Any", then each `(id, name)` option, the one matching `current`
    /// ticked.
    fn filter(&mut self, bind: &str, current: &str, options: &[(&str, &str)]) {
        let current = current.trim();
        let all = std::iter::once((FILTER_ANY, s::STATUS_ANY)).chain(options.iter().copied().take(MAX_FILTER_ROWS));
        for (i, (id, name)) in all.enumerate() {
            let active = if id == FILTER_ANY {
                current.is_empty()
            } else {
                id.eq_ignore_ascii_case(current) || name.eq_ignore_ascii_case(current)
            };
            self.row(bind, i, id, &[("name", &s::filter_option(active, name))]);
        }
    }

    /// The status pick list, which is the same online and offline.
    fn status_filter(&mut self, current: &str) {
        let options: Vec<(&str, &str)> = STATUSES
            .iter()
            .map(|st| (status_label(*st), status_label(*st)))
            .collect();
        self.filter(ui::FILTER_STATUS_BIND, current, &options);
    }
}

/// Distinct values, sorted and compared without case.
fn distinct<'a>(values: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut out: Vec<&str> = values.map(str::trim).filter(|v| !v.is_empty()).collect();
    out.sort_by_key(|v| v.to_lowercase());
    out.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    out
}

/// The registry's state as the panel shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    NotSetUp,
    Owner,
    ReadOnly,
    Member,
    Offline,
    Unreachable,
}

impl State {
    fn of(access: &Access) -> Self {
        match access {
            Access::NotSetUp => State::NotSetUp,
            Access::Owner => State::Owner,
            Access::ReadOnly { .. } => State::ReadOnly,
            Access::Member { .. } => State::Member,
        }
    }

    fn code(self) -> &'static str {
        match self {
            State::NotSetUp => "not_set_up",
            State::Owner => "owner",
            State::ReadOnly => "read_only",
            State::Member => "member",
            State::Offline => "offline",
            State::Unreachable => "unreachable",
        }
    }

    fn label(self) -> &'static str {
        match self {
            State::NotSetUp => s::STATUS_NOT_SET_UP,
            State::Owner => s::STATUS_READY,
            State::ReadOnly => s::STATUS_READ_ONLY,
            State::Member => s::STATUS_MEMBER,
            State::Offline => s::STATUS_OFFLINE,
            State::Unreachable => s::STATUS_UNREACHABLE,
        }
    }
}

/// Fills the whole panel. Reads only, so it is safe in a read run.
pub fn render<H: Host>(store: &mut Store<'_, H>, known: Known) -> Result<Shown, HostError> {
    let host = store.host();
    let view = match known.view {
        Some(v) => v,
        None => load_view(host),
    };
    let name = match known.display_name {
        Some(n) => Some(n),
        None => display_name(host)?,
    };
    let install = owner::install_id(host)?;
    let access = match known.access {
        Some(a) => Ok(a),
        None => owner::access(host),
    };

    let mut cells = Cells::default();
    let search = ui::SEARCH_BIND;
    cells.text(format!("{search}/query"), view.query.as_str());
    let me = ui::ME_BIND;
    cells.text(format!("{me}/display_name"), name.clone().unwrap_or_default());

    let mut shown = Shown::default();
    let (state, count) = match access {
        Ok(Access::NotSetUp) => (State::NotSetUp, None),
        Ok(access) => {
            let mut online = Cells::default();
            match registry_view(store, &view, &mut online, &mut shown) {
                Ok(count) => {
                    cells.0.append(&mut online.0);
                    (State::of(&access), Some(count))
                }
                Err(e) if unreachable(&e) => offline_view(store, &view, &mut cells),
                Err(e) => return Err(e),
            }
        }
        Err(e) if unreachable(&e) => offline_view(store, &view, &mut cells),
        Err(e) => return Err(e),
    };
    // The selected number, written on every render so a cleared selection empties the field.
    let number = match (&shown.selected, view.selected) {
        (Some(r), _) => r.pn.clone(),
        (None, Some(id)) if state == State::Offline => store
            .cached_rows()
            .into_iter()
            .find(|r| r.id == id)
            .map(|r| r.pn)
            .unwrap_or_default(),
        _ => String::new(),
    };
    cells.text(format!("{}/number", ui::NUMBER_BIND), number);

    let count_text = count.map(|(n, more)| s::results_count(n, more));
    let mut rows = vec![
        (s::STATUS_REGISTRY, state.label()),
        (s::STATUS_DISPLAY_NAME, name.as_deref().unwrap_or(s::STATUS_NOT_SET)),
    ];
    if let Some(id) = &install {
        rows.push((s::STATUS_INSTALL_ID, id.as_str()));
    }
    for (label, value) in [
        (
            s::FIELD_TYPE,
            shown.type_name.as_deref().unwrap_or(view.record_type.as_str()),
        ),
        (s::FIELD_STATUS, view.status.as_str()),
        (s::FIELD_PROJECT, view.project.as_str()),
    ] {
        if !value.trim().is_empty() {
            rows.push((label, value));
        }
    }
    if let Some(text) = &count_text {
        rows.push((s::STATUS_RESULTS, text.as_str()));
    }
    for warning in &shown.warnings {
        rows.push((s::STATUS_WARNING, warning.as_str()));
    }
    cells.item_values(ui::STATUS_BIND, &rows);
    let registry = matches!(state, State::Owner | State::ReadOnly | State::Member);
    let design = match known.design {
        Some(rows) => rows,
        None => design::auto_rows(store, registry),
    };
    let rows: Vec<(&str, &str)> = design.iter().map(|(i, v)| (i.as_str(), v.as_str())).collect();
    cells.item_values(ui::DESIGN_BIND, &rows);
    for (i, [component, pn, revision, result]) in design::part_rows(store, registry).iter().enumerate() {
        let columns = [
            ("component", component.as_str()),
            ("pn", pn.as_str()),
            ("revision", revision.as_str()),
            ("result", result.as_str()),
        ];
        cells.row(ui::PARTS_BIND, i, format!("c{i}"), &columns);
    }

    store.host().set_panel(cells.0)?;
    shown.value = json!({
        "registry": state.code(),
        "display_name": name,
        "results": count.map_or(0, |(n, _)| n),
    });
    Ok(shown)
}

fn matches_text(query: &str, fields: &[Option<&str>]) -> bool {
    query.is_empty() || fields.iter().flatten().any(|f| f.to_lowercase().contains(query))
}

fn type_name<'a>(config: &'a Config, key: &'a str) -> &'a str {
    config
        .types
        .iter()
        .find(|t| t.key == key)
        .map_or(key, |t| t.name.as_str())
}

/// The Registry and Settings tabs from the registry files. Returns the results count and
/// whether the list was cut short.
fn registry_view<H: Host>(
    store: &mut Store<'_, H>,
    view: &View,
    cells: &mut Cells,
    shown: &mut Shown,
) -> Result<(usize, bool), HostError> {
    let config = store.config().cloned();
    let config = config.map_err(|e| store.error(e))?;
    let shards = store.shard_numbers();
    let shards = shards.map_err(|e| store.error(e))?;
    let mut records = Vec::new();
    for shard in shards {
        records.extend(store.shard(shard).map_err(|e| store.error(e))?);
    }

    let types: Vec<(&str, &str)> = config.types.iter().map(|t| (t.key.as_str(), t.name.as_str())).collect();
    cells.filter(ui::FILTER_TYPE_BIND, &view.record_type, &types);
    cells.status_filter(&view.status);
    let projects: Vec<(&str, &str)> = distinct(records.iter().filter_map(|r| r.project.as_deref()))
        .into_iter()
        .map(|p| (p, p))
        .collect();
    cells.filter(ui::FILTER_PROJECT_BIND, &view.project, &projects);
    shown.type_name = config
        .types
        .iter()
        .find(|t| t.key.eq_ignore_ascii_case(view.record_type.trim()))
        .map(|t| t.name.clone());

    let query = view.query.trim().to_lowercase();
    let wanted_type = view.record_type.trim().to_lowercase();
    let wanted_status = parse_status(&view.status).unwrap_or(None);
    let project = view.project.trim();
    let mut found: Vec<&Record> = records
        .iter()
        .filter(|r| {
            matches_text(
                &query,
                &[
                    Some(r.pn.as_str()),
                    r.description.as_deref(),
                    r.mpn.as_deref(),
                    r.manufacturer.as_deref(),
                    r.supplier.as_deref(),
                ],
            )
        })
        .filter(|r| {
            wanted_type.is_empty()
                || r.record_type.to_lowercase() == wanted_type
                || type_name(&config, &r.record_type).to_lowercase() == wanted_type
        })
        .filter(|r| wanted_status.is_none_or(|st| r.status == st))
        .filter(|r| project.is_empty() || r.project.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(project)))
        .collect();
    found.sort_by_key(|r| std::cmp::Reverse(r.id));
    let more = found.len() > MAX_RESULTS;
    found.truncate(MAX_RESULTS);
    for (i, r) in found.iter().enumerate() {
        cells.row(
            ui::RESULTS_BIND,
            i,
            r.id.to_string(),
            &[
                ("pn", &r.pn),
                ("type", type_name(&config, &r.record_type)),
                ("revision", r.revision.as_deref().unwrap_or_default()),
                ("status", status_label(r.status)),
                ("description", r.description.as_deref().unwrap_or_default()),
            ],
        );
    }
    shown.results = found.iter().take(REMEMBER_RESULTS).map(|r| (*r).clone()).collect();

    if let Some(id) = view.selected {
        let record = store.record(id).map_err(|e| store.error(e))?;
        if let Some(record) = record {
            details(&config, &record, cells);
            chain(store, &record, cells)?;
            shown.selected = Some(record);
        }
    }
    settings_tables(&config, cells);
    members_table(store, &config, view, cells, shown);
    Ok((found.len(), more))
}

fn details(config: &Config, r: &Record, cells: &mut Cells) {
    let scheme = s::scheme_version(&r.scheme.name, r.scheme.version);
    let mut rows = vec![
        (s::COLUMN_NUMBER, r.pn.as_str()),
        (s::COLUMN_TYPE, type_name(config, &r.record_type)),
        (s::COLUMN_STATUS, status_label(r.status)),
    ];
    let optional = [
        (s::COLUMN_REVISION, &r.revision),
        (s::COLUMN_DESCRIPTION, &r.description),
        (s::DETAIL_PROJECT, &r.project),
        (s::DETAIL_MANUFACTURER, &r.manufacturer),
        (s::DETAIL_MPN, &r.mpn),
        (s::DETAIL_SUPPLIER, &r.supplier),
        (s::DETAIL_FILE, &r.file_ref),
    ];
    for (item, value) in &optional {
        if let Some(v) = value.as_deref().filter(|v| !v.is_empty()) {
            rows.push((item, v));
        }
    }
    rows.push((s::DETAIL_SCHEME, scheme.as_str()));
    cells.item_values(ui::DETAILS_BIND, &rows);

    if let Ok(scheme) = config.book.get(&r.scheme.name, r.scheme.version) {
        decode(config, scheme, r, cells);
    }

    for (i, h) in r.history.iter().enumerate() {
        let date = time::iso_date(h.at_ms).unwrap_or_default();
        cells.row(
            ui::HISTORY_BIND,
            i,
            format!("h{i}"),
            &[
                ("date", &date),
                ("action", action_label(h.action)),
                ("by", &h.by),
                ("note", &h.note),
            ],
        );
    }
}

/// One row per segment, then the whole number in words.
fn decode(config: &Config, scheme: &Scheme, r: &Record, cells: &mut Cells) {
    let lists = &config.book.code_lists;
    let mut children: &[Code] = &[];
    let mut i = 0;
    for (segment, text) in scheme.segments.iter().zip(&r.segments) {
        let mut meaning = String::new();
        let label = match segment {
            Segment::Fixed { .. } => s::SEGMENT_FIXED,
            Segment::Code { list } => {
                let pool = lists
                    .iter()
                    .find(|l| l.name == *list)
                    .map_or(&[][..], |l| l.codes.as_slice());
                children = describe(pool, text, &mut meaning);
                list.as_str()
            }
            Segment::SubCode => {
                children = describe(children, text, &mut meaning);
                s::SEGMENT_SUB_CODE
            }
            Segment::Seq { .. } => s::SEGMENT_SEQ,
            Segment::Field { field: FieldKind::Type } => {
                if let Some(t) = config.types.iter().find(|t| t.prefix == *text) {
                    meaning = t.name.clone();
                }
                s::FIELD_TYPE
            }
            Segment::Field {
                field: FieldKind::Project,
            } => s::FIELD_PROJECT,
            Segment::Field { field: FieldKind::Year } => s::SEGMENT_YEAR,
            Segment::Free { .. } => s::SEGMENT_FREE,
            Segment::Check { .. } => s::SEGMENT_CHECK,
        };
        cells.row(
            ui::DECODE_BIND,
            i,
            format!("d{i}"),
            &[("segment", label), ("text", text), ("meaning", &meaning)],
        );
        i += 1;
    }
    if let Ok(words) = scheme.explain(lists, &config.types, &r.segments) {
        cells.row(
            ui::DECODE_BIND,
            i,
            format!("d{i}"),
            &[("segment", s::DETAIL_MEANING), ("text", &r.pn), ("meaning", &words)],
        );
    }
}

/// Puts the code's description in `meaning` and returns its children.
fn describe<'a>(pool: &'a [Code], value: &str, meaning: &mut String) -> &'a [Code] {
    match codes::find(pool, value) {
        Some(code) => {
            meaning.clone_from(&code.description);
            &code.children
        }
        None => &[],
    }
}

/// The replacement chain the record belongs to: back along `supersedes` to the oldest record,
/// then every replacement under the one it replaces, indented.
fn chain<H: Host>(store: &mut Store<'_, H>, record: &Record, cells: &mut Cells) -> Result<(), HostError> {
    if record.supersession.is_empty() {
        return Ok(());
    }
    let mut root = record.clone();
    let mut seen = BTreeSet::from([root.id]);
    while let Some(link) = root.supersession.supersedes.first() {
        if seen.len() >= MAX_CHAIN || !seen.insert(link.id) {
            break;
        }
        match store.record(link.id).map_err(|e| store.error(e))? {
            Some(older) => root = older,
            None => break,
        }
    }
    let mut seen = BTreeSet::new();
    let mut stack = vec![(root, 0usize)];
    let mut i = 0;
    while let Some((r, depth)) = stack.pop() {
        if i >= MAX_CHAIN || !seen.insert(r.id) {
            continue;
        }
        let pn = s::indented(depth, &r.pn);
        cells.row(
            ui::CHAIN_BIND,
            i,
            r.id.to_string(),
            &[
                ("pn", &pn),
                ("revision", r.revision.as_deref().unwrap_or_default()),
                ("status", status_label(r.status)),
                ("description", r.description.as_deref().unwrap_or_default()),
            ],
        );
        i += 1;
        // Pushed in reverse so the first replacement comes out first.
        for link in r.supersession.superseded_by.iter().rev() {
            if seen.contains(&link.id) {
                continue;
            }
            if let Some(next) = store.record(link.id).map_err(|e| store.error(e))? {
                stack.push((next, depth + 1));
            }
        }
    }
    Ok(())
}

/// A scheme as a pattern such as `PRT-<Discipline>-#####`.
pub fn pattern(scheme: &Scheme) -> String {
    let mut out = String::new();
    for segment in &scheme.segments {
        match segment {
            Segment::Fixed { text } => out.push_str(text),
            Segment::Code { list } => out.push_str(&s::pattern_code(list)),
            Segment::SubCode => out.push_str(s::PATTERN_SUB_CODE),
            Segment::Seq { digits } => out.extend(std::iter::repeat_n(s::PATTERN_SEQ_DIGIT, usize::from(*digits))),
            Segment::Field { field: FieldKind::Type } => out.push_str(s::PATTERN_TYPE),
            Segment::Field {
                field: FieldKind::Project,
            } => out.push_str(s::PATTERN_PROJECT),
            Segment::Field { field: FieldKind::Year } => out.push_str(s::PATTERN_YEAR),
            Segment::Free { .. } => out.push_str(s::PATTERN_FREE),
            Segment::Check { .. } => out.push_str(s::PATTERN_CHECK),
        }
    }
    if scheme.counter == CounterScope::PerCode {
        out.push_str(s::PATTERN_PER_CODE);
    }
    out
}

fn settings_tables(config: &Config, cells: &mut Cells) {
    for (i, t) in config.types.iter().enumerate() {
        let (scheme, shape) = match config.book.latest(&t.scheme) {
            Ok(latest) => (s::scheme_version(&t.scheme, latest.version), pattern(latest)),
            Err(_) => (t.scheme.clone(), String::new()),
        };
        cells.row(
            ui::TYPES_BIND,
            i,
            t.key.as_str(),
            &[
                ("name", &t.name),
                ("prefix", &t.prefix),
                ("scheme", &scheme),
                ("pattern", &shape),
                ("enabled", if t.enabled { s::YES } else { s::NO }),
            ],
        );
    }
    let mut i = 0;
    for list in &config.book.code_lists {
        if i >= MAX_CODE_ROWS {
            break;
        }
        cells.row(
            ui::CODES_BIND,
            i,
            format!("{}:", list.name),
            &[("code", &list.name), ("description", ""), ("status", "")],
        );
        i += 1;
        code_rows(&list.name, &list.codes, 1, &mut i, cells);
    }
    let skip = if config.revisions.skip.is_empty() {
        s::SHOP_NONE
    } else {
        config.revisions.skip.as_str()
    };
    let template = config.save_as_template.as_deref().unwrap_or(s::SHOP_NONE);
    cells.item_values(
        ui::SHOP_BIND,
        &[(s::SHOP_SKIP_LETTERS, skip), (s::SHOP_TEMPLATE, template)],
    );
}

/// Above this part of a share used, the status table warns.
pub const SHARE_WARNING_PERCENT: u64 = 80;

/// The active member in `slot`, when the registry is shared.
pub fn active_member(config: &Config, slot: u64) -> Option<&Member> {
    config
        .shared
        .as_ref()?
        .members
        .iter()
        .find(|m| m.slot == slot && !m.retired)
}

/// The Members table of a shared registry, the owner first, and a warning for each active
/// slot past [`SHARE_WARNING_PERCENT`] of its share. Empty when the registry is not shared.
fn members_table<H: Host>(
    store: &mut Store<'_, H>,
    config: &Config,
    view: &View,
    cells: &mut Cells,
    shown: &mut Shown,
) {
    let Some(shared) = &config.shared else {
        return;
    };
    let owner = (0, s::MEMBER_OWNER, shared.owner_block(), false);
    let members = shared
        .members
        .iter()
        .map(|m| (m.slot, m.name.as_str(), m.block(), m.retired));
    let picked = view.member.filter(|&slot| active_member(config, slot).is_some());
    for (i, (slot, name, block, retired)) in std::iter::once(owner).chain(members).enumerate() {
        // A slot whose counters cannot be read shows no figure rather than hiding the table.
        let used = store
            .slot_counters(slot)
            .map_err(|e| store.error(e))
            .ok()
            .map(|counters| registry::share_used(block, &counters, &config.book));
        if let Some(used) = used.filter(|&u| !retired && u > SHARE_WARNING_PERCENT) {
            shown.warnings.push(s::share_used_warning(name, used));
        }
        let status = if retired {
            s::STATUS_RETIRED
        } else if picked.is_some_and(|p| p == slot && view.confirm_retire == Some(slot)) {
            s::STATUS_CONFIRM_RETIRE
        } else {
            s::STATUS_ACTIVE
        };
        cells.row(
            ui::MEMBERS_BIND,
            i,
            slot.to_string(),
            &[
                ("name", &s::filter_option(picked == Some(slot), name)),
                ("slot", &slot.to_string()),
                ("share", &s::percent((block.end - block.first) / 10)),
                ("used", &used.map(s::percent).unwrap_or_default()),
                ("status", status),
            ],
        );
    }
}

fn code_rows(path: &str, codes: &[Code], depth: usize, i: &mut usize, cells: &mut Cells) {
    for code in codes {
        if *i >= MAX_CODE_ROWS {
            return;
        }
        let id = format!("{path}/{}", code.value);
        let status = match code.status {
            CodeStatus::Active => s::STATUS_ACTIVE,
            CodeStatus::Retired => s::STATUS_RETIRED,
        };
        let value = s::indented(depth, &code.value);
        cells.row(
            ui::CODES_BIND,
            *i,
            id.as_str(),
            &[("code", &value), ("description", &code.description), ("status", status)],
        );
        *i += 1;
        code_rows(&id, &code.children, depth + 1, i, cells);
    }
}

/// The cached rows, read-only. Cached rows carry no project, so the project filter is not used.
fn offline_view<H: Host>(store: &mut Store<'_, H>, view: &View, cells: &mut Cells) -> (State, Option<(usize, bool)>) {
    let rows = store.cached_rows();
    if rows.is_empty() {
        return (State::Unreachable, None);
    }
    let types: Vec<(&str, &str)> = distinct(rows.iter().map(|r| r.record_type.as_str()))
        .into_iter()
        .map(|t| (t, t))
        .collect();
    cells.filter(ui::FILTER_TYPE_BIND, &view.record_type, &types);
    cells.status_filter(&view.status);
    cells.filter(ui::FILTER_PROJECT_BIND, &view.project, &[]);

    let query = view.query.trim().to_lowercase();
    let wanted_type = view.record_type.trim().to_lowercase();
    let wanted_status = parse_status(&view.status).unwrap_or(None);
    let found: Vec<&CachedRow> = rows
        .iter()
        .filter(|r| matches_text(&query, &[Some(r.pn.as_str()), Some(r.description.as_str())]))
        .filter(|r| wanted_type.is_empty() || r.record_type.to_lowercase() == wanted_type)
        .filter(|r| wanted_status.is_none_or(|st| r.status == st))
        .collect();
    for (i, r) in found.iter().enumerate() {
        cells.row(
            ui::RESULTS_BIND,
            i,
            r.id.to_string(),
            &[
                ("pn", &r.pn),
                ("type", &r.record_type),
                ("revision", r.revision.as_deref().unwrap_or_default()),
                ("status", status_label(r.status)),
                ("description", &r.description),
            ],
        );
    }
    if let Some(r) = view.selected.and_then(|id| rows.iter().find(|r| r.id == id)) {
        let mut items = vec![
            (s::COLUMN_NUMBER, r.pn.as_str()),
            (s::COLUMN_TYPE, r.record_type.as_str()),
            (s::COLUMN_STATUS, status_label(r.status)),
        ];
        if let Some(rev) = r.revision.as_deref() {
            items.push((s::COLUMN_REVISION, rev));
        }
        if !r.description.is_empty() {
            items.push((s::COLUMN_DESCRIPTION, r.description.as_str()));
        }
        items.push((s::DETAIL_CACHED, ""));
        cells.item_values(ui::DETAILS_BIND, &items);
    }
    (State::Offline, Some((found.len(), false)))
}

/// Text from a form event (`{"value": {"text": ..}}`) or a plain string.
fn text_of(value: &Value) -> Option<String> {
    value
        .as_str()
        .or_else(|| value["text"].as_str())
        .map(|t| t.trim().to_owned())
}

fn set_search_field(view: &mut View, key: &str, value: String) -> Result<(), HostError> {
    match key {
        "query" => view.query = value,
        "type" => view.record_type = value,
        "project" => view.project = value,
        "status" => {
            view.status = match parse_status(&value)? {
                Some(st) => status_label(st).into(),
                None => String::new(),
            }
        }
        _ => {}
    }
    Ok(())
}

/// The view field a filter pick list sets.
fn filter_key(path: &str) -> Option<&'static str> {
    match path {
        ui::FILTER_TYPE_BIND => Some("type"),
        ui::FILTER_STATUS_BIND => Some("status"),
        ui::FILTER_PROJECT_BIND => Some("project"),
        _ => None,
    }
}

/// A pick from a filter list. "Any", no row, or the active option again clears the filter.
fn pick_filter(view: &mut View, key: &str, row: Option<&str>) -> Result<(), HostError> {
    let current = match key {
        "type" => view.record_type.as_str(),
        "status" => view.status.as_str(),
        _ => view.project.as_str(),
    };
    let value = match row.map(str::trim) {
        None | Some(FILTER_ANY) | Some("") => String::new(),
        Some(r) if r.eq_ignore_ascii_case(current.trim()) => String::new(),
        Some(r) => r.to_owned(),
    };
    set_search_field(view, key, value)
}

/// Edit entry: changes the search and shows the matching records. Takes a search box event
/// (`path` `/search/query`), a pick from a filter list (`path` `/filter_<field>`, `row`), or any
/// of `query`, `type`, `status` and `project`.
fn search(host: &mut impl Host, params: &Value) -> Result<Value, HostError> {
    let mut view = load_view(host);
    let prefix = format!("{}/", ui::SEARCH_BIND);
    let path = params["path"].as_str();
    match (
        path.and_then(|p| p.strip_prefix(prefix.as_str())),
        path.and_then(filter_key),
    ) {
        (Some(key), _) => set_search_field(&mut view, key, text_of(&params["value"]).unwrap_or_default())?,
        (None, Some(key)) => pick_filter(&mut view, key, params["row"].as_str())?,
        (None, None) => {
            for key in ["query", "type", "status", "project"] {
                if let Some(value) = text_of(&params[key]) {
                    set_search_field(&mut view, key, value)?;
                }
            }
        }
    }
    host.user_set(VIEW_KEY, &json!(view))?;
    let mut store = Store::new(host);
    let shown = render(
        &mut store,
        Known {
            view: Some(view),
            ..Known::default()
        },
    )?;
    if !shown.results.is_empty() {
        store.remember(&shown.results)?;
    }
    Ok(shown.value)
}

/// The record id in a table event (`row`) or in `id`, as a string or a number; `pn` also works.
/// `Ok(None)` clears the selection.
fn wanted_record<H: Host>(
    store: &mut Store<'_, H>,
    params: &Value,
    offline: bool,
) -> Result<Option<RecordId>, HostError> {
    let id = ["row", "id"]
        .iter()
        .map(|k| &params[*k])
        .find(|v| !v.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    let parsed = match &id {
        Value::Null => None,
        Value::Number(n) => Some(n.as_u64().ok_or_else(|| HostError::invalid("id", s::ERROR_NO_RECORD))?),
        Value::String(t) if t.is_empty() => None,
        Value::String(t) => Some(
            t.trim()
                .parse()
                .map_err(|_| HostError::invalid("id", s::ERROR_NO_RECORD))?,
        ),
        _ => return Err(HostError::invalid("id", s::ERROR_NO_RECORD)),
    };
    if parsed.is_some() || offline {
        return Ok(parsed);
    }
    match params["pn"].as_str().map(str::trim).filter(|p| !p.is_empty()) {
        Some(pn) => match store.find(pn).map_err(|e| store.error(e))? {
            Some(r) => Ok(Some(r.id)),
            None => Err(HostError::invalid("pn", s::ERROR_NO_RECORD)),
        },
        None => Ok(None),
    }
}

/// Edit entry: shows one record's details, decode, history and chain. Takes a table event
/// (`row`), `id` or `pn`; no id clears the selection.
fn select_record(host: &mut impl Host, params: &Value) -> Result<Value, HostError> {
    let mut view = load_view(host);
    let mut store = Store::new(host);
    let access = owner::access(store.host());
    let offline = match &access {
        Ok(_) => false,
        Err(e) if unreachable(e) => true,
        Err(e) => return Err(e.clone()),
    };
    let wanted = match wanted_record(&mut store, params, offline) {
        Err(e) if unreachable(&e) => wanted_record(&mut store, params, true)?,
        other => other?,
    };
    if let Some(id) = wanted {
        let exists = match &access {
            Ok(Access::NotSetUp) => return Err(HostError::invalid("registry", s::ERROR_NOT_SET_UP)),
            Ok(_) => match store.record(id) {
                Ok(r) => r.is_some(),
                Err(e) => {
                    let e = store.error(e);
                    if !unreachable(&e) {
                        return Err(e);
                    }
                    store.cached_rows().iter().any(|r| r.id == id)
                }
            },
            Err(_) => store.cached_rows().iter().any(|r| r.id == id),
        };
        if !exists {
            return Err(HostError::invalid("id", s::ERROR_NO_RECORD));
        }
    }
    view.selected = wanted;
    store.host().user_set(VIEW_KEY, &json!(view))?;
    let shown = render(
        &mut store,
        Known {
            view: Some(view),
            access: access.ok(),
            ..Known::default()
        },
    )?;
    if let Some(record) = &shown.selected {
        store.remember(std::slice::from_ref(record))?;
    }
    Ok(shown.value)
}

/// Edit entry: changes the name this user's history lines carry (§8). Takes a form event
/// (`path` `/me/display_name`) or `display_name`.
fn set_display_name(host: &mut impl Host, params: &Value) -> Result<Value, HostError> {
    let value = if params["path"].is_string() {
        &params["value"]
    } else {
        &params["display_name"]
    };
    let name = text_of(value).unwrap_or_default();
    if name.is_empty() {
        return Err(HostError::invalid("display_name", s::ERROR_DISPLAY_NAME));
    }
    host.user_set(owner::DISPLAY_NAME_KEY, &json!(name))?;
    let mut store = Store::new(host);
    Ok(render(
        &mut store,
        Known {
            display_name: Some(name),
            ..Known::default()
        },
    )?
    .value)
}
