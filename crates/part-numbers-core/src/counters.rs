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

impl Counters {
    /// The last number issued under `key` (0 when none).
    pub fn last(&self, key: &str) -> u64 {
        self.0.get(key).copied().unwrap_or(0)
    }

    /// The number the next issue under `key` would get, without taking it.
    pub fn peek(&self, key: &str, digits: u8) -> Result<u64> {
        let next = self.last(key).checked_add(1).ok_or(Error::CounterExhausted(digits))?;
        if next > max_for(digits) {
            return Err(Error::CounterExhausted(digits));
        }
        Ok(next)
    }

    /// Takes the next number under `key`.
    pub fn take(&mut self, key: &str, digits: u8) -> Result<u64> {
        let next = self.peek(key, digits)?;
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
}
