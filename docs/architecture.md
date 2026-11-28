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
| `part-numbers-core` | Pure logic, no host calls: `ids`, `strings` (all UI text, `Display` for `Error`), `error`, `record` (record model, types), `codes` (code lists), `counters`, `time` (dates from the clock), `scheme` (segments, issue, manual entry, decoding, presets), `revision`, `supersession`. The registry format comes in stage 3. | Everywhere; unit tests |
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

`part-numbers/` is the package folder (its name must match the plugin id): `plugin.json`, the
built `part-numbers.wasm` (not committed) and `tests/`. `cargo xtask package` zips `plugin.json`
and the module into `dist/part-numbers.zip`.

`runtime.ui` in `plugin.json` is generated from `crates/part-numbers-app/src/ui.rs` by
`cargo xtask manifest --write`; CI fails when they differ. `ENTRIES` in `entries.rs` must match
`runtime.entries`.

## Where each spec section lives

| Spec | Code |
|---|---|
| §2 Record model | `part-numbers-core` (stage 2) |
| §3 Numbering schemes | `part-numbers-core` (stage 2) |
| §4–5 Revisions, supersession | `part-numbers-core` (stage 2) |
| §6.3 Registry layout, §6.4 owner.json | `part-numbers-core` (stage 3); `part-numbers-app/src/owner.rs` |
| §7 Integration | `part-numbers-app/src/entries.rs`, `plugin.json` `runtime.commands` (stage 4) |
| §8 Identity and time | `part-numbers-app/src/owner.rs`, `Host::now_ms` |
| §9 User interface | `part-numbers-app/src/ui.rs`, `part-numbers-core/src/strings.rs` (stage 5) |
| §10 Import and export | stage 6 |
| §11 Manifest | `part-numbers/plugin.json`, checked by `xtask/src/main.rs` |
| §12 Repository | `AGENTS.md`, `skills/`, `xtask/`, `.github/` |
