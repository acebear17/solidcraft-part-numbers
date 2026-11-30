//! Numbering schemes (spec §3): segments, validation, issuing, manual entry, decoding and the
//! shipped presets.
//!
//! A number is stored with the text of every segment (`Record::segments`), so decoding never
//! has to re-parse it. Only manual entry (§3.8) parses a typed string, and that parse is bounded.

use serde::{Deserialize, Serialize};

use crate::codes::{self, Code, CodeList, CodeStatus};
use crate::counters::{Block, Counters};
use crate::error::{Error, Result};
use crate::record::{RecordType, SchemeRef, check_types};
use crate::strings;

/// Name of the default scheme (§3.1).
pub const SIMPLE: &str = "Simple";
/// Name of the made-up example scheme (§3.10).
pub const MEANINGFUL: &str = "Meaningful";

/// Longest part number any scheme may produce.
pub const MAX_PN: usize = 64;
/// Most segments in one scheme.
pub const MAX_SEGMENTS: usize = 16;
/// Longest free-entry value.
pub const MAX_FREE: u8 = 32;
/// Longest free-entry regular expression.
pub const MAX_REGEX: usize = 256;
/// Longest scheme name.
pub const MAX_NAME: usize = 40;
/// Longest fixed-text segment.
pub const MAX_FIXED: usize = 16;
/// Most entries (scheme versions plus code lists) in one book.
pub const MAX_SCHEMES: usize = 256;
/// Most steps the manual-entry parser may take before giving up.
const PARSE_BUDGET: u32 = 20_000;

/// A record field used as a segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldKind {
    /// The record type's prefix (`PRT`).
    Type,
    /// The record's project code, `[A-Z0-9]{1,8}`.
    Project,
    /// The four-digit year (UTC) the number is issued; needs the clock.
    Year,
}

/// Which characters a free-entry value may hold. Letters are always upper case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CharClass {
    Letters,
    Digits,
    Both,
}

/// A free-entry rule (§3.4): simple builder plus an optional regular expression.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreeRule {
    pub min: u8,
    pub max: u8,
    pub chars: CharClass,
    /// Must match the whole value. Checked in addition to the simple rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regex: Option<String>,
}

/// Check-digit method (§3.2), computed over the digits of everything before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckMethod {
    /// Mod 10, Luhn.
    Luhn,
    /// Mod 11, weights 2…7 from the right; a remainder of 10 is written `X`.
    Mod11,
}

/// One scheme segment (§3.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Segment {
    Fixed {
        text: String,
    },
    /// A code from the top level of a code list.
    Code {
        list: String,
    },
    /// A code from the children of the code picked just before.
    SubCode,
    /// The running number, zero-padded to `digits`.
    Seq {
        digits: u8,
    },
    Field {
        field: FieldKind,
    },
    Free {
        rule: FreeRule,
    },
    Check {
        method: CheckMethod,
    },
}

/// Counter scope (§3.5).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CounterScope {
    #[default]
    Shared,
    PerCode,
}

/// One version of a named scheme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scheme {
    pub name: String,
    pub version: u32,
    pub segments: Vec<Segment>,
    #[serde(default)]
    pub counter: CounterScope,
}

/// What the user chose when asking for a new number.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inputs {
    /// One value per `Code` / `SubCode` segment, in order.
    pub codes: Vec<String>,
    /// One value per `Free` segment, in order.
    pub free: Vec<String>,
    pub project: Option<String>,
    /// The record type's prefix.
    pub type_prefix: String,
    /// Clock time in ms (0 = no clock).
    pub now_ms: u64,
}

/// A built number: the label, its segment texts, and the counter it used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    pub pn: String,
    pub segments: Vec<String>,
    /// Counter key and running number, when the scheme has a running number.
    pub seq: Option<(String, u64)>,
}

fn check_name(name: &str) -> Result<()> {
    let ok = !name.trim().is_empty()
        && name.trim() == name
        && name.chars().count() <= MAX_NAME
        && !name.contains('/')
        && !name.chars().any(char::is_control);
    if ok {
        Ok(())
    } else {
        Err(Error::SchemeName(name.into()))
    }
}

fn check_fixed(text: &str) -> Result<()> {
    let ok = !text.is_empty() && text.len() <= MAX_FIXED && text.bytes().all(|b| b.is_ascii_graphic());
    if ok { Ok(()) } else { Err(Error::FixedText(text.into())) }
}

fn is_project(value: &str) -> bool {
    codes::is_code_value(value)
}

impl FreeRule {
    fn check(&self) -> Result<()> {
        if self.min == 0 || self.min > self.max || self.max > MAX_FREE {
            return Err(Error::FreeLength);
        }
        if let Some(re) = &self.regex {
            compile(re)?;
        }
        Ok(())
    }

    /// Whether `value` passes the simple rule and the regular expression.
    pub fn accepts(&self, value: &str) -> bool {
        let len = value.len();
        let class_ok = value.bytes().all(|b| match self.chars {
            CharClass::Letters => b.is_ascii_uppercase(),
            CharClass::Digits => b.is_ascii_digit(),
            CharClass::Both => b.is_ascii_uppercase() || b.is_ascii_digit(),
        });
        if len < usize::from(self.min) || len > usize::from(self.max) || !class_ok {
            return false;
        }
        match &self.regex {
            None => true,
            Some(re) => compile(re).is_ok_and(|r| r.is_match(value)),
        }
    }
}

