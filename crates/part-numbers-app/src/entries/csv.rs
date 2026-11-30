//! CSV entries (Stage 6, §10): import, export and BOM export.
//!
//! Every file lives in the registry folder, the only folder the plugin may use:
//! `import-csv` reads `import.csv`, `export-csv` writes `exports/registry.csv` and `export-bom` writes `exports/bom.csv`. An
//! export that would pass the host's 1 MiB file limit continues in `registry-2.csv`,
//! `registry-3.csv`, …, each with the header row. Continuation files left by a longer earlier
//! export are emptied to the header, so no stale rows remain.

use super::{Effect, EntrySpec};
use crate::host::{Host, HostError};
use crate::owner::{self, Access};
use crate::store::Store;
use part_numbers_core::Error;
use part_numbers_core::codes;
use part_numbers_core::csv::{self, MAX_CSV_BYTES};
use part_numbers_core::record::{self as rec, Action, Record, RecordType, Stamp, Status, Supersession};
use part_numbers_core::registry::{Config, Placement};
use part_numbers_core::revision::Revision;
use part_numbers_core::scheme::{FieldKind, Segment};
use part_numbers_core::strings as s;
use part_numbers_core::supersession;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const ENTRIES: &[EntrySpec] = &[
    EntrySpec {
        name: "import-csv",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "export-csv",
        effect: Effect::Edit,
    },
    EntrySpec {
        name: "export-bom",
        effect: Effect::Edit,
    },
];

pub fn run(host: &mut impl Host, entry: &str, _params: &Value) -> Option<Result<Value, HostError>> {
    Some(match entry {
        "import-csv" => import_csv(host),
        "export-csv" => export_csv(host),
        "export-bom" => export_bom(host),
        _ => return None,
    })
}

/// Column names of `exports/registry.csv`, in order. Import reads the same names.
pub const REGISTRY_COLUMNS: [&str; 14] = [
    "part_number",
    "type",
    "scheme",
    "scheme_version",
    "description",
    "project",
    "revision",
    "status",
    "manufacturer",
    "mpn",
    "supplier",
    "file_ref",
    "superseded_by",
    "supersedes",
];

/// Most files one export writes.
pub const MAX_EXPORT_FILES: usize = 1000;

/// The SolidCraft command that lists the open assembly's bill of materials.
const BOM_COMMAND: &str = "assembly.bom";

/// Only the install that owns the registry writes to its folder (§6.4), exports included. A
/// member of a shared registry writes its own share only (§6.5).
fn require_owner(host: &mut impl Host) -> Result<(), HostError> {
    match owner::access(host)? {
        Access::Owner => Ok(()),
        Access::NotSetUp => Err(HostError::invalid("registry", s::ERROR_NOT_SET_UP)),
        Access::ReadOnly { .. } => Err(HostError::invalid("registry", s::ERROR_OWNED_ELSEWHERE)),
        Access::Member { .. } => Err(HostError::invalid("registry", s::ERROR_OWNER_ONLY)),
    }
}

/// Where an imported row's running number falls in a shared registry (§6.5); every number of
/// a registry that is not shared is the owner's.
fn placement(config: &Config, record: &Record, seq: Option<u64>) -> Placement {
    let digits = config
        .book
        .latest(&record.scheme.name)
        .ok()
        .and_then(|scheme| scheme.seq_digits());
    match (&config.shared, seq, digits) {
        (Some(shared), Some(seq), Some(digits)) => shared.place(seq, digits),
        _ => Placement::Owner,
    }
}

/// Writes CSV lines to `exports/<base>.csv` and its continuation files, each under the host's
/// file limit and each starting with the header.
struct Split {
    base: &'static str,
    header: String,
    buf: String,
    files: Vec<String>,
}

impl Split {
    fn new(base: &'static str, header: &[&str]) -> Self {
        Split {
            base,
            header: csv::line(header),
            buf: String::new(),
            files: Vec::new(),
        }
    }

