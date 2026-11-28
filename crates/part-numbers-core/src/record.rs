//! The record model (spec §2): record types, records, status, history and supersession links.
//!
//! These shapes are what the registry files hold (stage 3 adds the schema version and the JSON
//! Schema), so field names are chosen for the file format: snake_case, enums in lower case.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::strings as s;

/// Hidden internal running id (§2.2). Never shown as the part number.
pub type RecordId = u64;

/// Longest description, reason or note the core accepts, in characters.
pub const MAX_TEXT: usize = 1000;

/// Longest record type name, in characters.
pub const MAX_TYPE_NAME: usize = 40;

/// A record type (§2.1): Part, Assembly, Drawing, Purchased, Document, or a custom one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordType {
    /// Stable key, lower case (`part`). Records refer to their type by this key.
    pub key: String,
    /// Name shown to the user (`Part`). May be renamed.
    pub name: String,
    /// Prefix used by the `type` field segment (`PRT`).
    pub prefix: String,
    /// Whether records of this type normally have a CAD file.
    pub has_file: bool,
    /// Whether records of this type carry revisions (§4, Q58).
    pub revisions: bool,
    /// Disabled types are hidden from pickers; their records stay.
    pub enabled: bool,
    /// Default scheme for new numbers of this type (§3.6).
    pub scheme: String,
}

impl RecordType {
    fn new(key: &str, name: &str, prefix: &str, has_file: bool, revisions: bool) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            prefix: prefix.into(),
            has_file,
            revisions,
            enabled: true,
            scheme: crate::scheme::SIMPLE.into(),
        }
    }
}

/// The five default types of §2.1, all enabled, all on the "Simple" scheme.
pub fn default_types() -> Vec<RecordType> {
    vec![
        RecordType::new("part", s::TYPE_PART, "PRT", true, true),
        RecordType::new("assembly", s::TYPE_ASSEMBLY, "ASM", true, true),
        RecordType::new("drawing", s::TYPE_DRAWING, "DWG", true, true),
        RecordType::new("purchased", s::TYPE_PURCHASED, "PUR", false, false),
        RecordType::new("document", s::TYPE_DOCUMENT, "DOC", false, true),
    ]
}

/// Checks a type table: keys `[a-z0-9_]{1,32}`, prefixes `[A-Z0-9]{1,8}`, no duplicate keys or
/// prefixes (a duplicate prefix would make two types issue the same number), and names of
/// 1 to [`MAX_TYPE_NAME`] characters that are not blank. Whether each type's scheme exists is
/// checked by [`crate::scheme::SchemeBook::check_types`].
pub fn check_types(types: &[RecordType]) -> Result<()> {
    if types.len() > 64 {
        return Err(Error::TooManyTypes);
    }
    for (i, t) in types.iter().enumerate() {
        let key_ok = !t.key.is_empty()
            && t.key.len() <= 32
            && t.key
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !key_ok {
            return Err(Error::TypeKey(t.key.clone()));
        }
        if t.name.trim().is_empty() || t.name.chars().count() > MAX_TYPE_NAME {
            return Err(Error::TypeName(t.key.clone()));
        }
        if !crate::codes::is_code_value(&t.prefix) {
            return Err(Error::TypePrefix(t.prefix.clone()));
        }
        let earlier = types.get(..i).unwrap_or_default();
        if earlier.iter().any(|o| o.key == t.key || o.prefix == t.prefix) {
            return Err(Error::DuplicateType(t.key.clone()));
        }
    }
    Ok(())
}

/// Finds a type by key.
pub fn find_type<'a>(types: &'a [RecordType], key: &str) -> Result<&'a RecordType> {
    types
        .iter()
        .find(|t| t.key == key)
        .ok_or_else(|| Error::UnknownType(key.into()))
}

/// Record status (§2.2, §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Active,
    Superseded,
    Obsolete,
    Void,
}

/// Scheme name and version a number was issued with (§3.7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemeRef {
    pub name: String,
    pub version: u32,
}

/// How far a replacement can stand in for the old part (§5).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Interchangeability {
    TwoWay,
    #[default]
    OneWay,
    None,
}

/// Who did something and when (§8): display name and milliseconds since 1970.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub at_ms: u64,
    pub by: String,
}

/// What a supersede link carries (§5). Both ends store the same metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkMeta {
    pub interchangeability: Interchangeability,
    pub reason: String,
    pub at_ms: u64,
    pub by: String,
    #[serde(default)]
    pub use_old_stock_first: bool,
}

/// One end of a supersede link: the other record's id plus the metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub id: RecordId,
    #[serde(flatten)]
    pub meta: LinkMeta,
}

