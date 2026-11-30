//! The registry folder over [`Host`]: reads, caches and writes the files that
//! [`part_numbers_core::registry`] describes.
//!
//! The host publishes writes only when the run succeeds, and reads see committed files only, so
//! the store caches every file it loads or changes for the rest of the run. Entries load what
//! they need, change records through the core, and call the `save_*` methods; nothing is written
//! until then. A failed save may leave the caches half changed: return the error, which discards
//! the run's writes.
//!
//! A shared registry (§6.5) has one slot per writer: slot 0 at the folder root, slot `k` under
//! `slots/k/` with the same layout. Each slot's ids and numbers come from its own share, so a
//! file has one writer. Reads go over every slot; writes go to this install's slot only.

use std::cell::RefCell;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use part_numbers_core::Error;
use part_numbers_core::counters::Block;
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
    /// The slot this install writes: 0 unless it is a member of a shared registry.
    slot: u64,
    /// Every slot with its share, from `config.json`, loaded on first use.
    slots: RefCell<Option<Vec<(u64, Block)>>>,
    shards: RefCell<BTreeMap<u64, Shard>>,
    /// Index buckets by slot and bucket.
    buckets: RefCell<BTreeMap<(u64, u64), IndexBucket>>,
    /// The host error behind the last [`Error::Storage`], so [`Store::error`] can return it.
    failure: RefCell<Option<HostError>>,
}

impl<'h, H: Host> Store<'h, H> {
    pub fn new(host: &'h mut H) -> Self {
        Self {
            host: RefCell::new(host),
            config: None,
            counters: None,
            slot: 0,
            slots: RefCell::default(),
            shards: RefCell::default(),
            buckets: RefCell::default(),
            failure: RefCell::default(),
        }
    }

    /// A store that writes to `slot` of a shared registry (the slot [`crate::owner::Access`]
    /// gives this install).
    pub fn for_slot(host: &'h mut H, slot: u64) -> Self {
        let mut store = Self::new(host);
        store.slot = slot;
        store
    }

