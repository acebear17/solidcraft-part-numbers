//! The registry folder's files (spec §6.3): their names, their shapes and how they are read.
//!
//! Plugins cannot list folders, so every file name is computed: records are sharded by internal
//! id, and the pn → id index is bucketed by a hash of the part number. Every file carries
//! `schema_version`. Reading a file ([`decode`]) checks its size and version, runs migrations
//! ([`migrate`]) and then the shape's own `check`, so a hostile file is an [`Error`], never a
//! panic. The app's store (`part-numbers-app/src/store.rs`) does the host I/O around this.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::counters::{BLOCK_PARTS, Block, Counters, part_of};
use crate::error::{Error, Result};
use crate::record::{Record, RecordId, RecordType, Status, check_types, default_types};
use crate::revision::RevisionRules;
use crate::scheme::SchemeBook;

/// The format version every file is written with. Bump it (and add a migration step, a JSON
/// Schema in `schema/` and an old-version fixture) whenever a file's shape changes.
pub const SCHEMA_VERSION: u64 = 1;

/// The version of a `config.json` that has a `shared` section (§6.5). Only that file uses it,
/// so a registry that is not shared keeps every byte of version 1, and an older plugin refuses
/// a shared registry instead of writing to it without knowing the shares.
pub const SHARED_CONFIG_VERSION: u64 = 2;

pub const CONFIG_FILE: &str = "config.json";
pub const COUNTERS_FILE: &str = "counters.json";

/// Records per shard file (§6.3).
pub const SHARD_SIZE: u64 = 500;
/// Shard names have six digits, so ids stop below a million.
pub const MAX_RECORDS: u64 = 1_000_000;
/// Index bucket files, named `index/00.json` to `index/ff.json`.
pub const INDEX_BUCKETS: u64 = 256;
/// The host's whole-file limit (1 MiB). Larger files are refused on read and on write.
pub const MAX_FILE_BYTES: usize = 1024 * 1024;
/// Largest single record as JSON. A full shard averages about 2 KiB a record, so this does not
/// make a shard fit; it stops one record (a very long history) from taking a shard over alone.
/// Shards are checked as a whole when they are written ([`encode_shard`], spec §6.3).
pub const MAX_RECORD_BYTES: usize = 64 * 1024;

/// The shard holding record `id`.
pub fn shard_of(id: RecordId) -> u64 {
    id / SHARD_SIZE
}

/// `records/000500-000999.json` for shard 1.
pub fn shard_path(shard: u64) -> String {
    let first = shard * SHARD_SIZE;
    format!("records/{first:06}-{:06}.json", first + SHARD_SIZE - 1)
}

/// The shard file of record `id`, or an error past [`MAX_RECORDS`].
pub fn record_path(id: RecordId) -> Result<String> {
    if id >= MAX_RECORDS {
        return Err(Error::RegistryFull);
    }
    Ok(shard_path(shard_of(id)))
}

/// Ids per thousandth of the id range: block boundaries are whole shards.
pub const IDS_PER_PART: u64 = MAX_RECORDS / BLOCK_PARTS;
/// Members a shared registry can have over its life, retired ones included.
pub const MAX_MEMBERS: usize = 64;

/// Where a slot keeps `file`: slot 0 (the owner) at the folder root as before, slot `k` under
/// `slots/k/` with the same layout (§6.5).
pub fn slot_path(slot: u64, file: &str) -> String {
    if slot == 0 {
        file.to_owned()
    } else {
        format!("slots/{slot}/{file}")
    }
}

/// The internal ids of `block`, as `[low, high)`.
pub fn id_range(block: Block) -> (RecordId, RecordId) {
    (block.first * IDS_PER_PART, block.end.min(BLOCK_PARTS) * IDS_PER_PART)
}

/// The index bucket of a part number. Stable across versions: changing it is a format change.
pub fn bucket_of(pn: &str) -> u64 {
    crate::ids::fnv1a(pn.as_bytes(), 0) % INDEX_BUCKETS
}

/// `index/3f.json` for bucket 63.
pub fn index_path(bucket: u64) -> String {
    format!("index/{bucket:02x}.json")
}

/// Shop settings (§9.4): schemes, code lists, record types and revision rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub schema_version: u64,
    pub book: SchemeBook,
    pub types: Vec<RecordType>,
    #[serde(default)]
    pub revisions: RevisionRules,
    /// Save As file-name template (§7.2), such as `{pn}_{rev}_{description}`. `None` is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_as_template: Option<String>,
    /// Shared mode (§6.5): who else writes and which share of the ranges each one issues from.
    /// `None` for a registry with one writer, and then not written at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<Shared>,
}

/// The `shared` section of `config.json`. Only the owner writes it. Shares are thousandths of
/// every range: internal ids and each counter's running numbers. Slot 0 is the owner, with
/// `[0, owner_end)`; member slots follow in the order they were added. Shares are append-only:
/// once given, a share never moves, shrinks or goes to anyone else, even after its member is
/// retired.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shared {
    pub owner_end: u64,
    #[serde(default)]
    pub members: Vec<Member>,
    /// Numbers below this thousandth are taken by numbers the owner entered by hand or
    /// imported past every share; new shares start after it.
    #[serde(default)]
    pub reserved: u64,
}

