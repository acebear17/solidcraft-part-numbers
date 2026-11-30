//! `cargo xtask release X.Y.Z`: the version bump, as pure text edits that the tests cover.
//!
//! The command never tags, pushes or talks to GitHub. It prints the `gh` command for a person
//! to run once the bump is merged (spec §12.5).

use std::cmp::Ordering;
use std::fmt;

/// A plain `major.minor.patch` version, the only form SolidCraft's update check accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Parses `X.Y.Z`: three numbers, no leading zeros, no `v` prefix, no pre-release or build part.
pub fn parse_version(text: &str) -> Result<Version, String> {
    let bad = || {
        format!(
            "`{text}` is not a release version\nfix: give three numbers like 0.2.0 \
             (no `v`, no leading zeros, no -rc or +build part)"
        )
    };
    let parts: Vec<&str> = text.split('.').collect();
    let [major, minor, patch] = parts.as_slice() else {
        return Err(bad());
    };
    let number = |part: &str| -> Result<u64, String> {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) || (part.len() > 1 && part.starts_with('0')) {
            return Err(bad());
        }
        part.parse().map_err(|_| bad())
    };
    Ok(Version {
        major: number(major)?,
        minor: number(minor)?,
        patch: number(patch)?,
    })
}

/// Checks that `new` comes after `old`, so the update check offers it.
pub fn check_newer(old: Version, new: Version) -> Result<(), String> {
    match new.cmp(&old) {
        Ordering::Greater => Ok(()),
        Ordering::Equal => Err(format!(
            "the version is already {old}\nfix: give the next version, e.g. {}",
            next_patch(old)
        )),
        Ordering::Less => Err(format!(
            "{new} is older than the current {old}; SolidCraft only offers newer versions\n\
             fix: give a version above {old}, e.g. {}",
            next_patch(old)
        )),
    }
}

fn next_patch(v: Version) -> Version {
    Version {
        patch: v.patch.saturating_add(1),
        ..v
    }
}

/// Reads `[workspace.package].version` from the root `Cargo.toml`.
pub fn workspace_version(cargo_toml: &str) -> Result<String, String> {
    let mut section = "";
    for line in cargo_toml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            section = trimmed;
        } else if section == "[workspace.package]"
            && let Some(value) = version_value(trimmed)
        {
            return Ok(value.to_owned());
        }
    }
    Err("no `version = \"X.Y.Z\"` in [workspace.package] of Cargo.toml".into())
}

/// `"0.1.0"` from `version = "0.1.0"`, or `None` for any other line.
fn version_value(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("version")?.trim_start();
    let rest = rest.strip_prefix('=')?.trim();
    rest.strip_prefix('"')?.strip_suffix('"')
}

/// Sets `[workspace.package].version` in the root `Cargo.toml`, leaving every other line as it is.
pub fn bump_cargo_toml(text: &str, new: Version) -> Result<String, String> {
    let mut section = String::new();
    let mut done = false;
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            section = trimmed.to_owned();
        } else if !done && section == "[workspace.package]" && version_value(trimmed).is_some() {
            let indent = &line[..line.len() - line.trim_start().len()];
            let ending = if line.ends_with("\r\n") {
                "\r\n"
            } else if line.ends_with('\n') {
                "\n"
            } else {
                ""
            };
            out.push_str(&format!("{indent}version = \"{new}\"{ending}"));
            done = true;
            continue;
        }
        out.push_str(line);
    }
    if done {
        Ok(out)
    } else {
        Err("no `version = \"X.Y.Z\"` in [workspace.package] of Cargo.toml".into())
    }
}

/// Checks that a member crate's `Cargo.toml` takes its version from the workspace, so bumping
/// the root file is enough.
pub fn check_member_toml(name: &str, text: &str) -> Result<(), String> {
    let mut section = "";
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            section = trimmed;
        } else if section == "[package]" {
            if trimmed.replace(' ', "") == "version.workspace=true" {
                return Ok(());
            }
            if version_value(trimmed).is_some() {
                break;
            }
        }
    }
    Err(format!(
        "{name} does not use the workspace version\nfix: write `version.workspace = true` in its [package]"
    ))
}

