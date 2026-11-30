# Contributing

Thanks for helping. The rules are the same whether you work by hand or with a coding agent, and
they are written down once, in [AGENTS.md](AGENTS.md). Please read it first.

## Flow

1. Find or open an issue. Labels: `good first issue`, `help wanted`, `needs-triage`. Use the bug,
   feature or scheme-preset template.
2. Claim the issue by opening a **draft PR** that links it. If two people claim the same issue,
   the lower PR number wins.
3. Keep the PR to one topic. Read the skill file for the area (table in AGENTS.md).
4. Run `cargo xtask ci` and paste its tail into the PR template. CI on GitHub runs the same command.
5. For anything visible in SolidCraft, attach screenshots (`skills/testing/SKILL.md` shows how).
6. If your change alters a decision in `SPEC-plugin-part-number.md`, update the spec in the same PR.

Security problems are not issues: report them privately as [SECURITY.md](SECURITY.md) describes.

## Setup

- Install Rust with rustup. `rust-toolchain.toml` selects the version and the
  `wasm32-unknown-unknown` target.
- Install `wasm-tools` (`cargo install wasm-tools --version 1.263.0 --locked`, the version CI uses).
- Python 3 as `python3` or `python`: `cargo xtask package` reads the zip back with its `zipfile`
  module.
- Optional: SolidCraft 0.51.2 or later, for `solidcraft-cli plugin check/test` and for trying the
  plugin in the app.

## Releases

Maintainers release with `cargo xtask release X.Y.Z` on a clean `main` checkout with
`solidcraft-cli` installed. It bumps the version, runs `cargo xtask ci` and prints the commands to
run by hand; it never tags, pushes or publishes. The steps are in
[skills/releasing/SKILL.md](skills/releasing/SKILL.md).

## Licence

MIT. By contributing you agree that your work is released under it. Only add dependencies with
MIT-compatible licences.
