//! Running-number counters (spec §3.5). A counter holds the last number issued under a key; it
//! only ever goes up, so numbers are never reused (§2.3).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Last issued running number per counter key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Counters(pub BTreeMap<String, u64>);

/// Largest value a running number with `digits` digits can take.
pub fn max_for(digits: u8) -> u64 {
    10u64.checked_pow(u32::from(digits)).map_or(u64::MAX, |p| p - 1)
}

/// Number of parts a block boundary is measured in: blocks are given in thousandths of every
/// range (internal ids and each counter's running numbers), so one setting splits them all.
pub const BLOCK_PARTS: u64 = 1000;

/// The share of the id and number ranges one writer issues from in shared mode (spec §6.5):
/// thousandths `first` up to, not including, `end`. A single-writer registry uses [`Block::WHOLE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub first: u64,
    pub end: u64,
}

impl Block {
    /// The whole range: the one writer of a registry that is not shared.
    pub const WHOLE: Block = Block {
        first: 0,
        end: BLOCK_PARTS,
    };

    /// Running numbers with `digits` digits that fall in this block, as `[low, high)`. Number 0 is
    /// never issued.
    pub fn seq_range(&self, digits: u8) -> (u64, u64) {
        let span = u128::from(max_for(digits)) + 1;
        let at = |part: u64| -> u64 {
            let v = span * u128::from(part) / u128::from(BLOCK_PARTS);
            u64::try_from(v).unwrap_or(u64::MAX)
        };
        (at(self.first).max(1), at(self.end))
    }

    /// Whether running number `seq` (with `digits` digits) falls in this block.
    pub fn holds_seq(&self, seq: u64, digits: u8) -> bool {
        let (low, high) = self.seq_range(digits);
        seq >= low && seq < high
    }
}

/// The thousandth of the number range that running number `seq` (with `digits` digits) falls in.
pub fn part_of(seq: u64, digits: u8) -> u64 {
    let span = u128::from(max_for(digits)) + 1;
    let part = u128::from(seq) * u128::from(BLOCK_PARTS) / span;
    u64::try_from(part).unwrap_or(BLOCK_PARTS).min(BLOCK_PARTS)
}

impl Counters {
    /// The last number issued under `key` (0 when none).
    pub fn last(&self, key: &str) -> u64 {
        self.0.get(key).copied().unwrap_or(0)
    }

    /// The number the next issue under `key` would get, without taking it.
    pub fn peek(&self, key: &str, digits: u8) -> Result<u64> {
        self.peek_in(key, digits, Block::WHOLE)
    }

    /// The number the next issue under `key` would get from `block`, without taking it.
    pub fn peek_in(&self, key: &str, digits: u8, block: Block) -> Result<u64> {
        let (low, high) = block.seq_range(digits);
        let next = self
            .last(key)
            .checked_add(1)
            .ok_or(Error::CounterExhausted(digits))?
            .max(low);
        if next >= high {
            return Err(Error::CounterExhausted(digits));
        }
        Ok(next)
    }

    /// Takes the next number under `key`.
    pub fn take(&mut self, key: &str, digits: u8) -> Result<u64> {
        self.take_in(key, digits, Block::WHOLE)
    }

    /// Takes the next number under `key` from `block`.
    pub fn take_in(&mut self, key: &str, digits: u8, block: Block) -> Result<u64> {
        let next = self.peek_in(key, digits, block)?;
        self.0.insert(key.into(), next);
        Ok(next)
    }

    /// Records a number entered by hand (§3.8) so the counter never issues it later.
    pub fn observe(&mut self, key: &str, seq: u64) {
        if seq > self.last(key) {
            self.0.insert(key.into(), seq);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counting() {
        let mut c = Counters::default();
        assert_eq!(c.take("Simple", 5).unwrap(), 1);
        assert_eq!(c.take("Simple", 5).unwrap(), 2);
        assert_eq!(c.take("Meaningful/EL/20", 6).unwrap(), 1);
        c.observe("Simple", 40);
        assert_eq!(c.peek("Simple", 5).unwrap(), 41);
        c.observe("Simple", 3); // never goes down
        assert_eq!(c.take("Simple", 5).unwrap(), 41);
    }

    #[test]
    fn exhaustion() {
        let mut c = Counters::default();
        c.observe("k", 9);
        assert_eq!(c.take("k", 1), Err(Error::CounterExhausted(1)));
        c.observe("k", u64::MAX);
        assert_eq!(c.take("k", 12), Err(Error::CounterExhausted(12)));
        assert_eq!(max_for(12), 999_999_999_999);
        assert_eq!(max_for(255), u64::MAX);
    }

    #[test]
    fn blocks() {
        let half = Block { first: 0, end: 500 };
        let rest = Block { first: 500, end: 1000 };
        assert_eq!(Block::WHOLE.seq_range(5), (1, 100_000));
        assert_eq!(half.seq_range(5), (1, 50_000));
        assert_eq!(rest.seq_range(5), (50_000, 100_000));
        assert!(half.holds_seq(49_999, 5));
        assert!(!half.holds_seq(50_000, 5));
        assert!(rest.holds_seq(50_000, 5));
        assert_eq!(part_of(49_999, 5), 499);
        assert_eq!(part_of(50_000, 5), 500);
        assert_eq!(part_of(99_999, 5), 999);
        // Narrow counters still split without a gap or an overlap.
        assert_eq!(half.seq_range(1).1, rest.seq_range(1).0);
    }

    #[test]
    fn counting_in_a_block() {
        let rest = Block { first: 500, end: 1000 };
        let mut c = Counters::default();
        assert_eq!(c.take_in("Simple", 5, rest).unwrap(), 50_000);
        assert_eq!(c.take_in("Simple", 5, rest).unwrap(), 50_001);
        let half = Block { first: 0, end: 500 };
        assert_eq!(c.peek_in("Simple", 5, half), Err(Error::CounterExhausted(5)));
        let mut c = Counters::default();
        c.observe("k", 49_998);
        assert_eq!(c.take_in("k", 5, half).unwrap(), 49_999);
        assert_eq!(c.take_in("k", 5, half), Err(Error::CounterExhausted(5)));
    }
}
