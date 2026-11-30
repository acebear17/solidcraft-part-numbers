//! A small JSON Schema checker for the registry files, and the CI step that uses it.
//!
//! It knows only the keywords `schema/*.json` use and refuses any other, so a schema can never
//! say more than is checked. Written here instead of pulling in a validator crate: those bring
//! a large dependency tree, and some of it reaches for the network to resolve remote `$ref`s.

use crate::{Result, read_json, root};
use part_numbers_core::codes::{Code, CodeList, CodeStatus};
use part_numbers_core::counters::Counters;
use part_numbers_core::ids;
use part_numbers_core::record::{
    Action, HistoryEntry, Interchangeability, Link, LinkMeta, Record, SchemeRef, Status, Supersession,
};
use part_numbers_core::registry::{self as reg, Config, CountersFile, IndexBucket, Shard};
use part_numbers_core::scheme::{CharClass, CheckMethod, CounterScope, FieldKind, FreeRule, Scheme, Segment};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Keywords that only describe and are never checked.
const NOTES: &[&str] = &["$schema", "$id", "title", "description"];
/// Keywords the checker applies.
const RULES: &[&str] = &[
    "$defs",
    "$ref",
    "type",
    "properties",
    "required",
    "additionalProperties",
    "items",
    "enum",
    "const",
    "oneOf",
    "minimum",
    "maximum",
    "minLength",
    "maxLength",
    "pattern",
];

const CONFIG: &str = "config.schema.json";
const OWNER: &str = "owner.schema.json";
const COUNTERS: &str = "counters.schema.json";
const SHARD: &str = "shard.schema.json";
const BUCKET: &str = "index-bucket.schema.json";
const SCHEMAS: &[&str] = &[CONFIG, OWNER, COUNTERS, SHARD, BUCKET];

/// One loaded schema file.
pub struct Schema {
    name: String,
    root: Value,
}

impl Schema {
    /// Reads a schema and checks that it uses only known keywords and local `$ref`s.
    pub fn load(path: &Path) -> Result<Self> {
        let root = read_json(path)?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let schema = Self { name, root };
        schema.lint(&schema.root, "#")?;
        Ok(schema)
    }

    fn lint(&self, node: &Value, at: &str) -> Result {
        let Some(obj) = node.as_object() else {
            return Err(format!("{}: {at} is not a schema object", self.name));
        };
        for (key, sub) in obj {
            let here = format!("{at}/{key}");
            match key.as_str() {
                k if NOTES.contains(&k) => {}
                "$defs" | "properties" => {
                    let Some(map) = sub.as_object() else {
                        return Err(format!("{}: {here} must be an object", self.name));
                    };
                    for (name, s) in map {
                        self.lint(s, &format!("{here}/{name}"))?;
                    }
                }
                "items" => self.lint(sub, &here)?,
                "additionalProperties" if !sub.is_boolean() => self.lint(sub, &here)?,
                "oneOf" => {
                    let Some(list) = sub.as_array() else {
                        return Err(format!("{}: {here} must be an array", self.name));
                    };
                    for (i, s) in list.iter().enumerate() {
                        self.lint(s, &format!("{here}/{i}"))?;
                    }
                }
                "$ref" => {
                    self.resolve(sub)?;
                }
                "pattern" => {
                    let text = sub.as_str().unwrap_or_default();
                    regex_lite::Regex::new(text).map_err(|e| format!("{}: {here}: {e}", self.name))?;
                }
                k if RULES.contains(&k) => {}
                other => {
                    return Err(format!(
                        "{}: {here}: keyword {other:?} is not supported by the xtask checker\nfix: use only {RULES:?}",
                        self.name
                    ));
                }
            }
        }
        Ok(())
    }

    fn resolve(&self, reference: &Value) -> Result<&Value> {
        let name = reference
            .as_str()
            .and_then(|r| r.strip_prefix("#/$defs/"))
            .ok_or_else(|| format!("{}: only local \"#/$defs/...\" references are supported", self.name))?;
        self.root
            .get("$defs")
            .and_then(|d| d.get(name))
            .ok_or_else(|| format!("{}: $ref to unknown definition {name:?}", self.name))
    }