/// `supersedes` and `superseded_by` (§5), always kept in sync by [`crate::supersession`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Supersession {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub supersedes: Vec<Link>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub superseded_by: Vec<Link>,
}

impl Supersession {
    pub fn is_empty(&self) -> bool {
        self.supersedes.is_empty() && self.superseded_by.is_empty()
    }
}

/// What a history entry records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Issued,
    Edited,
    Revised,
    Released,
    Superseded,
    Supersedes,
    Obsoleted,
    Voided,
}

/// One append-only history line (§2.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub action: Action,
    pub at_ms: u64,
    pub by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// A registry record (§2.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub id: RecordId,
    pub pn: String,
    #[serde(rename = "type")]
    pub record_type: String,
    pub scheme: SchemeRef,
    /// The text of every scheme segment, in order; their concatenation is `pn`.
    pub segments: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Current revision label (§4); `None` when the type has revisions off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mpn: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supplier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Supersession::is_empty")]
    pub supersession: Supersession,
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
}

impl Record {
    /// Appends a history line.
    pub fn log(&mut self, action: Action, stamp: &Stamp, note: &str) {
        self.history.push(HistoryEntry {
            action,
            at_ms: stamp.at_ms,
            by: stamp.by.clone(),
            note: note.into(),
        });
    }
}

/// Checks free text the user typed (reason, note): at most [`MAX_TEXT`] characters.
pub fn check_text(text: &str) -> Result<()> {
    if text.chars().count() > MAX_TEXT {
        return Err(Error::TextTooLong);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_types_match_the_spec_table() {
        let types = default_types();
        check_types(&types).unwrap();
        let rows: Vec<_> = types
            .iter()
            .map(|t| (t.name.as_str(), t.prefix.as_str(), t.has_file, t.revisions))
            .collect();
        assert_eq!(
            rows,
            [
                ("Part", "PRT", true, true),
                ("Assembly", "ASM", true, true),
                ("Drawing", "DWG", true, true),
                ("Purchased", "PUR", false, false),
                ("Document", "DOC", false, true),
            ]
        );
    }

    type Edit = Box<dyn Fn(&mut Vec<RecordType>)>;

    #[test]
    fn type_table_checks() {
        let ok = default_types();
        let cases: Vec<(&str, Edit)> = vec![
            ("empty key", Box::new(|t| t[0].key.clear())),
            ("upper key", Box::new(|t| t[0].key = "Part".into())),
            ("lower prefix", Box::new(|t| t[0].prefix = "prt".into())),
            ("long prefix", Box::new(|t| t[0].prefix = "ABCDEFGHI".into())),
            ("duplicate key", Box::new(|t| t[1].key = "part".into())),
            ("duplicate prefix", Box::new(|t| t[1].prefix = "PRT".into())),
            ("non-ascii prefix", Box::new(|t| t[0].prefix = "PRÜ".into())),
            ("empty name", Box::new(|t| t[0].name.clear())),
            ("blank name", Box::new(|t| t[0].name = "  ".into())),
            ("long name", Box::new(|t| t[0].name = "n".repeat(MAX_TYPE_NAME + 1))),
            (
                "too many types",
                Box::new(|t| {
                    let extra: Vec<RecordType> = (0..64)
                        .map(|i| RecordType::new(&format!("t{i}"), "T", &format!("T{i}"), true, true))
                        .collect();
                    t.extend(extra);
                }),
            ),
        ];
        for (name, edit) in cases {
            let mut types = ok.clone();
            edit(&mut types);
            assert!(check_types(&types).is_err(), "{name}");
        }
    }

    #[test]
    fn record_round_trips_through_json() {
        let mut r = Record {
            id: 7,
            pn: "PRT-00007".into(),
            record_type: "part".into(),
            scheme: SchemeRef {
                name: "Simple".into(),
                version: 1,
            },
            segments: vec!["PRT".into(), "-".into(), "00007".into()],
            description: Some("Bracket".into()),
            project: None,
            revision: Some("01".into()),
            status: Status::Active,
            manufacturer: None,
            mpn: None,
            supplier: None,
            file_ref: None,
            supersession: Supersession::default(),
            history: vec![],
        };
        r.log(
            Action::Issued,
            &Stamp {
                at_ms: 5,
                by: "ACME designer".into(),
            },
            "",
        );
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains("\"type\":\"part\""));
        assert!(!json.contains("supersession"));
        let back: Record = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn text_limit() {
        assert!(check_text(&"x".repeat(MAX_TEXT)).is_ok());
        assert!(check_text(&"é".repeat(MAX_TEXT + 1)).is_err());
    }
}
