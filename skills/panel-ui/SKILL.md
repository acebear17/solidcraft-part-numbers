---
name: panel-ui
description: Read before changing the docked panel, its toolbar, tables or live warnings.
---

# Panel UI (spec §9)

- Declared once in `crates/part-numbers-app/src/ui.rs`. After a change run
  `cargo xtask manifest --write`; CI fails if `runtime.ui` in `plugin.json` differs.
- All labels come from `crates/part-numbers-core/src/strings.rs` (English only).
- Entries fill tables with `Host::set_panel` using the bind paths from `ui.rs` (for example
  `/status/<row>/<column>`). Each row needs an `id` cell.
- Toolbar buttons call manifest entries; the entry name must be listed by `entries()` (`part-numbers-app/src/entries/`).
- Live warnings (§9.3) come from a read-only `design.changed` listener; it must not edit, write
  files or start jobs.
- Match SolidCraft's existing panels; don't over-explain in labels.
- Visible change: attach screenshots to the PR (`skills/testing/SKILL.md`).
