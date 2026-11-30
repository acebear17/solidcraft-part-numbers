//! Check registry (§9.2): finds what is wrong in the files of every slot, changing nothing.
//!
//! The plugin reads the files into a [`Scan`]; [`check`] lists the problems and [`report`] turns
//! them into the lines shown to the user.

use std::collections::{BTreeMap, BTreeSet};

use crate::counters::Block;
use crate::error::Error;
use crate::record::{Record, RecordId};
use crate::registry::{
    COUNTERS_FILE, Config, CountersFile, Placement, bucket_of, id_range, index_path, shard_of, slot_path,
};
use crate::strings as s;

/// Most report lines before the rest are summed up in one line.
pub const MAX_LINES: usize = 100;

/// What was read from one slot's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotScan {
    pub slot: u64,
    pub block: Block,
    /// `None` when `counters.json` could not be read; a missing file is an empty one.
    pub counters: Option<CountersFile>,
    /// Every record from the shard files that could be read.
    pub records: Vec<Record>,
    /// Shard numbers whose file could not be read.
    pub bad_shards: BTreeSet<u64>,
    /// Every entry from the index buckets that could be read.
    pub index: BTreeMap<String, RecordId>,
    /// Bucket numbers whose file could not be read.
    pub bad_buckets: BTreeSet<u64>,
}

impl SlotScan {
    pub fn new(slot: u64, block: Block) -> Self {
        Self {
            slot,
            block,
            counters: Some(CountersFile::new()),
            records: Vec::new(),
            bad_shards: BTreeSet::new(),
            index: BTreeMap::new(),
            bad_buckets: BTreeSet::new(),
        }
    }
}

/// What was read from the whole registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scan {
    /// `None` when `config.json` could not be read: shares and running numbers are not checked.
    pub config: Option<Config>,
    pub slots: Vec<SlotScan>,
    /// Files that could not be read, as [`Problem::BadFile`].
    pub bad_files: Vec<Problem>,
    /// False when the scan stopped before reading every file. Links and index entries are then
    /// not blamed on records that may sit in the files left unread.
    pub complete: bool,
    /// Index files left unread to stay inside the call budget. They are in their slot's
    /// `bad_buckets`, so the records that belong in them are not called missing.
    pub unread_index: usize,
}

/// One thing wrong in the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The scan stopped before reading every file.
    Incomplete,
    /// Every record was read, but this many index files were not.
    IndexPartial(usize),
    BadFile {
        file: String,
        reason: String,
    },
    DuplicateNumber(String),
    DuplicateId(RecordId),
    OutsideShare(String),
    CounterBehind {
        file: String,
        pn: String,
    },
    MissingLink {
        pn: String,
        id: RecordId,
    },
    Loop(String),
    IndexWithoutRecord {
        file: String,
        pn: String,
    },
    NotIndexed {
        file: String,
        pn: String,
    },
}

impl Problem {
    /// The problem for a file at `file` (its full path) that failed to decode with `error`.
    pub fn bad_file(file: &str, error: &Error) -> Self {
        let reason = match error {
            Error::BadFile { reason, .. } => reason.clone(),
            Error::NewerFile { version, .. } => s::check_newer_file(*version),
            Error::FileTooLarge(_) => s::CHECK_TOO_LARGE.into(),
            other => other.to_string(),
        };
        Self::BadFile {
            file: file.into(),
            reason,
        }
    }

    /// The report line.
    pub fn line(&self) -> String {
        match self {
            Self::Incomplete => s::CHECK_INCOMPLETE.into(),
            Self::IndexPartial(n) => s::check_index_partial(*n),
            Self::BadFile { file, reason } => s::check_bad_file(file, reason),
            Self::DuplicateNumber(pn) => s::check_duplicate_number(pn),
            Self::DuplicateId(id) => s::check_duplicate_id(*id),
            Self::OutsideShare(pn) => s::check_outside_share(pn),
            Self::CounterBehind { file, pn } => s::check_counter_behind(file, pn),
            Self::MissingLink { pn, id } => s::check_missing_link(pn, *id),
            Self::Loop(pn) => s::check_loop(pn),
            Self::IndexWithoutRecord { file, pn } => s::check_index_without_record(file, pn),
            Self::NotIndexed { file, pn } => s::check_not_indexed(file, pn),
        }
    }
}

