//! An in-memory [`Host`] for tests: a registry folder, per-user storage, a clock, a design and a
//! command log. It enforces the read/edit split the real host enforces.

use crate::host::{Datum, Host, HostError, Level};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct FakeHost {
    /// Registry folder: path → bytes.
    pub files: BTreeMap<String, Vec<u8>>,
    /// Files written during the current run, published by [`FakeHost::finish`].
    pub pending: BTreeMap<String, Vec<u8>>,
    pub user: BTreeMap<String, Value>,
    pub now_ms: u64,
    pub design_token: Value,
    /// Whether the registry grant exists.
    pub registry_granted: bool,
    /// Whether the running entry is a read entry.
    pub read_only_run: bool,
    pub panel: Vec<Datum>,
    pub panel_visible: bool,
    /// Every command run, with its arguments.
    pub commands: Vec<(String, Value)>,
    /// Replies for commands, by name; commands without one reply `{}`.
    pub replies: BTreeMap<String, Value>,
    pub logs: Vec<(Level, String)>,
    pub cancel: bool,
}

impl FakeHost {
    pub fn new() -> Self {
        FakeHost {
            registry_granted: true,
            now_ms: 1_764_288_000_000,
            ..Default::default()
        }
    }

    /// Runs an entry the way SolidCraft does: writes are kept only when it succeeds.
    pub fn run(&mut self, entry: &str, params: Value) -> Result<Value, HostError> {
        let effect = crate::entries::find(entry).map(|e| e.effect);
        self.read_only_run = effect == Some(crate::Effect::Read);
        self.pending.clear();
        let user_before = self.user.clone();
        let replies_before = self.replies.clone();
        let result = crate::execute(self, entry, &params);
        if result.is_ok() {
            let pending = std::mem::take(&mut self.pending);
            self.files.extend(pending);
        } else {
            self.pending.clear();
            self.user = user_before;
            self.replies = replies_before;
        }
        result
    }

    /// Applies a design write to the replies later reads get, as SolidCraft shows a run's own
    /// edits to the rest of that run. An empty or null value clears the field.
    fn apply_write(&mut self, command: &str, args: &Value) {
        fn merge(target: &mut Value, values: &Value) {
            if !target.is_object() {
                *target = Value::Object(Default::default());
            }
            for (key, value) in values.as_object().into_iter().flatten() {
                let clear = value.is_null() || value.as_str() == Some("");
                if let Some(map) = target.as_object_mut() {
                    if clear {
                        map.remove(key);
                    } else {
                        map.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        match command {
            "document.metadata.set" => {
                let reply = self
                    .replies
                    .entry("document.inspect".into())
                    .or_insert_with(|| Value::Object(Default::default()));
                merge(&mut reply["metadata"], &args["values"]);
            }
            "component.metadata.set" => {
                let key = format!("component.metadata#{}", args["component"]);
                let fallback = self.replies.get("component.metadata").cloned();
                let reply = self
                    .replies
                    .entry(key)
                    .or_insert_with(|| fallback.unwrap_or_else(|| Value::Object(Default::default())));
                let mut fields = serde_json::Map::new();
                for field in ["part_number", "description", "revision"] {
                    if let Some(value) = args.get(field) {
                        fields.insert(field.into(), value.clone());
                    }
                }
                merge(reply, &Value::Object(fields));
                merge(&mut reply["metadata"], &args["values"]);
            }
            _ => {}
        }
    }

    pub fn file_json(&self, path: &str) -> Option<Value> {
        self.files.get(path).and_then(|b| serde_json::from_slice(b).ok())
    }

    pub fn panel_text(&self, path: &str) -> Option<&str> {
        self.panel.iter().find(|d| d.path == path).and_then(|d| match &d.value {
            crate::host::Cell::Text(t) => Some(t.as_str()),
            _ => None,
        })
    }
}

impl Host for FakeHost {
    fn command(&mut self, command: &str, args: &Value) -> Result<Value, HostError> {
        self.commands.push((command.to_owned(), args.clone()));
        self.apply_write(command, args);
        // A reply keyed "command#component" answers for that one component only.
        let keyed = format!("{command}#{}", args["component"]);
        Ok(self
            .replies
            .get(&keyed)
            .or_else(|| self.replies.get(command))
            .cloned()
            .unwrap_or_else(|| Value::Object(Default::default())))
    }

    fn read_file(&mut self, path: &str) -> Result<Option<Vec<u8>>, HostError> {
        if !self.registry_granted {
            return Err(HostError::PermissionDenied("files: registry".into()));
        }
        Ok(self.files.get(path).cloned())
    }

    fn write_file(&mut self, path: &str, data: &[u8]) -> Result<(), HostError> {
        if !self.registry_granted || self.read_only_run {
            return Err(HostError::PermissionDenied("files: registry".into()));
        }
        self.pending.insert(path.to_owned(), data.to_vec());
        Ok(())
    }

    fn user_get(&mut self, key: &str) -> Result<Option<Value>, HostError> {
        Ok(self.user.get(key).cloned())
    }

    fn user_set(&mut self, key: &str, value: &Value) -> Result<(), HostError> {
        if self.read_only_run {
            return Err(HostError::PermissionDenied("user-storage: read entry".into()));
        }
        self.user.insert(key.to_owned(), value.clone());
        Ok(())
    }

    fn user_remove(&mut self, key: &str) -> Result<bool, HostError> {
        if self.read_only_run {
            return Err(HostError::PermissionDenied("user-storage: read entry".into()));
        }
        Ok(self.user.remove(key).is_some())
    }

    fn design_token(&mut self) -> Result<Value, HostError> {
        Ok(self.design_token.clone())
    }

    fn now_ms(&mut self) -> u64 {
        self.now_ms
    }

    fn set_panel(&mut self, cells: Vec<Datum>) -> Result<(), HostError> {
        self.panel = cells;
        Ok(())
    }

    fn update_panel(&mut self, cells: Vec<Datum>) -> Result<(), HostError> {
        for cell in cells {
            match self.panel.iter_mut().find(|d| d.path == cell.path) {
                Some(old) => *old = cell,
                None => self.panel.push(cell),
            }
        }
        Ok(())
    }

    fn show_panel(&mut self, visible: bool) -> Result<(), HostError> {
        self.panel_visible = visible;
        Ok(())
    }

    fn progress(&mut self, _fraction: f32, _message: &str) {}

    fn cancelled(&mut self) -> bool {
        self.cancel
    }

    fn log(&mut self, level: Level, message: &str) {
        self.logs.push((level, message.to_owned()));
    }
}