/// One member of a shared registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub slot: u64,
    pub install_id: String,
    pub name: String,
    pub first: u64,
    pub end: u64,
    #[serde(default)]
    pub retired: bool,
}

impl Member {
    pub fn block(&self) -> Block {
        Block {
            first: self.first,
            end: self.end,
        }
    }
}

/// Where a number entered by hand falls in a shared registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// In the owner's share: the owner's counter observes it.
    Owner,
    /// In a member's share (retired ones too): refused.
    Member,
    /// Past every share, in this thousandth: reserved, so no later share covers it.
    Tail(u64),
}

impl Shared {
    pub fn new(owner_end: u64) -> Self {
        Self {
            owner_end,
            members: Vec::new(),
            reserved: 0,
        }
    }

    pub fn owner_block(&self) -> Block {
        Block {
            first: 0,
            end: self.owner_end,
        }
    }

    /// The share of `slot`, retired members included.
    pub fn block(&self, slot: u64) -> Option<Block> {
        if slot == 0 {
            return Some(self.owner_block());
        }
        let index = usize::try_from(slot - 1).ok()?;
        self.members.get(index).map(Member::block)
    }

    /// Every slot with its share, the owner first.
    pub fn slots(&self) -> Vec<(u64, Block)> {
        let mut out = vec![(0, self.owner_block())];
        out.extend(self.members.iter().map(|m| (m.slot, m.block())));
        out
    }

    /// The active member with `install_id`.
    pub fn member(&self, install_id: &str) -> Option<&Member> {
        self.members.iter().find(|m| !m.retired && m.install_id == install_id)
    }

    /// Where the next share starts.
    pub fn next_free(&self) -> u64 {
        let last = self.members.last().map_or(0, |m| m.end);
        self.owner_end.max(last).max(self.reserved)
    }

    /// Adds a member with `share` thousandths and returns its slot.
    pub fn add(&mut self, install_id: &str, name: &str, share: u64) -> Result<u64> {
        if self.member(install_id).is_some() {
            return Err(Error::MemberExists(install_id.into()));
        }
        if self.members.len() >= MAX_MEMBERS {
            return Err(Error::NoRoom);
        }
        let first = self.next_free();
        let end = first.checked_add(share).ok_or(Error::NoRoom)?;
        if share == 0 || end > BLOCK_PARTS {
            return Err(Error::NoRoom);
        }
        let slot = self.members.len() as u64 + 1;
        self.members.push(Member {
            slot,
            install_id: install_id.into(),
            name: name.into(),
            first,
            end,
            retired: false,
        });
        Ok(slot)
    }

    /// Retires the active member in `slot`: its share is never written or given again.
    pub fn retire(&mut self, slot: u64) -> Result<()> {
        let member = usize::try_from(slot.wrapping_sub(1))
            .ok()
            .and_then(|i| self.members.get_mut(i))
            .filter(|m| !m.retired)
            .ok_or(Error::UnknownMember(slot))?;
        member.retired = true;
        Ok(())
    }

    /// Where typed running number `seq` (with `digits` digits) falls.
    pub fn place(&self, seq: u64, digits: u8) -> Placement {
        if self.owner_block().holds_seq(seq, digits) {
            return Placement::Owner;
        }
        if self.members.iter().any(|m| m.block().holds_seq(seq, digits)) {
            return Placement::Member;
        }
        Placement::Tail(part_of(seq, digits))
    }

    pub fn check(&self) -> Result<()> {
        let bad = |reason: &str| Err(Error::SharedLayout(reason.into()));
        if self.owner_end == 0 || self.owner_end >= BLOCK_PARTS {
            return bad("the owner's share is out of range");
        }
        if self.reserved > BLOCK_PARTS {
            return bad("reserved is out of range");
        }
        if self.members.len() > MAX_MEMBERS {
            return bad("too many members");
        }
        let mut at = self.owner_end;
        for (i, m) in self.members.iter().enumerate() {
            if m.slot != i as u64 + 1 {
                return bad("member slots must count up from 1");
            }
            if m.first < at || m.end <= m.first || m.end > BLOCK_PARTS {
                return bad("member shares must follow each other without overlapping");
            }
            if !crate::ids::is_install_id(&m.install_id) {
                return bad("a member's install_id is malformed");
            }
            if m.name.trim().is_empty() {
                return bad("a member needs a name");
            }
            crate::record::check_text(&m.name)?;
            let twice = self.members[..i]
                .iter()
                .any(|o| !o.retired && !m.retired && o.install_id == m.install_id);
            if twice {
                return bad("an install is an active member twice");
            }
            at = m.end;
        }
        Ok(())
    }

    /// Refuses a change that is not append-only: the owner's share stays, every member keeps
    /// its slot, install, name and share, a member is only ever retired, and `reserved` only
    /// grows.
    pub fn check_change(&self, old: &Shared) -> Result<()> {
        let kept = self.owner_end == old.owner_end
            && self.reserved >= old.reserved
            && self.members.len() >= old.members.len()
            && old.members.iter().zip(&self.members).all(|(o, n)| {
                o.slot == n.slot
                    && o.install_id == n.install_id
                    && o.name == n.name
                    && o.first == n.first
                    && o.end == n.end
                    && (n.retired || !o.retired)
            });
        if kept { Ok(()) } else { Err(Error::SharedChange) }
    }
}