/// Sets the version of the workspace's own crates (the `[[package]]` entries with no `source`)
/// in `Cargo.lock`, which is what `cargo` would do, without asking the registry.
pub fn bump_lock(text: &str, members: &[&str], new: Version) -> Result<String, String> {
    let blocks: Vec<&str> = split_lock(text);
    let mut out = String::with_capacity(text.len());
    let mut seen = Vec::new();
    for block in blocks {
        let name = block
            .lines()
            .find_map(|l| l.strip_prefix("name = \""))
            .and_then(|l| l.strip_suffix('"'));
        let local = !block.lines().any(|l| l.starts_with("source = "));
        match name {
            Some(name) if local && members.contains(&name) => {
                let mut replaced = false;
                for line in block.split_inclusive('\n') {
                    if !replaced && line.starts_with("version = \"") {
                        let ending = if line.ends_with('\n') { "\n" } else { "" };
                        out.push_str(&format!("version = \"{new}\"{ending}"));
                        replaced = true;
                    } else {
                        out.push_str(line);
                    }
                }
                if !replaced {
                    return Err(format!("Cargo.lock: {name} has no version line"));
                }
                seen.push(name);
            }
            _ => out.push_str(block),
        }
    }
    let missing: Vec<&&str> = members.iter().filter(|m| !seen.contains(m)).collect();
    if missing.is_empty() {
        Ok(out)
    } else {
        Err(format!(
            "Cargo.lock has no entry for {missing:?}\nfix: run `cargo build` once so Cargo.lock lists every workspace crate, commit it, then release again"
        ))
    }
}

/// Splits `Cargo.lock` before each `[[package]]` line; joined again, the pieces are the input.
fn split_lock(text: &str) -> Vec<&str> {
    let mut blocks = Vec::new();
    let mut start = 0;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_end() == "[[package]]" && offset > start {
            blocks.push(&text[start..offset]);
            start = offset;
        }
        offset += line.len();
    }
    blocks.push(&text[start..]);
    blocks
}

/// Sets the top-level `"version"` of `plugin.json`, changing only that line.
pub fn bump_manifest(text: &str, old: &str, new: Version) -> Result<String, String> {
    // serde_json pretty-prints the top-level keys with two spaces, and only those.
    let from = format!("\n  \"version\": \"{old}\",");
    let to = format!("\n  \"version\": \"{new}\",");
    match text.matches(&from).count() {
        1 => Ok(text.replacen(&from, &to, 1)),
        0 => Err(format!(
            "part-numbers/plugin.json has no top-level `\"version\": \"{old}\",` line\nfix: run `cargo xtask manifest`, which reports the version it found"
        )),
        _ => Err("part-numbers/plugin.json has more than one top-level version line".into()),
    }
}

