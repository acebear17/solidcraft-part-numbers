//! Panel entries (Stage 5, §9): search, selection and the offline view.
//!
//! Reserved entry names: search, select-record, set-display-name.

use super::EntrySpec;
use crate::host::{Host, HostError};
use serde_json::Value;

pub const ENTRIES: &[EntrySpec] = &[];

pub fn run(_host: &mut impl Host, _entry: &str, _params: &Value) -> Option<Result<Value, HostError>> {
    None
}