    fn path(&self, n: usize) -> String {
        if n <= 1 {
            format!("exports/{}.csv", self.base)
        } else {
            format!("exports/{}-{n}.csv", self.base)
        }
    }

    fn push(&mut self, host: &mut impl Host, line: &str) -> Result<(), HostError> {
        if self.header.len().saturating_add(line.len()) > MAX_CSV_BYTES {
            return Err(HostError::LimitExceeded(s::ERROR_EXPORT_ROW_TOO_LARGE.into()));
        }
        if self.buf.len().saturating_add(line.len()) > MAX_CSV_BYTES {
            self.flush(host)?;
        }
        if self.buf.is_empty() {
            self.buf.push_str(&self.header);
        }
        self.buf.push_str(line);
        Ok(())
    }

    fn flush(&mut self, host: &mut impl Host) -> Result<(), HostError> {
        if self.buf.is_empty() {
            return Ok(());
        }
        if self.files.len() >= MAX_EXPORT_FILES {
            return Err(HostError::LimitExceeded(s::ERROR_EXPORT_TOO_MANY_FILES.into()));
        }
        let path = self.path(self.files.len().saturating_add(1));
        host.write_file(&path, self.buf.as_bytes())?;
        self.files.push(path);
        self.buf.clear();
        Ok(())
    }

    /// Writes the last file (a header-only file when there are no rows), empties stale
    /// continuation files, and returns the paths written.
    fn finish(mut self, host: &mut impl Host) -> Result<Vec<String>, HostError> {
        if self.buf.is_empty() && self.files.is_empty() {
            self.buf.push_str(&self.header);
        }
        self.flush(host)?;
        let mut n = self.files.len().saturating_add(1);
        while n <= MAX_EXPORT_FILES {
            let path = self.path(n);
            if host.read_file(&path)?.is_none() {
                break;
            }
            host.write_file(&path, self.header.as_bytes())?;
            n = n.saturating_add(1);
        }
        Ok(self.files)
    }
}

fn status_code(status: Status) -> &'static str {
    match status {
        Status::Active => "active",
        Status::Superseded => "superseded",
        Status::Obsolete => "obsolete",
        Status::Void => "void",
    }
}

/// Part numbers of linked records, joined with "; ". A link to a missing record is left out.
fn link_pns<H: Host>(store: &Store<'_, H>, ids: impl Iterator<Item = u64>) -> Result<String, HostError> {
    let mut pns = Vec::new();
    for id in ids {
        if let Some(r) = store.record(id).map_err(|e| store.error(e))? {
            pns.push(r.pn);
        }
    }
    Ok(pns.join("; "))
}

fn registry_line<H: Host>(store: &Store<'_, H>, r: &Record) -> Result<String, HostError> {
    let text = |v: &Option<String>| v.clone().unwrap_or_default();
    let by = link_pns(store, r.supersession.superseded_by.iter().map(|l| l.id))?;
    let supersedes = link_pns(store, r.supersession.supersedes.iter().map(|l| l.id))?;
    Ok(csv::line(&[
        r.pn.clone(),
        r.record_type.clone(),
        r.scheme.name.clone(),
        r.scheme.version.to_string(),
        text(&r.description),
        text(&r.project),
        text(&r.revision),
        status_code(r.status).into(),
        text(&r.manufacturer),
        text(&r.mpn),
        text(&r.supplier),
        text(&r.file_ref),
        by,
        supersedes,
    ]))
}

fn progress_fraction(done: usize, total: usize) -> f32 {
    if total == 0 {
        return 0.0;
    }
    (done as f32 / total as f32).clamp(0.0, 1.0)
}

