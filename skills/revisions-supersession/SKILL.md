---
name: revisions-supersession
description: Read before changing revision labels, release, or supersede/void links.
---

# Revisions and supersession (spec §4, §5)

- Revisions are stored separately from the number, never inside it.
- Labels: drafts `01`, `02`; Release turns the latest draft into `A`; edits after that are
  `B.01`, `B.02`, and releasing gives `B`. Letters go A..Y, then AA, AB. Skipped letters default
  to I, O, Q, S, X, Z and are editable. Revisions can be off per type (Purchased: off).
- Release is a label change only: no approvals or sign-off.
- Supersession: Active → Superseded → Obsolete, plus Void. `supersedes` and `superseded_by` are
  both stored and always kept in sync. 1→1, 1→many and many→1 are allowed.
- Chains resolve to the latest active replacement. A link that would make a loop is refused when
  it is created.
- Code: `crates/part-numbers-core/src/revision.rs` (labels, edit, release, the
  revision-or-new-number suggestion) and `supersession.rs` (`supersede`, `resolve`,
  `make_obsolete`, `void`, `check_links`). Records are read through the `Lookup` trait.
- Chain resolution must terminate on corrupt input (loops already on disk): `resolve` tracks the
  path and stops after `MAX_CHAIN` (1000) steps with an error.
- Void is refused while a record has links; use Obsolete.
