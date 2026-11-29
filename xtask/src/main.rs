//! Repository tasks. `cargo xtask ci` is the gate: GitHub runs exactly this.
//!
//! Every failure says what to run or change to fix it.

mod icons;
mod release;
mod schema;
mod zip;

use part_numbers_app::{Effect, entries};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The package folder: SolidCraft wants it named after the plugin id.
const PACKAGE: &str = "part-numbers";
const MODULE: &str = "part-numbers.wasm";
const ZIP: &str = "part-numbers.zip";
const PLUGIN_CRATE: &str = "part-numbers-plugin";
const WASM_TARGET: &str = "wasm32-unknown-unknown";
/// Our own budget; SolidCraft refuses manifests over 64 KiB.
const MANIFEST_BUDGET: usize = 48 * 1024;
/// Licences we accept, as SPDX ids (an `OR` needs one alternative made only of these).
const LICENCES: &[&str] = &[
    "MIT",
    "MIT-0",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "Unicode-3.0",
    "Unicode-DFS-2016",
    "BSL-1.0",
    "CC0-1.0",
    "Unlicense",
];
/// Crates that talk to the network. The host refuses network access, and so do we.
const NETWORK_CRATES: &[&str] = &[
    "reqwest",
    "ureq",
    "hyper",
    "curl",
    "isahc",
    "surf",
    "attohttpc",
    "tokio",
];
const NETWORK_CODE: &[&str] = &["std::net", "TcpStream", "UdpSocket", "TcpListener"];

type Result<T = ()> = std::result::Result<T, String>;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["ci"] => ci(false),
        ["build"] => build_component(),
        ["package"] => build_component().and_then(|()| package()),
        ["manifest"] => check_manifest(),
        ["manifest", "--write"] => write_manifest(),
        ["release", version] => release(version),
        _ => Err(USAGE.into()),
    };
    if let Err(message) = result {
        eprintln!("\nxtask: FAILED\n{message}");
        std::process::exit(1);
    }
}

const USAGE: &str = "usage:
  cargo xtask ci                    every check, in the order GitHub runs them
  cargo xtask build                 build the component into part-numbers/part-numbers.wasm
  cargo xtask package               build, then dist/part-numbers.zip (checked with Python's zipfile)
  cargo xtask manifest [--write]    check part-numbers/plugin.json (--write fixes runtime.ui)
  cargo xtask release X.Y.Z         on a clean tree: bump the version, run ci, build the zip and
                                    print the `gh release create` command to run by hand";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

fn step(name: &str) {
    println!("\n==> {name}");
}

fn cargo() -> Command {
    let mut cmd = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.current_dir(root());
    cmd
}

fn run(mut cmd: Command, fix: &str) -> Result {
    let shown = format!("{cmd:?}");
    let status = cmd
        .status()
        .map_err(|e| format!("could not start {shown}: {e}\nfix: {fix}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{shown} failed ({status})\nfix: {fix}"))
    }
}

fn read_json(path: &Path) -> Result<Value> {
    let text = fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{} is not valid JSON: {e}\nfix: correct the JSON", path.display()))
}