/// Job entry: writes every record to `exports/registry.csv`, in id order.
fn export_csv(host: &mut impl Host) -> Result<Value, HostError> {
    require_owner(host)?;
    let mut store = Store::new(host);
    let shards = store.shard_numbers().map_err(|e| store.error(e))?;
    let total = shards.len();
    let mut split = Split::new("registry", &REGISTRY_COLUMNS);
    let mut rows = 0usize;
    for (done, shard) in shards.into_iter().enumerate() {
        if store.host().cancelled() {
            return Err(HostError::Cancelled);
        }
        store
            .host()
            .progress(progress_fraction(done, total), s::PROGRESS_EXPORT);
        let records = store.shard(shard).map_err(|e| store.error(e))?;
        for record in &records {
            let line = registry_line(&store, record)?;
            split.push(store.host(), &line)?;
            rows = rows.saturating_add(1);
        }
    }
    let files = split.finish(store.host())?;
    store.host().progress(1.0, s::PROGRESS_EXPORT);
    Ok(json!({"rows": rows, "files": files}))
}

/// A number as a person writes it: `3`, not `3.0`.
fn number_text(n: &serde_json::Number) -> String {
    match n.as_f64() {
        Some(f) if n.is_f64() && f.fract() == 0.0 && f.abs() < 1e15 => format!("{f:.0}"),
        _ => n.to_string(),
    }
}

/// A BOM cell as text: strings as given, numbers as written, anything else blank.
fn cell_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(t)) => t.trim().to_owned(),
        Some(Value::Number(n)) => number_text(n),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// The quantity of a BOM row: its measured quantity ("1200 mm" for cut lengths) or its count.
/// Blank when the host says it is unknown.
fn quantity(row: &Value) -> String {
    if row.get("quantity_unknown").and_then(Value::as_bool) == Some(true) {
        return String::new();
    }
    match row.get("quantity").filter(|q| q.is_number()) {
        Some(q) if row.get("quantity_unit").and_then(Value::as_str) == Some("mm") => {
            format!("{} mm", cell_text(Some(q)))
        }
        Some(q) => cell_text(Some(q)),
        None => cell_text(row.get("count")),
    }
}

/// The "Superseded by" cell (§5, §10): blank for an Active or unknown number, otherwise the
/// latest active replacements, or "Obsolete" / "Void" when there are none.
fn superseded_by<H: Host>(store: &Store<'_, H>, pn: &str) -> Result<String, HostError> {
    if pn.is_empty() {
        return Ok(String::new());
    }
    let Some(record) = store.find(pn).map_err(|e| store.error(e))? else {
        return Ok(String::new());
    };
    if record.status == Status::Active {
        return Ok(String::new());
    }
    let latest = supersession::resolve(store, record.id).map_err(|e: Error| store.error(e))?;
    if latest.is_empty() {
        let end = if record.status == Status::Void {
            s::BOM_VOID
        } else {
            s::BOM_OBSOLETE
        };
        return Ok(end.into());
    }
    Ok(latest.iter().map(|r| r.pn.as_str()).collect::<Vec<_>>().join("; "))
}

/// Job entry: writes the open assembly's bill of materials to `exports/bom.csv`, with the
/// replacement of every superseded part.
fn export_bom(host: &mut impl Host) -> Result<Value, HostError> {
    require_owner(host)?;
    let reply = host.command(BOM_COMMAND, &json!({}))?;
    let bad = || HostError::CommandFailed {
        command: BOM_COMMAND.into(),
        reason: s::ERROR_BOM_REPLY.into(),
    };
    let items = reply.get("rows").and_then(Value::as_array).ok_or_else(bad)?;
    let mut store = Store::new(host);
    let mut split = Split::new(
        "bom",
        &[
            s::BOM_ITEM,
            s::BOM_PART_NUMBER,
            s::BOM_DESCRIPTION,
            s::BOM_REVISION,
            s::BOM_QUANTITY,
            s::BOM_SUPERSEDED_BY,
        ],
    );
    for (done, item) in items.iter().enumerate() {
        if !item.is_object() {
            return Err(bad());
        }
        if done % 100 == 0 {
            if store.host().cancelled() {
                return Err(HostError::Cancelled);
            }
            store
                .host()
                .progress(progress_fraction(done, items.len()), s::PROGRESS_EXPORT);
        }
        let pn = cell_text(item.get("part_number"));
        let replaced = superseded_by(&store, &pn)?;
        let line = csv::line(&[
            cell_text(item.get("item")),
            pn,
            cell_text(item.get("description")),
            cell_text(item.get("revision")),
            quantity(item),
            replaced,
        ]);
        split.push(store.host(), &line)?;
    }
    let files = split.finish(store.host())?;
    store.host().progress(1.0, s::PROGRESS_EXPORT);
    Ok(json!({"rows": items.len(), "files": files}))
}