/// Refuses to share a registry whose ids or running numbers already reach past `owner_end`
/// thousandths: those would fall in a member's share. Counter keys start with the scheme name;
/// a key whose scheme no longer exists issues nothing and is skipped.
pub fn check_owner_share(owner_end: u64, counters: &CountersFile, book: &SchemeBook) -> Result<()> {
    let block = Block {
        first: 0,
        end: owner_end,
    };
    if counters.next_id > id_range(block).1 {
        return Err(Error::PastOwnerShare);
    }
    for (key, &last) in &counters.counters.0 {
        let name = key.split('/').next().unwrap_or_default();
        let Some(digits) = book.latest(name).ok().and_then(|s| s.seq_digits()) else {
            continue;
        };
        if last >= block.seq_range(digits).1 {
            return Err(Error::PastOwnerShare);
        }
    }
    Ok(())
}

/// How much of `block` a slot has used, in whole percent (0 to 100, rounded down): the fullest of
/// its id range and each counter's share of running numbers. A counter whose scheme no longer
/// exists, or whose share holds no numbers at all, is skipped.
pub fn share_used(block: Block, counters: &CountersFile, book: &SchemeBook) -> u64 {
    let percent = |used: u64, span: u64| -> u64 {
        if span == 0 {
            return 0;
        }
        let p = u128::from(used.min(span)) * 100 / u128::from(span);
        u64::try_from(p).unwrap_or(100)
    };
    let (low, high) = id_range(block);
    let mut most = percent(counters.next_id.saturating_sub(low), high.saturating_sub(low));
    for (key, &last) in &counters.counters.0 {
        let name = key.split('/').next().unwrap_or_default();
        let Some(digits) = book.latest(name).ok().and_then(|s| s.seq_digits()) else {
            continue;
        };
        let (low, high) = block.seq_range(digits);
        let used = if last >= low { last - low + 1 } else { 0 };
        most = most.max(percent(used, high.saturating_sub(low)));
    }
    most
}

impl Config {
    /// A new registry's settings: the shipped presets, the default types, default revision rules.
    pub fn new() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            book: SchemeBook::presets(),
            types: default_types(),
            revisions: RevisionRules::default(),
            save_as_template: None,
            shared: None,
        }
    }

    pub fn check(&self) -> Result<()> {
        match (&self.shared, self.schema_version) {
            (None, SCHEMA_VERSION) => {}
            (Some(shared), SHARED_CONFIG_VERSION) => shared.check()?,
            (None, _) => {
                return Err(Error::bad_file(CONFIG_FILE, "schema_version 2 needs a shared section"));
            }
            (Some(_), _) => {
                return Err(Error::bad_file(CONFIG_FILE, "a shared section needs schema_version 2"));
            }
        }
        self.book.check()?;
        check_types(&self.types)?;
        self.book.check_types(&self.types)?;
        self.revisions.alphabet()?;
        if let Some(t) = &self.save_as_template {
            crate::record::check_text(t)?;
        }
        Ok(())
    }

    /// Refuses a settings change that would undo sharing or break the shares (§6.5).
    pub fn check_change(&self, old: &Config) -> Result<()> {
        match (&old.shared, &self.shared) {
            (None, _) => Ok(()),
            (Some(_), None) => Err(Error::SharedChange),
            (Some(old), Some(new)) => new.check_change(old),
        }
    }

    /// This registry's slots and shares: slot 0 holding everything when it is not shared.
    pub fn slots(&self) -> Vec<(u64, Block)> {
        self.shared
            .as_ref()
            .map_or_else(|| vec![(0, Block::WHOLE)], Shared::slots)
    }
}

impl Default for Config {
    fn default() -> Self {
        Self::new()
    }
}

/// `counters.json`: the next internal id and every running-number counter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountersFile {
    pub schema_version: u64,
    /// The id the next new record gets. Ids are never reused, not even after Void.
    pub next_id: RecordId,
    #[serde(default)]
    pub counters: Counters,
}

impl CountersFile {
    pub fn new() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            next_id: 0,
            counters: Counters::default(),
        }
    }

    pub fn check(&self) -> Result<()> {
        if self.next_id > MAX_RECORDS {
            return Err(Error::RegistryFull);
        }
        Ok(())
    }

    /// Hands out the next internal id.
    pub fn take_id(&mut self) -> Result<RecordId> {
        let id = self.next_id;
        if id >= MAX_RECORDS {
            return Err(Error::RegistryFull);
        }
        self.next_id = id + 1;
        Ok(id)
    }

    /// Hands out the next internal id from `block`.
    pub fn take_id_in(&mut self, block: Block) -> Result<RecordId> {
        let (low, high) = id_range(block);
        let id = self.next_id.max(low);
        if id >= high || id >= MAX_RECORDS {
            return Err(Error::RegistryFull);
        }
        self.next_id = id + 1;
        Ok(id)
    }

    /// The shard files that can exist for a slot with `block`.
    pub fn shards_in(&self, block: Block) -> std::ops::Range<u64> {
        let (low, _) = id_range(block);
        if self.next_id <= low {
            return 0..0;
        }
        shard_of(low)..self.next_id.div_ceil(SHARD_SIZE)
    }

    /// How many shard files can exist (shards `0..shard_count()`).
    pub fn shard_count(&self) -> u64 {
        self.next_id.div_ceil(SHARD_SIZE)
    }
}