    /// The `schema_version`s this schema accepts, from its `const` or its `enum`.
    fn versions(&self) -> Vec<u64> {
        let version = self.root.pointer("/properties/schema_version");
        if let Some(one) = version.and_then(|v| v.get("const")).and_then(Value::as_u64) {
            return vec![one];
        }
        let list = version.and_then(|v| v.get("enum")).and_then(Value::as_array);
        list.into_iter().flatten().filter_map(Value::as_u64).collect()
    }

    /// Checks `value`; the error names the first place that does not match.
    pub fn validate(&self, value: &Value) -> Result {
        self.check(&self.root, value, "")
            .map_err(|e| format!("does not match {}: {e}", self.name))
    }

    fn check(&self, schema: &Value, value: &Value, at: &str) -> Result {
        let place = if at.is_empty() { "/" } else { at };
        if let Some(reference) = schema.get("$ref") {
            self.check(self.resolve(reference)?, value, at)?;
        }
        if let Some(kind) = schema.get("type").and_then(Value::as_str) {
            let ok = match kind {
                "object" => value.is_object(),
                "array" => value.is_array(),
                "string" => value.is_string(),
                "boolean" => value.is_boolean(),
                "integer" => value.is_u64() || value.is_i64(),
                "number" => value.is_number(),
                "null" => value.is_null(),
                _ => return Err(format!("{place}: unknown type {kind:?}")),
            };
            if !ok {
                return Err(format!("{place}: expected {kind}, found {value}"));
            }
        }
        if let Some(expected) = schema.get("const")
            && expected != value
        {
            return Err(format!("{place}: expected {expected}, found {value}"));
        }
        if let Some(choices) = schema.get("enum").and_then(Value::as_array)
            && !choices.contains(value)
        {
            return Err(format!(
                "{place}: {value} is not one of {}",
                Value::from(choices.clone())
            ));
        }
        if let Some(n) = value.as_f64() {
            if let Some(min) = schema.get("minimum").and_then(Value::as_f64)
                && n < min
            {
                return Err(format!("{place}: {value} is below {min}"));
            }
            if let Some(max) = schema.get("maximum").and_then(Value::as_f64)
                && n > max
            {
                return Err(format!("{place}: {value} is above {max}"));
            }
        }
        if let Some(text) = value.as_str() {
            let len = text.chars().count() as u64;
            if let Some(min) = schema.get("minLength").and_then(Value::as_u64)
                && len < min
            {
                return Err(format!("{place}: shorter than {min} characters"));
            }
            if let Some(max) = schema.get("maxLength").and_then(Value::as_u64)
                && len > max
            {
                return Err(format!("{place}: longer than {max} characters"));
            }
            if let Some(pattern) = schema.get("pattern").and_then(Value::as_str) {
                let re = regex_lite::Regex::new(pattern).map_err(|e| format!("{place}: {e}"))?;
                if !re.is_match(text) {
                    return Err(format!("{place}: {value} does not match {pattern:?}"));
                }
            }
        }
        if let Some(obj) = value.as_object() {
            self.check_object(schema, obj, at)?;
        }
        if let (Some(items), Some(list)) = (schema.get("items"), value.as_array()) {
            for (i, item) in list.iter().enumerate() {
                self.check(items, item, &format!("{at}/{i}"))?;
            }
        }
        if let Some(choices) = schema.get("oneOf").and_then(Value::as_array) {
            let results: Vec<Result> = choices.iter().map(|c| self.check(c, value, at)).collect();
            match results.iter().filter(|r| r.is_ok()).count() {
                1 => {}
                0 => {
                    let why: Vec<String> = results.into_iter().filter_map(std::result::Result::err).collect();
                    return Err(format!("{place}: matches none of the choices ({})", why.join("; ")));
                }
                n => return Err(format!("{place}: matches {n} choices, expected exactly one")),
            }
        }
        Ok(())
    }