/// The file `import-csv` reads, in the registry folder.
pub const IMPORT_FILE: &str = "import.csv";

/// Most row errors one import lists; `error_count` still counts all of them.
pub const MAX_IMPORT_ERRORS: usize = 50;

fn display_name(host: &mut impl Host) -> Result<Option<String>, HostError> {
    Ok(host
        .user_get(owner::DISPLAY_NAME_KEY)?
        .and_then(|v| v.as_str().map(str::to_owned)))
}

/// Why one row cannot be imported.
enum RowError {
    Core(Error),
    Text(String),
}

impl From<Error> for RowError {
    fn from(e: Error) -> Self {
        RowError::Core(e)
    }
}

/// Column indexes of the import file. Only `part_number` and `type` must be present.
struct Columns {
    pn: usize,
    record_type: usize,
    scheme: Option<usize>,
    version: Option<usize>,
    description: Option<usize>,
    project: Option<usize>,
    revision: Option<usize>,
    status: Option<usize>,
    manufacturer: Option<usize>,
    mpn: Option<usize>,
    supplier: Option<usize>,
    file_ref: Option<usize>,
}

impl Columns {
    fn of(table: &csv::Table) -> Result<Self, csv::CsvError> {
        Ok(Columns {
            pn: table.require("part_number")?,
            record_type: table.require("type")?,
            scheme: table.column("scheme"),
            version: table.column("scheme_version"),
            description: table.column("description"),
            project: table.column("project"),
            revision: table.column("revision"),
            status: table.column("status"),
            manufacturer: table.column("manufacturer"),
            mpn: table.column("mpn"),
            supplier: table.column("supplier"),
            file_ref: table.column("file_ref"),
        })
    }
}

/// A row that passed every check, with the counter its number uses.
struct Checked {
    record: Record,
    seq: Option<(String, u64)>,
}

/// The type a cell names, by key or by name, ignoring case.
fn find_type<'c>(config: &'c Config, cell: &str) -> Result<&'c RecordType, Error> {
    let t = config
        .types
        .iter()
        .find(|t| t.key.eq_ignore_ascii_case(cell) || t.name.trim().eq_ignore_ascii_case(cell))
        .ok_or_else(|| Error::UnknownType(cell.into()))?;
    if !t.enabled {
        return Err(Error::TypeDisabled(t.name.clone()));
    }
    Ok(t)
}

fn optional_text(cell: &str) -> Result<Option<String>, Error> {
    rec::check_text(cell)?;
    Ok((!cell.is_empty()).then(|| cell.to_owned()))
}