/// The report: [`s::CHECK_FINE`] alone, or one line per problem, cut at [`MAX_LINES`].
pub fn report(problems: &[Problem]) -> Vec<String> {
    if problems.is_empty() {
        return vec![s::CHECK_FINE.into()];
    }
    let mut lines: Vec<String> = problems.iter().take(MAX_LINES).map(Problem::line).collect();
    if problems.len() > MAX_LINES {
        lines.push(s::check_more(MAX_LINES, problems.len()));
    }
    lines
}

/// The index file a slot keeps `pn` in, as a path from the registry folder.
fn index_file(slot: u64, pn: &str) -> String {
    slot_path(slot, &index_path(bucket_of(pn)))
}

/// Every problem in `scan`: a partial scan first, then bad files, numbers, shares, counters,
/// links and the index.
pub fn check(scan: &Scan) -> Vec<Problem> {
    let mut out = Vec::new();
    if !scan.complete {
        out.push(Problem::Incomplete);
    } else if scan.unread_index > 0 {
        out.push(Problem::IndexPartial(scan.unread_index));
    }
    out.extend(scan.bad_files.iter().cloned());
    let all: Vec<(&SlotScan, &Record)> = scan
        .slots
        .iter()
        .flat_map(|slot| slot.records.iter().map(move |r| (slot, r)))
        .collect();
    // Ids whose record may sit in a file that could not be read.
    let unreadable: BTreeSet<u64> = scan.slots.iter().flat_map(|s| s.bad_shards.iter().copied()).collect();

    duplicates(&all, &mut out);
    shares_and_counters(scan, &mut out);
    let by_id: BTreeMap<RecordId, &Record> = all.iter().map(|(_, r)| (r.id, *r)).collect();
    if scan.complete {
        links(&all, &by_id, &unreadable, &mut out);
    }
    loops(&by_id, &mut out);
    index(scan, &mut out);
    out
}

fn duplicates(all: &[(&SlotScan, &Record)], out: &mut Vec<Problem>) {
    let mut pns: BTreeMap<&str, usize> = BTreeMap::new();
    let mut ids: BTreeMap<RecordId, usize> = BTreeMap::new();
    for (_, r) in all {
        *pns.entry(r.pn.as_str()).or_default() += 1;
        *ids.entry(r.id).or_default() += 1;
    }
    out.extend(
        pns.into_iter()
            .filter(|(_, n)| *n > 1)
            .map(|(pn, _)| Problem::DuplicateNumber(pn.into())),
    );
    out.extend(
        ids.into_iter()
            .filter(|(_, n)| *n > 1)
            .map(|(id, _)| Problem::DuplicateId(id)),
    );
}

