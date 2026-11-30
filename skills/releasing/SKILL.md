---
name: releasing
description: Read before bumping the version or publishing a release.
---

# Releasing (spec §11, §12.5)

## What `cargo xtask release X.Y.Z` does

1. Checks `X.Y.Z` is plain `major.minor.patch` (no `v`, no leading zeros, no `-rc`) and newer
   than the current version.
2. Refuses to start unless `git status --porcelain` is empty and `solidcraft-cli` is on PATH: a
   release always runs the real host checks.
3. Bumps the version in `[workspace.package]` of `Cargo.toml` (every crate inherits it with
   `version.workspace = true`), in the workspace crates' entries in `Cargo.lock`, and in
   `part-numbers/plugin.json`. It edits the text directly and needs no network.
4. Runs `cargo xtask ci`. That builds `dist/part-numbers.zip` and reads it back with Python's
   `zipfile`: exactly `plugin.json` and `part-numbers.wasm` at the top, then the `icons/*.svg` files, stored, CRCs intact, and
   the manifest's id, module and new version. It prints the zip's sha256.
5. Prints the next steps. It never commits, tags, pushes or runs `gh`.

If ci fails after the bump, the three files stay changed. Undo them with
`git restore Cargo.toml Cargo.lock part-numbers/plugin.json`, fix the problem, commit, and
release again.

## The steps it prints

1. `git switch -c release-X.Y.Z`, `git commit -am "Release X.Y.Z"`, then open a PR. The PR
   goes through the normal review and CI.
2. After the merge: `git switch main && git pull && cargo xtask package`, so the zip is built
   from the commit the tag will point at.
3. `gh release create vX.Y.Z dist/part-numbers.zip --draft --title vX.Y.Z --generate-notes --target main`.
4. Install the zip from the draft in SolidCraft (Preferences > Plugins > Install plugin...),
   check it loads and works and the notes read well, then publish the draft.

## What SolidCraft's update check needs

- The latest stable release: drafts and pre-releases are not offered to users.
- A `vX.Y.Z` tag and an asset named `part-numbers.zip` (or `part-numbers-X.Y.Z.zip`), with the
  sha256 digest GitHub records for uploaded assets. The repo comes from `updates.github` in the
  manifest.
- The zip layout above. The host also accepts one top-level folder, but this repo keeps the flat
  layout so every release looks the same.

## Other version rules

- Raise `min_host_version` when the plugin starts using a newer host capability, and update the
  WIT copy in `crates/plugin/wit/` from that host release.
- Do not bump the version by hand. `cargo xtask ci` checks that `plugin.json` and `Cargo.toml`
  agree.