/// What a person runs after the bump is merged. Nothing here runs `gh` or `git push`.
pub fn next_steps(version: Version, asset: &str) -> String {
    let tag = format!("v{version}");
    format!(
        "Version {version} is ready; nothing was committed, tagged or pushed.

Next, by hand:
  1. Commit the bump on a branch and open a PR:
       git switch -c release-{version}
       git commit -am \"Release {version}\"
     Push it and open the PR as for any change; wait for CI and review.
  2. Once it is merged, build the zip from main:
       git switch main && git pull && cargo xtask package
  3. Draft the release (stable tag {tag}, asset {asset}):
       gh release create {tag} {asset} --draft --title {tag} --generate-notes --target main
  4. Install the draft's zip in SolidCraft (Preferences > Plugins > Install plugin...), check
     the notes, then publish the draft. Users are offered it only once it is published."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const V: Version = Version {
        major: 0,
        minor: 2,
        patch: 0,
    };

    #[test]
    fn accepts_plain_versions() {
        assert_eq!(parse_version("0.2.0"), Ok(V));
        assert_eq!(parse_version("10.0.12").map(|v| v.to_string()), Ok("10.0.12".into()));
    }

    #[test]
    fn refuses_anything_else() {
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "v1.2.3",
            "1.2.3-rc1",
            "1.2.3+build",
            "01.2.3",
            "1.02.3",
            "1..3",
            "1.2.",
            " 1.2.3",
            "1.2.x",
            "1.2.99999999999999999999",
            "-1.2.3",
        ] {
            assert!(parse_version(bad).is_err(), "{bad:?} was accepted");
        }
    }

    #[test]
    fn the_new_version_must_be_newer() {
        let old = Version {
            major: 0,
            minor: 1,
            patch: 9,
        };
        assert!(check_newer(old, V).is_ok());
        assert!(check_newer(V, V).is_err_and(|e| e.contains("0.2.1")));
        assert!(check_newer(V, old).is_err_and(|e| e.contains("older")));
        // 0.10.0 is newer than 0.9.0: numbers, not text.
        assert!(check_newer(parse_version("0.9.0").unwrap(), parse_version("0.10.0").unwrap()).is_ok());
    }

    const ROOT: &str = "[workspace]\nmembers = [\"a\"]\n\n[workspace.package]\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace.dependencies]\nserde = { version = \"1\" }\nversion = \"9.9.9\"\n";

    #[test]
    fn bumps_only_the_workspace_package_version() {
        let out = bump_cargo_toml(ROOT, V).unwrap();
        assert_eq!(out, ROOT.replacen("version = \"0.1.0\"", "version = \"0.2.0\"", 1));
        assert!(out.contains("serde = { version = \"1\" }"));
        assert!(out.contains("version = \"9.9.9\""));
        assert_eq!(workspace_version(&out), Ok("0.2.0".into()));
    }

    #[test]
    fn a_missing_workspace_version_is_an_error() {
        assert!(bump_cargo_toml("[package]\nversion = \"0.1.0\"\n", V).is_err());
        assert!(workspace_version("[workspace.package]\nedition = \"2024\"\n").is_err());
    }

    #[test]
    fn the_real_cargo_toml_bumps_one_line() {
        let text = include_str!("../../Cargo.toml");
        let out = bump_cargo_toml(text, V).unwrap();
        let changed = text.lines().zip(out.lines()).filter(|(a, b)| a != b).count();
        assert_eq!(changed, 1);
        assert_eq!(text.lines().count(), out.lines().count());
    }

    #[test]
    fn member_crates_must_inherit_the_version() {
        assert!(check_member_toml("a", "[package]\nname = \"a\"\nversion.workspace = true\n").is_ok());
        assert!(check_member_toml("a", "[package]\nname = \"a\"\nversion = \"0.1.0\"\n").is_err());
        assert!(check_member_toml("a", "[package]\nname = \"a\"\n").is_err());
        for (name, text) in [
            ("core", include_str!("../../crates/part-numbers-core/Cargo.toml")),
            ("app", include_str!("../../crates/part-numbers-app/Cargo.toml")),
            ("plugin", include_str!("../../crates/plugin/Cargo.toml")),
            ("xtask", include_str!("../Cargo.toml")),
        ] {
            assert!(check_member_toml(name, text).is_ok(), "{name}");
        }
    }

    const LOCK: &str = "version = 4\n\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\ndependencies = [\n \"serde\",\n]\n\n[[package]]\nname = \"serde\"\nversion = \"0.1.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"b\"\nversion = \"0.1.0\"\n";

    #[test]
    fn bumps_only_local_crates_in_the_lock_file() {
        let out = bump_lock(LOCK, &["a", "b"], V).unwrap();
        assert_eq!(out.matches("version = \"0.2.0\"").count(), 2);
        assert!(out.contains("name = \"serde\"\nversion = \"0.1.0\"\nsource"));
        assert!(out.starts_with("version = 4\n"));
        assert_eq!(out.lines().count(), LOCK.lines().count());
    }

    #[test]
    fn a_crate_missing_from_the_lock_file_is_an_error() {
        assert!(bump_lock(LOCK, &["a", "c"], V).is_err_and(|e| e.contains("\"c\"")));
        // A registry crate with a member's name is not the member.
        assert!(bump_lock(LOCK, &["serde"], V).is_err());
    }

    #[test]
    fn split_lock_round_trips() {
        assert_eq!(split_lock(LOCK).concat(), LOCK);
        assert_eq!(split_lock(LOCK).len(), 4);
    }

    #[test]
    fn the_real_lock_file_bumps_one_line_per_crate() {
        let text = include_str!("../../Cargo.lock");
        let members = ["part-numbers-core", "part-numbers-app", "part-numbers-plugin", "xtask"];
        let out = bump_lock(text, &members, V).unwrap();
        let changed = text.lines().zip(out.lines()).filter(|(a, b)| a != b).count();
        assert_eq!(changed, members.len());
    }

    #[test]
    fn the_real_manifest_bumps_one_line() {
        let text = include_str!("../../part-numbers/plugin.json");
        let old = serde_json::from_str::<serde_json::Value>(text).unwrap()["version"]
            .as_str()
            .unwrap()
            .to_owned();
        let out = bump_manifest(text, &old, V).unwrap();
        let changed: Vec<_> = text.lines().zip(out.lines()).filter(|(a, b)| a != b).collect();
        assert_eq!(
            changed,
            vec![(
                format!("  \"version\": \"{old}\",").as_str(),
                "  \"version\": \"0.2.0\","
            )]
        );
        assert_eq!(text.lines().count(), out.lines().count());
        let parsed: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed["version"], "0.2.0");
    }

    #[test]
    fn a_nested_version_is_not_the_manifest_version() {
        let text = "{\n  \"id\": \"x\",\n  \"other\": {\n    \"version\": \"0.1.0\",\n    \"a\": 1\n  }\n}\n";
        assert!(bump_manifest(text, "0.1.0", V).is_err());
    }

    #[test]
    fn next_steps_print_gh_but_never_run_it() {
        let text = next_steps(V, "dist/part-numbers.zip");
        assert!(text.contains(
            "gh release create v0.2.0 dist/part-numbers.zip --draft --title v0.2.0 --generate-notes --target main"
        ));
        assert!(text.contains("nothing was committed, tagged or pushed"));
    }
}