    /// The slot this store writes to.
    pub fn slot(&self) -> u64 {
        self.slot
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

    /// Writes `config.json`. An unreadable or newer file on disk is an error, not overwritten.
    /// A change that would undo sharing or move a share is refused (§6.5).
    pub fn save_config(&mut self, config: Config) -> Result<(), Error> {
        config.check()?;
        config.check_change(self.config()?)?;
        let bytes = reg::encode(CONFIG_FILE, &config)?;
        self.write(CONFIG_FILE, &bytes)?;
        self.config = Some(config);
        self.slots.replace(None);
        Ok(())
    }

    /// Every slot with its share: slot 0 holding everything when the registry is not shared.
    pub fn slots(&self) -> Result<Vec<(u64, Block)>, Error> {
        if let Some(slots) = self.slots.try_borrow().ok().and_then(|s| s.clone()) {
            return Ok(slots);
        }
        let slots = match &self.config {
            Some(config) => config.slots(),
            None => match self.read(CONFIG_FILE)? {
                Some(bytes) => reg::decode_config(&bytes)?.slots(),
                None => vec![(0, Block::WHOLE)],
            },
        };
        if let Ok(mut cached) = self.slots.try_borrow_mut() {
            *cached = Some(slots.clone());
        }
        Ok(slots)
    }

    /// The share this store issues from: the whole range when the registry is not shared.
    pub fn block(&self) -> Result<Block, Error> {
        self.slots()?
            .into_iter()
            .find(|(slot, _)| *slot == self.slot)
            .map(|(_, block)| block)
            .ok_or(Error::NotWriter)
    }

    /// The slot whose share holds record `id`, if any.
    fn slot_of(&self, id: RecordId) -> Result<Option<u64>, Error> {
        Ok(self.slots()?.into_iter().find_map(|(slot, block)| {
            let (low, high) = reg::id_range(block);
            (id >= low && id < high).then_some(slot)
        }))
    }

    /// Adds a reservation to the shared registry: no share given later starts before `part`.
    pub fn reserve(&mut self, part: u64) -> Result<(), Error> {
        let mut config = self.config()?.clone();
        let Some(shared) = config.shared.as_mut() else {
            return Ok(());
        };
        if shared.reserved >= part {
            return Ok(());
        }
        shared.reserved = part;
        self.save_config(config)
    }

    /// This slot's `counters.json`; a missing file is a new registry.
    pub fn counters(&mut self) -> Result<&mut CountersFile, Error> {
        if self.counters.is_none() {
            let path = reg::slot_path(self.slot, COUNTERS_FILE);
            let counters = match self.read(&path)? {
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
        self.block()?;
        let bytes = reg::encode(COUNTERS_FILE, self.counters()?)?;
        self.write(&reg::slot_path(self.slot, COUNTERS_FILE), &bytes)
    }

    /// Any slot's `counters.json`: this store's own as changed in this run, another's as saved.
    pub fn slot_counters(&mut self, slot: u64) -> Result<CountersFile, Error> {
        if slot == self.slot {
            return self.counters().map(|c| c.clone());
        }
        match self.read(&reg::slot_path(slot, COUNTERS_FILE))? {
            Some(bytes) => reg::decode_counters(&bytes),
            None => Ok(CountersFile::new()),
        }
    }

    /// Every shard file that can exist, over every slot, in order.
    pub fn shard_numbers(&mut self) -> Result<Vec<u64>, Error> {
        let mut out = Vec::new();
        for (slot, block) in self.slots()? {
            let range = if slot == self.slot {
                self.counters()?.shards_in(block)
            } else {
                match self.read(&reg::slot_path(slot, COUNTERS_FILE))? {
                    Some(bytes) => reg::decode_counters(&bytes)?.shards_in(block),
                    None => 0..0,
                }
            };
            out.extend(range);
        }
        Ok(out)
    }

    /// Where shard `shard` is kept: under the slot whose share holds its ids.
    fn shard_file(&self, shard: u64) -> Result<Option<String>, Error> {
        let slot = self.slot_of(shard * reg::SHARD_SIZE)?;
        Ok(slot.map(|slot| reg::slot_path(slot, &reg::shard_path(shard))))
    }

    fn with_shard<T>(&self, shard: u64, f: impl FnOnce(&mut Shard) -> T) -> Result<T, Error> {
        let mut shards = self
            .shards
            .try_borrow_mut()
            .map_err(|_| Error::Storage("the store is busy".into()))?;
        match shards.entry(shard) {
            Entry::Occupied(e) => Ok(f(e.into_mut())),
            Entry::Vacant(e) => {
                let bytes = match self.shard_file(shard)? {
                    Some(path) => self.read(&path)?,
                    None => None,
                };
                let loaded = match bytes {
                    Some(bytes) => reg::decode_shard(shard, &bytes)?,
                    None => Shard::new(shard),
                };
                Ok(f(e.insert(loaded)))
            }
        }
    }

    fn with_bucket<T>(&self, slot: u64, bucket: u64, f: impl FnOnce(&mut IndexBucket) -> T) -> Result<T, Error> {
        let mut buckets = self
            .buckets
            .try_borrow_mut()
            .map_err(|_| Error::Storage("the store is busy".into()))?;
        match buckets.entry((slot, bucket)) {
            Entry::Occupied(e) => Ok(f(e.into_mut())),
            Entry::Vacant(e) => {
                let loaded = match self.read(&reg::slot_path(slot, &reg::index_path(bucket)))? {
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
        if self.slot_of(id)?.is_none() {
            return Ok(None);
        }
        self.with_shard(reg::shard_of(id), |s| s.get(id).cloned())
    }

    /// The record with part number `pn`, through the index of every slot.
    pub fn find(&self, pn: &str) -> Result<Option<Record>, Error> {
        for (slot, _) in self.slots()? {
            if let Some(record) = self.find_in(slot, pn)? {
                return Ok(Some(record));
            }
        }
        Ok(None)
    }

    /// The record with part number `pn` through `slot`'s index. An entry pointing outside the
    /// slot's share is ignored: only the slot's own writer puts entries there.
    fn find_in(&self, slot: u64, pn: &str) -> Result<Option<Record>, Error> {
        let id = self.with_bucket(slot, reg::bucket_of(pn), |b| b.entries.get(pn).copied())?;
        match id {
            Some(id) if self.slot_of(id)? == Some(slot) => Ok(self.record(id)?.filter(|r| r.pn == pn)),
            _ => Ok(None),
        }
    }

    /// Stores new or changed records and their index entries, refusing a part number another
    /// record already has. Writes every touched shard and bucket once.
    ///
    /// Size limits (spec §6.3) come before any write: a record over [`reg::MAX_RECORD_BYTES`]
    /// is refused before the caches change, and a shard or bucket that would pass the host's
    /// file limit refuses the whole save with nothing written.
    ///
    /// In a shared registry only records in this store's share are written: a record another
    /// member issued is refused, so every file keeps one writer (§6.5).
    pub fn save_records(&mut self, records: &[Record]) -> Result<(), Error> {
        let mine = self.slot;
        self.block()?;
        for record in records {
            reg::record_path(record.id)?;
            reg::check_record_size(record)?;
            if self.slot_of(record.id)? != Some(mine) {
                return Err(Error::OtherSlot(record.pn.clone()));
            }
        }
        let slots = self.slots()?;
        let mut shards = BTreeSet::new();
        let mut buckets = BTreeSet::new();
        for record in records {
            let shard = reg::shard_of(record.id);
            let bucket = reg::bucket_of(&record.pn);
            for (slot, _) in &slots {
                let owner = self.with_bucket(*slot, bucket, |b| b.entries.get(&record.pn).copied())?;
                if let Some(owner) = owner.filter(|id| *id != record.id) {
                    // A stale entry (its record is missing or renumbered) is replaced: `find`
                    // ignores it.
                    if self.record(owner)?.is_some_and(|r| r.pn == record.pn) {
                        return Err(Error::DuplicateNumber(record.pn.clone()));
                    }
                }
            }
            let old_pn = self.with_shard(shard, |s| s.get(record.id).map(|r| r.pn.clone()))?;
            if let Some(old) = old_pn.filter(|old| *old != record.pn) {
                let old_bucket = reg::bucket_of(&old);
                self.with_bucket(mine, old_bucket, |b| {
                    if b.entries.get(&old) == Some(&record.id) {
                        b.entries.remove(&old);
                    }
                })?;
                buckets.insert(old_bucket);
            }
            self.with_bucket(mine, bucket, |b| b.entries.insert(record.pn.clone(), record.id))?;
            self.with_shard(shard, |s| s.put(record.clone()))?;
            shards.insert(shard);
            buckets.insert(bucket);
        }
        let mut files = Vec::new();
        for shard in shards {
            files.push((
                reg::slot_path(mine, &reg::shard_path(shard)),
                self.with_shard(shard, |s| reg::encode_shard(s))??,
            ));
        }
        for bucket in buckets {
            let path = reg::index_path(bucket);
            let bytes = self.with_bucket(mine, bucket, |b| reg::encode(&path, b))??;
            files.push((reg::slot_path(mine, &path), bytes));
        }
        for (path, bytes) in &files {
            self.write(path, bytes)?;
        }
        Ok(())
    }

    /// The offline cache, newest first. A missing or unreadable cache is empty.
    pub fn cached_rows(&mut self) -> Vec<CachedRow> {
        cached_rows(self.host())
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
            Error::BadFile { file, .. }
            | Error::NewerFile { file, .. }
            | Error::FileTooLarge(file)
            | Error::ShardFull(file) => HostError::invalid(file, e.to_string()),
            Error::Storage(_) => HostError::Other(e.to_string()),
            _ => HostError::invalid("request", e.to_string()),
        }
    }
}

/// The offline cache, newest first. A missing or unreadable cache is empty.
pub fn cached_rows(host: &mut impl Host) -> Vec<CachedRow> {
    match host.user_get(CACHE_KEY) {
        Ok(Some(value)) => serde_json::from_value(value).unwrap_or_default(),
        _ => Vec::new(),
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
    fn hostile_registry_files_are_errors_not_panics() {
        let deep = format!(
            "{{\"schema_version\": 1, \"x\": {}{}}}",
            "[".repeat(100_000),
            "]".repeat(100_000)
        );
        let bucket = reg::index_path(reg::bucket_of("PRT-00001"));
        let cases: Vec<(String, Vec<u8>)> = vec![
            (
                reg::shard_path(0),
                b"{\"schema_version\": 0, \"shard\": 0, \"records\": []}".to_vec(),
            ),
            (
                reg::shard_path(0),
                b"{\"schema_version\": 1, \"shard\": 0, \"records\": {}}".to_vec(),
            ),
            (reg::shard_path(0), deep.clone().into_bytes()),
            (reg::shard_path(0), vec![0xff, 0xfe, 0x00]),
            (
                bucket.clone(),
                b"{\"schema_version\": 2, \"bucket\": 0, \"entries\": {}}".to_vec(),
            ),
            (bucket.clone(), deep.into_bytes()),
            (bucket, vec![b'['; reg::MAX_FILE_BYTES + 1]),
        ];
        for (path, bytes) in cases {
            let mut host = FakeHost::new();
            host.files.insert(path.clone(), bytes);
            let mut store = Store::new(&mut host);
            let read = store.find("PRT-00001").and_then(|_| store.record(1));
            assert!(read.is_err(), "{path}");
            assert!(store.save_records(&[record(1, "PRT-00001")]).is_err(), "{path}");
            drop(store);
            assert!(host.pending.is_empty(), "{path}");
        }
    }

    #[test]
    fn config_on_disk_is_never_clobbered() {
        for bytes in [&b"{\"schema_version\": 2}"[..], b"{\"schema_version\": 0}", b"[1, 2"] {
            let mut host = FakeHost::new();
            host.files.insert(CONFIG_FILE.into(), bytes.to_vec());
            let mut store = Store::new(&mut host);
            assert!(store.config().is_err());
            assert!(store.save_config(Config::new()).is_err());
            drop(store);
            assert!(host.pending.is_empty());
        }
    }

    #[test]
    fn a_stale_index_entry_is_ignored_and_replaced() {
        let mut host = FakeHost::new();
        let pn = "PRT-00001";
        let mut stale = IndexBucket::new(reg::bucket_of(pn));
        stale.entries.insert(pn.into(), 42);
        let bytes = reg::encode(&reg::index_path(stale.bucket), &stale).unwrap();
        host.files.insert(reg::index_path(stale.bucket), bytes);
        {
            let mut store = Store::new(&mut host);
            // The entry points to a record that does not exist.
            assert_eq!(store.find(pn).unwrap(), None);
            store.save_records(&[record(1, pn)]).unwrap();
            assert_eq!(store.find(pn).unwrap().map(|r| r.id), Some(1));
        }
        commit(&mut host);
        let mut store = Store::new(&mut host);
        assert_eq!(store.find(pn).unwrap().map(|r| r.id), Some(1));
        // A live record still keeps its number.
        assert_eq!(
            store.save_records(&[record(2, pn)]),
            Err(Error::DuplicateNumber(pn.into()))
        );
    }

    #[test]
    fn renumbering_moves_the_index_entry() {
        let mut host = FakeHost::new();
        let mut store = Store::new(&mut host);
        store.save_records(&[record(1, "PRT-00001")]).unwrap();
        store.save_records(&[record(1, "PRT-00009")]).unwrap();
        assert_eq!(store.find("PRT-00001").unwrap(), None);
        assert_eq!(store.find("PRT-00009").unwrap().map(|r| r.id), Some(1));
        // The old number is free again.
        store.save_records(&[record(2, "PRT-00001")]).unwrap();
    }

    #[test]
    fn oversized_records_and_shards_write_nothing() {
        use part_numbers_core::record::{Action, MAX_TEXT, Stamp};
        let stamp = Stamp {
            at_ms: 1_764_288_000_000,
            by: "ACME designer".into(),
        };
        let long = |id: RecordId, history: usize| {
            let mut r = record(id, &format!("PRT-{id:05}"));
            r.description = Some("é".repeat(MAX_TEXT));
            for _ in 0..history {
                r.log(Action::Edited, &stamp, &"ü".repeat(MAX_TEXT));
            }
            r
        };
        let mut host = FakeHost::new();
        let mut store = Store::new(&mut host);
        assert_eq!(
            store.save_records(&[record(0, "PRT-00000"), long(1, 40)]),
            Err(Error::RecordTooLarge("PRT-00001".into()))
        );
        // Each record fits alone; the shard does not.
        let worst: Vec<_> = (0..reg::SHARD_SIZE).map(|id| long(id, 5)).collect();
        let e = store.save_records(&worst).unwrap_err();
        assert_eq!(e, Error::ShardFull(reg::shard_path(0)));
        assert!(matches!(store.error(e), HostError::InvalidInput { .. }));
        drop(store);
        assert!(host.pending.is_empty());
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
