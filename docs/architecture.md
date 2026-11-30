# Architecture

```
SolidCraft ──WIT (craft:plugin@0.2.0)──▶ crates/plugin            thin adapter, wasm32 only
                                            │ implements host::Host over the WIT imports
                                            ▼
                                         crates/part-numbers-app   entries, owner check, panel
                                            │ pure calls
                                            ▼
                                         crates/part-numbers-core  schemes, revisions, registry
```

| Crate | What lives there | Runs where |
|---|---|---|
| `part-numbers-core` | Pure logic, no host calls: `ids`, `strings` (all UI text, `Display` for `Error`), `error`, `record` (record model, types), `codes` (code lists), `counters`, `time` (dates from the clock), `scheme` (segments, issue, manual entry, decoding, presets), `revision`, `supersession`, `registry` (file shapes, size limits, migrations; schemas in `schema/`, fixtures in `tests/fixtures/`). | Everywhere; unit tests |
| `part-numbers-app` | `host::Host` trait, `entries::execute`, `owner` (who may write), `ui` (panel declarations). `fake` (feature `fake-host`) is an in-memory `Host` for tests. | Native tests and inside the plugin |
| `plugin` (`part-numbers-plugin`) | `wit-bindgen` bindings for `crates/plugin/wit/` and the `Host` implementation over them. Built as a cdylib, then wrapped by `wasm-tools component new`. | wasm32 only |
| `xtask` | `ci`, `build`, `package`, `manifest`, `release`. | Native |

## Data flow of an entry call

1. SolidCraft calls `entry.execute(name, params-json)`.
2. `crates/plugin` parses the JSON and calls `part_numbers_app::execute(&mut Wit, name, &params)`.
3. The entry reads and writes through `Host`: the `registry` folder grant (`read_file` /
   `write_file`), per-user storage (`user_get` / `user_set`), the clock, host commands and the
   panel data (`set_panel`).
4. The reply is JSON. Errors are `HostError`, mapped back to the WIT `plugin-error`.

The same entry code runs against `fake::FakeHost` in `crates/part-numbers-app/tests/`, and
against the real host in `solidcraft-cli plugin test` (cases in `part-numbers/tests/`).

## Package

`part-numbers/` is the package folder, named after the plugin id: `plugin.json`, the
built `part-numbers.wasm` (not committed), the ribbon icons in `icons/` and `tests/`.
`cargo xtask package` zips `plugin.json` and the module at the top of the archive (no wrapping
folder) and the icons under `icons/` (`xtask/src/icons.rs`), into `dist/part-numbers.zip` (stored entries, a
fixed timestamp so builds repeat; `xtask/src/zip.rs`). It then reads the zip back with Python's
`zipfile` and checks the entry names, CRCs and the manifest's id, module and version against the
host's install rules. `cargo xtask release` (`xtask/src/release.rs`) bumps the version and runs
ci; see `skills/releasing/SKILL.md`.

`runtime.ui` in `plugin.json` is generated from `crates/part-numbers-app/src/ui.rs` by
`cargo xtask manifest --write`; CI fails when they differ. `entries()` in `entries/mod.rs` (one
module per area, each with its own `ENTRIES`) must match `runtime.entries`.

Registry files are read and written through `part-numbers-app/src/store.rs`, which caches
everything it loads or changes for the rest of the run (the host publishes writes only when the
run succeeds). Their shapes, size limits and migrations are in `part-numbers-core/src/registry.rs`.

## Where each spec section lives

| Spec | Code |
|---|---|
| §2 Record model | `part-numbers-core` (stage 2) |
| §3 Numbering schemes | `part-numbers-core` (stage 2) |
| §4–5 Revisions, supersession | `part-numbers-core` (stage 2) |
| §6.3 Registry layout, §6.4 owner.json | `part-numbers-core/src/registry.rs`; `part-numbers-app/src/store.rs`, `owner.rs` |
| §7 Integration | `part-numbers-app/src/entries/` (`records.rs`, `design.rs`), `plugin.json` `runtime.commands` (stage 4) |
| §8 Identity and time | `part-numbers-app/src/owner.rs`, `Host::now_ms` |
| §9 User interface | `part-numbers-app/src/ui.rs`, `entries/panel.rs`, `entries/settings.rs`, `entries/check.rs` with `part-numbers-core/src/check.rs`, `part-numbers-core/src/strings.rs` (stage 5) |
| §10 Import and export | `part-numbers-app/src/entries/csv.rs` (stage 6) |
| §11 Manifest | `part-numbers/plugin.json`, checked by `xtask/src/main.rs` |
| §12 Repository | `AGENTS.md`, `skills/`, `xtask/`, `.github/` |