/// Records outside their slot's share, and counters behind what the slot already holds.
fn shares_and_counters(scan: &Scan, out: &mut Vec<Problem>) {
    let mut outside = Vec::new();
    let mut behind = Vec::new();
    for slot in &scan.slots {
        let (low, high) = id_range(slot.block);
        let counters_file = slot_path(slot.slot, COUNTERS_FILE);
        // Highest running number per counter key that the counter must have passed.
        let mut highest: BTreeMap<String, (u64, &str)> = BTreeMap::new();
        let mut highest_id: Option<&Record> = None;
        for r in &slot.records {
            if r.id < low || r.id >= high {
                outside.push(Problem::OutsideShare(r.pn.clone()));
                continue;
            }
            if highest_id.is_none_or(|h| r.id > h.id) {
                highest_id = Some(r);
            }
            let Some(config) = &scan.config else { continue };
            let Some(scheme) = config
                .book
                .get(&r.scheme.name, r.scheme.version)
                .or_else(|_| config.book.latest(&r.scheme.name))
                .ok()
            else {
                continue;
            };
            let (Some(digits), Some((key, n))) = (scheme.seq_digits(), scheme.seq_of(&r.segments)) else {
                continue;
            };
            let counted = match (&config.shared, slot.slot) {
                (Some(shared), 0) => match shared.place(n, digits) {
                    Placement::Owner => true,
                    Placement::Member => {
                        outside.push(Problem::OutsideShare(r.pn.clone()));
                        false
                    }
                    // Typed or imported past every share: reserved, not counted.
                    Placement::Tail(part) => {
                        if part >= shared.reserved {
                            outside.push(Problem::OutsideShare(r.pn.clone()));
                        }
                        false
                    }
                },
                _ if !slot.block.holds_seq(n, digits) => {
                    outside.push(Problem::OutsideShare(r.pn.clone()));
                    false
                }
                _ => true,
            };
            if counted && highest.get(&key).is_none_or(|(h, _)| n > *h) {
                highest.insert(key, (n, r.pn.as_str()));
            }
        }
        let Some(counters) = &slot.counters else { continue };
        // The id counter and a running-number counter can both be behind the same record; it is
        // reported once, since the line names the record, not the counter.
        let mut named: BTreeSet<&str> = BTreeSet::new();
        if let Some(r) = highest_id.filter(|r| r.id >= counters.next_id) {
            named.insert(&r.pn);
        }
        for (key, (n, pn)) in highest {
            if counters.counters.last(&key) < n {
                named.insert(pn);
            }
        }
        behind.extend(named.into_iter().map(|pn| Problem::CounterBehind {
            file: counters_file.clone(),
            pn: pn.into(),
        }));
    }
    out.append(&mut outside);
    out.append(&mut behind);
}

/// Supersede links to records that do not exist.
fn links(
    all: &[(&SlotScan, &Record)],
    by_id: &BTreeMap<RecordId, &Record>,
    unreadable: &BTreeSet<u64>,
    out: &mut Vec<Problem>,
) {
    for (_, r) in all {
        let ends = r.supersession.supersedes.iter().chain(&r.supersession.superseded_by);
        for link in ends {
            if !by_id.contains_key(&link.id) && !unreadable.contains(&shard_of(link.id)) {
                out.push(Problem::MissingLink {
                    pn: r.pn.clone(),
                    id: link.id,
                });
            }
        }
    }
}

/// Replacement chains (`superseded_by`) that come back to a record already on the chain.
fn loops(by_id: &BTreeMap<RecordId, &Record>, out: &mut Vec<Problem>) {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Mark {
        OnPath,
        Done,
    }
    let mut marks: BTreeMap<RecordId, Mark> = BTreeMap::new();
    let mut looped: BTreeSet<RecordId> = BTreeSet::new();
    for &start in by_id.keys() {
        if marks.contains_key(&start) {
            continue;
        }
        // Each frame: a record and how many of its `superseded_by` links were followed.
        let mut stack: Vec<(RecordId, usize)> = vec![(start, 0)];
        marks.insert(start, Mark::OnPath);
        while let Some(top) = stack.last_mut() {
            let (id, next) = *top;
            let targets = by_id.get(&id).map_or(&[][..], |r| &r.supersession.superseded_by[..]);
            let Some(link) = targets.get(next) else {
                marks.insert(id, Mark::Done);
                stack.pop();
                continue;
            };
            top.1 += 1;
            if !by_id.contains_key(&link.id) {
                continue;
            }
            match marks.get(&link.id) {
                Some(Mark::OnPath) => {
                    looped.insert(link.id);
                }
                Some(Mark::Done) => {}
                None => {
                    marks.insert(link.id, Mark::OnPath);
                    stack.push((link.id, 0));
                }
            }
        }
    }
    out.extend(
        looped
            .into_iter()
            .filter_map(|id| by_id.get(&id))
            .map(|r| Problem::Loop(r.pn.clone())),
    );
}

