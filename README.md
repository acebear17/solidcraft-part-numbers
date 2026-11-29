# Part Numbers

A SolidCraft plugin that gives parts, assemblies
and drawings unique part numbers. It issues numbers from schemes you define, tracks revisions and
which numbers supersede which, and keeps the registry as plain JSON files in a folder you choose.
It is meant for individuals and small shops; it is not a PDM system and never uses the network.

The design is in [SPEC-plugin-part-number.md](SPEC-plugin-part-number.md); §14 lists what is
still open. The plugin has a docked **Records** panel for searching and filtering the registry, checking the open design (and
fixing it from the registry) and viewing shop settings, and commands to assign numbers, revise, release, supersede, obsolete and
void them, and to import and export CSV and BOMs.
Before it assigns a number, it asks if the description looks like a part already in the
registry, so the same part does not get two numbers.
To copy a number, select the record and copy it from the **Number** field on the **Record**
tab (SolidCraft gives plugins no clipboard, so there is no Copy button).
The commands sit in three ribbon groups
(**Part**, **Setup** and **CSV**) under **Model > Plugins**, each with
its own icons in the SolidCraft style. The main ones (Records, Assign, Revise, Release,
Check and BOM) also have a **Part Numbers** group on the **Manage** tab (spec §9.2).

### Sharing a registry

By default one computer owns the registry and every other computer sees it read-only. To let
more people issue numbers, the owner runs **Share registry**, and each new member runs **Show
install ID** and sends the ID to the owner, who runs **Add member**. Each member writes only
its own files under `slots/` and issues numbers from its own fixed share of every range, so two
computers never write the same file and no number is issued twice. **Retire member** stops a
member for good; its share is never reused. The **Members** tab in Settings lists everyone with
how much of their share they have used, warns when a member passes 80%, and retires the picked
member after a second press of **Retire member**. See spec §6.5.

**Check registry** on the Settings tab reads the registry's settings, counters, records and the
index files those records belong in, changes nothing, and lists damaged files, repeated numbers,
counters that fell behind and broken replacement links or index entries. Any computer can run
it, including read-only ones. One run checks about 300 records in full; a larger registry gets a
partial report that says which part was skipped, and past 100 problems the last line says how many there are in all. The
**Last check** table under the button shows the first lines until the panel next updates, the
status bar says how many problems were found, and **Help > Messages** lists the whole report.
No result window opens. See spec §9.2.

## Install

You need SolidCraft 0.51.2 or later, on the desktop (plugins do not run in the web build).

1. Download `part-numbers.zip` from the
   [latest release](https://github.com/acebear17/solidcraft-part-numbers/releases/latest).
   GitHub shows the file's sha256 next to it if you want to check the download.
2. In SolidCraft, open **Preferences > Plugins**, choose **Install plugin…** and pick the zip.
3. The confirmation screen lists what the plugin asks for. Choose the `registry` folder with
   **Browse…**, check the rest and press **Install**.

SolidCraft checks this repository's releases for updates and offers new versions in the same
place.

## Permissions and why

| Permission | Why |
|---|---|
| `files`: `registry`, read and write | The registry lives in one folder you pick when you install the plugin. The plugin reads and writes only inside it. |
| `clock` | Records when a number was issued, revised or superseded. |
| `file` command group | Offers **Save As** under the new number after you assign one (spec §11). |

The plugin also uses these capabilities: `commands`, `ui`, `user-storage` (your per-user
settings), `forms` and `dialog` (set-up and assignment dialogs) and `design` (identifies
the open design). `host` is optional and only used to
detect host features.

There is no network access: SolidCraft refuses it for plugins, and the build rejects network
crates.

## Build from source

Install Rust with rustup (`rust-toolchain.toml` selects the toolchain and the
`wasm32-unknown-unknown` target), `wasm-tools` and Python 3. Then:

```sh
cargo xtask ci        # every check CI runs, ending with dist/part-numbers.zip
cargo xtask package   # just build the zip
```

The zip holds `plugin.json`, `part-numbers.wasm` and the ribbon icons from
`part-numbers/icons/`. Every icon file must be named in `plugin.json` and the reverse;
`cargo xtask manifest` checks both.

With `solidcraft-cli` on PATH, `cargo xtask ci` also runs `plugin check` and `plugin test`
against the real host. Install the zip from `dist/` as above.

## Contributing and security

- [CONTRIBUTING.md](CONTRIBUTING.md): how to pick up an issue, claim it and open a PR.
- [AGENTS.md](AGENTS.md): the rules every change follows and where to read before you start.
- [SECURITY.md](SECURITY.md): report security problems privately, not as issues.

## Licence

MIT, see [LICENSE](LICENSE).