fn compile(pattern: &str) -> Result<regex_lite::Regex> {
    if pattern.len() > MAX_REGEX {
        return Err(Error::RegexTooLong);
    }
    regex_lite::RegexBuilder::new(&format!("^(?:{pattern})$"))
        .size_limit(1 << 16)
        .nest_limit(16)
        .build()
        .map_err(|e| Error::Regex(e.to_string()))
}

/// The check character for `payload` (its non-digits are ignored). `None` when it has no digits.
pub fn check_char(method: CheckMethod, payload: &str) -> Option<char> {
    let digits: Vec<u32> = payload.chars().filter_map(|c| c.to_digit(10)).collect();
    if digits.is_empty() {
        return None;
    }
    match method {
        CheckMethod::Luhn => {
            let sum: u32 = digits
                .iter()
                .rev()
                .enumerate()
                .map(|(i, d)| {
                    if i % 2 == 0 {
                        let x = d * 2;
                        if x > 9 { x - 9 } else { x }
                    } else {
                        *d
                    }
                })
                .fold(0u32, u32::wrapping_add);
            char::from_digit((10 - sum % 10) % 10, 10)
        }
        CheckMethod::Mod11 => {
            let sum: u32 = digits
                .iter()
                .rev()
                .enumerate()
                .map(|(i, d)| d * (u32::try_from(i % 6).unwrap_or(0) + 2))
                .fold(0u32, u32::wrapping_add);
            match (11 - sum % 11) % 11 {
                10 => Some('X'),
                r => char::from_digit(r, 10),
            }
        }
    }
}

/// The code list a book holds under `name`.
fn list<'a>(lists: &'a [CodeList], name: &str) -> Result<&'a CodeList> {
    lists
        .iter()
        .find(|l| l.name == name)
        .ok_or_else(|| Error::UnknownCodeList(name.into()))
}

impl Segment {
    /// The longest text this segment can produce.
    fn max_len(&self) -> usize {
        match self {
            Self::Fixed { text } => text.len(),
            Self::Code { .. } | Self::SubCode => codes::MAX_VALUE,
            Self::Seq { digits } => usize::from(*digits),
            Self::Field { field: FieldKind::Year } => 4,
            Self::Field { .. } => codes::MAX_VALUE,
            Self::Free { rule } => usize::from(rule.max),
            Self::Check { .. } => 1,
        }
    }

    fn makes_digits(&self) -> bool {
        match self {
            Self::Seq { .. } | Self::Field { field: FieldKind::Year } => true,
            Self::Free { rule } => rule.chars == CharClass::Digits,
            _ => false,
        }
    }
}

impl Scheme {
    /// This scheme's name and version, for a record.
    pub fn reference(&self) -> SchemeRef {
        SchemeRef {
            name: self.name.clone(),
            version: self.version,
        }
    }

    /// Checks the scheme against the book's code lists.
    pub fn check(&self, lists: &[CodeList]) -> Result<()> {
        check_name(&self.name)?;
        if self.version == 0 {
            return Err(Error::SchemeVersion {
                name: self.name.clone(),
                expected: 1,
            });
        }
        if self.segments.is_empty() {
            return Err(Error::SchemeEmpty);
        }
        if self.segments.len() > MAX_SEGMENTS {
            return Err(Error::SchemeTooLong);
        }
        let total: usize = self.segments.iter().map(Segment::max_len).sum();
        if total > MAX_PN {
            return Err(Error::SchemeTooLong);
        }
        let seqs = self
            .segments
            .iter()
            .filter(|s| matches!(s, Segment::Seq { .. }))
            .count();
        if seqs > 1 {
            return Err(Error::SchemeTwoSequences);
        }
        let has_free = self.segments.iter().any(|s| matches!(s, Segment::Free { .. }));
        if seqs == 0 && !has_free {
            return Err(Error::SchemeNotUnique);
        }
        let last = self.segments.len() - 1;
        let mut code_before = false;
        for (i, segment) in self.segments.iter().enumerate() {
            match segment {
                Segment::Fixed { text } => check_fixed(text)?,
                Segment::Code { list: name } => {
                    list(lists, name)?;
                    code_before = true;
                }
                Segment::SubCode if !code_before => return Err(Error::SubCodeWithoutParent),
                Segment::SubCode => {}
                Segment::Seq { digits } => {
                    if !(1..=12).contains(digits) {
                        return Err(Error::SequenceDigits(*digits));
                    }
                }
                Segment::Field { .. } => {}
                Segment::Free { rule } => rule.check()?,
                Segment::Check { .. } => {
                    if i != last {
                        return Err(Error::CheckNotLast);
                    }
                    if !self.segments.iter().any(Segment::makes_digits) {
                        return Err(Error::CheckWithoutDigits);
                    }
                }
            }
            // A sub-code must follow a code directly (fixed text may sit between).
            if !matches!(segment, Segment::Code { .. } | Segment::SubCode | Segment::Fixed { .. }) {
                code_before = false;
            }
        }
        Ok(())
    }

    /// The counter key for a number with these code values before its running number.
    fn counter_key(&self, codes_before_seq: &[String]) -> String {
        match self.counter {
            CounterScope::Shared => self.name.clone(),
            CounterScope::PerCode => {
                let mut key = self.name.clone();
                for c in codes_before_seq {
                    key.push('/');
                    key.push_str(c);
                }
                key
            }
        }
    }

    /// The counter key and running number of a stored number, from its segment texts. `None`
    /// when the scheme has no running number or the texts do not fit it.
    pub fn seq_of(&self, texts: &[String]) -> Option<(String, u64)> {
        if texts.len() != self.segments.len() {
            return None;
        }
        let mut codes_before_seq = Vec::new();
        for (segment, text) in self.segments.iter().zip(texts) {
            match segment {
                Segment::Code { .. } | Segment::SubCode => codes_before_seq.push(text.clone()),
                Segment::Seq { .. } => {
                    let n: u64 = text.parse().ok()?;
                    return (n > 0).then(|| (self.counter_key(&codes_before_seq), n));
                }
                _ => {}
            }
        }
        None
    }

