//! The ribbon icons in `part-numbers/icons/`: which ones plugin.json names, and whether the
//! folder matches. The drawing rules themselves (palette, strokes, allowed elements) are
//! SolidCraft's to check; `solidcraft-cli plugin check` warns about any image it refuses.

use serde_json::Value;
use std::collections::BTreeSet;

/// The folder inside the package, and so the prefix of every icon path in plugin.json.
pub const DIR: &str = "icons";
/// SolidCraft's limits for a plugin's images.
pub const MAX_ICONS: usize = 64;
pub const MAX_ICON_BYTES: usize = 64 * 1024;
/// SolidCraft's limit for a ribbon group's icon path.
const MAX_PATH: usize = 128;

/// Every icon path plugin.json names: ribbon group icons and `x-solidcraft-icon` anywhere.
pub fn referenced(manifest: &Value) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for group in manifest["runtime"]["ribbon_groups"].as_array().into_iter().flatten() {
        if let Some(icon) = group["icon"].as_str() {
            out.insert(icon.to_owned());
        }
    }
    collect(&manifest["runtime"]["entries"], &mut out);
    out
}

fn collect(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                match value.as_str() {
                    Some(icon) if key == "x-solidcraft-icon" => {
                        out.insert(icon.to_owned());
                    }
                    _ => collect(value, out),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|v| collect(v, out)),
        _ => {}
    }
}

/// Problems between the icons plugin.json names and the files in the folder, given as
/// (`icons/<name>.svg`, size in bytes).
pub fn problems(referenced: &BTreeSet<String>, files: &[(String, usize)]) -> Vec<String> {
    let mut problems = Vec::new();
    for path in referenced {
        let shape_ok = path.len() <= MAX_PATH
            && path.strip_prefix(&format!("{DIR}/")).is_some_and(|name| {
                name.strip_suffix(".svg").is_some_and(|stem| {
                    !stem.is_empty()
                        && stem
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                })
            });
        if !shape_ok {
            problems.push(format!(
                "icon `{path}`: use {DIR}/<lower_snake_case>.svg, at most {MAX_PATH} characters"
            ));
        } else if !files.iter().any(|(name, _)| name == path) {
            problems.push(format!(
                "icon `{path}` is named in plugin.json but missing from part-numbers/{DIR}/"
            ));
        }
    }
    for (name, size) in files {
        if !referenced.contains(name) {
            problems.push(format!(
                "part-numbers/{name} is not named in plugin.json; name it or delete it"
            ));
        }
        if *size > MAX_ICON_BYTES {
            problems.push(format!(
                "part-numbers/{name} is {size} bytes; SolidCraft takes at most {MAX_ICON_BYTES}"
            ));
        }
    }
    if files.len() > MAX_ICONS {
        problems.push(format!("{} icons; SolidCraft takes at most {MAX_ICONS}", files.len()));
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn group_and_entry_icons_are_found() {
        let manifest = json!({"runtime": {
            "ribbon_groups": [{"label": "ACME", "icon": "icons/acme.svg", "entries": ["a"]}],
            "entries": [{"name": "a", "input_schema": {
                "x-solidcraft-icon": "icons/a.svg",
                "properties": {"k": {"oneOf": [{"const": "x", "x-solidcraft-icon": "icons/x.svg"}]}}
            }}]
        }});
        assert_eq!(
            referenced(&manifest),
            set(&["icons/a.svg", "icons/acme.svg", "icons/x.svg"])
        );
    }

    #[test]
    fn folder_and_manifest_must_match() {
        let files = vec![("icons/a.svg".to_owned(), 900), ("icons/b.svg".to_owned(), 900)];
        assert!(problems(&set(&["icons/a.svg", "icons/b.svg"]), &files).is_empty());

        let found = problems(&set(&["icons/a.svg", "icons/c.svg", "art/A.png"]), &files);
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found.iter().any(|p| p.contains("`icons/c.svg` is named")));
        assert!(found.iter().any(|p| p.contains("`art/A.png`: use")));
        assert!(found.iter().any(|p| p.contains("icons/b.svg is not named")));
    }

    #[test]
    fn host_limits_are_checked() {
        let big = vec![("icons/a.svg".to_owned(), MAX_ICON_BYTES + 1)];
        let found = problems(&set(&["icons/a.svg"]), &big);
        assert!(found.iter().any(|p| p.contains("at most 65536")), "{found:?}");

        let many: Vec<(String, usize)> = (0..=MAX_ICONS).map(|i| (format!("icons/i{i}.svg"), 10)).collect();
        let names: BTreeSet<String> = many.iter().map(|(n, _)| n.clone()).collect();
        let found = problems(&names, &many);
        assert_eq!(
            found,
            vec![format!("{} icons; SolidCraft takes at most {MAX_ICONS}", MAX_ICONS + 1)]
        );
    }
}
