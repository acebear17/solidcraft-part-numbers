# SPEC — Part Numbers (SolidCraft plugin)

Status: agreed design, 27 Nov 2026. Decision numbers (Q1–Q59) refer to the design interview.

---

## 1. Summary

| Item | Value |
|---|---|
| Name | **Part Numbers** |
| Tagline | Part numbering and supersession for individuals and small shops |
| Workshop category | Productivity |
| Plugin id | `part-numbers` |
| Repository | `acebear17/solidcraft-part-numbers` (one repo per plugin) |
| Licence | MIT |
| Language | Rust → WebAssembly component (`craft:plugin@0.2.0`) |
| Platforms | SolidCraft desktop only (plugins do not run in the web build) |
| UI language | English only |
| Price | Free |

### Scope
- Issue, decode and validate part numbers using user-defined schemes.
- Track revisions (drafts → released letters).
- Track supersession / replacement between numbers.
- Keep a shop-wide registry in a user-approved folder.
- Write numbers into SolidCraft's own design properties and drawing title blocks.

### Non-goals (left to a future PDM, in core or elsewhere)
- File vault, check-in/check-out, locking of design files.
- Multi-user server, accounts, logins, permissions.
- Approval workflows, lifecycle states beyond the labels below.
- Version history of design files, where-used across a vault.
- Any network access.

The plugin never uses "PDM" in its name or listing. It does not promote itself on SolidCraft's PDM issues.

---

## 2. Record model

### 2.1 Record types (Q3, Q21, Q22)
Defaults, all enabled. Users can rename, disable or add custom types.

| Type | Default prefix | Has CAD file | Revisions by default (Q58) |
|---|---|---|---|
| Part | `PRT` | yes | on |
| Assembly | `ASM` | yes | on |
| Drawing | `DWG` | yes | on |
| Purchased | `PUR` | no | **off** (supplier change = supersede) |
| Document | `DOC` | no | on |

- A drawing of a part or assembly carries **the same number** as what it documents. Only standalone drawings (layouts etc.) get their own `DWG-` number.
- Purchased and Document records can exist without a CAD file.

### 2.2 Record fields

| Field | Notes |
|---|---|
| `id` | Hidden internal running ID. Used for file sharding and links (Q55). Never shown as the part number. |
| `pn` | Visible part number (the formatted label). Unique in the registry. |
| `type` | One of the record types. |
| `scheme` | Scheme name + scheme version used to issue it. |
| `segments` | The chosen code values / sequence used to build `pn` (enables decoding). |
| `description` | **Optional** (Q27). |
| `project` | Optional. |
| `revision` | Current revision label (see §4). |
| `status` | Active / Superseded / Obsolete / Void. |
| `manufacturer`, `mpn`, `supplier` | Optional; Purchased only (Q35). |
| `file_ref` | Optional plain path inside the registry folder; Document only, reference only, not managed (Q57). |
| `supersession` | See §5. |
| `history` | Append-only list of changes: action, date, display name, note. |

### 2.3 Number lifecycle (Q7)
- Numbers are **never reused**.
- A number issued by mistake is set to **Void** with a reason and stays in the registry.
- Void is refused while the record has supersede links; such a record is made Obsolete instead.

---

## 3. Numbering schemes

### 3.1 Default (Q4, Q23, Q24)
- One scheme, "Simple": `{TYPE}-{SEQ:5}` → `PRT-00042`.
- One running counter shared by all types, so `PRT-00042` and `ASM-00042` can never both exist.
- Digit count is configurable.

### 3.2 Segment model (Q45)
A scheme is an ordered list of segments:

| Segment | Example | Notes |
|---|---|---|
| Fixed text | `-` | Separators, constant prefixes |
| Code list | `MS` = Electrical | User picks from a table with descriptions |
| Running number | `{SEQ:6}` → `000123` | Fixed length |
| Record field | type prefix, project, year | Year needs the clock (§8) |
| Free entry | "exactly 3 letters" | Validated by a rule (§3.4) |
| Check digit | mod 10 (Luhn) / mod 11 | Optional, off by default (Q50) |

Every scheme must contain a running number or enough constraints to guarantee uniqueness; the registry rejects duplicates in all cases.

### 3.3 Code lists (Q46)
- Nestable to any depth: a child list depends on the code picked in its parent (`321` = Alternator exists only under `MS`).
- Each code has: value, description, optional notes, status (active / retired).

### 3.4 Free-entry rules (Q49)
- Simple builder: length (exact / min–max), letters / digits / both, upper-case only.
- **Advanced**: a regular expression.