    /// Digits of the running number, or `None` for a scheme without one.
    pub fn seq_digits(&self) -> Option<u8> {
        self.segments.iter().find_map(|s| match s {
            Segment::Seq { digits } => Some(*digits),
            _ => None,
        })
    }

    /// Builds a number, reading the running number from `counters` within `block`.
    fn build(&self, lists: &[CodeList], inputs: &Inputs, counters: &Counters, block: Block) -> Result<Built> {
        let mut texts: Vec<String> = Vec::with_capacity(self.segments.len());
        let mut code_values = inputs.codes.iter();
        let mut free_values = inputs.free.iter();
        let mut children: &[Code] = &[];
        let mut parent = String::new();
        let mut codes_before_seq: Vec<String> = Vec::new();
        let mut seq_at = None;
        let mut seq = None;
        for (i, segment) in self.segments.iter().enumerate() {
            let text = match segment {
                Segment::Fixed { text } => text.clone(),
                Segment::Code { .. } | Segment::SubCode => {
                    let pool = match segment {
                        Segment::Code { list: name } => list(lists, name)?.codes.as_slice(),
                        _ if children.is_empty() => return Err(Error::NoChildCodes(parent)),
                        _ => children,
                    };
                    let value = code_values.next().ok_or(Error::MissingCode)?;
                    let code = codes::find(pool, value).ok_or_else(|| Error::UnknownCode(value.clone()))?;
                    if code.status == CodeStatus::Retired {
                        return Err(Error::RetiredCode(value.clone()));
                    }
                    children = &code.children;
                    parent = value.clone();
                    if seq_at.is_none() {
                        codes_before_seq.push(value.clone());
                    }
                    value.clone()
                }
                Segment::Seq { digits } => {
                    seq_at = Some(i);
                    String::new() // filled in below, once the key is known
                        + &format!("{:0width$}", 0, width = usize::from(*digits))
                }
                Segment::Field { field: FieldKind::Type } => {
                    if !codes::is_code_value(&inputs.type_prefix) {
                        return Err(Error::TypePrefix(inputs.type_prefix.clone()));
                    }
                    inputs.type_prefix.clone()
                }
                Segment::Field {
                    field: FieldKind::Project,
                } => {
                    let p = inputs.project.as_ref().ok_or(Error::MissingProject)?;
                    if !is_project(p) {
                        return Err(Error::Project(p.clone()));
                    }
                    p.clone()
                }
                Segment::Field { field: FieldKind::Year } => {
                    format!("{:04}", crate::time::year_from_ms(inputs.now_ms)?)
                }
                Segment::Free { rule } => {
                    let value = free_values.next().ok_or(Error::MissingFree)?;
                    if !rule.accepts(value) {
                        return Err(Error::FreeRejected(value.clone()));
                    }
                    value.clone()
                }
                Segment::Check { method } => {
                    let payload: String = texts.concat();
                    check_char(*method, &payload)
                        .ok_or_else(|| Error::CheckDigit(payload.clone()))?
                        .to_string()
                }
            };
            if let (true, Some(digits)) = (seq_at == Some(i), self.seq_digits()) {
                let key = self.counter_key(&codes_before_seq);
                let n = counters.peek_in(&key, digits, block)?;
                let padded = format!("{n:0width$}", width = usize::from(digits));
                texts.push(padded);
                seq = Some((key, n));
                continue;
            }
            texts.push(text);
        }
        Ok(Built {
            pn: texts.concat(),
            segments: texts,
            seq,
        })
    }

    /// The number the next issue would get, without taking it.
    pub fn preview(&self, lists: &[CodeList], inputs: &Inputs, counters: &Counters) -> Result<Built> {
        self.build(lists, inputs, counters, Block::WHOLE)
    }

    /// The number the next issue from `block` would get, without taking it.
    pub fn preview_in(&self, lists: &[CodeList], inputs: &Inputs, counters: &Counters, block: Block) -> Result<Built> {
        self.build(lists, inputs, counters, block)
    }

    /// Issues a number: builds it, then takes the running number. On error nothing changes.
    pub fn issue(&self, lists: &[CodeList], inputs: &Inputs, counters: &mut Counters) -> Result<Built> {
        self.issue_in(lists, inputs, counters, Block::WHOLE)
    }

    /// Issues a number with its running number taken from `block` (spec §6.5).
    pub fn issue_in(
        &self,
        lists: &[CodeList],
        inputs: &Inputs,
        counters: &mut Counters,
        block: Block,
    ) -> Result<Built> {
        let built = self.build(lists, inputs, counters, block)?;
        if let (Some((key, _)), Some(digits)) = (&built.seq, self.seq_digits()) {
            counters.take_in(key, digits, block)?;
        }
        Ok(built)
    }

