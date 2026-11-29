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

use crate::counters::Counters;
use crate::error::{Error, Result};
use crate::record::{Record, RecordId, RecordType, Status, check_types, default_types};
use crate::revision::RevisionRules;
use crate::scheme::SchemeBook;

/// The format version every file is written with. Bump it (and add a migration step, a JSON
/// Schema in `schema/` and an old-version fixture) whenever a file's shape changes.
pub const SCHEMA_VERSION: u64 = 1;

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
        }
    }

    pub fn check(&self) -> Result<()> {
        self.book.check()?;
        check_types(&self.types)?;
        self.book.check_types(&self.types)?;
        self.revisions.alphabet()?;
        if let Some(t) = &self.save_as_template {
            crate::record::check_text(t)?;
        }
        Ok(())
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
}
