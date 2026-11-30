//! Likely duplicates (§7.2): descriptions that name the same thing in other words.
//!
//! Two descriptions look alike when their word sets are equal, or one holds the other with at
//! most one extra word. Words are compared ignoring case, spacing, punctuation and order.

use std::collections::BTreeSet;

use crate::record::{Record, Status};

/// The lowercase words of `text`, split on anything that is not a letter or digit.
pub fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Whether `a` and `b` likely describe the same thing. An empty description matches nothing.
pub fn looks_similar(a: &str, b: &str) -> bool {
    let (a, b) = (words(a), words(b));
    let (small, big) = if a.len() <= b.len() { (&a, &b) } else { (&b, &a) };
    !small.is_empty() && big.len() - small.len() <= 1 && small.is_subset(big)
}

/// The first active record of type `record_type` whose description looks like `description`,
/// in the order given.
pub fn find<'a>(
    description: &str,
    record_type: &str,
    records: impl IntoIterator<Item = &'a Record>,
) -> Option<&'a Record> {
    records.into_iter().find(|r| {
        r.status == Status::Active
            && r.record_type == record_type
            && r.description.as_deref().is_some_and(|d| looks_similar(description, d))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_case_spacing_punctuation_and_order() {
        assert!(looks_similar("ACME mounting bracket", "acme  MOUNTING bracket"));
        assert!(looks_similar("Bracket, mounting (ACME)", "ACME mounting bracket"));
        assert!(looks_similar("bracket-mounting acme.", "acme mounting bracket"));
    }

    #[test]
    fn allows_one_extra_word_either_way() {
        assert!(looks_similar("mounting bracket", "ACME mounting bracket"));
        assert!(looks_similar("ACME mounting bracket", "mounting bracket"));
        assert!(!looks_similar("bracket", "ACME mounting bracket"));
    }

    #[test]
    fn different_words_do_not_match() {
        assert!(!looks_similar("M6 bolt", "M8 bolt"));
        assert!(!looks_similar("ACME bracket", "ACME shaft"));
        assert!(!looks_similar("left mounting bracket", "right mounting bracket"));
    }

    #[test]
    fn empty_descriptions_match_nothing() {
        assert!(!looks_similar("", "bracket"));
        assert!(!looks_similar("  - ", ""));
        assert!(words("--").is_empty());
    }

    #[test]
    fn repeated_words_count_once() {
        assert!(looks_similar("bolt bolt", "bolt"));
    }
}
