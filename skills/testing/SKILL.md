---
name: testing
description: Read before adding tests, fixtures, plugin test cases or PR screenshots.
---

# Testing (spec §12.4)

Levels, fastest first:

1. **Core unit tests** in `crates/part-numbers-core` (`#[cfg(test)]` modules).
2. **Fake-host tests** in `crates/part-numbers-app/tests/`: `fake::FakeHost` keeps files,
   user storage, the clock and the panel in memory. Use it for entry behaviour end to end.
3. **Real host cases** in `part-numbers/tests/*.json`, run by
   `solidcraft-cli plugin test part-numbers --require-cases`. Every entry needs at least one.
   Fields: `entry`, `description`, `params`, `grants` (`folders: [{name, from}]`, omitted =
   everything the manifest asks for, `{}` = nothing), `expect` (`error`, `message` substring,
   `reply` subset, `files` like `"registry/owner.json"`). Folder fixtures live in
   `part-numbers/tests/fixtures/`.

`cargo xtask ci` runs all three (the third prints SKIP without `solidcraft-cli`; set
`XTASK_REQUIRE_SOLIDCRAFT=1` to make it fail instead).

## Screenshots for PRs

1. Start a display: `Xvfb :99 -screen 0 1600x1000x24 &`.
2. Use throwaway `XDG_CONFIG_HOME`/`XDG_DATA_HOME` and a random `SOLIDCRAFT_CONTROL_TOKEN`
   (`openssl rand -hex 32`). Never print or commit the token.
3. `DISPLAY=:99 solidcraft --sample --control PORT`.
4. Send JSON lines to `127.0.0.1:PORT`; the first request carries `"token"`. Run
   `cargo xtask package`, then `plugin.install` with `{"path": "<repo>/dist/part-numbers.zip",
   "dry_run": true}`. Install for real with the `approval` and `archive` hashes from the dry run
   and `"approve": {"folders": [{"name": "registry", "path": "<an existing folder>", "read": true,
   "write": true}]}`. Use `panel.list` to find the panel, `panel.open` to show it, then
   `ui.screenshot` with `{"path": "/tmp/shot.png"}`.
5. Look at every PNG before attaching it. No personal names or real company names in the shot.
