//! Check registry (§9.2): reads every slot's files and lists what is wrong. Writes nothing.

use super::panel;
use super::{Effect, EntrySpec};
use crate::host::{Cell, Datum, Host, HostError, Level};
use crate::owner::{self, Access};
use crate::ui;
use part_numbers_core::check::{self, Problem, Scan, SlotScan};
use part_numbers_core::counters::Block;
use part_numbers_core::registry as reg;
use part_numbers_core::strings as s;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const ENTRIES: &[EntrySpec] = &[EntrySpec {
    name: "check-registry",
    effect: Effect::Edit,
}];

pub fn run(host: &mut impl Host, entry: &str, _params: &Value) -> Option<Result<Value, HostError>> {
    Some(match entry {
        "check-registry" => check_registry(host),
        _ => return None,
    })
}

/// Edit entry that changes nothing in the design, so SolidCraft shows no result window: the
/// report goes to the Last check table and the Messages log, and a one-line summary to the status
/// bar. Owner, member and read-only installs can all check the registry.
fn check_registry(host: &mut impl Host) -> Result<Value, HostError> {
    if panel::previewing(host)? {
        return Ok(Value::Null);
    }
    match owner::access(host) {
        Ok(Access::NotSetUp) => return Err(HostError::invalid("registry", s::ERROR_NOT_SET_UP)),
        Ok(_) => {}
        Err(e) if panel::unreachable(&e) => return Err(HostError::invalid("registry", s::ERROR_CHECK_OFFLINE)),
        Err(e) => return Err(e),
    }
    let scan = scan(host).map_err(|e| {
        if panel::unreachable(&e) {
            HostError::invalid("registry", s::ERROR_CHECK_OFFLINE)
        } else {
            e
        }
    })?;
    let problems = check::check(&scan);
    let lines = check::report(&problems);
    // Few calls after the scan: every host call counts against the entry's budget. The status
    // bar shows the last warning logged, so the summary goes last.
    if problems.is_empty() {
        host.log(Level::Info, &lines.join("\n"));
    } else {
        host.log(Level::Warn, &lines.join("\n"));
        host.log(Level::Warn, &s::check_registry_summary(problems.len()));
    }
    host.update_panel(result_cells(&lines))?;
    host.show_panel(true)?;
    Ok(json!({ "ok": problems.is_empty(), "problems": lines }))
}

/// Rows in the Settings tab's Last check table.
pub const TABLE_ROWS: usize = 6;

/// The Settings tab's Last check table: the report's first lines, and when they do not all fit,
/// a last row saying how many more the Messages log lists. Only these cells change, so the rest of
/// the panel stays as it was. The host cannot remove panel cells, so all [`TABLE_ROWS`] rows are
/// written each time, blank past this report, and no line from an earlier check stays; a few
/// fixed rows keep the settings below the table in view (spec §9.2).
fn result_cells(lines: &[String]) -> Vec<Datum> {
    let text = |path: String, text: &str| Datum {
        path,
        value: Cell::Text(text.to_owned()),
    };
    let mut rows: Vec<String> = if lines.len() > TABLE_ROWS {
        let shown = TABLE_ROWS - 1;
        let mut rows = lines[..shown].to_vec();
        rows.push(s::check_table_more(lines.len() - shown));
        rows
    } else {
        lines.to_vec()
    };
    rows.resize(TABLE_ROWS, String::new());
    rows.iter()
        .enumerate()
        .flat_map(|(i, line)| {
            let row = format!("{}/{i}", ui::CHECK_BIND);
            [
                text(format!("{row}/id"), &format!("c{i}")),
                text(format!("{row}/line"), line),
            ]
        })
        .collect()
}

/// Host calls the scan may make. The entry gets 256 in all; this leaves room for the preview and
/// access checks before the scan and the log and panel calls after it.
pub const SCAN_CALLS: usize = 220;

/// Shards read between two cancel checks.
const SHARDS_PER_CANCEL_CHECK: u64 = 8;

/// The scan's host calls left.
struct Budget(usize);

impl Budget {
    /// Takes `n` calls, or returns false when fewer are left.
    fn take(&mut self, n: usize) -> bool {
        let ok = self.0 >= n;
        if ok {
            self.0 -= n;
        }
        ok
    }
}