impl Default for CountersFile {
    fn default() -> Self {
        Self::new()
    }
}

/// One `records/*.json` file: up to [`SHARD_SIZE`] records, sorted by id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shard {
    pub schema_version: u64,
    pub shard: u64,
    pub records: Vec<Record>,
}

impl Shard {
    pub fn new(shard: u64) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            shard,
            records: Vec::new(),
        }
    }

    /// Every record belongs to this shard, ids are sorted and unique, and each part number is
    /// the concatenation of its segments.
    pub fn check(&self, expected: u64) -> Result<()> {
        let file = shard_path(expected);
        if self.shard != expected {
            return Err(Error::bad_file(&file, "it holds another shard"));
        }
        let mut last = None;
        for r in &self.records {
            if shard_of(r.id) != expected || last.is_some_and(|l| l >= r.id) {
                return Err(Error::bad_file(&file, format!("record {} is out of place", r.id)));
            }
            last = Some(r.id);
            if r.pn.is_empty() || r.segments.concat() != r.pn {
                return Err(Error::bad_file(&file, format!("record {} has a broken number", r.id)));
            }
        }
        Ok(())
    }

    pub fn get(&self, id: RecordId) -> Option<&Record> {
        self.records
            .binary_search_by_key(&id, |r| r.id)
            .ok()
            .and_then(|i| self.records.get(i))
    }

    /// Inserts or replaces `record`, keeping the order. The caller checks the shard.
    pub fn put(&mut self, record: Record) {
        match self.records.binary_search_by_key(&record.id, |r| r.id) {
            Ok(i) => {
                if let Some(slot) = self.records.get_mut(i) {
                    *slot = record;
                }
            }
            Err(i) => self.records.insert(i, record),
        }
    }
}

/// One `index/*.json` file: part number → internal id for the numbers hashing to this bucket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexBucket {
    pub schema_version: u64,
    pub bucket: u64,
    pub entries: BTreeMap<String, RecordId>,
}

impl IndexBucket {
    pub fn new(bucket: u64) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            bucket,
            entries: BTreeMap::new(),
        }
    }

    pub fn check(&self, expected: u64) -> Result<()> {
        let file = index_path(expected);
        if self.bucket != expected {
            return Err(Error::bad_file(&file, "it holds another bucket"));
        }
        if let Some((pn, _)) = self.entries.iter().find(|(pn, _)| bucket_of(pn) != expected) {
            return Err(Error::bad_file(&file, format!("{pn:?} belongs in another bucket")));
        }
        if let Some((pn, _)) = self.entries.iter().find(|(_, id)| **id >= MAX_RECORDS) {
            return Err(Error::bad_file(&file, format!("{pn:?} points past the last record id")));
        }
        Ok(())
    }
}

/// Longest cached description, in characters.
pub const CACHE_DESCRIPTION: usize = 80;
/// Budget for the offline cache in per-user storage (§6.6, §14 item 2), in bytes of JSON. The
/// host allows 64 KiB for everything; the rest is left for settings.
pub const CACHE_BYTES: usize = 40 * 1024;

/// One row of the offline cache: enough to show a recently used number read-only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedRow {
    pub id: RecordId,
    pub pn: String,
    #[serde(rename = "type")]
    pub record_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    pub status: Status,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

impl CachedRow {
    pub fn of(record: &Record) -> Self {
        Self {
            id: record.id,
            pn: record.pn.clone(),
            record_type: record.record_type.clone(),
            revision: record.revision.clone(),
            status: record.status,
            description: record
                .description
                .as_deref()
                .unwrap_or_default()
                .chars()
                .take(CACHE_DESCRIPTION)
                .collect(),
        }
    }
}

/// Upgrades a parsed file of `version` to [`SCHEMA_VERSION`]. Version 1 is the first format, so
/// there is nothing to do yet; each later version adds one step here and a fixture test.
pub fn migrate(file: &str, version: u64, value: Value) -> Result<Value> {
    match version {
        SCHEMA_VERSION => Ok(value),
        SHARED_CONFIG_VERSION if file == CONFIG_FILE => Ok(value),
        0 => Err(Error::bad_file(file, "schema_version 0 is not a version")),
        newer => Err(Error::NewerFile {
            file: file.into(),
            version: newer,
        }),
    }
}

/// Reads a registry file: size limit, JSON, `schema_version`, migration, then the shape.
/// The caller runs the shape's `check`.
pub fn decode<T: DeserializeOwned>(file: &str, bytes: &[u8]) -> Result<T> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(Error::FileTooLarge(file.into()));
    }
    let value: Value = serde_json::from_slice(bytes).map_err(|e| Error::bad_file(file, e))?;
    let version = value
        .get("schema_version")
        .and_then(Value::as_u64)
        .ok_or_else(|| Error::bad_file(file, "schema_version is missing"))?;
    let value = migrate(file, version, value)?;
    serde_json::from_value(value).map_err(|e| Error::bad_file(file, e))
}

/// Writes a registry file as compact JSON, refusing anything over the host's limit.
pub fn encode<T: Serialize>(file: &str, value: &T) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(value).map_err(|e| Error::bad_file(file, e))?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(Error::FileTooLarge(file.into()));
    }
    Ok(bytes)
}

