//! Revision labels (spec §4): drafts `01`, `02` …, releases `A`, `B` …, and `B.01` for a draft
//! after a release. The revision is stored next to the part number, never inside it.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::record::{Action, Record, RecordType, Stamp};

/// Longest release label (`YYYY` is the last one).
pub const MAX_LETTERS: usize = 4;
/// Highest draft number.
pub const MAX_DRAFT: u32 = 999;
/// Letters skipped by default (§4): they read like digits or other letters.
pub const DEFAULT_SKIP: &str = "IOQSXZ";

/// Revision settings, one per registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevisionRules {
    /// Letters never used in release labels, upper case.
    pub skip: String,
}

impl Default for RevisionRules {
    fn default() -> Self {
        Self {
            skip: DEFAULT_SKIP.into(),
        }
    }
}

impl RevisionRules {
    /// The allowed letters in order. At least two must remain.
    pub fn alphabet(&self) -> Result<Vec<char>> {
        if !self.skip.chars().all(|c| c.is_ascii_uppercase()) {
            return Err(Error::SkipList);
        }
        let letters: Vec<char> = ('A'..='Z').filter(|c| !self.skip.contains(*c)).collect();
        if letters.len() < 2 {
            return Err(Error::SkipList);
        }
        Ok(letters)
    }
}

/// A parsed revision label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Revision {
    /// `01`: not yet released.
    Draft(u32),
    /// `A`: released.
    Released(String),
    /// `B.01`: draft of the next release `next`.
    Pending { next: String, draft: u32 },
}

impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Draft(n) => write!(f, "{n:02}"),
            Self::Released(l) => f.write_str(l),
            Self::Pending { next, draft } => write!(f, "{next}.{draft:02}"),
        }
    }
}

fn parse_draft(s: &str) -> Option<u32> {
    if s.len() < 2 || s.len() > 3 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok().filter(|n| (1..=MAX_DRAFT).contains(n))
}

fn is_letters(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_LETTERS && s.bytes().all(|b| b.is_ascii_uppercase())
}

impl Revision {
    /// The label of a new record: draft `01`.
    pub fn first() -> Self {
        Self::Draft(1)
    }

    /// Parses a stored label. Letters that are skipped now are accepted (old labels stay valid).
    pub fn parse(label: &str) -> Result<Self> {
        let bad = || Error::Revision(label.into());
        if let Some(n) = parse_draft(label) {
            return Ok(Self::Draft(n));
        }
        if is_letters(label) {
            return Ok(Self::Released(label.into()));
        }
        let (next, draft) = label.split_once('.').ok_or_else(bad)?;
        let draft = parse_draft(draft).ok_or_else(bad)?;
        if !is_letters(next) {
            return Err(bad());
        }
        Ok(Self::Pending {
            next: next.into(),
            draft,
        })
    }

    /// What editing a record does to its revision.
    pub fn edit(&self, rules: &RevisionRules) -> Result<Self> {
        let bump = |n: u32| {
            n.checked_add(1)
                .filter(|n| *n <= MAX_DRAFT)
                .ok_or_else(|| Error::Revision(self.to_string()))
        };
        Ok(match self {
            Self::Draft(n) => Self::Draft(bump(*n)?),
            Self::Released(l) => Self::Pending {
                next: next_letters(l, rules)?,
                draft: 1,
            },
            Self::Pending { next, draft } => Self::Pending {
                next: next.clone(),
                draft: bump(*draft)?,
            },
        })
    }

    /// What Release does: the latest draft becomes the release letter.
    pub fn release(&self, rules: &RevisionRules) -> Result<Self> {
        match self {
            Self::Draft(_) => {
                let first = rules.alphabet()?.first().copied().ok_or(Error::SkipList)?;
                Ok(Self::Released(first.to_string()))
            }
            Self::Pending { next, .. } => Ok(Self::Released(next.clone())),
            Self::Released(_) => Err(Error::NothingToRelease),
        }
    }
}

/// The release label after `label`: bijective counting over the allowed letters (A … Y, AA …).
/// A label holding a letter that is skipped now still advances to the next allowed label.
pub fn next_letters(label: &str, rules: &RevisionRules) -> Result<String> {
    let alphabet = rules.alphabet()?;
    let too_far = || Error::Revision(label.into());
    if !is_letters(label) {
        return Err(too_far());
    }
    let (min, max) = match (alphabet.first(), alphabet.last()) {
        (Some(a), Some(b)) => (*a, *b),
        _ => return Err(Error::SkipList),
    };
    let chars: Vec<char> = label.chars().collect();

    // An old label with a now-skipped letter: move that letter up to the next allowed one.
    if let Some(p) = chars.iter().position(|c| !alphabet.contains(c)) {
        let prefix: Vec<char> = chars.get(..p).unwrap_or_default().to_vec();
        let fill = chars.len().saturating_sub(p).saturating_sub(1);
        let current = chars.get(p).copied().unwrap_or(max);
        let out = match alphabet.iter().find(|a| **a > current) {
            Some(up) => {
                let mut v = prefix;
                v.push(*up);
                v.extend(std::iter::repeat_n(min, fill));
                v
            }
            None => {
                let mut v = increment(&prefix, &alphabet, min, max);
                v.extend(std::iter::repeat_n(min, fill + 1));
                v
            }
        };
        return finish(out, too_far);
    }
    finish(increment(&chars, &alphabet, min, max), too_far)
}

fn finish(out: Vec<char>, too_far: impl Fn() -> Error) -> Result<String> {
    if out.len() > MAX_LETTERS {
        return Err(too_far());
    }
    Ok(out.into_iter().collect())
}