/// `require_host` turns a missing solidcraft-cli into an error instead of a SKIP line.
fn ci(require_host: bool) -> Result {
    step("format");
    let mut cmd = cargo();
    cmd.args(["fmt", "--all", "--", "--check"]);
    run(cmd, "run `cargo fmt --all`")?;

    step("clippy (host crates)");
    let mut cmd = cargo();
    cmd.args([
        "clippy",
        "--workspace",
        "--exclude",
        PLUGIN_CRATE,
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ]);
    run(
        cmd,
        "fix each warning above; unwrap/expect/panic are allowed only in tests",
    )?;

    step("clippy (component, wasm32)");
    let mut cmd = cargo();
    cmd.args([
        "clippy",
        "-p",
        PLUGIN_CRATE,
        "--target",
        WASM_TARGET,
        "--",
        "-D",
        "warnings",
    ]);
    run(
        cmd,
        "fix each warning above (`rustup target add wasm32-unknown-unknown` if the target is missing)",
    )?;

    step("unit and fake-host tests");
    let mut cmd = cargo();
    cmd.args(["test", "--workspace", "--exclude", PLUGIN_CRATE]);
    run(cmd, "fix the failing tests above")?;

    step("hard rules: no network code, MIT-compatible licences");
    check_no_network()?;
    check_licences()?;

    step("registry JSON: schemas and fixtures");
    check_json_files()?;
    schema::check_registry_json()?;

    step("component build");
    build_component()?;

    step("manifest");
    check_manifest()?;

    step("package");
    package()?;

    step("AGENTS.md skill table");
    check_skills()?;

    step("SolidCraft: plugin check and plugin test");
    solidcraft_checks(require_host)?;

    println!("\nxtask: ci passed");
    Ok(())
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n != "target") {
                rust_files(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn check_no_network() -> Result {
    let mut files = Vec::new();
    rust_files(&root().join("crates"), &mut files);
    let mut found = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).unwrap_or_default();
        for (n, line) in text.lines().enumerate() {
            for pattern in NETWORK_CODE {
                if line.contains(pattern) {
                    found.push(format!("  {}:{}: {pattern}", file.display(), n + 1));
                }
            }
        }
    }
    if found.is_empty() {
        println!("no network code");
        Ok(())
    } else {
        Err(format!(
            "network code found (SolidCraft refuses network access):\n{}\nfix: remove it",
            found.join("\n")
        ))
    }
}

fn licence_ok(expr: &str) -> bool {
    let expr = expr.replace('/', " OR ");
    expr.split(" OR ").any(|alt| {
        alt.trim_matches(|c| c == '(' || c == ')' || c == ' ')
            .split(" AND ")
            .all(|part| LICENCES.contains(&part.trim_matches(|c| c == '(' || c == ')' || c == ' ')))
    })
}

fn check_licences() -> Result {
    let output = cargo()
        .args(["metadata", "--format-version", "1", "--locked"])
        .output()
        .map_err(|e| format!("cargo metadata: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed: {}\nfix: run `cargo update -w` so Cargo.lock matches",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let meta: Value = serde_json::from_slice(&output.stdout).map_err(|e| format!("cargo metadata: {e}"))?;
    let mut bad = Vec::new();
    let mut count = 0;
    for pkg in meta["packages"].as_array().into_iter().flatten() {
        count += 1;
        let name = pkg["name"].as_str().unwrap_or("?");
        let version = pkg["version"].as_str().unwrap_or("?");
        if NETWORK_CRATES.contains(&name) {
            bad.push(format!("  {name} {version}: a network crate"));
        }
        match pkg["license"].as_str() {
            Some(l) if licence_ok(l) => {}
            Some(l) => bad.push(format!("  {name} {version}: {l}")),
            None => bad.push(format!("  {name} {version}: no licence declared")),
        }
    }
    if bad.is_empty() {
        println!("{count} packages, all MIT-compatible");
        Ok(())
    } else {
        Err(format!(
            "dependencies outside the allowed licences ({}):\n{}\nfix: drop or replace these dependencies",
            LICENCES.join(", "),
            bad.join("\n")
        ))
    }
}

fn json_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            json_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "json") {
            out.push(path);
        }
    }
}

fn check_json_files() -> Result {
    let mut files = Vec::new();
    json_files(&root().join("schema"), &mut files);
    json_files(&root().join(PACKAGE).join("tests"), &mut files);
    for file in &files {
        read_json(file)?;
    }
    println!("{} JSON files parse", files.len());
    Ok(())
}