    fn check_object(&self, schema: &Value, obj: &Map<String, Value>, at: &str) -> Result {
        let place = if at.is_empty() { "/" } else { at };
        let props = schema.get("properties").and_then(Value::as_object);
        if let Some(required) = schema.get("required").and_then(Value::as_array) {
            for key in required.iter().filter_map(Value::as_str) {
                if !obj.contains_key(key) {
                    return Err(format!("{place}: {key:?} is missing"));
                }
            }
        }
        for (key, item) in obj {
            let here = format!("{at}/{key}");
            if let Some(sub) = props.and_then(|p| p.get(key)) {
                self.check(sub, item, &here)?;
                continue;
            }
            match schema.get("additionalProperties") {
                Some(Value::Bool(false)) => return Err(format!("{place}: {key:?} is not allowed")),
                Some(Value::Bool(true)) | None => {}
                Some(sub) => self.check(sub, item, &here)?,
            }
        }
        Ok(())
    }
}

/// The CI step: schemas are sound and current, fixtures pass or fail as their folder says,
/// real serialized values still match the schemas, and a generated large registry fits.
pub fn check_registry_json() -> Result {
    let dir = root().join("schema");
    let mut schemas = BTreeMap::new();
    for name in SCHEMAS {
        let schema = Schema::load(&dir.join(name))?;
        // Only config.json has a second version, for the shared section (spec 6.5).
        let expected = if *name == CONFIG {
            vec![reg::SCHEMA_VERSION, reg::SHARED_CONFIG_VERSION]
        } else {
            vec![reg::SCHEMA_VERSION]
        };
        if schema.versions() != expected {
            return Err(format!(
                "schema/{name}: schema_version accepts {:?}, not {expected:?}\nfix: update schema/ with SCHEMA_VERSION and SHARED_CONFIG_VERSION",
                schema.versions()
            ));
        }
        schemas.insert(*name, schema);
    }
    let get = |name: &str| schemas.get(name).ok_or_else(|| format!("schema/{name} is missing"));
    println!("{} schemas use only supported keywords", schemas.len());

    check_samples(&get)?;
    check_fixtures(&get)?;
    check_large(&get)?;
    Ok(())
}

type Lookup<'a> = dyn Fn(&str) -> Result<&'a Schema> + 'a;

fn to_value<T: Serialize>(what: &str, value: &T) -> Result<Value> {
    serde_json::to_value(value).map_err(|e| format!("{what}: {e}"))
}

/// Serializes real values with every optional field and variant filled, and checks each
/// against its schema, so a field added to a struct but not to `schema/` fails here.
fn check_samples<'a>(get: &Lookup<'a>) -> Result {
    let mut config = Config::new();
    config.save_as_template = Some("{pn}_{rev}".into());
    config.book.schemes.push(Scheme {
        name: "Everything".into(),
        version: 1,
        segments: vec![
            Segment::Fixed { text: "X".into() },
            Segment::Code { list: "Area".into() },
            Segment::SubCode,
            Segment::Seq { digits: 4 },
            Segment::Field { field: FieldKind::Year },
            Segment::Free {
                rule: FreeRule {
                    min: 1,
                    max: 4,
                    chars: CharClass::Both,
                    regex: Some("^[A-Z]+$".into()),
                },
            },
            Segment::Check {
                method: CheckMethod::Mod11,
            },
        ],
        counter: CounterScope::PerCode,
    });
    let mut retired = Code::new("OLD", "Old code");
    retired.notes = Some("ACME only".into());
    retired.status = CodeStatus::Retired;
    config.book.code_lists.push(CodeList {
        name: "Extra".into(),
        codes: vec![Code::new("NEW", "New code").with(vec![retired])],
    });
    get(CONFIG)?
        .validate(&to_value("config", &config)?)
        .map_err(|e| format!("Config: {e}"))?;
    let mut shared = reg::Shared::new(500);
    for (slot, id) in [(1, "1"), (2, "2")] {
        shared
            .add(&id.repeat(32), &format!("ACME bench {slot}"), 100)
            .map_err(|e| format!("Shared: {e}"))?;
    }
    shared.retire(1).map_err(|e| format!("Shared: {e}"))?;
    shared.reserved = 750;
    config.schema_version = reg::SHARED_CONFIG_VERSION;
    config.shared = Some(shared);
    config.check().map_err(|e| format!("shared Config: {e}"))?;
    get(CONFIG)?
        .validate(&to_value("config", &config)?)
        .map_err(|e| format!("shared Config: {e}"))?;

    let mut shard = Shard::new(0);
    shard.put(full_record(0, 3));
    get(SHARD)?
        .validate(&to_value("shard", &shard)?)
        .map_err(|e| format!("Shard: {e}"))?;

    let mut counters = CountersFile::new();
    counters.next_id = 12;
    counters.counters = Counters(BTreeMap::from([("PRT".to_owned(), 11)]));
    get(COUNTERS)?
        .validate(&to_value("counters", &counters)?)
        .map_err(|e| format!("CountersFile: {e}"))?;

    let mut bucket = IndexBucket::new(reg::bucket_of("PRT-00001"));
    bucket.entries.insert("PRT-00001".into(), 0);
    get(BUCKET)?
        .validate(&to_value("bucket", &bucket)?)
        .map_err(|e| format!("IndexBucket: {e}"))?;

    let owner = json!({
        "schema_version": part_numbers_app::owner::OWNER_SCHEMA,
        "install_id": ids::install_id(1, "token", "ACME"),
        "since_ms": 1,
    });
    get(OWNER)?.validate(&owner).map_err(|e| format!("owner.json: {e}"))?;
    println!("serialized config, shard, counters, index and owner values match their schemas");
    Ok(())
}

