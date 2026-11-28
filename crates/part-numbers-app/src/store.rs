//! The registry folder over [`Host`]: reads, caches and writes the files that
//! [`part_numbers_core::registry`] describes.
//!
//! The host publishes writes only when the run succeeds, and reads see committed files only, so
//! the store caches every file it loads or changes for the rest of the run. Entries load what
//! they need, change records through the core, and call the `save_*` methods; nothing is written
//! until then. A failed save may leave the caches half changed: return the error, which discards
//! the run's writes.

use std::cell::RefCell;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use part_numbers_core::Error;
use part_numbers_core::record::{Record, RecordId};
use part_numbers_core::registry::{
    self as reg, CONFIG_FILE, COUNTERS_FILE, CachedRow, Config, CountersFile, IndexBucket, Shard,
};
use part_numbers_core::supersession::Lookup;
use serde_json::Value;

use crate::host::{Host, HostError};

/// Per-user storage key of the offline cache (§14 item 2): recently used rows, newest first.
pub const CACHE_KEY: &str = "recent_rows";

pub struct Store<'h, H: Host> {
    host: RefCell<&'h mut H>,
    config: Option<Config>,
    counters: Option<CountersFile>,
    shards: RefCell<BTreeMap<u64, Shard>>,
    buckets: RefCell<BTreeMap<u64, IndexBucket>>,
    /// The host error behind the last [`Error::Storage`], so [`Store::error`] can return it.
    failure: RefCell<Option<HostError>>,
}

impl<'h, H: Host> Store<'h, H> {
    pub fn new(host: &'h mut H) -> Self {
        Self {
            host: RefCell::new(host),
            config: None,
            counters: None,
            shards: RefCell::default(),
            buckets: RefCell::default(),
            failure: RefCell::default(),
        }
    }

    /// The host, for panel and storage calls between registry calls.
    pub fn host(&mut self) -> &mut H {
        self.host.get_mut()
    }

    /// Turns a core error into the entry's error. A storage failure comes back as the host's
    /// own error; a bad file names the file; anything else is a refused request.
    pub fn error(&self, e: Error) -> HostError {
        match e {
            Error::Storage(_) => self
                .failure
                .borrow_mut()
                .take()
                .unwrap_or_else(|| HostError::Other(e.to_string())),
            other => HostError::from(other),
        }
    }

    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, Error> {
        let mut host = self
            .host
            .try_borrow_mut()
            .map_err(|_| Error::Storage("the store is busy".into()))?;
        host.read_file(path).map_err(|e| self.fail(e))
    }

    fn write(&self, path: &str, bytes: &[u8]) -> Result<(), Error> {
        let mut host = self
            .host
            .try_borrow_mut()
            .map_err(|_| Error::Storage("the store is busy".into()))?;
        host.write_file(path, bytes).map_err(|e| self.fail(e))
    }

    fn fail(&self, e: HostError) -> Error {
        let text = e.to_string();
        if let Ok(mut slot) = self.failure.try_borrow_mut() {
            *slot = Some(e);
        }
        Error::Storage(text)
    }

    /// `config.json`. A registry without one (set up before Stage 3) gets the defaults.
    pub fn config(&mut self) -> Result<&Config, Error> {
        if self.config.is_none() {
            let config = match self.read(CONFIG_FILE)? {
                Some(bytes) => reg::decode_config(&bytes)?,
                None => Config::new(),
            };
            self.config = Some(config);
        }
        self.config.as_ref().ok_or_else(|| Error::Storage("config.json".into()))
    }

    pub fn save_config(&mut self, config: Config) -> Result<(), Error> {
        config.check()?;
        let bytes = reg::encode(CONFIG_FILE, &config)?;
        self.write(CONFIG_FILE, &bytes)?;
        self.config = Some(config);
        Ok(())
    }

    /// `counters.json`; a missing file is a new registry.
    pub fn counters(&mut self) -> Result<&mut CountersFile, Error> {
        if self.counters.is_none() {
            let counters = match self.read(COUNTERS_FILE)? {
                Some(bytes) => reg::decode_counters(&bytes)?,
                None => CountersFile::new(),
            };
            self.counters = Some(counters);
        }
        self.counters
            .as_mut()
            .ok_or_else(|| Error::Storage("counters.json".into()))
    }

    /// Writes the counters as changed through [`Store::counters`].
    pub fn save_counters(&mut self) -> Result<(), Error> {
        let bytes = reg::encode(COUNTERS_FILE, self.counters()?)?;
        self.write(COUNTERS_FILE, &bytes)
    }

