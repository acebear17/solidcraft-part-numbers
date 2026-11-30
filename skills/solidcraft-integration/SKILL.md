---
name: solidcraft-integration
description: Read before changing plugin.json, host commands, permissions or the WIT adapter.
---

# SolidCraft integration (spec §7, §11, §13)

- Manifest: `part-numbers/plugin.json`. The folder name must equal the plugin id.
  `cargo xtask ci` checks the id, version (= `[workspace.package]`), entries, cases, size
  (48 KiB budget, host limit 64 KiB), `runtime.ui` and that no `net` permission is asked.
- Host rules worth knowing (checked by `solidcraft-cli plugin check`):
  - entry names: 1–64 lowercase letters, digits and dashes, all of one kind; at most 32 entries;
  - `limits`, `permissions`, `commands`, `listeners` sit inside `runtime`;
  - `design-state.get-token` needs `design@0.1`; listeners need it too;
  - the clock returns seconds (the adapter converts to ms) and 0 without `permissions.clock`.
- Host source: `tangency-labs/solidcraft` (`crates/craft-plugin`, `crates/craft-plugin-wasm`,
  `docs/plugins.md`). The WIT copy in `crates/plugin/wit/` must match the host release in
  `min_host_version`.
- The adapter (`crates/plugin/src/lib.rs`) only translates. Logic belongs in `part-numbers-app`
  behind `host::Host`, so it can be tested with the fake host.
- Values written into designs: core properties `part_number`, `revision`, `description`; plugin
  data under `io.github.acebear17.partnumbers` (`part_numbers_core::METADATA_NAMESPACE`).
- A new host command goes into `runtime.commands` and needs a `plugin test` case.