### 3.5 Counter scope (Q47)
Per scheme, one of:
- **Shared** (default): one counter across everything that scheme issues.
- **Per code combination**: counts separately inside the codes that precede it (`MS321-000001` and `MS322-000001` can coexist).

### 3.6 Multiple schemes (Q48)
- Several named schemes per registry.
- Each record type has a default scheme; the user may pick another when assigning.

### 3.7 Scheme changes (Q51)
- Schemes are versioned; new numbers follow the latest version.
- Issued numbers never change.
- A code already used can be **retired** (hidden from pickers) but never deleted or reassigned.

### 3.8 Manual entry (Q52)
A user may type a number (e.g. customer-assigned). It is validated against the chosen scheme and checked for uniqueness before it is accepted.

### 3.9 Decoding (Q53)
The panel explains any number, e.g. `MS321-000123` → "Electrical › Alternator · #123".

### 3.9a Limits (core, stage 2)
Bounds the core enforces so a hand-edited or hostile `config.json` can't stall the plugin:
- Part number at most 64 characters, at most 16 segments.
- Scheme names 1–40 characters, no `/`, no spaces at the ends. At most 256 scheme versions and 256 code lists.
- Fixed text 1–16 visible characters, no spaces.
- Code values and type prefixes `[A-Z0-9]{1,8}`. Code lists nest at most 8 deep and hold at most 5000 codes; code descriptions and notes at most 200 characters.
- Free entry at most 32 characters; a regular expression at most 256 characters, compiled with `regex-lite` (matching time stays linear in the input).
- At most 64 record types, each named with 1–40 characters. Reasons, notes and descriptions at most 1000 characters.

### 3.10 Shipped presets (Q54)
- "Simple" (the default).
- One **made-up** "Meaningful" example scheme with nested code lists. No real company's encoding is copied.

---

## 4. Revisions (Q5, Q25, Q39, Q58)

| Rule | Default |
|---|---|
| Draft labels | `01`, `02`, … before the first release |
| Release | **Release** turns the latest draft into `A` |
| After release | Editing starts `B.01`, `B.02`; releasing gives `B` |
| Letter sequence | A, B, C … Y, then AA, AB … |
| Skipped letters | I, O, Q, S, X, Z (editable list) |
| Per type | Revisions can be switched off per type; Purchased is off by default |

- The revision is stored **separately** from the part number, never inside it.
- Release is a label change only: no approvals, no sign-off states.

### 4.1 Revision vs new number (Q8)
When a change is made, the plugin asks: *"Can the new version replace the old one everywhere it's used?"*
- Yes → suggest a new revision.
- No → suggest a new number + supersede link (§5).
The user always confirms.

---

## 5. Supersession (Q38)

| Element | Specification |
|---|---|
| Status | Active → Superseded → Obsolete (plus Void, §2.3). A part can go straight to Obsolete with no replacement. |
| Links | `supersedes` and `superseded_by`, both stored, always kept in sync |
| Interchangeability | Two-way / **one-way (default)** / none |
| Cardinality | 1→1, 1→many (part replaced by a kit), many→1 (parts merged) |
| Metadata | Reason, date, display name, optional "use old stock first" flag |
| Chains | A → B → C resolves to the latest active replacement |
| Loops | Blocked when the link is created. A walk over links already on disk stops with an error on a loop or after 1000 steps |
| Warnings | Superseded parts used in the open design are flagged with **Use B instead** |

---

## 6. Registry storage

### 6.1 Location (Q6, Q15, Q26)
- **One registry per shop**, with a `project` field on records.
- Lives in **one folder approved at install** (manifest grant `registry`, read + write).
- Local folder, mapped drive letter or mount point. Raw UNC paths (`\\server\share`) are not supported; docs tell users to map the share.
- One folder slot at launch. A freelancer with several clients switches by changing the folder in the install/update review.

### 6.2 Source of truth (Q33)
- The registry folder is the **only** source of truth. Design files carry a copy of the number.
- **Check this design against the registry** flags any mismatch (unknown number, wrong revision, superseded/void part).

### 6.3 Layout (Q37, Q55)
All filenames are computable, because plugins cannot list folders.

```
<registry>/
  config.json            shop settings, schemes, code lists, type table
  owner.json             install ID that owns the registry (§6.4)
  counters.json          running-number state per scheme / code combination
  records/
    000000-000499.json   records sharded by internal id, 500 per file
    000500-000999.json
  index/
    <bucket>.json        visible pn → internal id, bucketed by hash of pn
  slots/<k>/             shared mode only (§6.5): member k's own counters.json,
    counters.json        records/ and index/, in the same layout as the root
    records/…
    index/…
```