/// A record with every optional field, both kinds of link and a history.
fn full_record(id: u64, history: usize) -> Record {
    let pn = format!("PRT-{:05}", id + 1);
    let meta = LinkMeta {
        interchangeability: Interchangeability::TwoWay,
        reason: "Cheaper".into(),
        at_ms: 1_767_225_600_000,
        by: "ACME designer".into(),
        use_old_stock_first: true,
    };
    let link = |to: u64| Link {
        id: to,
        meta: meta.clone(),
    };
    let history = (0..history)
        .map(|i| HistoryEntry {
            action: if i == 0 { Action::Issued } else { Action::Edited },
            at_ms: 1_767_225_600_000 + i as u64,
            by: "ACME designer".into(),
            note: format!("change {i}"),
        })
        .collect();
    Record {
        id,
        segments: vec!["PRT".into(), "-".into(), format!("{:05}", id + 1)],
        pn,
        record_type: "part".into(),
        scheme: SchemeRef {
            name: "Simple".into(),
            version: 1,
        },
        description: Some(format!("ACME bracket number {id}")),
        project: Some("ACME-1".into()),
        revision: Some("B.01".into()),
        status: Status::Active,
        manufacturer: Some("ACME".into()),
        mpn: Some("ACME-1000".into()),
        supplier: Some("ACME Supply".into()),
        file_ref: Some(format!("parts/{id}.scpart")),
        supersession: Supersession {
            supersedes: vec![link(id + 1_000)],
            superseded_by: vec![link(id + 2_000)],
        },
        history,
    }
}

/// How a fixture folder must behave.
#[derive(Clone, Copy, PartialEq)]
enum Expect {
    /// Matches its schema and decodes.
    Valid,
    /// Refused by `decode`, and also by the schema (wrong `schema_version`).
    WrongVersion,
    /// Refused by `decode`.
    Broken,
}