    fn with_shard<T>(&self, shard: u64, f: impl FnOnce(&mut Shard) -> T) -> Result<T, Error> {
        let mut shards = self
            .shards
            .try_borrow_mut()
            .map_err(|_| Error::Storage("the store is busy".into()))?;
        match shards.entry(shard) {
            Entry::Occupied(e) => Ok(f(e.into_mut())),
            Entry::Vacant(e) => {
                let loaded = match self.read(&reg::shard_path(shard))? {
                    Some(bytes) => reg::decode_shard(shard, &bytes)?,
                    None => Shard::new(shard),
                };
                Ok(f(e.insert(loaded)))
            }
        }
    }

    fn with_bucket<T>(&self, bucket: u64, f: impl FnOnce(&mut IndexBucket) -> T) -> Result<T, Error> {
        let mut buckets = self
            .buckets
            .try_borrow_mut()
            .map_err(|_| Error::Storage("the store is busy".into()))?;
        match buckets.entry(bucket) {
            Entry::Occupied(e) => Ok(f(e.into_mut())),
            Entry::Vacant(e) => {
                let loaded = match self.read(&reg::index_path(bucket))? {
                    Some(bytes) => reg::decode_bucket(bucket, &bytes)?,
                    None => IndexBucket::new(bucket),
                };
                Ok(f(e.insert(loaded)))
            }
        }
    }

    /// Every record of one shard, in id order (for search, export and checks).
    pub fn shard(&self, shard: u64) -> Result<Vec<Record>, Error> {
        self.with_shard(shard, |s| s.records.clone())
    }

    pub fn record(&self, id: RecordId) -> Result<Option<Record>, Error> {
        reg::record_path(id)?;
        self.with_shard(reg::shard_of(id), |s| s.get(id).cloned())
    }

    /// The record with part number `pn`, through the index.
    pub fn find(&self, pn: &str) -> Result<Option<Record>, Error> {
        let id = self.with_bucket(reg::bucket_of(pn), |b| b.entries.get(pn).copied())?;
        match id {
            Some(id) => Ok(self.record(id)?.filter(|r| r.pn == pn)),
            None => Ok(None),
        }
    }

    /// Stores new or changed records and their index entries, refusing a part number another
    /// record already has. Writes every touched shard and bucket once.
    pub fn save_records(&mut self, records: &[Record]) -> Result<(), Error> {
        let mut shards = BTreeSet::new();
        let mut buckets = BTreeSet::new();
        for record in records {
            reg::record_path(record.id)?;
            let shard = reg::shard_of(record.id);
            let bucket = reg::bucket_of(&record.pn);
            let owner = self.with_bucket(bucket, |b| b.entries.get(&record.pn).copied())?;
            if owner.is_some_and(|id| id != record.id) {
                return Err(Error::DuplicateNumber(record.pn.clone()));
            }
            let old_pn = self.with_shard(shard, |s| s.get(record.id).map(|r| r.pn.clone()))?;
            if let Some(old) = old_pn.filter(|old| *old != record.pn) {
                let old_bucket = reg::bucket_of(&old);
                self.with_bucket(old_bucket, |b| b.entries.remove(&old))?;
                buckets.insert(old_bucket);
            }
            self.with_bucket(bucket, |b| b.entries.insert(record.pn.clone(), record.id))?;
            self.with_shard(shard, |s| s.put(record.clone()))?;
            shards.insert(shard);
            buckets.insert(bucket);
        }
        for shard in shards {
            let path = reg::shard_path(shard);
            let bytes = self.with_shard(shard, |s| reg::encode(&path, s))??;
            self.write(&path, &bytes)?;
        }
        for bucket in buckets {
            let path = reg::index_path(bucket);
            let bytes = self.with_bucket(bucket, |b| reg::encode(&path, b))??;
            self.write(&path, &bytes)?;
        }
        Ok(())
    }