/// Bijective +1 over `alphabet` (every char of `digits` must be in it). Empty → `[min]`.
fn increment(digits: &[char], alphabet: &[char], min: char, max: char) -> Vec<char> {
    let mut out = digits.to_vec();
    for slot in out.iter_mut().rev() {
        if *slot == max {
            *slot = min;
            continue;
        }
        let pos = alphabet.iter().position(|a| a == slot);
        if let Some(next) = pos.and_then(|i| alphabet.get(i + 1)) {
            *slot = *next;
            return out;
        }
    }
    out.insert(0, min);
    out
}

/// The answer to "Can the new version replace the old one everywhere it's used?" (§4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Suggestion {
    NewRevision,
    NewNumber,
}

/// Suggests a new revision when the change is interchangeable and the type has revisions;
/// otherwise a new number and a supersede link. The user always confirms.
pub fn suggest_change(interchangeable: bool, revisions_on: bool) -> Suggestion {
    if interchangeable && revisions_on {
        Suggestion::NewRevision
    } else {
        Suggestion::NewNumber
    }
}

fn current(record: &Record, record_type: &RecordType) -> Result<Revision> {
    if !record_type.revisions {
        return Err(Error::RevisionsOff);
    }
    match &record.revision {
        Some(label) => Revision::parse(label),
        None => Ok(Revision::first()),
    }
}

/// Applies an edit to a record's revision and logs it.
pub fn edit_record(record: &mut Record, record_type: &RecordType, rules: &RevisionRules, stamp: &Stamp) -> Result<()> {
    let next = current(record, record_type)?.edit(rules)?;
    let label = next.to_string();
    record.revision = Some(label.clone());
    record.log(Action::Revised, stamp, &label);
    Ok(())
}

/// Releases a record's latest draft and logs it.
pub fn release_record(
    record: &mut Record,
    record_type: &RecordType,
    rules: &RevisionRules,
    stamp: &Stamp,
) -> Result<()> {
    let next = current(record, record_type)?.release(rules)?;
    let label = next.to_string();
    record.revision = Some(label.clone());
    record.log(Action::Released, stamp, &label);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> RevisionRules {
        RevisionRules::default()
    }

    #[test]
    fn letter_sequence() {
        let rows = [
            ("A", "B"),
            ("H", "J"),
            ("N", "P"),
            ("P", "R"),
            ("R", "T"),
            ("W", "Y"),
            ("Y", "AA"),
            ("AH", "AJ"),
            ("AY", "BA"),
            ("YY", "AAA"),
            // Old labels holding a letter that is skipped now.
            ("I", "J"),
            ("Z", "AA"),
            ("AS", "AT"),
            ("AZ", "BA"),
            ("YZ", "AAA"),
            ("IA", "JA"),
            ("AIY", "AJA"),
        ];
        for (from, want) in rows {
            assert_eq!(next_letters(from, &rules()).unwrap(), want, "{from}");
        }
        assert!(next_letters("YYYY", &rules()).is_err());
        assert!(next_letters("", &rules()).is_err());
        assert!(next_letters("a", &rules()).is_err());
        assert!(next_letters("É", &rules()).is_err());
    }

    #[test]
    fn custom_skip_list() {
        let none = RevisionRules { skip: String::new() };
        assert_eq!(next_letters("H", &none).unwrap(), "I");
        assert_eq!(next_letters("Z", &none).unwrap(), "AA");
        let bad = RevisionRules { skip: "abc".into() };
        assert_eq!(bad.alphabet(), Err(Error::SkipList));
        let all_but_one = RevisionRules {
            skip: "ABCDEFGHIJKLMNOPQRSTUVWXY".into(),
        };
        assert_eq!(all_but_one.alphabet(), Err(Error::SkipList));
    }

    #[test]
    fn draft_edit_release_flow() {
        let r = rules();
        let mut rev = Revision::first();
        let mut labels = vec![rev.to_string()];
        for step in ["edit", "release", "edit", "edit", "release", "edit"] {
            rev = if step == "edit" { rev.edit(&r) } else { rev.release(&r) }.unwrap();
            labels.push(rev.to_string());
        }
        assert_eq!(labels, ["01", "02", "A", "B.01", "B.02", "B", "C.01"]);
        assert_eq!(Revision::parse("B").unwrap().release(&r), Err(Error::NothingToRelease));
    }

    #[test]
    fn parsing() {
        for (label, ok) in [
            ("01", true),
            ("999", true),
            ("B.01", true),
            ("AB.12", true),
            ("I", true), // skipped now, still a valid old label
            ("", false),
            ("1", false),
            ("00", false),
            ("1000", false),
            ("b", false),
            ("B.", false),
            (".01", false),
            ("B.1", false),
            ("ABCDE", false),
            ("Ä", false),
            ("B.01.02", false),
        ] {
            assert_eq!(Revision::parse(label).is_ok(), ok, "{label:?}");
        }
        for label in ["01", "A", "B.01", "AA.999"] {
            assert_eq!(Revision::parse(label).unwrap().to_string(), label);
        }
        assert!(Revision::Draft(MAX_DRAFT).edit(&rules()).is_err());
    }

    #[test]
    fn suggestion() {
        assert_eq!(suggest_change(true, true), Suggestion::NewRevision);
        assert_eq!(suggest_change(false, true), Suggestion::NewNumber);
        assert_eq!(suggest_change(true, false), Suggestion::NewNumber);
    }
}
