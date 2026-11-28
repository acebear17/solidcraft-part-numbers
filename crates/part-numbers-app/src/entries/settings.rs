//! Settings entries (Stage 5, §9.4): schemes, code lists, types and revision rules.
//!
//! Reserved entry names: save-settings, edit-scheme, edit-code-list, edit-types.

use super::EntrySpec;
use crate::host::{Host, HostError};
use serde_json::Value;

pub const ENTRIES: &[EntrySpec] = &[];

pub fn run(_host: &mut impl Host, _entry: &str, _params: &Value) -> Option<Result<Value, HostError>> {
    None
}