- Index buckets: 256 files, `index/00.json` to `index/ff.json`; the bucket is the 64-bit FNV-1a hash of the part number's UTF-8 bytes, modulo 256. Changing the hash is a format change.
- Internal ids start at 0, are never reused and stop below 1,000,000 (six-digit shard names). `counters.json` holds `next_id`.
- The root files are slot 0, the owner's. A shared registry (§6.5) adds one folder per member under `slots/`; the root files keep the same names and contents, so a registry that is never shared looks exactly as before.

- Every file stays well under the 1 MiB plugin read/write limit.
- Size limits: one record is at most 64 KiB as JSON (a very long history is refused with a clear error). A full shard of typical records is about half the limit; a change that would take a shard or index bucket past 1 MiB is refused as a whole and nothing is written.
- Fixtures in `tests/fixtures/` (small, corrupted, old schema version) and a generated 2,000-record registry are checked against `schema/` by `cargo xtask ci`. Setting up a registry also writes the default `config.json` when it has none.
- Format documented as a published **JSON Schema** in the repo (Q43), with a schema version field in every file.

### 6.4 Single-workstation mode (Q30, Q36) — launch mode
SolidCraft plugins currently have no append, no create-if-absent, and writes are published by an overwriting rename, so concurrent writers could lose data. At launch:
- On first setup the plugin creates a random **install ID** (kept in per-user plugin storage) and writes it to `owner.json`.
- Any other install sees a different ID and opens the registry **read-only**.
- **Take over registry** (with a warning) handles a replaced or reinstalled PC. A member that takes over retires its own share and writes slot 0 from then on.
- The owner can also let other installs write, each to its own files (§6.5). Every other install stays read-only.

### 6.5 Shared registry (multi-user) — owner-written slots
Several installs write one registry folder without new host file operations, because no file ever has two writers.
- **Share registry** (owner only): sets the owner's share, a whole percent of every range. It is refused when the registry already uses record ids or running numbers past that share. `config.json` moves to `schema_version` 2 and gains a `shared` section; nothing else changes.
- **Show install ID** (any install) logs `This computer's install ID: <id>`. The owner enters it in **Add member** with a name and a share. Each member gets the next slot (1, 2, …) and the next free share, in thousandths of every running-number range and of the record ids. Shard names stay aligned, because a thousandth of the ids (1,000) is two whole shards.
- Only the owner writes `config.json` and the root files. Member k writes only `slots/k/`: its own `counters.json`, `records/` and `index/`. Reads (search, lookups, duplicate checks, the panel) go over every slot.
- Shares are **append-only**: once given, a share never moves, shrinks or goes to anyone else. **Retire member** (owner only) stops a member writing for good; its share and its slot are never reused, and its records stay readable. From the menu it takes the slot and a confirmation; in the panel the owner picks the member's row in the **Members** table and presses **Retire member** twice: the first press only marks the row *Press Retire member again*, and picking another row starts over. The plugin refuses to save a `shared` section that breaks this.
- The **Members** table (Settings tab, §9.1) lists the owner first, then every member: name, slot, share, how much of the share its counters have used, and active or retired. It stays empty until the registry is shared. An active member past 80% of its share gets a warning in the status table (*Sam has used 85% of their share.*).
- An install is a member only while `config.json` lists it as active. An install whose copy of the folder is behind sees itself as not a member and stays read-only; a retired member that has not yet seen the retirement can still write only its own slot and its own share, so no number repeats.
- Records belong to the slot that issued them. Revise, release, obsolete, void, edit and supersede are refused on another slot's records (*was issued by another member of the shared registry*).
- Numbers that did not come from the counter: a member cannot type or import numbers. The owner may, but not inside a member's share; a number past every share is kept for the owner and later shares start after it. Shared registries issue only schemes with a running number. Shop settings and CSV import stay owner-only.

### 6.6 Registry unreachable (Q10, Q20)
- No offline number blocks: numbers are issued only while the folder is reachable. A shared registry's member shares (§6.5) are not offline blocks; a member issues from its share only with the folder connected.
- The panel shows the last cached copy, read-only, with an **Offline** badge. Assign / Revise / Supersede / Void are disabled until the folder is back.
- The cache holds the most recently used records only (id, number, type, revision, status and the first 80 characters of the description), newest first, within 40 KiB of per-user storage; the rest is left for settings. With nothing cached the panel shows **Registry unreachable**. Search runs over the cached rows only.
- An empty registry folder on a computer that has cached rows is treated the same way: it is most likely a network drive mounted on an empty folder that is not connected. **Set up registry** there needs **Start a new registry** ticked, so a new registry is not started next to the real one by mistake; starting one clears the cached rows. The same applies after pointing the grant at a new, empty folder (§6.1): the panel shows the previous registry's rows as Offline until a new registry is set up there.
- When the folder itself is missing, the host fails the run before the plugin starts, so the plugin cannot show the cached copy; SolidCraft reports the missing folder instead.