/// Checks one row the way a typed number is checked (§3.8), plus the record fields.
fn check_row<H: Host>(
    store: &Store<'_, H>,
    config: &Config,
    cols: &Columns,
    row: &csv::Row,
    seen: &mut BTreeMap<String, usize>,
) -> Result<Checked, RowError> {
    let pn = row.get(Some(cols.pn));
    let rt = find_type(config, row.get(Some(cols.record_type)))?;

    let scheme_name = row.get(cols.scheme);
    let scheme = if scheme_name.is_empty() {
        config.book.latest(&rt.scheme)?
    } else {
        match row.get(cols.version) {
            "" => config.book.latest(scheme_name)?,
            v => {
                let version = v
                    .parse::<u32>()
                    .map_err(|_| Error::UnknownScheme(scheme_name.into(), 0))?;
                config.book.get(scheme_name, version)?
            }
        }
    };
    let built = scheme.parse_manual(&config.book.code_lists, &rt.prefix, pn)?;
    if let Some(first) = seen.get(&built.pn) {
        return Err(RowError::Text(s::import_repeated(&built.pn, *first)));
    }
    seen.insert(built.pn.clone(), row.number);
    if store.find(&built.pn)?.is_some() {
        return Err(Error::DuplicateNumber(built.pn).into());
    }

    let revision = match row.get(cols.revision) {
        "" if rt.revisions => Some(Revision::first().to_string()),
        "" => None,
        _ if !rt.revisions => return Err(Error::RevisionsOff.into()),
        label => Some(Revision::parse(label)?.to_string()),
    };
    let status = match row.get(cols.status).to_ascii_lowercase().as_str() {
        "" | "active" => Status::Active,
        "obsolete" => Status::Obsolete,
        "void" => Status::Void,
        _ => return Err(RowError::Text(s::ERROR_CSV_STATUS.into())),
    };

    let in_number = scheme
        .segments
        .iter()
        .zip(&built.segments)
        .find(|(segment, _)| {
            matches!(
                segment,
                Segment::Field {
                    field: FieldKind::Project
                }
            )
        })
        .map(|(_, text)| text.clone());
    let project = match (row.get(cols.project), in_number) {
        ("", in_number) => in_number,
        (cell, _) if !codes::is_code_value(cell) => return Err(Error::Project(cell.into()).into()),
        (cell, Some(number)) if cell != number => {
            return Err(RowError::Text(s::import_project_mismatch(cell, &number)));
        }
        (cell, _) => Some(cell.to_owned()),
    };

    let record = Record {
        id: 0,
        pn: built.pn,
        record_type: rt.key.clone(),
        scheme: scheme.reference(),
        segments: built.segments,
        description: optional_text(row.get(cols.description))?,
        project,
        revision,
        status,
        manufacturer: optional_text(row.get(cols.manufacturer))?,
        mpn: optional_text(row.get(cols.mpn))?,
        supplier: optional_text(row.get(cols.supplier))?,
        file_ref: optional_text(row.get(cols.file_ref))?,
        supersession: Supersession::default(),
        history: Vec::new(),
    };
    Ok(Checked { record, seq: built.seq })
}

/// A storage problem stops the import; any other error is the row's.
fn is_fatal(e: &Error) -> bool {
    matches!(e, Error::Storage(..) | Error::BadFile { .. } | Error::NewerFile { .. })
}