fn build_component() -> Result {
    let mut cmd = cargo();
    cmd.args(["build", "-p", PLUGIN_CRATE, "--release", "--target", WASM_TARGET]);
    run(cmd, "fix the build errors above")?;
    let core = root()
        .join("target")
        .join(WASM_TARGET)
        .join("release")
        .join("part_numbers_plugin.wasm");
    let out = root().join(PACKAGE).join(MODULE);
    let mut cmd = Command::new("wasm-tools");
    cmd.arg("component").arg("new").arg(&core).arg("-o").arg(&out);
    run(cmd, "install wasm-tools (`cargo install wasm-tools --locked`)")?;
    let mut cmd = Command::new("wasm-tools");
    cmd.arg("validate").arg(&out);
    run(
        cmd,
        "the component is invalid; check the wit-bindgen version against the WIT",
    )?;
    let size = fs::metadata(&out).map(|m| m.len()).unwrap_or_default();
    println!("{} ({size} bytes)", out.display());
    Ok(())
}

fn manifest_path() -> PathBuf {
    root().join(PACKAGE).join("plugin.json")
}

fn workspace_version() -> Result<String> {
    let text = fs::read_to_string(root().join("Cargo.toml")).map_err(|e| format!("Cargo.toml: {e}"))?;
    release::workspace_version(&text)
}

/// SolidCraft's rule for entry names (spec §11): lowercase letters, digits and dashes.
fn entry_name_ok(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The host allows at most this many entries.
const MAX_ENTRIES: usize = 32;

fn effect_name(effect: Effect) -> &'static str {
    match effect {
        Effect::Read => "read",
        Effect::Edit => "edit",
    }
}