---

## 7. Integration with SolidCraft

### 7.1 Where values are written (Q13)
- Core design properties: `part_number`, `revision`, `description` (design and component metadata).
- Plugin-only data under the reverse-DNS key `io.github.acebear17.partnumbers`: internal record id and scheme (name and version). A registry id waits for shared-folder mode (§6.5): with one registry per install there is nothing to tell apart yet.
- A future PDM therefore inherits the number, revision and description directly.

### 7.2 Assigning to a design (Q12, Q18)
- **Assign number** writes the properties, then offers **Save As** with a file-name template, default `{pn}_{rev}_{description}` (configurable; off by default).
- The open design is never renamed (SolidCraft refuses moving the open design).
- **Likely duplicates**: before issuing, the description is compared with every active record of the same type, ignoring case, spacing, punctuation and word order. Word sets that are equal, or where one holds the other plus at most one word, ask "PRT-00003 ACME mounting bracket looks similar; tick Assign anyway". Ticking **Assign anyway** (`confirm`) assigns as usual; void, superseded and obsolete records never match.

### 7.3 Assemblies (Q56)
**Assign numbers to all unnumbered parts** lists every unnumbered component in the open assembly, lets the user pick a scheme and codes per row or per selection, and writes the numbers into the components.
Likely duplicates (§7.2) are listed in one refusal for the whole assembly, up to five components and a count of the rest; **Assign anyway** numbers them all.

### 7.4 Drawings (Q40)
**Release** fills the drawing title block cells (part number, revision, description) via `drawing.sheet.set` `title_block_overrides`, and adds a revision row (date, display name, change note) via `drawing.revision.add`.

---

## 8. Identity and time (Q11, Q31, Q32)
- Plugins cannot read the OS username or machine name. On first run the plugin asks for a **display name**, stored in per-user plugin storage and editable in the panel.
- The plugin **requires** the `clock` permission; without it every date would read 1970.

---

## 9. User interface (Q16)

### 9.1 Docked panel "Records"
The panel is titled **Records**; the host already puts the plugin name in front of it. Tabs:
- **Registry**: a search box over four sub-tabs: **Results**; **Filter**, with pick lists for type, status and project; **Record** (a **Number** field with the selected number, then details and decode view); **History** (history and supersede chain). The `ui@0.1` form choice field has a fixed list in the manifest, and a panel event cannot open a dialog, so the filters are one-column tables built from the registry: "Any", every type in `config.json`, every status, and every project the records use (at most 100 each). Picking a row filters by it and ticks it; picking it again, or "Any", clears that filter. The active filters are also listed in the status table above the tabs. Offline, the type list comes from the cached rows and the project list only offers "Any". The sub-tabs keep each page short, because the host draws the panel without a scroll bar of its own. The host gives plugins no clipboard call, so the Number field is there to select and copy the number by hand. It is editable because the host draws a read-only field disabled, and a disabled field cannot be selected; typing in it saves nothing, and the number comes back when the field loses focus.
- **This design**: two sub-tabs. **Design**: number, revision and status of the open design, and its warnings. **Components**: each component's name, number and revision with the check result, problems first. It checks at most 100 components and lists at most 20 rows; a last row says how many more there are. Offline it lists the numbers without checking them.
- **Settings**: the **Set up registry** button (it is used once, so it is not kept above the tabs) and **Check registry** (§9.2), the **Last check** table with that check's report, the display name, then four sub-tabs: **Types** (types and prefixes, scheme and pattern), **Codes** (code lists), **Other** (skip letters, file-name template) and **Members** (the shared-registry table of §6.5, with a **Retire member** button for the picked row). The tables are read-only; the settings entries (§9.4) and Retire member change them.

The `ui@0.1` panel has no tree widget, so nested code lists and supersede chains are shown as indented tables.

### 9.2 Ribbon commands
`runtime.ribbon_groups` declares three groups, each with a label, an icon and its entries in order:
- **Part**: Assign number · Assign numbers to all components · Edit record · Revise · Release · Supersede · Mark obsolete · Void.
- **Setup**: Refresh panel · Set up registry · Take over registry · Registry settings · Edit types · Edit scheme · Edit code list · Share registry · Add member · Retire member · Show install ID · Check registry.
- **CSV**: Import CSV · Export registry CSV · Export BOM.