    /// The offline cache, newest first. A missing or unreadable cache is empty.
    pub fn cached_rows(&mut self) -> Vec<CachedRow> {
        match self.host().user_get(CACHE_KEY) {
            Ok(Some(value)) => serde_json::from_value(value).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// Moves `records` to the front of the offline cache and trims it to
    /// [`reg::CACHE_BYTES`].
    pub fn remember(&mut self, records: &[Record]) -> Result<(), HostError> {
        let mut rows: Vec<CachedRow> = records.iter().map(CachedRow::of).collect();
        let fresh: BTreeSet<RecordId> = rows.iter().map(|r| r.id).collect();
        rows.extend(self.cached_rows().into_iter().filter(|r| !fresh.contains(&r.id)));
        // `[` + rows joined by `,` + `]`, the same bytes `Value::to_string` gives.
        let mut kept = Vec::new();
        let mut size = 2;
        for row in rows {
            let value = serde_json::to_value(&row).map_err(|e| HostError::Other(e.to_string()))?;
            size += value.to_string().len() + usize::from(!kept.is_empty());
            if size > reg::CACHE_BYTES {
                break;
            }
            kept.push(value);
        }
        self.host().user_set(CACHE_KEY, &Value::Array(kept))
    }
}

impl<H: Host> Lookup for Store<'_, H> {
    fn load(&self, id: RecordId) -> part_numbers_core::Result<Option<Record>> {
        self.record(id)
    }
}

impl From<Error> for HostError {
    fn from(e: Error) -> Self {
        match &e {
            Error::BadFile { file, .. } | Error::NewerFile { file, .. } | Error::FileTooLarge(file) => {
                HostError::invalid(file, e.to_string())
            }
            Error::Storage(_) => HostError::Other(e.to_string()),
            _ => HostError::invalid("request", e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeHost;
    use part_numbers_core::record::{SchemeRef, Status, Supersession};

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
            revision: None,
            status: Status::Active,
            manufacturer: None,
            mpn: None,
            supplier: None,
            file_ref: None,
            supersession: Supersession::default(),
            history: vec![],
        }
    }

    fn commit(host: &mut FakeHost) {
        let pending = std::mem::take(&mut host.pending);
        host.files.extend(pending);
    }

    #[test]
    fn records_round_trip_through_shards_and_index() {
        let mut host = FakeHost::new();
        {
            let mut store = Store::new(&mut host);
            store
                .save_records(&[record(1, "PRT-00001"), record(501, "PRT-00501")])
                .unwrap();
            // Visible within the run, before the host publishes anything.
            assert_eq!(store.find("PRT-00501").unwrap().map(|r| r.id), Some(501));
        }
        assert!(host.pending.contains_key("records/000000-000499.json"));
        assert!(host.pending.contains_key("records/000500-000999.json"));
        commit(&mut host);
        let store = Store::new(&mut host);
        assert_eq!(store.find("PRT-00001").unwrap().map(|r| r.id), Some(1));
        assert_eq!(store.load(501).unwrap().map(|r| r.pn), Some("PRT-00501".into()));
        assert_eq!(store.find("PRT-99999").unwrap(), None);
    }

    #[test]
    fn duplicate_numbers_are_refused() {
        let mut host = FakeHost::new();
        let mut store = Store::new(&mut host);
        store.save_records(&[record(1, "PRT-00001")]).unwrap();
        assert_eq!(
            store.save_records(&[record(2, "PRT-00001")]),
            Err(Error::DuplicateNumber("PRT-00001".into()))
        );
        store.save_records(&[record(1, "PRT-00001")]).unwrap();
    }

    #[test]
    fn config_and_counters_default_and_persist() {
        let mut host = FakeHost::new();
        {
            let mut store = Store::new(&mut host);
            assert_eq!(store.config().unwrap(), &Config::new());
            assert_eq!(store.counters().unwrap().take_id().unwrap(), 0);
            store.save_counters().unwrap();
            store.save_config(Config::new()).unwrap();
        }
        commit(&mut host);
        let mut store = Store::new(&mut host);
        assert_eq!(store.counters().unwrap().next_id, 1);
    }

    #[test]
    fn bad_files_and_host_failures_are_errors() {
        let mut host = FakeHost::new();
        host.files
            .insert(reg::shard_path(0), b"{\"schema_version\": 9}".to_vec());
        let store = Store::new(&mut host);
        let e = store.record(3).unwrap_err();
        assert!(matches!(e, Error::NewerFile { version: 9, .. }));
        assert!(matches!(store.error(e), HostError::InvalidInput { .. }));

        let mut host = FakeHost::new();
        host.registry_granted = false;
        let store = Store::new(&mut host);
        let e = store.record(3).unwrap_err();
        assert!(matches!(e, Error::Storage(_)));
        assert!(matches!(store.error(e), HostError::PermissionDenied(_)));
    }

    #[test]
    fn offline_cache_keeps_recent_rows_within_budget() {
        let mut host = FakeHost::new();
        let mut store = Store::new(&mut host);
        store
            .remember(&[record(1, "PRT-00001"), record(2, "PRT-00002")])
            .unwrap();
        store.remember(&[record(2, "PRT-00002")]).unwrap();
        let ids: Vec<_> = store.cached_rows().iter().map(|r| r.id).collect();
        assert_eq!(ids, [2, 1]);
        let many: Vec<_> = (0..2000).map(|i| record(i, &format!("PRT-{i:05}"))).collect();
        store.remember(&many).unwrap();
        let rows = store.cached_rows();
        assert!(!rows.is_empty() && rows.len() < 2000);
        assert!(serde_json::to_string(&rows).unwrap().len() <= reg::CACHE_BYTES);
    }
}
