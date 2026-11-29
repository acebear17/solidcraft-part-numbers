//! Check registry (§9.2): reads every slot's files and lists what is wrong. Writes nothing.

use super::panel;
use super::{Effect, EntrySpec};
use crate::host::{Host, HostError, Level};
use crate::owner::{self, Access};
use part_numbers_core::check::{self, Problem, Scan, SlotScan};
use part_numbers_core::counters::Block;
use part_numbers_core::registry as reg;
use part_numbers_core::strings as s;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const ENTRIES: &[EntrySpec] = &[EntrySpec {
    name: "check-registry",
    effect: Effect::Read,
}];

pub fn run(host: &mut impl Host, entry: &str, _params: &Value) -> Option<Result<Value, HostError>> {
    Some(match entry {
        "check-registry" => check_registry(host),
        _ => return None,
    })
}

/// Read entry: owner, member and read-only installs can all check the registry.
fn check_registry(host: &mut impl Host) -> Result<Value, HostError> {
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
    // One log call: every host call counts against the entry's budget.
    let level = if problems.is_empty() { Level::Info } else { Level::Warn };
    host.log(level, &lines.join("\n"));
    Ok(json!({ "ok": problems.is_empty(), "problems": lines }))
}

/// Host calls the scan may make. The entry gets 256 in all; this leaves room for the access
/// check before the scan and the log after it.
pub const SCAN_CALLS: usize = 220;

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

/// Reads `config.json`, every slot's counters and shards, and the index buckets their records
/// belong in. Stops early, marked incomplete, when the call budget runs out.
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
        let (out, done) = scan_slot(host, slot, block, &mut budget, &mut bad_files)?;
        scans.push(out);
        if !done {
            complete = false;
            break;
        }
    }
    Ok(Scan {
        config,
        slots: scans,
        bad_files,
        complete,
    })
}

/// One slot's files, and whether they were all read.
fn scan_slot(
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
    let expected_end = out.counters.as_ref().map_or(0, |c| c.next_id.div_ceil(reg::SHARD_SIZE));
    let mut done = true;
    for shard in reg::shard_of(low)..high.div_ceil(reg::SHARD_SIZE) {
        if !budget.take(2) {
            done = false;
            break;
        }
        if host.cancelled() {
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
    // Only the buckets this slot's numbers belong in: all 256 would not fit the budget.
    let buckets: BTreeSet<u64> = out.records.iter().map(|r| reg::bucket_of(&r.pn)).collect();
    for bucket in buckets {
        if !done || !budget.take(1) {
            // Not read, so its numbers are not called missing from it.
            done = false;
            out.bad_buckets.insert(bucket);
            continue;
        }
        let path = reg::slot_path(slot, &reg::index_path(bucket));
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
    Ok((out, done))
}