The panel's own entries (search, show record, set display name, check design, fix from registry, pick member) are in no group, but have icons too.

The labels are one short word each because SolidCraft 0.51.2 draws a group button's label on one line beside its drop-down arrow, in the button width less 16 px, and a button is at most 76 px wide; a longer label such as "Part number" or "Import / export" is cut to "Part num…". Each label stays under 38 px at the ribbon's 12 px font.

Decisions (ribbon icons):
- **Where the groups appear.** SolidCraft 0.51.2 shows each group as a button with a drop-down in the **Plugins** group of the **Model** tab; there is no separate Plugins tab. A plugin cannot add or name a tab: a ribbon slot only places entries on an existing tab, and a slot naming any other tab is ignored. Declared groups always show in Model › Plugins, and their entries get no buttons of their own there.
- **Manage tab.** CAD and PDM tools keep part numbers and release on a management tab, so six entries also carry a ribbon slot `{"kind": "ribbon", "name": "Manage", "label": …}`: **Records** (Refresh panel, which also opens the panel), **Assign** (Assign number), **Revise**, **Release**, **Check** (Check design) and **BOM** (Export BOM). The host draws them as one group on the **Manage** tab, named "Part Numbers" after the plugin, with the host's fixed plugins icon and each entry as a flat button with its own icon; clicking the group's name lists the same six. The slots leave `model_group` unset, so the three groups stay in Model › Plugins as well, with every command.
- **Icons.** One SVG per group and per entry, in `part-numbers/icons/` (32 files). A group's icon is its `icon` field; an entry's is `"x-solidcraft-icon": "icons/<name>.svg"` at the top of its `input_schema`. The group button shows the group icon; the drop-down rows, menus and dialogs show the entry icons. Missing or refused icons only give a warning, and the host draws its generic icon instead.
- **Style.** The icons follow SolidCraft's own icon rules (`crates/look/icons/design`): 64 × 64 viewBox, the app's palette (ink `#34465b`, active blue `#236ead`), 2.55 outlines and 4.25 active strokes, and a round badge at the lower right for the action (plus, minus, check, cross, pencil, cycle, arrow, save). They pass SolidCraft's `tools/lint_icons.py` and `plugin check` reports no icon warnings.
- **Checks.** `cargo xtask manifest` fails when plugin.json names an icon the folder lacks, the folder has an icon plugin.json does not name, a path is not `icons/<lower_snake_case>.svg`, or the host's limits are passed (at most 64 images, each at most 64 KiB).

**No result windows.** SolidCraft shows a read entry's result as raw JSON in a window after the run, which means nothing to an engineer. So Refresh panel, Check design and Check registry are declared as `edit` entries although they change nothing: an edit entry gets no result window, an edit that changes nothing adds no undo step and no unsaved mark, and the status bar shows the last warning logged. SolidCraft runs an edit entry once as a dry-run preview while its dialog is open; these three ask `plugin.preview` and do nothing in a preview. Their results go to the panel and the Messages log instead.

**Check registry** (`check-registry`, Settings tab) reads `config.json`, every slot's counters and shards, then the index buckets the slot's records belong in, and writes nothing, so owner, member and read-only installs can all run it. It lists, one line each (the first 100; past that a last line says "Showing the first 100 of N problems; fix these and check again for the rest."), files that do not parse or fail the schema, numbers used by more than one record, records outside their slot's share, counters behind the highest number issued (one line per record, even when two of its counters are behind), replacement links to a missing record or that loop, index entries with no record and records missing from the index. Index entries with no record are found only in buckets that hold at least one live number; buckets no record belongs in are not read. A clean registry reports "Registry looks fine." The full report goes to SolidCraft's Messages log (Help > Messages); with problems, a last line such as "3 problems in the registry; see Last check on the Settings tab." follows it, so the status bar shows that summary after the run. The **Last check** table on the Settings tab has six rows: up to six report lines, or the first five and "N more lines; Help > Messages lists the full report." The check also opens the panel. The check changes only that table, and the next panel update (any write entry or Refresh panel) empties it. SolidCraft gives a plugin no way to remove panel cells, so each check writes all six rows, blank past its own lines; a second check therefore never leaves a line from the first, and the few fixed rows keep the settings below the table in view. The check stays within the entry's 256 host calls (it plans for 220), so records come first and the index gets the calls left. A single-computer registry of about 300 records is checked in full; with members, every slot's files share the same calls. Past that, while every shard file still fits the call budget (about 190 of them on a single computer), the report starts with "Index only partly checked; N index files not read." and records in unread buckets are not called missing. Past that, it stops, reports "Registry too large to check at once; some files were not read." first and checks neither links to missing records nor the index. Either way it lists only what the files read prove and never reports the registry as fine. Without a set-up registry it returns "set up the registry first".

