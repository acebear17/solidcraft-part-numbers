//! Design entries (Stage 4, §7.1–§7.3): checks between the open design and the registry.
//!
//! Reserved entry names: check-design.

use super::EntrySpec;
use crate::host::{Host, HostError};
use serde_json::Value;

pub const ENTRIES: &[EntrySpec] = &[];

pub fn run(_host: &mut impl Host, _entry: &str, _params: &Value) -> Option<Result<Value, HostError>> {
    None
}