/// Index entries without their record, and records missing from their slot's index.
fn index(scan: &Scan, out: &mut Vec<Problem>) {
    for slot in &scan.slots {
        let ids: BTreeMap<RecordId, &str> = slot.records.iter().map(|r| (r.id, r.pn.as_str())).collect();
        for (pn, id) in slot.index.iter().filter(|_| scan.complete) {
            let found = ids.get(id).is_some_and(|p| p == pn);
            if !found && !slot.bad_shards.contains(&shard_of(*id)) {
                out.push(Problem::IndexWithoutRecord {
                    file: index_file(slot.slot, pn),
                    pn: pn.clone(),
                });
            }
        }
        for r in &slot.records {
            let bucket = bucket_of(&r.pn);
            if slot.index.get(&r.pn) != Some(&r.id) && !slot.bad_buckets.contains(&bucket) {
                out.push(Problem::NotIndexed {
                    file: index_file(slot.slot, &r.pn),
                    pn: r.pn.clone(),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{Interchangeability, Link, LinkMeta, SchemeRef, Status, Supersession};
    use crate::registry::Shared;

    fn record(id: RecordId, seq: u64) -> Record {
        let n = format!("{seq:05}");
        Record {
            id,
            pn: format!("PRT-{n}"),
            record_type: "part".into(),
            scheme: SchemeRef {
                name: "Simple".into(),
                version: 1,
            },
            segments: vec!["PRT".into(), "-".into(), n],
            description: Some("ACME bracket".into()),
            project: None,
            revision: Some("01".into()),
            status: Status::Active,
            manufacturer: None,
            mpn: None,
            supplier: None,
            file_ref: None,
            supersession: Supersession::default(),
            history: vec![],
        }
    }

    fn link(id: RecordId) -> Link {
        Link {
            id,
            meta: LinkMeta {
                interchangeability: Interchangeability::OneWay,
                reason: "ACME change".into(),
                at_ms: 0,
                by: "ACME".into(),
                use_old_stock_first: false,
            },
        }
    }

    /// A healthy slot: its records indexed and its counters past them.
    fn slot(slot: u64, block: Block, records: Vec<Record>) -> SlotScan {
        let mut scan = SlotScan::new(slot, block);
        let mut counters = CountersFile::new();
        for r in &records {
            scan.index.insert(r.pn.clone(), r.id);
            counters.next_id = counters.next_id.max(r.id + 1);
            if let Some(n) = r.segments.get(2).and_then(|t| t.parse().ok()) {
                counters.counters.observe("Simple", n);
            }
        }
        scan.counters = Some(counters);
        scan.records = records;
        scan
    }

    fn single(records: Vec<Record>) -> Scan {
        Scan {
            config: Some(Config::new()),
            slots: vec![slot(0, Block::WHOLE, records)],
            bad_files: vec![],
            complete: true,
            unread_index: 0,
        }
    }

    /// Owner with the first half; member slot 1 with the next quarter.
    fn shared(owner: Vec<Record>, member: Vec<Record>) -> Scan {
        let mut config = Config::new();
        let mut share = Shared::new(500);
        share.add("ACME-2", "ACME Two", 25).unwrap();
        config.shared = Some(share);
        let slots = config
            .slots()
            .into_iter()
            .zip([owner, member])
            .map(|((k, block), records)| slot(k, block, records))
            .collect();
        Scan {
            config: Some(config),
            slots,
            bad_files: vec![],
            complete: true,
            unread_index: 0,
        }
    }

    fn lines(scan: &Scan) -> Vec<String> {
        report(&check(scan))
    }

    #[test]
    fn a_healthy_registry_looks_fine() {
        let mut a = record(0, 1);
        let mut b = record(1, 2);
        a.supersession.superseded_by.push(link(1));
        b.supersession.supersedes.push(link(0));
        assert_eq!(lines(&single(vec![a, b, record(2, 3)])), ["Registry looks fine."]);
        assert_eq!(
            lines(&shared(vec![record(0, 1)], vec![record(500_000, 50_000)])),
            ["Registry looks fine."]
        );
    }

    #[test]
    fn bad_files_are_listed_by_path() {
        let mut scan = single(vec![record(0, 1)]);
        let error = Error::bad_file("records/000000-000499.json", "expected value at line 1");
        scan.bad_files
            .push(Problem::bad_file("slots/1/records/000000-000499.json", &error));
        scan.bad_files.push(Problem::bad_file(
            "config.json",
            &Error::NewerFile {
                file: "config.json".into(),
                version: 9,
            },
        ));
        assert_eq!(
            lines(&scan),
            [
                "slots/1/records/000000-000499.json: cannot be read (expected value at line 1)",
                "config.json: cannot be read (written by a newer version of this plugin (format 9))",
            ]
        );
    }

    #[test]
    fn duplicate_numbers_and_ids() {
        let scan = single(vec![record(0, 1), record(1, 1)]);
        let out = lines(&scan);
        assert_eq!(out[0], "PRT-00001: number used by more than one record");

        let mut scan = single(vec![record(0, 1), record(0, 2)]);
        scan.slots[0].index.insert("PRT-00001".into(), 0);
        let found = check(&scan);
        assert!(found.contains(&Problem::DuplicateId(0)), "{found:?}");
    }

    #[test]
    fn records_outside_their_share() {
        // An id in the member's share, kept in the owner's files.
        let scan = shared(vec![record(0, 1), record(500_000, 2)], vec![]);
        assert_eq!(lines(&scan), ["PRT-00002: outside its share"]);
        // A member number past the member's share.
        let scan = shared(vec![], vec![record(500_000, 90_000)]);
        assert_eq!(lines(&scan), ["PRT-90000: outside its share"]);
        // An owner number in the member's share.
        let scan = shared(vec![record(0, 60_000)], vec![]);
        assert_eq!(lines(&scan), ["PRT-60000: outside its share"]);
    }

    #[test]
    fn owner_numbers_past_every_share_need_a_reservation() {
        let mut scan = shared(vec![record(0, 1), record(1, 80_000)], vec![]);
        // Not counted by the owner's counter, so a counter below it is fine.
        if let Some(c) = scan.slots[0].counters.as_mut() {
            c.counters.0.insert("Simple".into(), 1);
        }
        assert_eq!(lines(&scan), ["PRT-80000: outside its share"]);
        if let Some(shared) = scan.config.as_mut().and_then(|c| c.shared.as_mut()) {
            shared.reserved = 801;
        }
        assert_eq!(lines(&scan), ["Registry looks fine."]);
    }

    #[test]
    fn counters_behind_the_highest_number() {
        let mut scan = single(vec![record(0, 1), record(1, 7)]);
        if let Some(c) = scan.slots[0].counters.as_mut() {
            c.counters.0.insert("Simple".into(), 3);
        }
        assert_eq!(lines(&scan), ["counters.json: counter is behind PRT-00007"]);
        // Both counters behind the same record: one line.
        if let Some(c) = scan.slots[0].counters.as_mut() {
            c.next_id = 1;
        }
        assert_eq!(lines(&scan), ["counters.json: counter is behind PRT-00007"]);

        let mut scan = shared(vec![], vec![record(500_000, 50_000), record(500_001, 50_001)]);
        if let Some(c) = scan.slots[1].counters.as_mut() {
            c.next_id = 500_001;
        }
        assert_eq!(lines(&scan), ["slots/1/counters.json: counter is behind PRT-50001"]);

        // An unreadable counters file is reported once, as a bad file, not as behind.
        scan.slots[1].counters = None;
        assert_eq!(lines(&scan), ["Registry looks fine."]);
    }

    #[test]
    fn broken_links() {
        let mut a = record(0, 1);
        a.supersession.superseded_by.push(link(9));
        let mut b = record(1, 2);
        b.supersession.supersedes.push(link(8));
        assert_eq!(
            lines(&single(vec![a.clone(), b])),
            [
                "PRT-00001: links to record 9, which does not exist",
                "PRT-00002: links to record 8, which does not exist",
            ]
        );
        // Not when the target may be in a file that could not be read.
        let mut scan = single(vec![a]);
        scan.slots[0].bad_shards.insert(0);
        assert_eq!(lines(&scan), ["Registry looks fine."]);
    }

    #[test]
    fn replacement_loops() {
        let mut a = record(0, 1);
        let mut b = record(1, 2);
        let mut c = record(2, 3);
        a.supersession.superseded_by.push(link(1));
        b.supersession.superseded_by.push(link(2));
        c.supersession.superseded_by.push(link(0));
        b.supersession.supersedes.push(link(0));
        c.supersession.supersedes.push(link(1));
        a.supersession.supersedes.push(link(2));
        assert_eq!(lines(&single(vec![a, b, c])), ["PRT-00001: replacement chain loops"]);

        let mut d = record(3, 4);
        d.supersession.superseded_by.push(link(3));
        d.supersession.supersedes.push(link(3));
        assert_eq!(lines(&single(vec![d])), ["PRT-00004: replacement chain loops"]);
    }

    #[test]
    fn long_chains_do_not_overflow() {
        let records: Vec<Record> = (0..20_000)
            .map(|i| {
                let mut r = record(i, i + 1);
                if i > 0 {
                    r.supersession.supersedes.push(link(i - 1));
                }
                if i < 19_999 {
                    r.supersession.superseded_by.push(link(i + 1));
                }
                r
            })
            .collect();
        assert!(check(&single(records)).is_empty());
    }

    #[test]
    fn index_entries_without_records() {
        let mut scan = single(vec![record(0, 1)]);
        scan.slots[0].index.insert("PRT-00009".into(), 4);
        let file = index_path(bucket_of("PRT-00009"));
        assert_eq!(lines(&scan), [format!("{file}: PRT-00009 has no record")]);
        // Not when the record's shard could not be read.
        scan.slots[0].bad_shards.insert(0);
        assert_eq!(lines(&scan), ["Registry looks fine."]);
    }

    #[test]
    fn records_missing_from_the_index() {
        let mut scan = shared(vec![], vec![record(500_000, 50_000)]);
        scan.slots[1].index.clear();
        let file = slot_path(1, &index_path(bucket_of("PRT-50000")));
        assert_eq!(lines(&scan), [format!("PRT-50000: missing from {file}")]);
        // Not when that bucket could not be read.
        scan.slots[1].bad_buckets.insert(bucket_of("PRT-50000"));
        assert_eq!(lines(&scan), ["Registry looks fine."]);
    }

    #[test]
    fn long_reports_are_cut() {
        let records: Vec<Record> = (0..150).map(|i| record(i, i + 1)).collect();
        let mut scan = single(records);
        scan.slots[0].index.clear();
        let out = lines(&scan);
        assert_eq!(out.len(), MAX_LINES + 1);
        assert_eq!(out[MAX_LINES], s::check_more(MAX_LINES, MAX_LINES + 50));
    }

    #[test]
    fn a_partial_scan_says_so_and_blames_nothing_unread() {
        let mut a = record(0, 1);
        a.supersession.superseded_by.push(link(7));
        let mut scan = single(vec![a]);
        scan.slots[0].index.insert("PRT-00009".into(), 9);
        scan.complete = false;
        assert_eq!(lines(&scan), [s::CHECK_INCOMPLETE]);
    }

    #[test]
    fn unread_index_files_are_counted_and_their_records_not_called_missing() {
        let mut a = record(0, 1);
        a.supersession.superseded_by.push(link(7));
        let mut scan = single(vec![a]);
        scan.slots[0].index.clear();
        scan.slots[0].bad_buckets.insert(bucket_of("PRT-00001"));
        scan.unread_index = 1;
        assert_eq!(
            lines(&scan),
            [s::check_index_partial(1), s::check_missing_link("PRT-00001", 7)]
        );
    }
}
