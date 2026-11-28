//! Part Numbers core: pure logic with no host calls.
//!
//! Everything here runs the same in unit tests, in the fake host and inside the plugin.

pub mod ids;
pub mod strings;

/// The key under which plugin-only data is written into SolidCraft design metadata (§7.1).
pub const METADATA_NAMESPACE: &str = "io.github.acebear17.partnumbers";
