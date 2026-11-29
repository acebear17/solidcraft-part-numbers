//! What the app needs from SolidCraft. The plugin crate implements this over the WIT imports;
//! [`crate::fake::FakeHost`] implements it in memory for tests.

use serde_json::Value;

/// One cell of panel data: the value at `path`, such as `/status/0/value`.
#[derive(Debug, Clone, PartialEq)]
pub struct Datum {
    pub path: String,
    pub value: Cell,
}

/// A panel value. Mirrors the WIT `value` variant, without geometry.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    None,
    Flag(bool),
    Integer(i64),
    Number(f64),
    Text(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

/// A failure, in the shape of the WIT `plugin-error`.
#[derive(Debug, Clone, PartialEq)]
pub enum HostError {
    PermissionDenied(String),
    CommandFailed {
        command: String,
        reason: String,
    },
    LimitExceeded(String),
    InvalidInput {
        field: String,
        reason: String,
    },
    Unsupported(String),
    Cancelled,
    /// A trap or anything else the app cannot act on.
    Other(String),
}

impl HostError {
    pub fn invalid(field: &str, reason: impl ToString) -> Self {
        HostError::InvalidInput {
            field: field.into(),
            reason: reason.to_string(),
        }
    }
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HostError::PermissionDenied(what) => write!(f, "permission denied: {what}"),
            HostError::CommandFailed { command, reason } => write!(f, "{command} failed: {reason}"),
            HostError::LimitExceeded(what) => write!(f, "limit exceeded: {what}"),
            HostError::InvalidInput { field, reason } => write!(f, "{field}: {reason}"),
            HostError::Unsupported(what) => write!(f, "unsupported: {what}"),
            HostError::Cancelled => write!(f, "cancelled"),
            HostError::Other(what) => write!(f, "{what}"),
        }
    }
}

/// The registry folder grant's name in plugin.json.
pub const REGISTRY_GRANT: &str = "registry";

pub trait Host {
    /// Runs a SolidCraft command listed in the manifest.
    fn command(&mut self, command: &str, args: &Value) -> Result<Value, HostError>;
    /// Reads a file in the registry folder. `Ok(None)` when it does not exist.
    fn read_file(&mut self, path: &str) -> Result<Option<Vec<u8>>, HostError>;
    /// Writes a file in the registry folder. Published only when the run succeeds.
    fn write_file(&mut self, path: &str, data: &[u8]) -> Result<(), HostError>;
    fn user_get(&mut self, key: &str) -> Result<Option<Value>, HostError>;
    fn user_set(&mut self, key: &str, value: &Value) -> Result<(), HostError>;
    fn user_remove(&mut self, key: &str) -> Result<bool, HostError>;
    /// The `design-state` token, or `Value::Null` with no design open.
    fn design_token(&mut self) -> Result<Value, HostError>;
    /// Milliseconds since the Unix epoch; 0 without the clock permission.
    fn now_ms(&mut self) -> u64;
    /// Replaces the panel's data with `cells`.
    fn set_panel(&mut self, cells: Vec<Datum>) -> Result<(), HostError>;
    /// Sets `cells` and keeps the rest of the panel's data.
    fn update_panel(&mut self, cells: Vec<Datum>) -> Result<(), HostError>;
    fn show_panel(&mut self, visible: bool) -> Result<(), HostError>;
    fn progress(&mut self, fraction: f32, message: &str);
    fn cancelled(&mut self) -> bool;
    fn log(&mut self, level: Level, message: &str);
}
