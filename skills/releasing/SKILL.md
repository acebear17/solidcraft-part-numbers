---
name: releasing
description: Read before bumping the version or publishing a release.
---

# Releasing (spec §11, §12.5)

- `cargo xtask release X.Y.Z` bumps `[workspace.package].version` and `plugin.json`, refreshes
  `Cargo.lock`, runs `cargo xtask ci` and builds `dist/part-numbers.zip`. It then prints the
  `gh release create vX.Y.Z --draft` command. With `--draft` and a clean tree it runs it.
- SolidCraft's update check reads the latest stable release, a `vX.Y.Z` tag and a
  `part-numbers.zip` asset (`updates.github` in the manifest). Drafts and pre-releases are not
  offered to users.
- Raise `min_host_version` when the plugin starts using a newer host capability, and update the
  WIT copy in `crates/plugin/wit/` from that host release.
- A maintainer publishes the draft after checking the zip installs in SolidCraft.