/// Job entry (§10): adds the records listed in `import.csv`. Every row is checked first; if
/// any row fails, nothing is written and the reply lists the failing rows. Otherwise each
/// counter is moved past the highest running number imported.
fn import_csv(host: &mut impl Host) -> Result<Value, HostError> {
    require_owner(host)?;
    let bytes = host
        .read_file(IMPORT_FILE)?
        .ok_or_else(|| HostError::invalid(IMPORT_FILE, s::ERROR_IMPORT_MISSING))?;
    if bytes.len() > MAX_CSV_BYTES {
        return Err(HostError::invalid(IMPORT_FILE, s::ERROR_CSV_TOO_LARGE));
    }
    let table = csv::parse(&bytes).map_err(|e| HostError::invalid(IMPORT_FILE, e))?;
    let cols = Columns::of(&table).map_err(|e| HostError::invalid(IMPORT_FILE, e))?;
    let by = display_name(host)?.unwrap_or_default();
    let at_ms = host.now_ms();

    let mut store = Store::new(host);
    let config = store.config().cloned().map_err(|e| store.error(e))?;
    let total = table.rows.len();
    let mut seen = BTreeMap::new();
    let mut checked = Vec::with_capacity(total);
    let mut errors = Vec::new();
    let mut error_count = 0usize;
    for (done, row) in table.rows.iter().enumerate() {
        if done % 100 == 0 {
            if store.host().cancelled() {
                return Err(HostError::Cancelled);
            }
            let fraction = progress_fraction(done, total) * 0.5;
            store.host().progress(fraction, s::PROGRESS_IMPORT_CHECK);
        }
        let row_checked = check_row(&store, &config, &cols, row, &mut seen).and_then(|c| {
            match placement(&config, &c.record, c.seq.as_ref().map(|(_, n)| *n)) {
                Placement::Member => Err(RowError::Core(Error::InMemberRange(c.record.pn.clone()))),
                _ => Ok(c),
            }
        });
        match row_checked {
            Ok(c) => checked.push(c),
            Err(RowError::Core(e)) if is_fatal(&e) => return Err(store.error(e)),
            Err(e) => {
                error_count = error_count.saturating_add(1);
                if errors.len() < MAX_IMPORT_ERRORS {
                    let message = match e {
                        RowError::Core(e) => e.to_string(),
                        RowError::Text(t) => t,
                    };
                    errors.push(json!({"row": row.number, "message": message}));
                }
            }
        }
    }
    if error_count > 0 {
        return Ok(json!({"imported": 0, "errors": errors, "error_count": error_count}));
    }

    if store.host().cancelled() {
        return Err(HostError::Cancelled);
    }
    store.host().progress(0.5, s::PROGRESS_IMPORT_SAVE);
    let stamp = Stamp { at_ms, by };
    let mut records = Vec::with_capacity(checked.len());
    // Loaded once with the storage error kept; the second call returns the loaded file.
    store.counters().map(|_| ()).map_err(|e| store.error(e))?;
    let block = store.block().map_err(|e| store.error(e))?;
    let mut reserve = 0;
    let counters = store.counters()?;
    for Checked { mut record, seq } in checked {
        record.id = counters.take_id_in(block)?;
        record.log(Action::Issued, &stamp, s::IMPORT_NOTE);
        if let Some((key, n)) = seq {
            // A number past every share is reserved instead, so no later share covers it.
            match placement(&config, &record, Some(n)) {
                Placement::Tail(part) => reserve = reserve.max(part + 1),
                _ => counters.counters.observe(&key, n),
            }
        }
        records.push(record);
    }
    if reserve > 0 {
        store.reserve(reserve).map_err(|e| store.error(e))?;
    }
    store.save_records(&records).map_err(|e| store.error(e))?;
    store.save_counters().map_err(|e| store.error(e))?;
    store.host().progress(1.0, s::PROGRESS_IMPORT_SAVE);
    Ok(json!({"imported": records.len()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeHost;

    #[test]
    fn a_long_export_continues_in_numbered_files_under_the_limit() {
        let mut host = FakeHost::new();
        host.files.insert("exports/bom-4.csv".into(), b"stale".to_vec());
        host.files.insert("exports/bom-6.csv".into(), b"stale".to_vec());
        let mut split = Split::new("bom", &["a"]);
        let line = csv::line(&["x".repeat(1000)]);
        for _ in 0..2500 {
            split.push(&mut host, &line).unwrap();
        }
        let files = split.finish(&mut host).unwrap();
        assert_eq!(files, ["exports/bom.csv", "exports/bom-2.csv", "exports/bom-3.csv"]);
        let mut rows = 0;
        for path in &files {
            let bytes = &host.pending[path];
            assert!(bytes.len() <= MAX_CSV_BYTES);
            let table = csv::parse(bytes).unwrap();
            assert_eq!(table.header, ["a"]);
            rows += table.rows.len();
        }
        assert_eq!(rows, 2500);
        // A file left by an earlier, longer export keeps only the header; the run of files
        // ends at the first gap.
        assert_eq!(
            host.pending.get("exports/bom-4.csv").map(Vec::as_slice),
            Some(&b"a\r\n"[..])
        );
        assert_eq!(host.pending.get("exports/bom-6.csv"), None);

        let mut split = Split::new("bom", &["a"]);
        let huge = csv::line(&["x".repeat(MAX_CSV_BYTES)]);
        assert!(matches!(split.push(&mut host, &huge), Err(HostError::LimitExceeded(_))));
    }
}
