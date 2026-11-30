---
name: numbering-schemes
description: Read before changing how numbers are built, validated, decoded or counted.
---

# Numbering schemes (spec §3)

- Code: `crates/part-numbers-core/src/`: `scheme.rs` (segments, `Scheme::issue`, `preview`,
  `parse_manual`, `explain`, `SchemeBook` and the presets), `codes.rs` (code lists, retire rule),
  `counters.rs` (counters only go up), `time.rs` (year and dates from the clock). Pure functions
  only; no `Host` calls, so everything is unit-tested in the same crate.
- Limits are constants at the top of `scheme.rs` and `codes.rs` and are listed in spec §3.9a;
  change both together.
- A scheme is an ordered list of segments: fixed text, code list, running number, record field,
  free entry, check digit (§3.2). The default is "Simple", `{TYPE}-{SEQ:5}` with one counter
  shared by all types (§3.1).
- Numbers are never reused or changed after issue (§2.3, §3.7). Schemes are versioned; a used code
  can be retired, never deleted or reassigned.
- Every scheme must guarantee uniqueness; the registry rejects duplicates regardless (§3.2).
- Manual numbers go through the same validation as generated ones (§3.8).
- Presets: "Simple" and one made-up "Meaningful" scheme. Never copy a real company's encoding;
  use ACME for examples (§3.10).
- Free-entry regular expressions come from users: bound their size and treat them as hostile.

Tests: parsing, formatting, decoding and counter scope each get table tests; a bug fix adds a row
to the existing table.
