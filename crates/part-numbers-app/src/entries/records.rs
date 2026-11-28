//! Record entries (Stage 4, §5, §7): issuing, revising, releasing, superseding and fixing records.
//!
//! Reserved entry names: assign, assign-all, revise, release, supersede, obsolete, void, take-over, edit-record.

use super::EntrySpec;
use crate::host::{Host, HostError};
use serde_json::Value;

pub const ENTRIES: &[EntrySpec] = &[];

pub fn run(_host: &mut impl Host, _entry: &str, _params: &Value) -> Option<Result<Value, HostError>> {
    None
}
