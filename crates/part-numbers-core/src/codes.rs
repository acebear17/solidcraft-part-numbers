//! Code lists (spec §3.3, §3.7): nested tables of short codes with descriptions.
//!
//! Codes are never deleted or reassigned once a list is in use; they are retired instead. The
//! [`check_list_change`] guard enforces that between two versions of a list.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Deepest nesting a code list may have.
pub const MAX_DEPTH: usize = 8;
/// Most codes in one list, counting every level.
pub const MAX_CODES: usize = 5000;
/// Longest code value.
pub const MAX_VALUE: usize = 8;
/// Longest description or note, in characters.
pub const MAX_DESCRIPTION: usize = 200;

/// Active codes show in pickers; retired codes only decode old numbers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodeStatus {
    #[default]
    Active,
    Retired,
}

/// One code and the codes that may follow it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Code {
    pub value: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default)]
    pub status: CodeStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Code>,
}

impl Code {
    /// An active code with no notes and no children.
    pub fn new(value: &str, description: &str) -> Self {
        Self {
            value: value.into(),
            description: description.into(),
            notes: None,
            status: CodeStatus::Active,
            children: Vec::new(),
        }
    }

    /// Builder: adds children.
    pub fn with(mut self, children: Vec<Code>) -> Self {
        self.children = children;
        self
    }
}

/// A named code list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeList {
    pub name: String,
    pub codes: Vec<Code>,
}

/// `[A-Z0-9]{1,8}`: what code values and type prefixes may look like.
pub fn is_code_value(value: &str) -> bool {
    !value.is_empty() && value.len() <= MAX_VALUE && value.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// Finds a code by value among siblings.
pub fn find<'a>(codes: &'a [Code], value: &str) -> Option<&'a Code> {
    codes.iter().find(|c| c.value == value)
}

impl CodeList {
    /// Checks values, descriptions, sibling uniqueness, depth and size.
    pub fn check(&self) -> Result<()> {
        let mut count = 0usize;
        check_level(&self.codes, 1, &mut count)
    }
}

fn check_level(codes: &[Code], depth: usize, count: &mut usize) -> Result<()> {
    if depth > MAX_DEPTH {
        return Err(Error::CodesTooDeep);
    }
    for (i, code) in codes.iter().enumerate() {
        *count = count.saturating_add(1);
        if *count > MAX_CODES {
            return Err(Error::TooManyCodes);
        }
        if !is_code_value(&code.value) {
            return Err(Error::CodeValue(code.value.clone()));
        }
        let long = |s: &str| s.chars().count() > MAX_DESCRIPTION;
        if code.description.trim().is_empty() || long(&code.description) || code.notes.as_deref().is_some_and(long) {
            return Err(Error::CodeDescription(code.value.clone()));
        }
        let earlier = codes.get(..i).unwrap_or_default();
        if earlier.iter().any(|c| c.value == code.value) {
            return Err(Error::DuplicateCode(code.value.clone()));
        }
        if !code.children.is_empty() {
            check_level(&code.children, depth.saturating_add(1), count)?;
        }
    }
    Ok(())
}

/// Checks that `new` keeps every code of `old` at the same place (§3.7): codes may be added,
/// retired, re-described or annotated, never removed. Retired codes may be re-activated.
pub fn check_list_change(old: &CodeList, new: &CodeList) -> Result<()> {
    new.check()?;
    keeps_all(&old.codes, &new.codes, "")
}

fn keeps_all(old: &[Code], new: &[Code], path: &str) -> Result<()> {
    for o in old {
        let here = if path.is_empty() {
            o.value.clone()
        } else {
            format!("{path}/{}", o.value)
        };
        let Some(n) = find(new, &o.value) else {
            return Err(Error::CodeRemoved(here));
        };
        keeps_all(&o.children, &n.children, &here)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list() -> CodeList {
        CodeList {
            name: "Area".into(),
            codes: vec![
                Code::new("ME", "Mechanical").with(vec![Code::new("10", "Fasteners")]),
                Code::new("EL", "Electrical"),
            ],
        }
    }

    #[test]
    fn code_values() {
        for (v, ok) in [
            ("ME", true),
            ("A1B2C3D4", true),
            ("", false),
            ("me", false),
            ("A-1", false),
            ("ABCDEFGHI", false),
            ("ÄB", false),
            (" A", false),
        ] {
            assert_eq!(is_code_value(v), ok, "{v:?}");
        }
    }

    #[test]
    fn list_checks() {
        assert!(list().check().is_ok());
        let mut dup = list();
        dup.codes.push(Code::new("ME", "Again"));
        assert_eq!(dup.check(), Err(Error::DuplicateCode("ME".into())));
        let mut blank = list();
        blank.codes[1].description = "  ".into();
        assert!(matches!(blank.check(), Err(Error::CodeDescription(_))));
        let mut long_note = list();
        long_note.codes[1].notes = Some("n".repeat(MAX_DESCRIPTION + 1));
        assert!(matches!(long_note.check(), Err(Error::CodeDescription(_))));
        // Same value under different parents is fine.
        let mut cousins = list();
        cousins.codes[1].children = vec![Code::new("10", "Cables")];
        assert!(cousins.check().is_ok());
    }

    #[test]
    fn depth_limit() {
        let mut code = Code::new("A", "leaf");
        for _ in 1..MAX_DEPTH {
            code = Code::new("A", "level").with(vec![code]);
        }
        let ok = CodeList {
            name: "Deep".into(),
            codes: vec![code.clone()],
        };
        assert!(ok.check().is_ok());
        let too_deep = CodeList {
            name: "Deep".into(),
            codes: vec![Code::new("A", "top").with(vec![code])],
        };
        assert_eq!(too_deep.check(), Err(Error::CodesTooDeep));
    }

    #[test]
    fn size_limit() {
        let codes = (0..=MAX_CODES).map(|i| Code::new(&format!("{i}"), "x")).collect();
        let big = CodeList {
            name: "Big".into(),
            codes,
        };
        assert_eq!(big.check(), Err(Error::TooManyCodes));
    }

    #[test]
    fn codes_are_retired_not_removed() {
        let old = list();
        let mut retired = list();
        retired.codes[0].children[0].status = CodeStatus::Retired;
        retired.codes[0].description = "Mechanical parts".into();
        retired.codes.push(Code::new("PK", "Packaging"));
        assert!(check_list_change(&old, &retired).is_ok());

        let mut removed = list();
        removed.codes[0].children.clear();
        assert_eq!(
            check_list_change(&old, &removed),
            Err(Error::CodeRemoved("ME/10".into()))
        );

        let mut moved = list();
        moved.codes.remove(1);
        assert_eq!(check_list_change(&old, &moved), Err(Error::CodeRemoved("EL".into())));
    }
}
