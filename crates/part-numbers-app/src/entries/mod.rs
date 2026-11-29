//! The manifest's entries, one module per area so each area changes only its own file.
//!
//! [`entries`] must list exactly the entries in `part-numbers/plugin.json` (`cargo xtask ci`
//! checks it). Names are reserved in each module's doc comment; the host allows 32 entries.

use crate::host::{Host, HostError};
use serde_json::Value;

pub mod check;
pub mod csv;
pub mod design;
pub mod panel;
pub mod records;
pub mod settings;
pub mod shared;
pub mod status;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Read,
    Edit,
}

#[derive(Debug, Clone, Copy)]
pub struct EntrySpec {
    pub name: &'static str,
    pub effect: Effect,
}

/// The host's entry limit.
pub const MAX_ENTRIES: usize = 32;

/// Every entry, area by area.
pub fn entries() -> impl Iterator<Item = &'static EntrySpec> {
    [
        status::ENTRIES,
        check::ENTRIES,
        records::ENTRIES,
        design::ENTRIES,
        panel::ENTRIES,
        settings::ENTRIES,
        csv::ENTRIES,
        shared::ENTRIES,
    ]
    .into_iter()
    .flatten()
}

pub fn find(entry: &str) -> Option<&'static EntrySpec> {
    entries().find(|e| e.name == entry)
}

pub fn execute(host: &mut impl Host, entry: &str, params: &Value) -> Result<Value, HostError> {
    status::run(host, entry, params)
        .or_else(|| records::run(host, entry, params))
        .or_else(|| design::run(host, entry, params))
        .or_else(|| panel::run(host, entry, params))
        .or_else(|| settings::run(host, entry, params))
        .or_else(|| csv::run(host, entry, params))
        .or_else(|| shared::run(host, entry, params))
        .or_else(|| check::run(host, entry, params))
        .unwrap_or_else(|| Err(HostError::invalid("entry", format!("no entry `{entry}`"))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeHost;
    use std::collections::BTreeSet;

    #[test]
    fn names_are_unique_and_fit_the_host() {
        let names: Vec<_> = entries().map(|e| e.name).collect();
        let unique: BTreeSet<_> = names.iter().collect();
        assert_eq!(unique.len(), names.len(), "{names:?}");
        assert!(names.len() <= MAX_ENTRIES);
        for n in names {
            assert!(n.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'), "{n}");
        }
    }

    #[test]
    fn every_listed_entry_is_dispatched() {
        for spec in entries() {
            let mut host = FakeHost::new();
            let result = execute(&mut host, spec.name, &Value::Null);
            let unknown = HostError::invalid("entry", format!("no entry `{}`", spec.name));
            assert_ne!(result.err(), Some(unknown), "{} is listed but not run", spec.name);
        }
    }
}
