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

Screenshots come from the real app on a real display. On Windows with WSL2 that is WSLg (no
Xvfb): the app uses the `DISPLAY` / `WAYLAND_DISPLAY` that WSLg already sets. On a Linux desktop,
use your own session.

1. `cargo xtask package` (writes `dist/part-numbers.zip`).
2. Make throwaway `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_STATE_HOME` folders, an empty folder
   for the registry, and a random `SOLIDCRAFT_CONTROL_TOKEN` (`openssl rand -hex 32`). Never print
   or commit the token.
3. Start `solidcraft --sample --control PORT` with those variables, keeping the inherited
   `DISPLAY` / `WAYLAND_DISPLAY`. Stop it when you are done (two minutes is plenty).
4. Send JSON lines to `127.0.0.1:PORT`; the first request carries `"token"`.
   - `ui.resize` `{"width": 1600, "height": 1000}` so shots have a known size.
   - Engine commands go through `engine.execute`:
     `{"method": "engine.execute", "params": {"command": "plugin.install", "params": {...}}}`.
     First `{"path": "<repo>/dist/part-numbers.zip", "dry_run": true}`, then again with the
     `approval` and `archive` hashes from the dry run and
     `"approve": {"folders": [{"name": "registry", "path": "<the empty folder>", "read": true,
     "write": true}]}`.
   - The panel docks on the right by itself after the install. Dismiss any first-run toast with
     `ui.click` on its button, then `ui.click` `{"x": .., "y": ..}` on the panel buttons
     (`ui.inspect` lists widgets if you need positions).
   - `ui.screenshot` `{"path": "<throwaway folder>/shot.png"}` after each step you want to show.
5. Look at every PNG before attaching it. No personal names or real company names in the shot.
   Caption them "Linux, WSLg (Wayland)" (or your platform).
