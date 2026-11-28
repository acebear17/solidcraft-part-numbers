---
name: registry-format
description: Read before changing any file the plugin reads or writes in the registry folder.
---

# Registry format (spec §6)

- Layout (§6.3): `config.json`, `owner.json`, `counters.json`, `records/NNNNNN-NNNNNN.json`
  (500 records per shard, by internal id), `index/<bucket>.json` (pn → id). Plugins cannot list
  folders, so every file name must be computable.
- Each file stays well under the host's 1 MiB read/write limit and carries `schema_version`.
- Format change = bump `schema_version`, update the JSON Schema in `schema/`, add a migration
  test with an old-version fixture. `cargo xtask ci` validates the fixtures.
- Everything read from the folder is hostile: bad JSON, wrong types, huge values, missing files.
  Return `HostError`, never panic. A missing file reads as `None` (`Host::read_file`).
- Writes replace a whole file (the host publishes with an overwriting rename). There is no append
  and no create-if-absent, so only the owning install writes (§6.4).
- `owner.json` (`crates/part-numbers-app/src/owner.rs`): `{schema_version: 1, install_id,
  since_ms}`. `install_id` is 32 lowercase hex characters, kept in per-user storage. Another id
  means read-only.
- Shapes, size checks and migrations: `crates/part-numbers-core/src/registry.rs` (`decode` checks
  size, JSON, `schema_version` and runs `migrate`, then each shape's `check`). A missing or newer
  `schema_version` is refused; never write over a newer file.
- I/O: `crates/part-numbers-app/src/store.rs`. Reads see committed files only, so the store
  caches every file it loads or changes for the run. Go through `Store`, not `Host::read_file`.
- Index buckets: FNV-1a of the pn mod 256, `index/00.json`..`index/ff.json`. Frozen.
- Offline cache (§6.6): per-user key `recent_rows`, newest first, within 40 KiB.
