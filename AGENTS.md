# Part Numbers: rules for agents and contributors

Part Numbers is a SolidCraft plugin (Rust, compiled to a `craft:plugin@0.2.0` WebAssembly
component) that issues part numbers, tracks revisions and supersession, and keeps a registry in a
folder the user approves. The design is in `SPEC-plugin-part-number.md`; read the sections your
change touches, and update the spec in the same PR when a decision changes.

## Build, test, check

| Task | Command |
|---|---|
| Everything CI runs | `cargo xtask ci` |
| Build the component | `cargo xtask build` (writes `part-numbers/part-numbers.wasm`) |
| Build the zip | `cargo xtask package` (writes `dist/part-numbers.zip` and checks it with Python's `zipfile`) |
| Regenerate the manifest's `runtime.ui` | `cargo xtask manifest --write` |
| Prepare a release | `cargo xtask release X.Y.Z` (bumps, runs ci, prints the `gh` command; `skills/releasing/SKILL.md`) |
| Unit and fake-host tests | `cargo test --workspace --exclude part-numbers-plugin` |
| Real host checks | `solidcraft-cli plugin check part-numbers` and `solidcraft-cli plugin test part-numbers --require-cases` |

`rust-toolchain.toml` selects the stable toolchain and the `wasm32-unknown-unknown` target. You also need
`wasm-tools` and Python 3 (the zip check). `solidcraft-cli` is optional locally: without it `cargo xtask ci` prints a SKIP line.
Every failing check says what to do next.

## Hard rules (spec §12.3)

- No `unwrap`, `expect`, `panic!`, `todo!` or `unimplemented!` outside tests (clippy denies them).
  Treat everything read from the registry folder as hostile and return an error.
- A registry format change bumps the schema version, updates the JSON Schema in `schema/` and
  adds a migration test.
- MIT-compatible dependencies only. No GPL, LGPL or AGPL (`cargo xtask ci` scans licences).
- Nothing copied from commercial CAD/PDM products or real companies' numbering schemes. Use
  "ACME" for any example company.
- No network code. The host refuses `net`, and `cargo xtask ci` rejects network crates.
- UI strings are English and live in `crates/part-numbers-core/src/strings.rs`.
- One topic per PR. A regression test goes in the area's existing test file.
- Every manifest entry needs a case in `part-numbers/tests/`.

## Where to look before you start

| Area | Read first |
|---|---|
| Schemes, segments, code lists, check digits, decoding | `skills/numbering-schemes/SKILL.md` |
| Registry files, sharding, index, schema versions, owner.json | `skills/registry-format/SKILL.md` |
| Revision labels, release, supersede chains | `skills/revisions-supersession/SKILL.md` |
| Manifest, host commands, permissions, the WIT adapter | `skills/solidcraft-integration/SKILL.md` |
| The docked panel, toolbar and live warnings | `skills/panel-ui/SKILL.md` |
| Unit tests, the fake host, plugin test cases, screenshots | `skills/testing/SKILL.md` |
| Versions, the zip and GitHub releases | `skills/releasing/SKILL.md` |

Code layout and data flow: `docs/architecture.md`. Contribution flow: `CONTRIBUTING.md`.
