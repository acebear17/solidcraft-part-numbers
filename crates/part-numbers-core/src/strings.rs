//! Every English string the user can see, in one place (AGENTS.md hard rule).
//!
//! Panel labels, button labels, dialog titles and messages live here. Code elsewhere refers to
//! these constants instead of writing user-facing text inline.

pub const PANEL_ID: &str = "part-numbers";
pub const PANEL_TITLE: &str = "Part Numbers";

pub const BUTTON_REFRESH: &str = "Refresh";
pub const BUTTON_SET_UP: &str = "Set up registry";

pub const COLUMN_ITEM: &str = "Item";
pub const COLUMN_VALUE: &str = "Value";

pub const STATUS_REGISTRY: &str = "Registry";
pub const STATUS_NOT_SET_UP: &str = "Not set up";
pub const STATUS_READY: &str = "Ready";
pub const STATUS_READ_ONLY: &str = "Read-only (owned by another install)";
pub const STATUS_DISPLAY_NAME: &str = "Display name";
pub const STATUS_NOT_SET: &str = "Not set";

pub const ERROR_DISPLAY_NAME: &str = "enter a display name";
pub const ERROR_ALREADY_SET_UP: &str = "this registry is already set up here";
pub const ERROR_OWNED_ELSEWHERE: &str = "another install owns this registry; use Take over registry";
