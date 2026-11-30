//! Part Numbers core: pure logic with no host calls.
//!
//! Everything here runs the same in unit tests, in the fake host and inside the plugin.

pub mod check;
pub mod codes;
pub mod counters;
pub mod csv;
pub mod error;
pub mod ids;
pub mod record;
pub mod registry;
pub mod revision;
pub mod scheme;
pub mod similar;
pub mod strings;
pub mod supersession;
pub mod time;

pub use error::{Error, Result};

/// The key under which plugin-only data is written into SolidCraft design metadata (§7.1).
pub const METADATA_NAMESPACE: &str = "io.github.acebear17.partnumbers";