fn check_fixtures<'a>(get: &Lookup<'a>) -> Result {
    let dir = root().join("tests").join("fixtures");
    let mut cases = 0;
    let mut files = 0;
    let entries = fs::read_dir(&dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    let mut folders: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    folders.sort();
    for folder in folders {
        let name = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let expect = match name.as_str() {
            "small" => Expect::Valid,
            "old-version" | "newer-version" => Expect::WrongVersion,
            "corrupted" => Expect::Broken,
            _ => {
                return Err(format!(
                    "tests/fixtures/{name}: unknown fixture folder\nfix: use small, old-version, newer-version or corrupted"
                ));
            }
        };
        let registry = folder.join("registry");
        let mut paths = Vec::new();
        crate::json_files(&registry, &mut paths);
        paths.sort();
        if paths.is_empty() {
            return Err(format!("tests/fixtures/{name}/registry has no JSON files"));
        }
        let mut decoded = Decoded::default();
        for path in &paths {
            let rel = path
                .strip_prefix(&registry)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let shown = format!("tests/fixtures/{name}/registry/{rel}");
            check_fixture(get, expect, &rel, path, &mut decoded).map_err(|e| format!("{shown}: {e}"))?;
            files += 1;
        }
        if expect == Expect::Valid {
            decoded
                .cross_check()
                .map_err(|e| format!("tests/fixtures/{name}: {e}"))?;
        }
        cases += 1;
    }
    println!("{files} fixture files in {cases} fixture registries behave as expected");
    Ok(())
}

/// What the valid fixture decoded to, for the index and counter cross-checks.
#[derive(Default)]
struct Decoded {
    records: BTreeMap<u64, String>,
    index: BTreeMap<String, u64>,
    next_id: Option<u64>,
}

impl Decoded {
    fn cross_check(&self) -> Result {
        let by_pn: BTreeMap<String, u64> = self.records.iter().map(|(id, pn)| (pn.clone(), *id)).collect();
        if by_pn != self.index {
            return Err("the index buckets do not list exactly the records in the shards".into());
        }
        let next = self.records.keys().next_back().map_or(0, |id| id + 1);
        if self.next_id.is_some_and(|n| n < next) {
            return Err("counters.json next_id would reuse a record id".into());
        }
        Ok(())
    }
}

/// The schema and the core decoder for one registry file, by its path in the folder.
fn check_fixture<'a>(get: &Lookup<'a>, expect: Expect, rel: &str, path: &Path, out: &mut Decoded) -> Result {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let (schema, decoded): (&str, part_numbers_core::Result<()>) = if rel == reg::CONFIG_FILE {
        (CONFIG, reg::decode_config(&bytes).map(drop))
    } else if rel == part_numbers_app::owner::OWNER_FILE {
        let owner = reg::decode::<Value>(rel, &bytes).and_then(|v| {
            if ids::is_install_id(v["install_id"].as_str().unwrap_or_default()) {
                Ok(())
            } else {
                Err(part_numbers_core::Error::bad_file(rel, "install_id is malformed"))
            }
        });
        (OWNER, owner)
    } else if rel == reg::COUNTERS_FILE {
        let counters = reg::decode_counters(&bytes);
        if let Ok(c) = &counters {
            out.next_id = Some(c.next_id);
        }
        (COUNTERS, counters.map(drop))
    } else if let Some(shard) = shard_number(rel) {
        let decoded = reg::decode_shard(shard, &bytes);
        if let Ok(s) = &decoded {
            out.records.extend(s.records.iter().map(|r| (r.id, r.pn.clone())));
        }
        (SHARD, decoded.map(drop))
    } else if let Some(bucket) = bucket_number(rel) {
        let decoded = reg::decode_bucket(bucket, &bytes);
        if let Ok(b) = &decoded {
            out.index.extend(b.entries.iter().map(|(pn, id)| (pn.clone(), *id)));
        }
        (BUCKET, decoded.map(drop))
    } else {
        return Err("not a registry file name".into());
    };
    let matches = serde_json::from_slice::<Value>(&bytes)
        .map_err(|e| e.to_string())
        .and_then(|v| get(schema)?.validate(&v));
    match expect {
        Expect::Valid => {
            matches?;
            decoded.map_err(|e| format!("does not decode: {e}"))
        }
        Expect::WrongVersion if matches.is_ok() => Err(format!("should not match {schema}")),
        Expect::WrongVersion | Expect::Broken if decoded.is_ok() => Err("decoded, but should be refused".into()),
        Expect::WrongVersion | Expect::Broken => Ok(()),
    }
}

/// `records/000500-000999.json` is shard 1; anything else is `None`.
fn shard_number(rel: &str) -> Option<u64> {
    let name = rel.strip_prefix("records/")?.strip_suffix(".json")?;
    let first: u64 = name.split('-').next()?.parse().ok()?;
    let shard = first / reg::SHARD_SIZE;
    (reg::shard_path(shard) == rel).then_some(shard)
}

/// `index/3f.json` is bucket 63; anything else is `None`.
fn bucket_number(rel: &str) -> Option<u64> {
    let name = rel.strip_prefix("index/")?.strip_suffix(".json")?;
    let bucket = u64::from_str_radix(name, 16).ok()?;
    (bucket < reg::INDEX_BUCKETS && reg::index_path(bucket) == rel).then_some(bucket)
}

