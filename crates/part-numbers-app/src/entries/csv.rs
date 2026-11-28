//! CSV entries (Stage 6, §10): import, export and BOM export.
//!
//! Reserved entry names: import-csv, export-csv, export-bom.

use super::EntrySpec;
use crate::host::{Host, HostError};
use serde_json::Value;

pub const ENTRIES: &[EntrySpec] = &[];

pub fn run(_host: &mut impl Host, _entry: &str, _params: &Value) -> Option<Result<Value, HostError>> {
    None
}
