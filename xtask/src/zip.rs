//! A minimal writer for stored (uncompressed) zip archives, enough for a plugin package, and a
//! check that reads the result back with Python's `zipfile`, an independent reader.

use serde_json::Value;
use std::path::Path;
use std::process::Command;

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn u16le(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn u32le(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Builds a zip holding `files` (name, bytes) in order, with a fixed timestamp so builds repeat.
pub fn build(files: &[(&str, Vec<u8>)]) -> Result<Vec<u8>, String> {
    // 1980-01-01 00:00, the earliest DOS time: the archive does not change between builds.
    const DOS_TIME: u16 = 0;
    const DOS_DATE: u16 = (1 << 5) | 1;
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let size = u32::try_from(data.len()).map_err(|_| format!("{name} is too large for a zip"))?;
        let offset = u32::try_from(out.len()).map_err(|_| "archive too large".to_owned())?;
        let name_len = u16::try_from(name.len()).map_err(|_| format!("name too long: {name}"))?;
        let crc = crc32(data);
        // Local file header.
        u32le(&mut out, 0x0403_4b50);
        for v in [20, 0, 0, DOS_TIME, DOS_DATE] {
            u16le(&mut out, v);
        }
        for v in [crc, size, size] {
            u32le(&mut out, v);
        }
        u16le(&mut out, name_len);
        u16le(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        // Central directory entry.
        u32le(&mut central, 0x0201_4b50);
        for v in [20, 20, 0, 0, DOS_TIME, DOS_DATE] {
            u16le(&mut central, v);
        }
        for v in [crc, size, size] {
            u32le(&mut central, v);
        }
        for v in [name_len, 0, 0, 0, 0] {
            u16le(&mut central, v);
        }
        u32le(&mut central, 0o100644 << 16);
        u32le(&mut central, offset);
        central.extend_from_slice(name.as_bytes());
    }
    let count = u16::try_from(files.len()).map_err(|_| "too many files".to_owned())?;
    let central_offset = u32::try_from(out.len()).map_err(|_| "archive too large".to_owned())?;
    let central_len = u32::try_from(central.len()).map_err(|_| "archive too large".to_owned())?;
    out.extend_from_slice(&central);
    u32le(&mut out, 0x0605_4b50);
    for v in [0, 0, count, count] {
        u16le(&mut out, v);
    }
    u32le(&mut out, central_len);
    u32le(&mut out, central_offset);
    u16le(&mut out, 0);
    Ok(out)
}

/// Reads `path` with Python's `zipfile` (the CRC of every entry, the entry names and methods,
/// the manifest inside) and returns `{names, bad, methods, manifest, sha256}`. Python runs
/// isolated (`-I`), with the path as an argument.
pub fn inspect(path: &Path) -> Result<Value, String> {
    const SCRIPT: &str = r#"
import hashlib, json, sys, zipfile
path = sys.argv[1]
with zipfile.ZipFile(path) as z:
    names = z.namelist()
    bad = z.testzip()
    methods = sorted({i.compress_type for i in z.infolist()})
    manifest = json.loads(z.read("plugin.json")) if "plugin.json" in names else None
with open(path, "rb") as f:
    sha = hashlib.sha256(f.read()).hexdigest()
print(json.dumps({"names": names, "bad": bad, "methods": methods, "manifest": manifest, "sha256": sha}))
"#;
    let mut tried = Vec::new();
    for python in ["python3", "python"] {
        match Command::new(python).arg("-I").arg("-c").arg(SCRIPT).arg(path).output() {
            Ok(out) if out.status.success() => {
                return serde_json::from_slice(&out.stdout)
                    .map_err(|e| format!("the {python} zipfile check printed no JSON: {e}"));
            }
            Ok(out) => {
                return Err(format!(
                    "Python's zipfile cannot read {}:\n{}\nfix: the zip writer in xtask/src/zip.rs is broken",
                    path.display(),
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
            Err(e) => tried.push(format!("{python}: {e}")),
        }
    }
    Err(format!(
        "no Python to check the zip with ({})\nfix: install Python 3 (`python3` or `python` on PATH)",
        tried.join("; ")
    ))
}

/// Problems with a package zip as [`inspect`] saw it, against SolidCraft's install rules (one
/// plugin, `plugin.json` and its module at the top of the zip, intact entries) and the expected
/// id, module and version.
/// `extra` lists the files after plugin.json and the module, in order (the ribbon icons).
pub fn package_problems(info: &Value, id: &str, module: &str, extra: &[String], version: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let names: Vec<&str> = info["names"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut expected = vec!["plugin.json", module];
    expected.extend(extra.iter().map(String::as_str));
    if names != expected {
        problems.push(format!(
            "entries are {names:?}, expected {expected:?} at the top of the zip"
        ));
    }
    if !info["bad"].is_null() {
        problems.push(format!("entry {} fails its CRC check", info["bad"]));
    }
    if info["methods"] != serde_json::json!([0]) {
        problems.push(format!(
            "entries should be stored (method 0), found methods {}",
            info["methods"]
        ));
    }
    let manifest = &info["manifest"];
    if manifest["id"] != id {
        problems.push(format!("plugin.json id is {}, expected \"{id}\"", manifest["id"]));
    }
    if manifest["runtime"]["module"] != module {
        problems.push(format!(
            "runtime.module is {}, expected \"{module}\"",
            manifest["runtime"]["module"]
        ));
    }
    if manifest["version"] != version {
        problems.push(format!(
            "plugin.json version is {}, expected \"{version}\"",
            manifest["version"]
        ));
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(name: &str, files: &[(&str, Vec<u8>)]) -> Value {
        let dir = std::env::temp_dir().join(format!("xtask-zip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, build(files).unwrap()).unwrap();
        let info = inspect(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        info
    }

    const MANIFEST: &[u8] = br#"{"id": "acme", "version": "1.2.3", "runtime": {"module": "acme.wasm"}}"#;

    #[test]
    fn python_reads_what_we_write() {
        let info = written(
            "good.zip",
            &[
                ("plugin.json", MANIFEST.to_vec()),
                ("acme.wasm", vec![0, 97, 115, 109, 255]),
            ],
        );
        assert_eq!(info["names"], serde_json::json!(["plugin.json", "acme.wasm"]));
        assert!(info["bad"].is_null());
        assert_eq!(info["sha256"].as_str().map(str::len), Some(64));
        assert!(package_problems(&info, "acme", "acme.wasm", &[], "1.2.3").is_empty());
    }

    #[test]
    fn wrong_layouts_are_reported() {
        let info = written(
            "nested.zip",
            &[
                ("acme/plugin.json", MANIFEST.to_vec()),
                ("acme/acme.wasm", vec![1]),
                ("tests/x.json", b"{}".to_vec()),
            ],
        );
        let problems = package_problems(&info, "acme", "acme.wasm", &[], "1.2.3");
        assert!(problems.iter().any(|p| p.starts_with("entries are")), "{problems:?}");
        assert!(problems.iter().any(|p| p.contains("id is null")), "{problems:?}");

        let info = written("old.zip", &[("plugin.json", MANIFEST.to_vec()), ("acme.wasm", vec![1])]);
        let problems = package_problems(&info, "acme", "acme.wasm", &[], "2.0.0");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("version"));
    }

    #[test]
    fn icons_follow_the_module() {
        let icons = vec!["icons/acme.svg".to_owned()];
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"/>"#.to_vec();
        let info = written(
            "icons.zip",
            &[
                ("plugin.json", MANIFEST.to_vec()),
                ("acme.wasm", vec![1]),
                ("icons/acme.svg", svg),
            ],
        );
        assert!(package_problems(&info, "acme", "acme.wasm", &icons, "1.2.3").is_empty());

        let problems = package_problems(&info, "acme", "acme.wasm", &[], "1.2.3");
        assert!(problems.iter().any(|p| p.starts_with("entries are")), "{problems:?}");

        let info = written(
            "no-icons.zip",
            &[("plugin.json", MANIFEST.to_vec()), ("acme.wasm", vec![1])],
        );
        let problems = package_problems(&info, "acme", "acme.wasm", &icons, "1.2.3");
        assert!(problems.iter().any(|p| p.contains("icons/acme.svg")), "{problems:?}");
    }

    #[test]
    fn crc_matches_the_reference_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn archive_ends_with_the_end_record() {
        let zip = build(&[("a.txt", b"hi".to_vec())]).unwrap();
        assert_eq!(&zip[..4], &[0x50, 0x4b, 0x03, 0x04]);
        assert_eq!(&zip[zip.len() - 22..zip.len() - 18], &[0x50, 0x4b, 0x05, 0x06]);
    }
}