/// Refuses a record over [`MAX_RECORD_BYTES`] before it goes into a shard.
pub fn check_record_size(record: &Record) -> Result<()> {
    let bytes = serde_json::to_vec(record).map_err(|e| Error::bad_file(&shard_path(shard_of(record.id)), e))?;
    if bytes.len() > MAX_RECORD_BYTES {
        return Err(Error::RecordTooLarge(record.pn.clone()));
    }
    Ok(())
}

/// Encodes a shard for writing. A shard over the host's limit is [`Error::ShardFull`]: the
/// change that grew it is refused and the file on disk stays as it was (spec §6.3).
pub fn encode_shard(shard: &Shard) -> Result<Vec<u8>> {
    let file = shard_path(shard.shard);
    encode(&file, shard).map_err(|e| match e {
        Error::FileTooLarge(file) => Error::ShardFull(file),
        other => other,
    })
}

pub fn decode_config(bytes: &[u8]) -> Result<Config> {
    let config: Config = decode(CONFIG_FILE, bytes)?;
    config.check()?;
    Ok(config)
}

pub fn decode_counters(bytes: &[u8]) -> Result<CountersFile> {
    let counters: CountersFile = decode(COUNTERS_FILE, bytes)?;
    counters.check()?;
    Ok(counters)
}

pub fn decode_shard(shard: u64, bytes: &[u8]) -> Result<Shard> {
    let decoded: Shard = decode(&shard_path(shard), bytes)?;
    decoded.check(shard)?;
    Ok(decoded)
}

