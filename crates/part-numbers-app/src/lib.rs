//! Part Numbers entries, written against [`host::Host`] so they run the same in tests and in
//! SolidCraft. The plugin crate is a thin adapter from the WIT bindings to this crate.

pub mod entries;
#[cfg(feature = "fake-host")]
pub mod fake;
pub mod host;
pub mod owner;
pub mod store;
pub mod ui;

pub use entries::{Effect, EntrySpec, entries, execute};