    /// Validates a typed number against this scheme (§3.8) and splits it into segments. The
    /// caller still checks uniqueness, then calls [`Counters::observe`] with `seq`.
    pub fn parse_manual(&self, lists: &[CodeList], type_prefix: &str, input: &str) -> Result<Built> {
        let no_match = || Error::NoMatch(input.into());
        if input.is_empty() || input.len() > MAX_PN || !input.is_ascii() {
            return Err(no_match());
        }
        let mut parser = Parser {
            scheme: self,
            lists,
            type_prefix,
            input: input.as_bytes(),
            steps: 0,
            found: Vec::new(),
            count: 0,
        };
        let mut path = Vec::with_capacity(self.segments.len());
        parser.walk(0, 0, &[], &mut path)?;
        if parser.count > 1 {
            return Err(Error::Ambiguous(input.into()));
        }
        if parser.count == 0 {
            return Err(no_match());
        }
        let texts = parser.found;
        self.validate_parsed(lists, &texts)?;

        let mut codes_before_seq = Vec::new();
        let mut seq = None;
        for (segment, text) in self.segments.iter().zip(&texts) {
            match segment {
                Segment::Code { .. } | Segment::SubCode if seq.is_none() => codes_before_seq.push(text.clone()),
                Segment::Seq { .. } => {
                    let n: u64 = text.parse().map_err(|_| no_match())?;
                    if n == 0 {
                        return Err(no_match());
                    }
                    seq = Some((self.counter_key(&codes_before_seq), n));
                }
                _ => {}
            }
        }
        Ok(Built {
            pn: input.into(),
            segments: texts,
            seq,
        })
    }