pub fn decode_bucket(bucket: u64, bytes: &[u8]) -> Result<IndexBucket> {
    let decoded: IndexBucket = decode(&index_path(bucket), bytes)?;
    decoded.check(bucket)?;
    Ok(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{MAX_TEXT, SchemeRef, Supersession};

    fn record(id: RecordId, pn: &str) -> Record {
        Record {
            id,
            pn: pn.into(),
            record_type: "part".into(),
            scheme: SchemeRef {
                name: "Simple".into(),
                version: 1,
            },
            segments: vec![pn.into()],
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

    #[test]
    fn file_names_are_computable() {
        assert_eq!(shard_path(0), "records/000000-000499.json");
        assert_eq!(record_path(499).unwrap(), "records/000000-000499.json");
        assert_eq!(record_path(500).unwrap(), "records/000500-000999.json");
        assert_eq!(record_path(999_999).unwrap(), "records/999500-999999.json");
        assert_eq!(record_path(MAX_RECORDS), Err(Error::RegistryFull));
        assert_eq!(index_path(0), "index/00.json");
        assert_eq!(index_path(255), "index/ff.json");
        assert!(bucket_of("PRT-00001") < INDEX_BUCKETS);
        // Frozen: a different hash would orphan every existing index file.
        assert_eq!(bucket_of(""), 0xcbf2_9ce4_8422_2325 % INDEX_BUCKETS);
    }

    #[test]
    fn config_round_trips_and_checks() {
        let config = Config::new();
        config.check().unwrap();
        let bytes = encode(CONFIG_FILE, &config).unwrap();
        assert_eq!(decode_config(&bytes).unwrap(), config);
    }

    #[test]
    fn counters_hand_out_ids() {
        let mut c = CountersFile::new();
        assert_eq!(c.shard_count(), 0);
        assert_eq!(c.take_id().unwrap(), 0);
        assert_eq!(c.shard_count(), 1);
        c.next_id = MAX_RECORDS;
        assert_eq!(c.take_id(), Err(Error::RegistryFull));
    }

    #[test]
    fn shards_keep_order_and_reject_strays() {
        let mut s = Shard::new(1);
        s.put(record(502, "PRT-00502"));
        s.put(record(500, "PRT-00500"));
        s.put(record(500, "PRT-00500"));
        assert_eq!(s.records.iter().map(|r| r.id).collect::<Vec<_>>(), [500, 502]);
        s.check(1).unwrap();
        assert!(s.get(502).is_some() && s.get(501).is_none());
        assert!(s.check(0).is_err());
        s.put(record(3, "PRT-00003"));
        assert!(s.check(1).is_err());
    }

    #[test]
    fn index_rejects_entries_in_the_wrong_bucket() {
        let pn = "PRT-00001";
        let mut b = IndexBucket::new(bucket_of(pn));
        b.entries.insert(pn.into(), 1);
        b.check(bucket_of(pn)).unwrap();
        let mut wrong = IndexBucket::new((bucket_of(pn) + 1) % INDEX_BUCKETS);
        wrong.entries.insert(pn.into(), 1);
        assert!(wrong.check(wrong.bucket).is_err());
    }

    #[test]
    fn hostile_files_are_errors() {
        let cases: &[&[u8]] = &[
            b"",
            b"not json",
            b"[]",
            b"{}",
            b"{\"schema_version\": \"1\"}",
            b"{\"schema_version\": 0}",
            b"{\"schema_version\": 1}",
            b"{\"schema_version\": 1, \"next_id\": -1}",
            b"{\"schema_version\": 1, \"next_id\": 1e30}",
            b"{\"schema_version\": 1, \"next_id\": 2000000}",
        ];
        for bytes in cases {
            assert!(decode_counters(bytes).is_err(), "{:?}", String::from_utf8_lossy(bytes));
        }
        let newer = decode_counters(b"{\"schema_version\": 2, \"next_id\": 0}");
        assert!(matches!(newer, Err(Error::NewerFile { version: 2, .. })));
        let huge = vec![b' '; MAX_FILE_BYTES + 1];
        assert!(matches!(decode_config(&huge), Err(Error::FileTooLarge(_))));
    }

    #[test]
    fn migrate_keeps_current_files_and_refuses_old_and_newer() {
        let value = serde_json::json!({"schema_version": SCHEMA_VERSION});
        assert_eq!(migrate("x.json", SCHEMA_VERSION, value.clone()), Ok(value));
        assert!(matches!(migrate("x.json", 0, Value::Null), Err(Error::BadFile { .. })));
        assert_eq!(
            migrate("x.json", SCHEMA_VERSION + 1, Value::Null),
            Err(Error::NewerFile {
                file: "x.json".into(),
                version: SCHEMA_VERSION + 1
            })
        );
        // Every file shape goes through the same steps.
        let current = encode(CONFIG_FILE, &Config::new()).unwrap();
        let with_version = |v: u64| {
            let mut value: Value = serde_json::from_slice(&current).unwrap();
            value["schema_version"] = v.into();
            value.to_string().into_bytes()
        };
        assert!(decode_config(&with_version(SCHEMA_VERSION)).is_ok());
        assert!(matches!(decode_config(&with_version(0)), Err(Error::BadFile { .. })));
        assert!(matches!(
            decode_config(&with_version(7)),
            Err(Error::NewerFile { version: 7, .. })
        ));
        for (v, newer) in [(0, false), (SCHEMA_VERSION, false), (7, true)] {
            let shard = serde_json::json!({"schema_version": v, "shard": 0, "records": []}).to_string();
            let bucket = serde_json::json!({"schema_version": v, "bucket": 0, "entries": {}}).to_string();
            let counters = serde_json::json!({"schema_version": v, "next_id": 0}).to_string();
            for result in [
                decode_shard(0, shard.as_bytes()).map(|_| ()),
                decode_bucket(0, bucket.as_bytes()).map(|_| ()),
                decode_counters(counters.as_bytes()).map(|_| ()),
            ] {
                match v {
                    SCHEMA_VERSION => assert_eq!(result, Ok(())),
                    _ if newer => assert!(matches!(result, Err(Error::NewerFile { version: 7, .. }))),
                    _ => assert!(matches!(result, Err(Error::BadFile { .. }))),
                }
            }
        }
    }

    fn long_record(id: RecordId, description: usize, history: usize, note: usize) -> Record {
        let mut r = record(id, &format!("PRT-{id:05}"));
        r.segments = vec![r.pn.clone()];
        r.description = Some("é".repeat(description));
        let stamp = crate::record::Stamp {
            at_ms: 1_764_288_000_000,
            by: "ACME designer".into(),
        };
        for _ in 0..history {
            r.log(crate::record::Action::Edited, &stamp, &"ü".repeat(note));
        }
        r
    }

    #[test]
    fn a_typical_full_shard_fits() {
        let mut shard = Shard::new(0);
        for id in 0..SHARD_SIZE {
            shard.put(long_record(id, 100, 5, 20));
        }
        let bytes = encode_shard(&shard).unwrap();
        assert!(bytes.len() < MAX_FILE_BYTES / 2);
        assert_eq!(decode_shard(0, &bytes).unwrap(), shard);
    }

    #[test]
    fn a_worst_case_shard_is_refused_not_written() {
        // Every record at the text limit with a long history: each one is allowed alone...
        let mut shard = Shard::new(0);
        for id in 0..SHARD_SIZE {
            let r = long_record(id, MAX_TEXT, 5, MAX_TEXT);
            check_record_size(&r).unwrap();
            shard.put(r);
        }
        // ...but together they are over the host's limit, which is a clean error.
        assert_eq!(
            encode_shard(&shard),
            Err(Error::ShardFull("records/000000-000499.json".into()))
        );
        // One record cannot grow without bound.
        let huge = long_record(7, MAX_TEXT, 40, MAX_TEXT);
        assert_eq!(check_record_size(&huge), Err(Error::RecordTooLarge("PRT-00007".into())));
    }

    #[test]
    fn hostile_shards_and_buckets_are_errors() {
        let good = |r: &Record| serde_json::to_value(r).unwrap();
        let shard =
            |records: Value| serde_json::json!({"schema_version": 1, "shard": 0, "records": records}).to_string();
        let one = record(1, "PRT-00001");
        let mut wrong_type = good(&one);
        wrong_type["id"] = "1".into();
        let mut negative = good(&one);
        negative["id"] = (-1).into();
        let mut broken = good(&one);
        broken["segments"] = serde_json::json!(["PRT-", "00002"]);
        let mut unknown_status = good(&one);
        unknown_status["status"] = "lost".into();
        let mut huge_id = good(&one);
        huge_id["id"] = serde_json::json!(1e300);
        let cases = [
            shard(serde_json::json!({})),
            shard(serde_json::json!([wrong_type])),
            shard(serde_json::json!([negative])),
            shard(serde_json::json!([huge_id])),
            shard(serde_json::json!([broken])),
            shard(serde_json::json!([unknown_status])),
            // An id that belongs in another shard, ids out of order, a repeated id.
            shard(serde_json::json!([good(&record(600, "PRT-00600"))])),
            shard(serde_json::json!([good(&record(2, "PRT-00002")), good(&one)])),
            shard(serde_json::json!([good(&one), good(&one)])),
            serde_json::json!({"schema_version": 1, "shard": 1, "records": []}).to_string(),
            serde_json::json!({"schema_version": 1, "shard": 1e300, "records": []}).to_string(),
            // Deep nesting stops at the parser's recursion limit, not at the stack.
            format!(
                "{{\"schema_version\": 1, \"x\": {}{}}}",
                "[".repeat(100_000),
                "]".repeat(100_000)
            ),
        ];
        for text in &cases {
            assert!(decode_shard(0, text.as_bytes()).is_err(), "{text:.200}");
        }

        let pn = "PRT-00001";
        let b = bucket_of(pn);
        let bucket =
            |entries: Value| serde_json::json!({"schema_version": 1, "bucket": b, "entries": entries}).to_string();
        assert!(decode_bucket(b, bucket(serde_json::json!({pn: 1})).as_bytes()).is_ok());
        for entries in [
            serde_json::json!({pn: "1"}),
            serde_json::json!({pn: -1}),
            serde_json::json!({pn: 1.5}),
            serde_json::json!({pn: MAX_RECORDS}),
            serde_json::json!({pn: u64::MAX}),
            serde_json::json!({pn: 1e300}),
            serde_json::json!([pn, 1]),
        ] {
            assert!(
                decode_bucket(b, bucket(entries.clone()).as_bytes()).is_err(),
                "{entries}"
            );
        }
    }

    #[test]
    fn cache_rows_trim_descriptions() {
        let mut r = record(1, "PRT-00001");
        r.description = Some("é".repeat(200));
        assert_eq!(CachedRow::of(&r).description.chars().count(), CACHE_DESCRIPTION);
    }

    const A: &str = "0123456789abcdef0123456789abcdef";
    const B: &str = "fedcba9876543210fedcba9876543210";

    fn shared_config() -> Config {
        let mut config = Config::new();
        config.schema_version = SHARED_CONFIG_VERSION;
        config.shared = Some(Shared::new(500));
        config
    }

    #[test]
    fn slot_paths_keep_slot_zero_at_the_root() {
        assert_eq!(slot_path(0, COUNTERS_FILE), "counters.json");
        assert_eq!(slot_path(0, &shard_path(0)), "records/000000-000499.json");
        assert_eq!(slot_path(3, COUNTERS_FILE), "slots/3/counters.json");
        assert_eq!(slot_path(3, &index_path(63)), "slots/3/index/3f.json");
        assert_eq!(id_range(Block::WHOLE), (0, MAX_RECORDS));
        assert_eq!(id_range(Block { first: 500, end: 600 }), (500_000, 600_000));
        assert_eq!(IDS_PER_PART % SHARD_SIZE, 0);
    }

    #[test]
    fn ids_come_from_the_block() {
        let block = Block { first: 1, end: 2 };
        let mut c = CountersFile::new();
        assert_eq!(c.shards_in(block), 0..0);
        assert_eq!(c.take_id_in(block).unwrap(), 1000);
        assert_eq!(c.take_id_in(block).unwrap(), 1001);
        assert_eq!(c.shards_in(block), 2..3);
        c.next_id = 1999;
        assert_eq!(c.take_id_in(block).unwrap(), 1999);
        assert_eq!(c.take_id_in(block), Err(Error::RegistryFull));
        let mut c = CountersFile::new();
        assert_eq!(c.take_id_in(Block::WHOLE).unwrap(), 0);
        assert_eq!(c.shards_in(Block::WHOLE), 0..1);
    }

    #[test]
    fn shares_are_append_only() {
        let mut shared = Shared::new(500);
        assert_eq!(shared.add(A, "ACME bench 2", 100).unwrap(), 1);
        assert_eq!(shared.add(A, "again", 100), Err(Error::MemberExists(A.into())));
        assert_eq!(shared.add(B, "ACME bench 3", 300).unwrap(), 2);
        assert_eq!(shared.block(1), Some(Block { first: 500, end: 600 }));
        assert_eq!(shared.block(2), Some(Block { first: 600, end: 900 }));
        assert_eq!(shared.block(3), None);
        assert_eq!(shared.add("1".repeat(32).as_str(), "big", 101), Err(Error::NoRoom));
        shared.check().unwrap();

        let old = shared.clone();
        shared.retire(1).unwrap();
        assert_eq!(shared.retire(1), Err(Error::UnknownMember(1)));
        assert_eq!(shared.retire(0), Err(Error::UnknownMember(0)));
        assert_eq!(shared.member(A), None);
        assert_eq!(shared.block(1), Some(Block { first: 500, end: 600 }));
        shared.check_change(&old).unwrap();
        // A retired member's share is never given again: a new share starts after the last.
        assert_eq!(shared.add(A, "ACME bench 2", 50).unwrap(), 3);
        assert_eq!(shared.block(3), Some(Block { first: 900, end: 950 }));
        shared.check().unwrap();

        let mut moved = shared.clone();
        moved.members[0].end = 550;
        assert_eq!(moved.check_change(&shared), Err(Error::SharedChange));
        let mut back = shared.clone();
        back.members[0].retired = false;
        assert_eq!(back.check_change(&shared), Err(Error::SharedChange));
        let mut dropped = shared.clone();
        dropped.members.pop();
        assert_eq!(dropped.check_change(&shared), Err(Error::SharedChange));
        let mut grown = shared.clone();
        grown.owner_end = 600;
        assert_eq!(grown.check_change(&shared), Err(Error::SharedChange));
    }

    #[test]
    fn typed_numbers_are_placed() {
        let mut shared = Shared::new(500);
        shared.add(A, "ACME bench 2", 100).unwrap();
        assert_eq!(shared.place(42, 5), Placement::Owner);
        assert_eq!(shared.place(55_000, 5), Placement::Member);
        assert_eq!(shared.place(77_000, 5), Placement::Tail(770));
        shared.reserved = 771;
        assert_eq!(shared.next_free(), 771);
    }

    #[test]
    fn shared_layout_is_checked() {
        let mut shared = Shared::new(500);
        shared.add(A, "ACME bench 2", 100).unwrap();
        let mut overlap = shared.clone();
        overlap.members[0].first = 400;
        assert!(matches!(overlap.check(), Err(Error::SharedLayout(_))));
        let mut slot = shared.clone();
        slot.members[0].slot = 2;
        assert!(matches!(slot.check(), Err(Error::SharedLayout(_))));
        let mut id = shared.clone();
        id.members[0].install_id = "ACME".into();
        assert!(matches!(id.check(), Err(Error::SharedLayout(_))));
        assert!(matches!(Shared::new(0).check(), Err(Error::SharedLayout(_))));
        assert!(matches!(Shared::new(1000).check(), Err(Error::SharedLayout(_))));
    }

    #[test]
    fn sharing_needs_room_for_the_owner() {
        let book = SchemeBook::presets();
        let mut counters = CountersFile::new();
        counters.next_id = 120;
        counters.counters.observe("Simple", 120);
        check_owner_share(500, &counters, &book).unwrap();
        counters.counters.observe("Simple", 50_000);
        assert_eq!(check_owner_share(500, &counters, &book), Err(Error::PastOwnerShare));
        let mut counters = CountersFile::new();
        counters.next_id = 500_001;
        assert_eq!(check_owner_share(500, &counters, &book), Err(Error::PastOwnerShare));
        // A counter of a scheme that no longer exists is skipped.
        let mut counters = CountersFile::new();
        counters.counters.observe("Gone", 99_999);
        check_owner_share(500, &counters, &book).unwrap();
    }

    #[test]
    fn share_used_is_the_fullest_range() {
        let book = SchemeBook::presets();
        let half = Block { first: 500, end: 1000 };
        let mut counters = CountersFile::new();
        assert_eq!(share_used(half, &counters, &book), 0);
        // Ids: 500_000..1_000_000, a quarter used.
        counters.next_id = 625_000;
        assert_eq!(share_used(half, &counters, &book), 25);
        // Simple (5 digits): 50_000..100_000; 45_000 numbers used is 90%.
        counters.counters.observe("Simple", 94_999);
        assert_eq!(share_used(half, &counters, &book), 90);
        // A number below the share counts nothing; past it, the share is full.
        let mut below = CountersFile::new();
        below.counters.observe("Simple", 10);
        assert_eq!(share_used(half, &below, &book), 0);
        below.counters.observe("Simple", 200_000);
        assert_eq!(share_used(half, &below, &book), 100);
        // A gone scheme and an empty share are skipped.
        let mut gone = CountersFile::new();
        gone.counters.observe("Gone", 99_999);
        assert_eq!(share_used(half, &gone, &book), 0);
        assert_eq!(share_used(Block { first: 3, end: 3 }, &counters, &book), 0);
    }

    #[test]
    fn shared_config_round_trips_and_pairs_with_its_version() {
        let mut config = shared_config();
        config.shared.as_mut().unwrap().add(A, "ACME bench 2", 100).unwrap();
        let bytes = encode(CONFIG_FILE, &config).unwrap();
        assert_eq!(decode_config(&bytes).unwrap(), config);

        let plain = encode(CONFIG_FILE, &Config::new()).unwrap();
        let plain = String::from_utf8(plain).unwrap();
        assert!(!plain.contains("\"shared\":"), "{plain}");

        let mut wrong = config.clone();
        wrong.schema_version = SCHEMA_VERSION;
        assert!(wrong.check().is_err());
        let mut wrong = Config::new();
        wrong.schema_version = SHARED_CONFIG_VERSION;
        assert!(wrong.check().is_err());
        // Only config.json has a version 2.
        let counters = br#"{"schema_version":2,"next_id":0}"#;
        assert!(matches!(decode_counters(counters), Err(Error::NewerFile { .. })));

        assert_eq!(config.check_change(&Config::new()), Ok(()));
        assert_eq!(Config::new().check_change(&config), Err(Error::SharedChange));
        assert_eq!(Config::new().slots(), vec![(0, Block::WHOLE)]);
        assert_eq!(config.slots().len(), 2);
    }
}