/// A generated registry of 2,000 full records: every file matches its schema, decodes, and
/// stays under the host's file limit.
fn check_large<'a>(get: &Lookup<'a>) -> Result {
    const RECORDS: u64 = 2_000;
    let mut shards: BTreeMap<u64, Shard> = BTreeMap::new();
    let mut buckets: BTreeMap<u64, IndexBucket> = BTreeMap::new();
    for id in 0..RECORDS {
        let record = full_record(id, 5);
        reg::check_record_size(&record).map_err(|e| format!("large registry: {e}"))?;
        let bucket = reg::bucket_of(&record.pn);
        buckets
            .entry(bucket)
            .or_insert_with(|| IndexBucket::new(bucket))
            .entries
            .insert(record.pn.clone(), id);
        let shard = reg::shard_of(id);
        shards.entry(shard).or_insert_with(|| Shard::new(shard)).put(record);
    }
    let mut largest = 0;
    for (n, shard) in &shards {
        let bytes = reg::encode_shard(shard).map_err(|e| format!("large registry: {e}"))?;
        largest = largest.max(bytes.len());
        let value: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        get(SHARD)?
            .validate(&value)
            .map_err(|e| format!("large shard {n}: {e}"))?;
        reg::decode_shard(*n, &bytes).map_err(|e| format!("large shard {n}: {e}"))?;
    }
    for (n, bucket) in &buckets {
        let bytes = reg::encode(&reg::index_path(*n), bucket).map_err(|e| format!("large registry: {e}"))?;
        largest = largest.max(bytes.len());
        let value: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        get(BUCKET)?
            .validate(&value)
            .map_err(|e| format!("large bucket {n}: {e}"))?;
        reg::decode_bucket(*n, &bytes).map_err(|e| format!("large bucket {n}: {e}"))?;
    }
    println!(
        "generated registry: {RECORDS} records in {} shards and {} index buckets, largest file {largest} bytes (limit {})",
        shards.len(),
        buckets.len(),
        reg::MAX_FILE_BYTES
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema(root: Value) -> Schema {
        let s = Schema {
            name: "test".into(),
            root,
        };
        s.lint(&s.root, "#").unwrap();
        s
    }

    #[test]
    fn unknown_keywords_are_refused() {
        let s = Schema {
            name: "test".into(),
            root: json!({"type": "object", "patternProperties": {}}),
        };
        assert!(s.lint(&s.root, "#").is_err());
        let s = Schema {
            name: "test".into(),
            root: json!({"$ref": "other.json#/x"}),
        };
        assert!(s.lint(&s.root, "#").is_err());
    }

    #[test]
    fn each_keyword_is_applied() {
        let s = schema(json!({
            "type": "object",
            "properties": {
                "v": { "const": 1 },
                "n": { "type": "integer", "minimum": 0, "maximum": 9 },
                "s": { "type": "string", "minLength": 1, "maxLength": 2, "pattern": "^[a-z]+$" },
                "e": { "enum": ["a", "b"] },
                "l": { "type": "array", "items": { "$ref": "#/$defs/kind" } },
                "m": { "type": "object", "additionalProperties": { "type": "boolean" } }
            },
            "required": ["v"],
            "additionalProperties": false,
            "$defs": {
                "kind": { "oneOf": [{ "const": "x" }, { "type": "integer" }] }
            }
        }));
        assert!(
            s.validate(&json!({"v": 1, "n": 3, "s": "ab", "e": "a", "l": ["x", 2], "m": {"k": true}}))
                .is_ok()
        );
        for bad in [
            json!({}),
            json!({"v": 2}),
            json!({"v": 1, "x": 0}),
            json!({"v": 1, "n": -1}),
            json!({"v": 1, "n": 10}),
            json!({"v": 1, "n": 1.5}),
            json!({"v": 1, "s": ""}),
            json!({"v": 1, "s": "abc"}),
            json!({"v": 1, "s": "A"}),
            json!({"v": 1, "e": "c"}),
            json!({"v": 1, "l": ["y"]}),
            json!({"v": 1, "m": {"k": 1}}),
            json!([]),
        ] {
            assert!(s.validate(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn file_names_map_to_shards_and_buckets() {
        assert_eq!(shard_number("records/000500-000999.json"), Some(1));
        assert_eq!(shard_number("records/000501-000999.json"), None);
        assert_eq!(bucket_number("index/3f.json"), Some(63));
        assert_eq!(bucket_number("index/3F.json"), None);
        assert_eq!(bucket_number("index/100.json"), None);
    }
}