    /// Checks codes are active and the check digit is right, for a parsed manual number.
    fn validate_parsed(&self, lists: &[CodeList], texts: &[String]) -> Result<()> {
        let mut children: &[Code] = &[];
        for (i, (segment, text)) in self.segments.iter().zip(texts).enumerate() {
            match segment {
                Segment::Code { .. } | Segment::SubCode => {
                    let pool = match segment {
                        Segment::Code { list: name } => list(lists, name)?.codes.as_slice(),
                        _ => children,
                    };
                    let code = codes::find(pool, text).ok_or_else(|| Error::UnknownCode(text.clone()))?;
                    if code.status == CodeStatus::Retired {
                        return Err(Error::RetiredCode(text.clone()));
                    }
                    children = &code.children;
                }
                Segment::Check { method } => {
                    let payload = texts.get(..i).unwrap_or_default().concat();
                    if check_char(*method, &payload).map(String::from) != Some(text.clone()) {
                        return Err(Error::CheckDigit(text.clone()));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Explains a stored number (§3.9), e.g. "Electrical › Connectors · #1".
    pub fn explain(&self, lists: &[CodeList], types: &[RecordType], segments: &[String]) -> Result<String> {
        if segments.len() != self.segments.len() {
            return Err(Error::Segments);
        }
        let mut path: Vec<String> = Vec::new();
        let mut parts: Vec<String> = Vec::new();
        let mut children: &[Code] = &[];
        for (segment, text) in self.segments.iter().zip(segments) {
            match segment {
                Segment::Code { .. } | Segment::SubCode => {
                    let pool = match segment {
                        Segment::Code { list: name } => list(lists, name).map(|l| l.codes.as_slice()).unwrap_or(&[]),
                        _ => children,
                    };
                    match codes::find(pool, text) {
                        Some(code) => {
                            path.push(code.description.clone());
                            children = &code.children;
                        }
                        None => {
                            path.push(text.clone());
                            children = &[];
                        }
                    }
                }
                Segment::Seq { .. } => {
                    let n = text.trim_start_matches('0');
                    parts.push(strings::explain_seq(if n.is_empty() { "0" } else { n }));
                }
                Segment::Field { field: FieldKind::Type } => {
                    let name = types
                        .iter()
                        .find(|t| t.prefix == *text)
                        .map_or(text.as_str(), |t| t.name.as_str());
                    parts.insert(0, name.to_string());
                }
                Segment::Field {
                    field: FieldKind::Project,
                } => parts.push(strings::explain_project(text)),
                Segment::Field { field: FieldKind::Year } => parts.push(text.clone()),
                Segment::Free { .. } => parts.push(text.clone()),
                Segment::Fixed { .. } | Segment::Check { .. } => {}
            }
        }
        if !path.is_empty() {
            parts.insert(0, path.join(strings::EXPLAIN_CODE_SEPARATOR));
        }
        Ok(parts.join(strings::EXPLAIN_SEPARATOR))
    }
}

/// Bounded backtracking parser for manual entry: counts whole-input parses, stopping at two.
struct Parser<'a> {
    scheme: &'a Scheme,
    lists: &'a [CodeList],
    type_prefix: &'a str,
    input: &'a [u8],
    steps: u32,
    found: Vec<String>,
    count: u8,
}

impl Parser<'_> {
    fn walk(&mut self, seg: usize, pos: usize, children: &[Code], path: &mut Vec<String>) -> Result<()> {
        self.steps = self.steps.saturating_add(1);
        if self.steps > PARSE_BUDGET {
            return Err(Error::NumberTooComplex);
        }
        if self.count > 1 {
            return Ok(());
        }
        let rest = self.input.get(pos..).unwrap_or_default();
        let Some(segment) = self.scheme.segments.get(seg) else {
            if rest.is_empty() {
                self.count = self.count.saturating_add(1);
                if self.count == 1 {
                    self.found = path.clone();
                }
            }
            return Ok(());
        };
        let text = |len: usize| rest.get(..len).and_then(|b| std::str::from_utf8(b).ok());
        match segment {
            Segment::Code { .. } | Segment::SubCode => {
                let pool: &[Code] = match segment {
                    Segment::Code { list: name } => list(self.lists, name)?.codes.as_slice(),
                    _ => children,
                };
                for code in pool {
                    if rest.starts_with(code.value.as_bytes()) {
                        path.push(code.value.clone());
                        self.walk(seg + 1, pos + code.value.len(), &code.children, path)?;
                        path.pop();
                    }
                }
            }
            _ => {
                let lengths: Vec<usize> = match segment {
                    Segment::Fixed { text } => vec![text.len()],
                    Segment::Seq { digits } => vec![usize::from(*digits)],
                    Segment::Field { field: FieldKind::Type } => vec![self.type_prefix.len()],
                    Segment::Field { field: FieldKind::Year } => vec![4],
                    Segment::Field {
                        field: FieldKind::Project,
                    } => (1..=codes::MAX_VALUE).collect(),
                    Segment::Free { rule } => (usize::from(rule.min)..=usize::from(rule.max)).collect(),
                    Segment::Check { .. } => vec![1],
                    Segment::Code { .. } | Segment::SubCode => vec![],
                };
                for len in lengths {
                    let Some(t) = text(len) else { continue };
                    let ok = match segment {
                        Segment::Fixed { text } => t == text,
                        Segment::Seq { .. } | Segment::Field { field: FieldKind::Year } => {
                            t.bytes().all(|b| b.is_ascii_digit())
                        }
                        Segment::Field { field: FieldKind::Type } => t == self.type_prefix,
                        Segment::Field {
                            field: FieldKind::Project,
                        } => is_project(t),
                        Segment::Free { rule } => rule.accepts(t),
                        Segment::Check { .. } => t.bytes().all(|b| b.is_ascii_digit() || b == b'X'),
                        Segment::Code { .. } | Segment::SubCode => false,
                    };
                    if ok {
                        path.push(t.to_string());
                        self.walk(seg + 1, pos + len, children, path)?;
                        path.pop();
                    }
                }
            }
        }
        Ok(())
    }
}

/// Every scheme version and code list of a registry (§3.6, §3.7).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemeBook {
    pub schemes: Vec<Scheme>,
    #[serde(default)]
    pub code_lists: Vec<CodeList>,
}

impl SchemeBook {
    /// The latest version of `name`: what new numbers follow.
    pub fn latest(&self, name: &str) -> Result<&Scheme> {
        self.schemes
            .iter()
            .filter(|s| s.name == name)
            .max_by_key(|s| s.version)
            .ok_or_else(|| Error::UnknownScheme(name.into(), 0))
    }

    /// A specific version, for decoding numbers issued with it.
    pub fn get(&self, name: &str, version: u32) -> Result<&Scheme> {
        self.schemes
            .iter()
            .find(|s| s.name == name && s.version == version)
            .ok_or_else(|| Error::UnknownScheme(name.into(), version))
    }

    /// Names of all schemes, in first-seen order.
    pub fn names(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for s in &self.schemes {
            if !out.contains(&s.name.as_str()) {
                out.push(&s.name);
            }
        }
        out
    }

    /// Adds a new version (or a new scheme at version 1). Old versions never change.
    pub fn add_version(&mut self, scheme: Scheme) -> Result<()> {
        let expected = self.latest(&scheme.name).map_or(1, |s| s.version.saturating_add(1));
        if scheme.version != expected {
            return Err(Error::SchemeVersion {
                name: scheme.name,
                expected,
            });
        }
        if self.schemes.len() >= MAX_SCHEMES {
            return Err(Error::TooManySchemes);
        }
        scheme.check(&self.code_lists)?;
        self.schemes.push(scheme);
        Ok(())
    }

    /// Adds or updates a code list. An update may only add, retire or re-describe codes.
    pub fn set_code_list(&mut self, new: CodeList) -> Result<()> {
        new.check()?;
        match self.code_lists.iter_mut().find(|l| l.name == new.name) {
            Some(old) => {
                codes::check_list_change(old, &new)?;
                *old = new;
            }
            None => {
                check_name(&new.name)?;
                if self.code_lists.len() >= MAX_SCHEMES {
                    return Err(Error::TooManySchemes);
                }
                self.code_lists.push(new);
            }
        }
        Ok(())
    }

    /// Checks a whole book read from the registry: every scheme valid, versions 1…n with no
    /// gaps or duplicates, code lists valid with unique names.
    pub fn check(&self) -> Result<()> {
        if self.schemes.len() > MAX_SCHEMES || self.code_lists.len() > MAX_SCHEMES {
            return Err(Error::TooManySchemes);
        }
        for (i, l) in self.code_lists.iter().enumerate() {
            check_name(&l.name)?;
            l.check()?;
            if self
                .code_lists
                .get(..i)
                .unwrap_or_default()
                .iter()
                .any(|o| o.name == l.name)
            {
                return Err(Error::UnknownCodeList(l.name.clone()));
            }
        }
        for name in self.names() {
            let mut versions: Vec<u32> = self
                .schemes
                .iter()
                .filter(|s| s.name == name)
                .map(|s| s.version)
                .collect();
            versions.sort_unstable();
            for (i, v) in versions.iter().enumerate() {
                let expected = u32::try_from(i).map_or(u32::MAX, |i| i.saturating_add(1));
                if *v != expected {
                    return Err(Error::SchemeVersion {
                        name: name.into(),
                        expected,
                    });
                }
            }
        }
        for s in &self.schemes {
            s.check(&self.code_lists)?;
        }
        Ok(())
    }

    /// Checks a type table against this book: the table itself ([`check_types`]) and that every
    /// type's default scheme exists.
    pub fn check_types(&self, types: &[RecordType]) -> Result<()> {
        check_types(types)?;
        for t in types {
            self.latest(&t.scheme)?;
        }
        Ok(())
    }

    /// The shipped presets (§3.10): "Simple" and the made-up "Meaningful" example.
    pub fn presets() -> Self {
        let area = CodeList {
            name: strings::PRESET_AREA.into(),
            codes: vec![
                Code::new("ME", strings::PRESET_MECHANICAL).with(vec![
                    Code::new("10", strings::PRESET_FASTENERS),
                    Code::new("20", strings::PRESET_BRACKETS),
                    Code::new("30", strings::PRESET_SHAFTS),
                ]),
                Code::new("EL", strings::PRESET_ELECTRICAL).with(vec![
                    Code::new("10", strings::PRESET_CABLES),
                    Code::new("20", strings::PRESET_CONNECTORS),
                    Code::new("30", strings::PRESET_MOTORS),
                ]),
                Code::new("PK", strings::PRESET_PACKAGING).with(vec![
                    Code::new("10", strings::PRESET_BOXES),
                    Code::new("20", strings::PRESET_LABELS),
                ]),
            ],
        };
        let simple = Scheme {
            name: SIMPLE.into(),
            version: 1,
            segments: vec![
                Segment::Field { field: FieldKind::Type },
                Segment::Fixed { text: "-".into() },
                Segment::Seq { digits: 5 },
            ],
            counter: CounterScope::Shared,
        };
        let meaningful = Scheme {
            name: MEANINGFUL.into(),
            version: 1,
            segments: vec![
                Segment::Code {
                    list: strings::PRESET_AREA.into(),
                },
                Segment::SubCode,
                Segment::Fixed { text: "-".into() },
                Segment::Seq { digits: 6 },
            ],
            counter: CounterScope::PerCode,
        };
        Self {
            schemes: vec![simple, meaningful],
            code_lists: vec![area],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::default_types;

    fn inputs(prefix: &str, codes: &[&str]) -> Inputs {
        Inputs {
            codes: codes.iter().map(|c| (*c).to_string()).collect(),
            type_prefix: prefix.into(),
            now_ms: 1_798_761_600_000, // 2027-01-01
            ..Inputs::default()
        }
    }

    fn scheme(segments: Vec<Segment>) -> Scheme {
        Scheme {
            name: "Test".into(),
            version: 1,
            segments,
            counter: CounterScope::Shared,
        }
    }

    fn seq(digits: u8) -> Segment {
        Segment::Seq { digits }
    }

    fn fixed(text: &str) -> Segment {
        Segment::Fixed { text: text.into() }
    }

    fn free(min: u8, max: u8, chars: CharClass, regex: Option<&str>) -> Segment {
        Segment::Free {
            rule: FreeRule {
                min,
                max,
                chars,
                regex: regex.map(Into::into),
            },
        }
    }

    #[test]
    fn presets_are_valid() {
        SchemeBook::presets().check().unwrap();
        let book = SchemeBook::presets();
        let mut types = crate::record::default_types();
        book.check_types(&types).unwrap();
        types[0].scheme = MEANINGFUL.into();
        book.check_types(&types).unwrap();
        types[0].scheme = "Missing".into();
        assert!(book.check_types(&types).is_err());
    }

    #[test]
    fn simple_shares_one_counter() {
        let book = SchemeBook::presets();
        let simple = book.latest(SIMPLE).unwrap();
        let mut c = Counters::default();
        let a = simple.issue(&book.code_lists, &inputs("PRT", &[]), &mut c).unwrap();
        let b = simple.issue(&book.code_lists, &inputs("ASM", &[]), &mut c).unwrap();
        assert_eq!(a.pn, "PRT-00001");
        assert_eq!(b.pn, "ASM-00002");
        assert_eq!(a.segments, ["PRT", "-", "00001"]);
        let types = default_types();
        assert_eq!(
            simple.explain(&book.code_lists, &types, &b.segments).unwrap(),
            "Assembly · #2"
        );
    }

    #[test]
    fn meaningful_counts_per_code() {
        let book = SchemeBook::presets();
        let m = book.latest(MEANINGFUL).unwrap();
        let mut c = Counters::default();
        let issue = |c: &mut Counters, codes: &[&str]| m.issue(&book.code_lists, &inputs("PRT", codes), c);
        assert_eq!(issue(&mut c, &["EL", "20"]).unwrap().pn, "EL20-000001");
        assert_eq!(issue(&mut c, &["EL", "20"]).unwrap().pn, "EL20-000002");
        assert_eq!(issue(&mut c, &["EL", "10"]).unwrap().pn, "EL10-000001");
        let built = issue(&mut c, &["ME", "30"]).unwrap();
        assert_eq!(built.seq, Some(("Meaningful/ME/30".to_string(), 1)));
        let explained = m.explain(
            &book.code_lists,
            &default_types(),
            &["EL".into(), "20".into(), "-".into(), "000001".into()],
        );
        assert_eq!(explained.unwrap(), "Electrical › Connectors · #1");
    }

    #[test]
    fn issuing_refusals_change_nothing() {
        let mut book = SchemeBook::presets();
        let mut area = book.code_lists[0].clone();
        area.codes[2].status = CodeStatus::Retired;
        book.set_code_list(area).unwrap();
        let m = book.latest(MEANINGFUL).unwrap().clone();
        let mut c = Counters::default();
        let rows: [(&[&str], Error); 5] = [
            (&[], Error::MissingCode),
            (&["EL"], Error::MissingCode),
            (&["XX", "10"], Error::UnknownCode("XX".into())),
            (&["EL", "99"], Error::UnknownCode("99".into())),
            (&["PK", "10"], Error::RetiredCode("PK".into())),
        ];
        for (codes, want) in rows {
            assert_eq!(
                m.issue(&book.code_lists, &inputs("PRT", codes), &mut c),
                Err(want),
                "{codes:?}"
            );
        }
        assert!(c.0.is_empty());
    }

    #[test]
    fn fields_free_and_year() {
        let s = scheme(vec![
            Segment::Field {
                field: FieldKind::Project,
            },
            fixed("-"),
            Segment::Field { field: FieldKind::Year },
            fixed("-"),
            free(3, 3, CharClass::Letters, None),
            seq(3),
        ]);
        s.check(&[]).unwrap();
        let mut i = inputs("PRT", &[]);
        let mut c = Counters::default();
        assert_eq!(s.issue(&[], &i, &mut c), Err(Error::MissingProject));
        i.project = Some("P1".into());
        assert_eq!(s.issue(&[], &i, &mut c), Err(Error::MissingFree));
        i.free = vec!["ab1".into()];
        assert_eq!(s.issue(&[], &i, &mut c), Err(Error::FreeRejected("ab1".into())));
        i.free = vec!["ABC".into()];
        assert_eq!(s.issue(&[], &i, &mut c).unwrap().pn, "P1-2027-ABC001");
        i.now_ms = 0;
        assert_eq!(s.issue(&[], &i, &mut c), Err(Error::ClockUnavailable));
        i.now_ms = 1;
        i.project = Some("p 1".into());
        assert_eq!(s.issue(&[], &i, &mut c), Err(Error::Project("p 1".into())));
    }

    #[test]
    fn scheme_checks() {
        let lists = SchemeBook::presets().code_lists;
        let code = Segment::Code { list: "Area".into() };
        let check = Segment::Check {
            method: CheckMethod::Luhn,
        };
        let rows: Vec<(Vec<Segment>, Error)> = vec![
            (vec![], Error::SchemeEmpty),
            (vec![fixed("A")], Error::SchemeNotUnique),
            (vec![seq(3), seq(3)], Error::SchemeTwoSequences),
            (vec![seq(0)], Error::SequenceDigits(0)),
            (vec![seq(13)], Error::SequenceDigits(13)),
            (vec![fixed(""), seq(3)], Error::FixedText(String::new())),
            (vec![fixed("A B"), seq(3)], Error::FixedText("A B".into())),
            (vec![fixed("Ä"), seq(3)], Error::FixedText("Ä".into())),
            (vec![check.clone(), seq(3)], Error::CheckNotLast),
            (
                vec![free(2, 2, CharClass::Letters, None), check.clone()],
                Error::CheckWithoutDigits,
            ),
            (vec![Segment::SubCode, seq(3)], Error::SubCodeWithoutParent),
            (
                vec![code.clone(), seq(3), Segment::SubCode],
                Error::SubCodeWithoutParent,
            ),
            (
                vec![Segment::Code { list: "Nope".into() }, seq(3)],
                Error::UnknownCodeList("Nope".into()),
            ),
            (vec![free(0, 2, CharClass::Both, None)], Error::FreeLength),
            (vec![free(3, 2, CharClass::Both, None)], Error::FreeLength),
            (vec![free(1, 33, CharClass::Both, None)], Error::FreeLength),
            (
                vec![free(1, 2, CharClass::Both, Some(&"A".repeat(257)))],
                Error::RegexTooLong,
            ),
            (
                vec![seq(12), seq(12), seq(12), seq(12), seq(12), seq(12)],
                Error::SchemeTooLong,
            ),
            ((0..17).map(|_| fixed("-")).collect(), Error::SchemeTooLong),
        ];
        for (segments, want) in rows {
            let s = scheme(segments.clone());
            assert_eq!(s.check(&lists), Err(want), "{segments:?}");
        }
        assert!(matches!(
            scheme(vec![free(1, 2, CharClass::Both, Some("(["))]).check(&lists),
            Err(Error::Regex(_))
        ));
        // A huge repetition is refused by the size limit, not compiled.
        assert!(
            scheme(vec![free(1, 2, CharClass::Both, Some("(?:A{1000}){1000}"))])
                .check(&lists)
                .is_err()
        );
        for bad in ["", " Simple", "A/B", "a\u{7}", &"n".repeat(41)] {
            let mut s = scheme(vec![seq(3)]);
            s.name = bad.into();
            assert_eq!(s.check(&lists), Err(Error::SchemeName(bad.into())), "{bad:?}");
        }
    }

    #[test]
    fn check_digits() {
        assert_eq!(check_char(CheckMethod::Luhn, "7992739871"), Some('3'));
        assert_eq!(check_char(CheckMethod::Luhn, "PRT-0000"), Some('0'));
        assert_eq!(check_char(CheckMethod::Mod11, "123456"), Some('0'));
        assert_eq!(check_char(CheckMethod::Mod11, "1234"), Some('3'));
        assert_eq!(check_char(CheckMethod::Mod11, "5"), Some('1'));
        assert_eq!(check_char(CheckMethod::Mod11, "6"), Some('X'));
        assert_eq!(check_char(CheckMethod::Luhn, "ABC"), None);

        let s = scheme(vec![
            fixed("N"),
            seq(10),
            Segment::Check {
                method: CheckMethod::Luhn,
            },
        ]);
        let mut c = Counters::default();
        c.observe("Test", 7_992_739_870);
        assert_eq!(s.issue(&[], &inputs("PRT", &[]), &mut c).unwrap().pn, "N79927398713");
        assert!(s.parse_manual(&[], "PRT", "N79927398713").is_ok());
        assert_eq!(
            s.parse_manual(&[], "PRT", "N79927398714"),
            Err(Error::CheckDigit("4".into()))
        );
    }

    #[test]
    fn manual_entry() {
        let book = SchemeBook::presets();
        let lists = &book.code_lists;
        let m = book.latest(MEANINGFUL).unwrap();
        let ok = m.parse_manual(lists, "PRT", "EL20-000123").unwrap();
        assert_eq!(ok.segments, ["EL", "20", "-", "000123"]);
        assert_eq!(ok.seq, Some(("Meaningful/EL/20".to_string(), 123)));
        let simple = book.latest(SIMPLE).unwrap();
        assert_eq!(
            simple.parse_manual(lists, "PRT", "PRT-00042").unwrap().seq,
            Some(("Simple".into(), 42))
        );

        let refused = [
            "",
            "EL20-00012",   // too short
            "EL20-0001234", // too long
            "EL99-000123",  // no such child
            "XX20-000123",
            "el20-000123",
            "EL20_000123",
            "EL20-000000", // running number 0 is never issued
            "ÉL20-000123",
            "EL20-00012\u{0}",
        ];
        for input in refused {
            assert!(m.parse_manual(lists, "PRT", input).is_err(), "{input:?}");
        }
        assert!(m.parse_manual(lists, "PRT", &"A".repeat(10_000)).is_err());
        assert!(simple.parse_manual(lists, "ASM", "PRT-00042").is_err());
    }

    #[test]
    fn seq_of_stored_numbers() {
        let book = SchemeBook::presets();
        let texts = |t: &[&str]| t.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        let m = book.latest(MEANINGFUL).unwrap();
        assert_eq!(
            m.seq_of(&texts(&["EL", "20", "-", "000123"])),
            Some(("Meaningful/EL/20".into(), 123))
        );
        let simple = book.latest(SIMPLE).unwrap();
        assert_eq!(
            simple.seq_of(&texts(&["PRT", "-", "00042"])),
            Some(("Simple".into(), 42))
        );
        assert_eq!(simple.seq_of(&texts(&["PRT", "-", "00000"])), None);
        assert_eq!(simple.seq_of(&texts(&["PRT-00042"])), None);
        assert_eq!(simple.seq_of(&texts(&["PRT", "-", "4x"])), None);
    }

    #[test]
    fn manual_entry_ambiguity_and_budget() {
        let lists = vec![CodeList {
            name: "L".into(),
            codes: vec![
                Code::new("A", "a"),
                Code::new("AA", "aa"),
                Code::new("B", "b"),
                Code::new("AB", "ab"),
            ],
        }];
        let code = || Segment::Code { list: "L".into() };
        let s = scheme(vec![code(), code(), seq(2)]);
        s.check(&lists).unwrap();
        assert_eq!(
            s.parse_manual(&lists, "PRT", "AAB01"),
            Err(Error::Ambiguous("AAB01".into()))
        );
        assert_eq!(
            s.parse_manual(&lists, "PRT", "BB01").unwrap().segments,
            ["B", "B", "01"]
        );

        // Many variable-length free segments: refused within the step budget, not hung.
        let wide: Vec<Segment> = (0..8).map(|_| free(1, 7, CharClass::Letters, None)).collect();
        let s = scheme(wide);
        s.check(&lists).unwrap();
        let r = s.parse_manual(&lists, "PRT", &format!("{}1", "A".repeat(56)));
        assert!(matches!(
            r,
            Err(Error::NumberTooComplex | Error::NoMatch(_) | Error::Ambiguous(_))
        ));
    }

    #[test]
    fn retired_codes_still_decode() {
        let mut book = SchemeBook::presets();
        let mut area = book.code_lists[0].clone();
        area.codes[1].children[1].status = CodeStatus::Retired;
        book.set_code_list(area).unwrap();
        let m = book.latest(MEANINGFUL).unwrap();
        let segments: Vec<String> = ["EL", "20", "-", "000007"].map(String::from).to_vec();
        assert_eq!(
            m.explain(&book.code_lists, &[], &segments).unwrap(),
            "Electrical › Connectors · #7"
        );
        assert_eq!(
            m.parse_manual(&book.code_lists, "PRT", "EL20-000007"),
            Err(Error::RetiredCode("20".into()))
        );
        assert_eq!(m.explain(&book.code_lists, &[], &segments[..2]), Err(Error::Segments));
    }

    #[test]
    fn versions() {
        let mut book = SchemeBook::presets();
        let mut v2 = book.latest(SIMPLE).unwrap().clone();
        v2.version = 3;
        assert_eq!(
            book.add_version(v2.clone()),
            Err(Error::SchemeVersion {
                name: SIMPLE.into(),
                expected: 2
            })
        );
        v2.version = 2;
        v2.segments[2] = seq(6);
        book.add_version(v2).unwrap();
        assert_eq!(book.latest(SIMPLE).unwrap().version, 2);
        assert_eq!(book.get(SIMPLE, 1).unwrap().segments[2], seq(5));
        assert!(book.get(SIMPLE, 9).is_err());
        assert!(book.latest("Nope").is_err());
        book.check().unwrap();

        let mut gap = book.clone();
        gap.schemes.retain(|s| !(s.name == SIMPLE && s.version == 1));
        assert!(gap.check().is_err());

        let mut removed = book.code_lists[0].clone();
        removed.codes.pop();
        assert_eq!(book.set_code_list(removed), Err(Error::CodeRemoved("PK".into())));
    }

    #[test]
    fn book_round_trips_through_json() {
        let book = SchemeBook::presets();
        let json = serde_json::to_string(&book).unwrap();
        assert!(json.contains(r#"{"kind":"seq","digits":5}"#));
        let back: SchemeBook = serde_json::from_str(&json).unwrap();
        assert_eq!(back, book);
    }
}