### 9.3 Live warnings
The tab flags a missing number, a superseded or obsolete part in use, and a number that is not in the registry. The plugin declares no listener: a listener cannot update the panel, and the `ui@0.1` tabs widget has no on-open event, so every panel update checks the open design and its components again (`document.inspect`, `component.list`, `component.metadata`, all read-only). The **Check design** button runs the same check on demand, opens the panel and logs each warning, then a summary such as "2 problems with this design; see the This design tab." (or "This design matches the registry."), which the status bar shows. Registry lookups need the registry folder; without it the tab shows only what the design itself holds.

The **Fix from registry** button next to it (`fix-from-registry`, an edit entry) writes the registry's number, revision, description and record link into the design and each checked component wherever they differ, as one undoable edit. A superseded or obsolete number is replaced by the active end of its supersede chain, with that record's values; a number whose chain has no active end (a void part, for one), more than one, or is not in the registry is left as it is and named as not fixed. It writes nothing to the registry, reads the same components as the tab (the first 100), then checks again, so the tab shows the result and a short summary such as "Fixed 3 parts. PRT-00007 is void and has no replacement." It needs an install that may write to the registry: a read-only, offline or not-set-up install is refused.

### 9.4 Settings scope (Q41)
- Shop settings (schemes, codes, types, prefixes, skip letters, digit count) live in `config.json`, so everyone using the registry shares them.
- Personal settings (display name, install ID) live in per-user plugin storage.

---

## 10. Import and export (Q34)
- **Import CSV**: existing numbers from a spreadsheet or another tool. Each row is validated; the counter is set above the highest running number found.
- **Export CSV**: the registry; the open assembly's BOM with a **Superseded by** column.