fn check_manifest() -> Result {
    let path = manifest_path();
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let manifest: Value = read_json(&path)?;
    let mut problems = Vec::new();

    if text.len() > MANIFEST_BUDGET {
        problems.push(format!(
            "plugin.json is {} bytes, over our {MANIFEST_BUDGET}-byte budget",
            text.len()
        ));
    }
    if manifest["id"] != PACKAGE {
        problems.push(format!("id must be `{PACKAGE}` (the package folder's name)"));
    }
    let version = workspace_version()?;
    if manifest["version"] != version.as_str() {
        problems.push(format!(
            "version {} differs from Cargo.toml's {version}; use `cargo xtask release` to change versions",
            manifest["version"]
        ));
    }
    if manifest["runtime"]["ui"] != part_numbers_app::ui::declarations_json() {
        problems.push(
            "runtime.ui differs from crates/part-numbers-app/src/ui.rs; run `cargo xtask manifest --write`".into(),
        );
    }
    if manifest["permissions"].get("net").is_some() {
        problems.push("permissions.net: no network access (hard rule)".into());
    }

    let declared: Vec<(String, String)> = manifest["runtime"]["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| {
            (
                e["name"].as_str().unwrap_or("").to_owned(),
                e["effect"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect();
    if declared.len() > MAX_ENTRIES {
        problems.push(format!(
            "{} entries; SolidCraft allows at most {MAX_ENTRIES}",
            declared.len()
        ));
    }
    for (name, _) in &declared {
        if !entry_name_ok(name) {
            problems.push(format!(
                "entry `{name}`: use lowercase letters, digits and dashes (`set-up`, not `set_up`)"
            ));
        }
    }
    for spec in entries() {
        match declared.iter().find(|(name, _)| name == spec.name) {
            None => problems.push(format!(
                "entry `{}` is in entries() (entries/) but not in plugin.json",
                spec.name
            )),
            Some((_, effect)) if effect != effect_name(spec.effect) => problems.push(format!(
                "entry `{}` has effect `{effect}` in plugin.json but {} in entries/",
                spec.name,
                effect_name(spec.effect)
            )),
            Some(_) => {}
        }
    }
    for (name, _) in &declared {
        if !entries().any(|e| e.name == name) {
            problems.push(format!(
                "entry `{name}` is in plugin.json but not in entries() (entries/)"
            ));
        }
    }

    let mut cases = BTreeSet::new();
    let mut files = Vec::new();
    json_files(&root().join(PACKAGE).join("tests"), &mut files);
    for file in files {
        if let Some(entry) = read_json(&file)?["entry"].as_str() {
            cases.insert(entry.to_owned());
        }
    }
    for spec in entries() {
        if !cases.contains(spec.name) {
            problems.push(format!(
                "entry `{}` has no case in {PACKAGE}/tests/ (add <entry>-<case>.json)",
                spec.name
            ));
        }
    }

    let icon_files = icon_files()?;
    let sizes: Vec<(String, usize)> = icon_files.iter().map(|(n, b)| (n.clone(), b.len())).collect();
    problems.extend(icons::problems(&icons::referenced(&manifest), &sizes));

    if problems.is_empty() {
        println!(
            "{} ok: {} entries, {} icons, {} bytes",
            path.display(),
            declared.len(),
            icon_files.len(),
            text.len()
        );
        Ok(())
    } else {
        Err(format!("{}:\n  {}", path.display(), problems.join("\n  ")))
    }
}

/// The ribbon icons as (`icons/<name>.svg`, bytes), sorted by name. Only `.svg` files count;
/// anything else in the folder is an error, so nothing ships by accident.
fn icon_files() -> Result<Vec<(String, Vec<u8>)>> {
    let dir = root().join(PACKAGE).join(icons::DIR);
    let mut out = Vec::new();
    let read = match fs::read_dir(&dir) {
        Ok(read) => read,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    for item in read {
        let path = item.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("{}: name is not UTF-8", path.display()))?
            .to_owned();
        if !path.is_file() || !name.ends_with(".svg") {
            return Err(format!(
                "{}: only .svg files belong in {PACKAGE}/{}/",
                path.display(),
                icons::DIR
            ));
        }
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        out.push((format!("{}/{name}", icons::DIR), bytes));
    }
    out.sort();
    Ok(out)
}

fn write_manifest() -> Result {
    let path = manifest_path();
    let mut manifest = read_json(&path)?;
    manifest["runtime"]["ui"] = part_numbers_app::ui::declarations_json();
    save_json(&path, &manifest)?;
    println!("wrote runtime.ui to {}", path.display());
    check_manifest()
}

fn save_json(path: &Path, value: &Value) -> Result {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())? + "\n";
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn package() -> Result {
    let dir = root().join(PACKAGE);
    let mut owned = Vec::new();
    for name in ["plugin.json", MODULE] {
        let bytes = fs::read(dir.join(name))
            .map_err(|e| format!("{PACKAGE}/{name}: {e}\nfix: run `cargo xtask build` first"))?;
        owned.push((name.to_owned(), bytes));
    }
    let icon_files = icon_files()?;
    let icon_names: Vec<String> = icon_files.iter().map(|(n, _)| n.clone()).collect();
    owned.extend(icon_files);
    let files: Vec<(&str, Vec<u8>)> = owned.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
    let archive = zip::build(&files)?;
    let dist = root().join("dist");
    fs::create_dir_all(&dist).map_err(|e| format!("dist/: {e}"))?;
    let out = dist.join(ZIP);
    fs::write(&out, &archive).map_err(|e| format!("{}: {e}", out.display()))?;
    let info = zip::inspect(&out)?;
    let version = workspace_version()?;
    let problems = zip::package_problems(&info, PACKAGE, MODULE, &icon_names, &version);
    if !problems.is_empty() {
        return Err(format!(
            "{} does not install as a SolidCraft plugin:\n  {}\nfix: see package() in xtask/src/main.rs",
            out.display(),
            problems.join("\n  ")
        ));
    }
    println!(
        "{} ({} bytes; tests are left out)\nzipfile: {} intact, sha256 {}",
        out.display(),
        archive.len(),
        info["names"],
        info["sha256"].as_str().unwrap_or("?")
    );
    Ok(())
}

fn check_skills() -> Result {
    let agents = fs::read_to_string(root().join("AGENTS.md")).map_err(|e| format!("AGENTS.md: {e}"))?;
    let mut listed = BTreeSet::new();
    for line in agents.lines().filter(|l| l.starts_with('|')) {
        for part in line.split('`') {
            if let Some(rest) = part.strip_prefix("skills/")
                && let Some(name) = rest.strip_suffix("/SKILL.md")
            {
                listed.insert(name.to_owned());
            }
        }
    }
    let mut present = BTreeSet::new();
    let mut problems = Vec::new();
    for entry in fs::read_dir(root().join("skills"))
        .map_err(|e| format!("skills/: {e}"))?
        .flatten()
    {
        if !entry.path().is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let skill = entry.path().join("SKILL.md");
        match fs::read_to_string(&skill) {
            Ok(text) if text.starts_with("---\n") && text.contains(&format!("\nname: {name}\n")) => {}
            Ok(_) => problems.push(format!("skills/{name}/SKILL.md needs front matter with `name: {name}`")),
            Err(_) => problems.push(format!("skills/{name}/ has no SKILL.md")),
        }
        present.insert(name);
    }
    for name in listed.difference(&present) {
        problems.push(format!("AGENTS.md lists skills/{name}/SKILL.md, which does not exist"));
    }
    for name in present.difference(&listed) {
        problems.push(format!("skills/{name}/ is missing from the AGENTS.md skill table"));
    }
    if problems.is_empty() {
        println!("{} skills, all listed", present.len());
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

fn solidcraft_found() -> bool {
    Command::new("solidcraft-cli")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn solidcraft_checks(require: bool) -> Result {
    if !solidcraft_found() {
        let message = "solidcraft-cli is not on PATH, so `plugin check` and `plugin test` did not run";
        if require || std::env::var_os("XTASK_REQUIRE_SOLIDCRAFT").is_some() {
            return Err(format!("{message}\nfix: install SolidCraft 0.51.2 or later"));
        }
        println!(
            "\n!!!!!!!! SKIPPED: {message}.\n!!!!!!!! Install SolidCraft to run them; set XTASK_REQUIRE_SOLIDCRAFT=1 to make this an error.\n"
        );
        return Ok(());
    }
    let dir = root().join(PACKAGE);
    let mut cmd = Command::new("solidcraft-cli");
    cmd.args(["plugin", "check"]).arg(&dir);
    run(cmd, "fix the manifest problems listed above")?;
    let mut cmd = Command::new("solidcraft-cli");
    cmd.args(["plugin", "test"]).arg(&dir).arg("--require-cases");
    run(cmd, "fix the failing cases above (cases are in part-numbers/tests/)")
}

/// Files the release command rewrites; on failure, these are the ones to restore.
const BUMPED: &str = "Cargo.toml Cargo.lock part-numbers/plugin.json";

fn check_clean_tree() -> Result {
    let output = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(root())
        .output()
        .map_err(|e| format!("could not run git: {e}\nfix: install git and run this in a clone"))?;
    if !output.status.success() {
        return Err(format!(
            "git status failed: {}\nfix: run this in a git clone of the repository",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    if output.stdout.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "the working tree is not clean:\n{}\nfix: commit or remove these changes, then release again",
            String::from_utf8_lossy(&output.stdout).trim_end()
        ))
    }
}

/// Names and `Cargo.toml` paths of the workspace's crates.
fn workspace_crates() -> Result<Vec<(String, PathBuf)>> {
    let output = cargo()
        .args(["metadata", "--format-version", "1", "--no-deps", "--offline"])
        .output()
        .map_err(|e| format!("cargo metadata: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let meta: Value = serde_json::from_slice(&output.stdout).map_err(|e| format!("cargo metadata: {e}"))?;
    let crates: Vec<(String, PathBuf)> = meta["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            Some((
                p["name"].as_str()?.to_owned(),
                PathBuf::from(p["manifest_path"].as_str()?),
            ))
        })
        .collect();
    if crates.is_empty() {
        return Err("cargo metadata lists no workspace crates".into());
    }
    Ok(crates)
}

fn read_text(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

fn write_text(path: &Path, text: &str) -> Result {
    fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// `cargo xtask release X.Y.Z` (spec §12.5). It bumps and checks; a person tags and publishes.
fn release(version: &str) -> Result {
    let new = release::parse_version(version)?;
    check_clean_tree()?;
    let old_text = workspace_version()?;
    let old = release::parse_version(&old_text)?;
    release::check_newer(old, new)?;
    if !solidcraft_found() {
        return Err(
            "a release runs `plugin check` and `plugin test` in the real host, and solidcraft-cli is not on PATH\nfix: install SolidCraft 0.51.2 or later, then release again".into(),
        );
    }

    // Work out every new file before writing any, so a refusal leaves the tree as it was.
    let crates = workspace_crates()?;
    for (name, path) in &crates {
        release::check_member_toml(name, &read_text(path)?)?;
    }
    let members: Vec<&str> = crates.iter().map(|(name, _)| name.as_str()).collect();
    let cargo_toml = root().join("Cargo.toml");
    let cargo_lock = root().join("Cargo.lock");
    let manifest = manifest_path();
    let manifest_text = read_text(&manifest)?;
    if read_json(&manifest)?["version"] != old_text.as_str() {
        return Err(format!(
            "part-numbers/plugin.json and Cargo.toml disagree before the bump\nfix: set \"version\" in part-numbers/plugin.json to {old_text}, commit, and release again"
        ));
    }
    let new_toml = release::bump_cargo_toml(&read_text(&cargo_toml)?, new)?;
    let new_lock = release::bump_lock(&read_text(&cargo_lock)?, &members, new)?;
    let new_manifest = release::bump_manifest(&manifest_text, &old_text, new)?;
    write_text(&cargo_toml, &new_toml)?;
    write_text(&cargo_lock, &new_lock)?;
    write_text(&manifest, &new_manifest)?;
    println!(
        "version {old} -> {new} in Cargo.toml (all {} crates), Cargo.lock and part-numbers/plugin.json",
        members.len()
    );

    // `ci` ends by building and checking dist/part-numbers.zip against the new version.
    ci(true).map_err(|e| {
        format!(
            "{e}\n\nThe version bump is still in place ({BUMPED}).\nfix: undo it with `git restore {BUMPED}`, fix the problem, commit, and release again"
        )
    })?;
    println!("\n{}", release::next_steps(new, &format!("dist/{ZIP}")));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn licence_expressions() {
        assert!(licence_ok("MIT"));
        assert!(licence_ok("MIT OR Apache-2.0"));
        assert!(licence_ok("MIT/Apache-2.0"));
        assert!(licence_ok("Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT"));
        assert!(licence_ok("(MIT OR Apache-2.0) AND Unicode-3.0"));
        assert!(!licence_ok("GPL-3.0-only"));
        assert!(!licence_ok("LGPL-2.1-or-later"));
        assert!(licence_ok("MIT OR GPL-3.0"));
        assert!(!licence_ok("MIT AND GPL-3.0"));
    }

    #[test]
    fn package_names_follow_the_plugin_id() {
        // §11: the release asset is `<id>.zip` and the module is `<id>.wasm`.
        assert_eq!(ZIP, format!("{PACKAGE}.zip"));
        assert_eq!(MODULE, format!("{PACKAGE}.wasm"));
        let manifest: Value = serde_json::from_str(include_str!("../../part-numbers/plugin.json")).unwrap();
        assert_eq!(manifest["id"], PACKAGE);
        assert_eq!(manifest["runtime"]["module"], MODULE);
    }

    #[test]
    fn entry_names() {
        for good in ["assign", "set-type", "a1", "x"] {
            assert!(entry_name_ok(good), "{good}");
        }
        for bad in ["", "-a", "a-", "Assign", "set_type", "a b", "ä"] {
            assert!(!entry_name_ok(bad), "{bad}");
        }
    }

    #[test]
    fn declared_ui_has_one_panel() {
        assert_eq!(
            part_numbers_app::ui::declarations_json()["panels"]
                .as_array()
                .map(Vec::len),
            Some(1)
        );
    }
}