/// Reads `config.json`, then every slot's counters and shards, then with the calls left the
/// index buckets the records belong in. Records come first: without them nothing else can be
/// checked. Stops early, marked incomplete, when the records do not fit the call budget.
fn scan(host: &mut impl Host) -> Result<Scan, HostError> {
    // The config read is the first call.
    let mut budget = Budget(SCAN_CALLS - 1);
    let mut bad_files = Vec::new();
    let config = match host.read_file(reg::CONFIG_FILE)? {
        None => Some(reg::Config::new()),
        Some(bytes) => match reg::decode_config(&bytes) {
            Ok(config) => Some(config),
            Err(e) => {
                bad_files.push(Problem::bad_file(reg::CONFIG_FILE, &e));
                None
            }
        },
    };
    let slots = match &config {
        Some(config) => config.slots(),
        None => reg::Config::new().slots(),
    };
    let mut scans = Vec::new();
    let mut complete = true;
    for (slot, block) in slots {
        let (out, done) = scan_records(host, slot, block, &mut budget, &mut bad_files)?;
        scans.push(out);
        if !done {
            complete = false;
            break;
        }
    }
    let mut unread_index = 0;
    for out in &mut scans {
        if complete {
            unread_index += scan_index(host, out, &mut budget, &mut bad_files)?;
        } else {
            // No index was read, so no record is called missing from it.
            let buckets: Vec<u64> = out.records.iter().map(|r| reg::bucket_of(&r.pn)).collect();
            out.bad_buckets.extend(buckets);
        }
    }
    Ok(Scan {
        config,
        slots: scans,
        bad_files,
        complete,
        unread_index,
    })
}

/// One slot's counters and shards, and whether they were all read.
fn scan_records(
    host: &mut impl Host,
    slot: u64,
    block: Block,
    budget: &mut Budget,
    bad_files: &mut Vec<Problem>,
) -> Result<(SlotScan, bool), HostError> {
    let mut out = SlotScan::new(slot, block);
    // The cancel check and the counters read.
    if !budget.take(2) {
        return Ok((out, false));
    }
    if host.cancelled() {
        return Err(HostError::Cancelled);
    }
    let counters_path = reg::slot_path(slot, reg::COUNTERS_FILE);
    if let Some(bytes) = host.read_file(&counters_path)? {
        match reg::decode_counters(&bytes) {
            Ok(counters) => out.counters = Some(counters),
            Err(e) => {
                bad_files.push(Problem::bad_file(&counters_path, &e));
                out.counters = None;
            }
        }
    }
    // Shards up to the counter must all be there; past it, records the counter missed are
    // read until the first shard that does not exist.
    let (low, high) = reg::id_range(block);
    let first = reg::shard_of(low);
    let expected_end = out.counters.as_ref().map_or(0, |c| c.next_id.div_ceil(reg::SHARD_SIZE));
    for shard in first..high.div_ceil(reg::SHARD_SIZE) {
        let check_cancel = (shard - first).is_multiple_of(SHARDS_PER_CANCEL_CHECK);
        if !budget.take(1 + usize::from(check_cancel)) {
            return Ok((out, false));
        }
        if check_cancel && host.cancelled() {
            return Err(HostError::Cancelled);
        }
        let path = reg::slot_path(slot, &reg::shard_path(shard));
        match host.read_file(&path)? {
            None if shard < expected_end => {}
            None => break,
            Some(bytes) => match reg::decode_shard(shard, &bytes) {
                Ok(file) => out.records.extend(file.records),
                Err(e) => {
                    bad_files.push(Problem::bad_file(&path, &e));
                    out.bad_shards.insert(shard);
                }
            },
        }
    }
    Ok((out, true))
}

/// The index buckets a slot's records belong in, as far as the budget goes (all 256 would not
/// fit it). Returns how many were left unread.
fn scan_index(
    host: &mut impl Host,
    out: &mut SlotScan,
    budget: &mut Budget,
    bad_files: &mut Vec<Problem>,
) -> Result<usize, HostError> {
    let buckets: BTreeSet<u64> = out.records.iter().map(|r| reg::bucket_of(&r.pn)).collect();
    let mut unread = 0;
    for bucket in buckets {
        if !budget.take(1) {
            // Not read, so its numbers are not called missing from it.
            unread += 1;
            out.bad_buckets.insert(bucket);
            continue;
        }
        let path = reg::slot_path(out.slot, &reg::index_path(bucket));
        if let Some(bytes) = host.read_file(&path)? {
            match reg::decode_bucket(bucket, &bytes) {
                Ok(file) => out.index.extend(file.entries),
                Err(e) => {
                    bad_files.push(Problem::bad_file(&path, &e));
                    out.bad_buckets.insert(bucket);
                }
            }
        }
    }
    Ok(unread)
}