Decisions (Stage 6):
- **Fixed file names in the registry folder.** The plugin may only use the registry folder grant, and the host has no save dialog for plugin writes, so: `import-csv` reads `import.csv`; `export-csv` writes `exports/registry.csv`; `export-bom` writes `exports/bom.csv`. All three are `job: true` entries with the `edit` effect, and only the owning install may run them (§6.4), exports included, since they write to the folder. Anyone else gets "set up the registry first" or the read-only error.
- **Format.** RFC 4180, UTF-8 without a byte order mark (one on input is skipped), CRLF. Exported cells that a spreadsheet would run as a formula get a leading `'`, which import removes again.
- **Size.** Each file is at most 1 MiB (the host's file limit). A longer export continues in `registry-2.csv`, `registry-3.csv`, … (at most 1000 files), each with the header row. Continuation files left by a longer earlier export are rewritten with the header only. An import file over 1 MiB is refused.
- **Registry columns**, in order: `part_number, type, scheme, scheme_version, description, project, revision, status, manufacturer, mpn, supplier, file_ref, superseded_by, supersedes`. The link columns hold part numbers joined with `; `.
- **Import** needs `part_number` and `type` (type key or name, any case); every other column is optional. A blank `scheme` uses the type's scheme, and a blank `scheme_version` uses the latest version. Each number is checked as a typed number (§3.8). A blank revision starts at the first draft for types with revisions; a revision on a type without them is refused. `status` may be blank, `active`, `obsolete` or `void`. `superseded` is refused, and the link columns are ignored, because links are made with Supersede. A `project` cell must match the project segment in the number. Numbers already in the registry, and numbers repeated within the file, are refused.
- **All or nothing.** Every row is checked before anything is written. If any row fails, nothing is written and the reply lists the failing rows (row number as the spreadsheet shows it, header = 1; at most 50 listed, plus `error_count`). Otherwise each record gets an internal id and an `Issued` history entry ("Imported from CSV"), and each counter moves up to the highest running number imported. A counter is never lowered.
- **BOM** rows come from `assembly.bom`: `Item, Part number, Description, Revision, Quantity, Superseded by`. The quantity is the measured quantity ("1200 mm" for cut lengths) or the count, and is blank when the host marks it unknown. **Superseded by** is blank for an Active or unregistered number. Otherwise it lists the latest active replacements (§5), or reads "Obsolete" / "Void" when there are none.
- **Cancel** is checked between shards or every 100 rows. A cancelled import before its save writes nothing. Files already written by a cancelled export stay.

---

## 11. Manifest outline

| Field | Value |
|---|---|
| `id` | `part-numbers` |
| `capabilities` | `commands@0.2`, `ui@0.1`, `user-storage@0.1`, `dialog@0.1`, `forms@0.1`, `design@0.1` (needed for `design-state.get-token`, used in the install ID) |
| `optional_capabilities` | `host@0.1` (only used to detect future file operations, §6.5) |
| `permissions.files` | `registry`: read + write |
| `permissions.clock` | required |
| `permissions.command_groups` | `file` (Save As) |
| `runtime.commands` | `plugin.preview`, `document.inspect`, `component.list`, `component.metadata`, `document.metadata.set`, `component.metadata.set`, `assembly.bom`, `drawing.sheet.set`, `drawing.revision.add`, `file.save_as` |
| Long operations | Import, export and bulk assign declared as `job: true` |
| `updates` | `{"github": "acebear17/solidcraft-part-numbers"}` |
| `min_host_version` | `0.51.2`, the release the WIT in `crates/plugin/wit/` was copied from and the plugin is tested against (Q59). |
| `runtime.ribbon_groups` | Three groups, each `{label, icon, entries}` (§9.2) |
| Icons | `part-numbers/icons/*.svg`, named by a group's `icon` or an entry's `x-solidcraft-icon` (§9.2) |
| Package folder | `part-numbers/` in the repo, named after the plugin id. The release zip holds `plugin.json` and `part-numbers.wasm` at its top level, with no wrapping folder, and the SVGs under `icons/` (the host also accepts one top-level folder of any name); SolidCraft installs it into `plugins/<id>/`, taking the id from the manifest. |
| Entry names | Lowercase with dashes (`set-up`, not `set_up`); the host refuses underscores and allows at most 32 entries, all of one kind. |

Release assets: tag `vX.Y.Z`, asset `part-numbers.zip` or `part-numbers-X.Y.Z.zip`, stable release.

---

## 12. Repository: fully agent-ready

The repo must let anyone contribute with their own coding agent (Claude Code, Codex, Copilot or similar) as easily as by hand. An agent that opens the repo cold must be able to find the rules, build, test and prepare a correct PR without asking anyone.

### 12.1 Instructions for agents
| File | Purpose |
|---|---|
| `AGENTS.md` | Single entry point for all agents: what the plugin is, the hard rules (§12.3), how to build/test/check, and a table routing each kind of task to its skill file. Kept short; it routes rather than explains. |
| `CLAUDE.md` | One line pointing to `AGENTS.md`, so every agent reads the same rules. |
| `skills/<topic>/SKILL.md` | One file per area, read before working on it: numbering schemes, registry format, revisions & supersession, SolidCraft integration (commands, manifest, permissions), panel UI, testing, releasing. |
| `CONTRIBUTING.md` | Same rules for humans, linking to `AGENTS.md`. |
| `docs/architecture.md` | Module map and data flow; where each spec section lives in the code. |
| `SPEC-plugin-part-number.md` | This spec, kept current; decisions changed by PRs update it in the same PR. |

### 12.2 One command checks everything
- `cargo xtask ci` runs, in order: format check, clippy with warnings denied, unit tests, registry JSON Schema validation against fixtures, component build, manifest validation, package build (`part-numbers.zip`, read back with Python's `zipfile` to check its entries and manifest), and a check that `AGENTS.md`'s skill table matches the `skills/` folder.
- CI on GitHub runs exactly the same command, so a green local run means a green PR.
- Every check prints what failed and how to fix it, so an agent can act on the output without guessing.

### 12.3 Hard rules (enforced by `cargo xtask ci` where possible)
- No `unwrap`/`expect`/`panic` in non-test code; all registry input is treated as hostile and returns errors.
- Every registry format change bumps the schema version, updates the JSON Schema, and adds a migration test.
- MIT-compatible dependencies only; no GPL/LGPL/AGPL code (checked by a licence scan).
- Nothing copied from commercial CAD/PDM products or from real companies' numbering schemes.
- No network code (the host refuses it anyway).
- English only for UI strings, kept in one strings file.
- One topic per PR; a regression test goes in the area's existing test file.

### 12.4 Testable without a human
- Core logic (schemes, segment parsing, check digits, revisions, supersede chains, sharding, index) is a plain Rust library with no SolidCraft dependency, fully unit-testable.
- A fake host implements the plugin's host calls in memory, so commands can be tested end to end without SolidCraft.
- Fixture registries in `tests/fixtures/` (small, large, corrupted, old schema versions).
- Where SolidCraft's agent control channel allows it, an integration test drives a real SolidCraft with the plugin installed and captures screenshots for PR evidence (to be confirmed, §14).

### 12.5 Contribution flow
- Issues labelled `good first issue`, `help wanted`, `needs-triage`; issue templates for bug, feature and scheme-preset requests.
- Claim work by opening a draft PR; lowest PR number wins.
- PR template: summary, linked issue, spec sections touched, `cargo xtask ci` output, screenshots for visible changes.
- A dev container / reproducible toolchain file (`rust-toolchain.toml` pinning the toolchain and the `wasm32-unknown-unknown` target) so agents start from the same environment.
- Release steps scripted (`cargo xtask release X.Y.Z`): on a clean tree with `solidcraft-cli` installed (a release always runs the real host checks) it bumps the version in `Cargo.toml`, `Cargo.lock` and the manifest, runs `cargo xtask ci` (which builds the zip with the asset named per §11 and reads it back with Python's `zipfile`), and prints the `gh release create vX.Y.Z --draft` command. It never runs `gh`, tags or pushes: a maintainer commits the bump through a PR, drafts the release and publishes it after installing the zip.

---

## 13. Platform facts this spec relies on
Verified in `tangency-labs/solidcraft` at commit `3e8251a5` (27 Nov 2026):

| Fact | Source |
|---|---|
| Plugins are wasm components; `net` permission refused | `crates/craft-plugin-wasm/README.md`, `docs/plugin-runtime.md` |
| Core properties `part_number`, `revision`, `description`; reverse-DNS keys for tools | `crates/doc/src/metadata.rs` |
| Plugin file I/O: whole-file read/write only, ≤ 1 MiB, no list/append/create-new | `crates/craft-plugin/wit/plugin.wit:101-105`, `crates/craft-plugin/src/lib.rs:17` |
| Writes published with an overwriting rename | `crates/craft-plugin-wasm/src/native.rs:335-348` |
| Missing-file read is catchable by the plugin | `native.rs:565-581` |
| Per-user storage: 128 keys, 64 KiB | `docs/plugins.md` §Per-user settings |
| Up to 32 named folder grants; changed via install review | `crates/craft-plugin/src/lib.rs:643-651`, `docs/plugins.md:182-224` |
| No OS username / hostname exposed to plugins | `crates/craft-plugin/wit-host/plugin.wit` |
| Clock returns 0 without permission; it counts seconds, so the plugin multiplies by 1000 | `native.rs:512-518` |
| Only `design.changed` / `design.links_changed` listeners, read-only | `docs/plugins.md` §Design revisions |
| Jobs: 10-minute deadline, progress + Cancel | `docs/plugins.md:1093-1120` |
| Updates: latest release, version tag, `<id>.zip` asset, 0.49+ | `docs/plugins.md:253-275` |
| Plugins do not run in the web build | `docs/plugin-runtime.md` §Platforms |
| Marketplace listing requires open source | RFC 0002 §5 |
| Ribbon groups go in the Model tab's Plugins group; no plugin tab; a `ribbon` slot naming **Manage** adds one group there named after the plugin; a group's `icon` and `x-solidcraft-icon` are package SVGs, at most 64 images of 64 KiB, 64 × 64 viewBox (checked at tag `v0.51.2`) | `crates/ui-egui/src/toolbar.rs` (`MODEL:PLUGINS`), `crates/ui-egui/src/plugin_slots.rs` (`ribbon_groups`), `crates/craft-plugin/src/lib.rs` (`RibbonGroup`), `crates/craft-plugin/src/images.rs` |

---

## 14. Open items
1. ~~**`min_host_version`**~~: settled at 0.51.2 (§11).
2. ~~**Offline cache size**~~: recently used rows only, within 40 KiB (§6.6).
3. ~~**Unreliable-mount detection (multi-user mode)**~~: no longer needed. Shared mode (§6.5) never has two writers on one file, so it does not rely on exclusive create.
4. ~~**Upstream file API** (`files.create-new`, `files.append`)~~: not needed for multi-user mode; owner-written slots (§6.5) work with today's file API.
5. ~~**Automated UI testing**~~: the control channel's `plugin.install` (with `dry_run`) and `ui.screenshot` work for this (`skills/testing/SKILL.md`). `solidcraft-cli plugin test` runs manifest cases against the real runtime.
6. ~~**Components on the This design tab**~~: `component.list` and `component.metadata` give each component's number, revision and record link (§9.1).
7. ~~**Offline mode on the real host**~~: an empty folder (a drive that is not connected) shows the cached copy (§6.6). A missing folder still fails the run in the host before the plugin starts; that stays a host limitation.
8. ~~**Ribbon placement**~~: the groups stay in Model › Plugins, and the main lifecycle commands also have a **Manage** tab group (§9.2).
