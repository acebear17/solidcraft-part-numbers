//! The SolidCraft component. Everything the plugin does is in `part-numbers-app`; this crate only
//! converts between the WIT types and the app's [`Host`] trait.

wit_bindgen::generate!({ path: "wit", world: "panel-dialog-plugin" });

use craft::plugin::types::{CommandFailure, Datum as WitDatum, FieldFailure, PluginError, Value as WitValue};
use craft::plugin::{clock, commands, control, design_state, files, log, ui, user_storage};
use part_numbers_app::host::{Cell, Datum, Host, HostError, Level, REGISTRY_GRANT};
use part_numbers_app::ui as app_ui;
use serde_json::Value;

struct Plugin;

fn from_wit(error: PluginError) -> HostError {
    match error {
        PluginError::PermissionDenied(what) => HostError::PermissionDenied(what),
        PluginError::CommandFailed(f) => HostError::CommandFailed {
            command: f.command,
            reason: f.reason,
        },
        PluginError::LimitExceeded(what) => HostError::LimitExceeded(what),
        PluginError::InvalidInput(f) | PluginError::InvalidManifest(f) => HostError::InvalidInput {
            field: f.field,
            reason: f.reason,
        },
        PluginError::Unsupported(what) => HostError::Unsupported(what),
        PluginError::Cancelled => HostError::Cancelled,
        other => HostError::Other(format!("{other:?}")),
    }
}

fn to_wit(error: HostError) -> PluginError {
    match error {
        HostError::PermissionDenied(what) => PluginError::PermissionDenied(what),
        HostError::CommandFailed { command, reason } => PluginError::CommandFailed(CommandFailure { command, reason }),
        HostError::LimitExceeded(what) => PluginError::LimitExceeded(what),
        HostError::InvalidInput { field, reason } => PluginError::InvalidInput(FieldFailure { field, reason }),
        HostError::Unsupported(what) => PluginError::Unsupported(what),
        HostError::Cancelled => PluginError::Cancelled,
        HostError::Other(what) => PluginError::Unsupported(what),
    }
}

fn parse(text: &str) -> Result<Value, HostError> {
    serde_json::from_str(text).map_err(|e| HostError::Other(format!("host sent bad JSON: {e}")))
}

/// The real host, over the WIT imports.
struct Wit;

impl Host for Wit {
    fn command(&mut self, command: &str, args: &Value) -> Result<Value, HostError> {
        parse(&commands::run(command, &args.to_string()).map_err(from_wit)?)
    }

    fn read_file(&mut self, path: &str) -> Result<Option<Vec<u8>>, HostError> {
        match files::read_file(REGISTRY_GRANT, path) {
            Ok(bytes) => Ok(Some(bytes)),
            // SolidCraft 0.51 answers a missing file with this error and lets the run go on.
            Err(PluginError::InvalidInput(f)) if f.field == "path" && f.reason == "no such file" => Ok(None),
            Err(e) => Err(from_wit(e)),
        }
    }

    fn write_file(&mut self, path: &str, data: &[u8]) -> Result<(), HostError> {
        files::write_file(REGISTRY_GRANT, path, data).map_err(from_wit)
    }

    fn user_get(&mut self, key: &str) -> Result<Option<Value>, HostError> {
        user_storage::get(key).map_err(from_wit)?.map(|t| parse(&t)).transpose()
    }

    fn user_set(&mut self, key: &str, value: &Value) -> Result<(), HostError> {
        user_storage::set(key, &value.to_string()).map_err(from_wit)
    }

    fn user_remove(&mut self, key: &str) -> Result<bool, HostError> {
        user_storage::remove(key).map_err(from_wit)
    }

    fn design_token(&mut self) -> Result<Value, HostError> {
        parse(&design_state::get_token().map_err(from_wit)?)
    }

    fn now_ms(&mut self) -> u64 {
        // SolidCraft's clock is in whole seconds.
        clock::now().saturating_mul(1000)
    }

    fn set_panel(&mut self, cells: Vec<Datum>) -> Result<(), HostError> {
        ui::clear_data(part_numbers_core::strings::PANEL_ID).map_err(from_wit)?;
        self.update_panel(cells)
    }

    fn update_panel(&mut self, cells: Vec<Datum>) -> Result<(), HostError> {
        let id = part_numbers_core::strings::PANEL_ID;
        let cells: Vec<WitDatum> = cells
            .into_iter()
            .map(|d| WitDatum {
                path: d.path,
                value: match d.value {
                    Cell::None => WitValue::None,
                    Cell::Flag(b) => WitValue::Flag(b),
                    Cell::Integer(i) => WitValue::Integer(i),
                    Cell::Number(n) => WitValue::Number(n),
                    Cell::Text(t) => WitValue::Text(t),
                },
            })
            .collect();
        ui::set_data(id, &cells).map_err(from_wit)
    }

    fn show_panel(&mut self, visible: bool) -> Result<(), HostError> {
        ui::show_panel(part_numbers_core::strings::PANEL_ID, visible).map_err(from_wit)
    }

    fn progress(&mut self, fraction: f32, message: &str) {
        control::progress(fraction, message);
    }

    fn cancelled(&mut self) -> bool {
        control::cancelled()
    }

    fn log(&mut self, level: Level, message: &str) {
        let level = match level {
            Level::Debug => log::Level::Debug,
            Level::Info => log::Level::Info,
            Level::Warn => log::Level::Warn,
            Level::Error => log::Level::Error,
        };
        log::log(level, message);
    }
}

impl exports::craft::plugin::entry::Guest for Plugin {
    fn execute(entry: String, params: String) -> Result<String, PluginError> {
        let params = if params.trim().is_empty() {
            Value::Null
        } else {
            parse(&params).map_err(to_wit)?
        };
        part_numbers_app::execute(&mut Wit, &entry, &params)
            .map(|v| v.to_string())
            .map_err(to_wit)
    }
}

fn wit_widget(widget: app_ui::Widget) -> ui::Widget {
    match widget {
        app_ui::Widget::Group(children) => ui::Widget::Group(children),
        app_ui::Widget::Tabs(tabs) => ui::Widget::Tabs(
            tabs.into_iter()
                .map(|(label, child)| ui::Tab {
                    label: label.into(),
                    child,
                })
                .collect(),
        ),
        app_ui::Widget::Toolbar(buttons) => ui::Widget::Toolbar(
            buttons
                .into_iter()
                .map(|b| ui::ButtonSpec {
                    label: b.label.into(),
                    icon: None,
                    entry: b.entry.into(),
                })
                .collect(),
        ),
        app_ui::Widget::Table(t) => ui::Widget::Table(ui::TableSpec {
            bind: t.bind.into(),
            row_id: t.row_id.into(),
            columns: t
                .columns
                .into_iter()
                .map(|c| ui::Column {
                    key: c.key.into(),
                    label: c.label.into(),
                    unit: c.unit.map(Into::into),
                })
                .collect(),
            select: match t.select {
                app_ui::Select::None => ui::SelectionMode::None,
                app_ui::Select::Single => ui::SelectionMode::Single,
                app_ui::Select::Multi => ui::SelectionMode::Multi,
            },
            on_select: t.on_select.map(Into::into),
            on_edit: None,
        }),
        app_ui::Widget::Text(text) => ui::Widget::Text(text.into()),
        app_ui::Widget::Form(f) => ui::Widget::Form(ui::FormSpec {
            bind: f.bind.into(),
            fields: f
                .fields
                .into_iter()
                .map(|x| ui::Field {
                    key: x.key.into(),
                    label: x.label.into(),
                    kind: match x.kind {
                        app_ui::FieldKind::Text => ui::FieldKind::Text,
                        app_ui::FieldKind::Choice => ui::FieldKind::Choice,
                    },
                    choices: x.choices.iter().map(|c| (*c).into()).collect(),
                    on_change: x.on_change.map(Into::into),
                })
                .collect(),
        }),
    }
}

impl exports::craft::plugin::ui_provider::Guest for Plugin {
    fn describe() -> ui::Declarations {
        let p = app_ui::panel();
        ui::Declarations {
            ui_version: 1,
            panels: vec![ui::PanelSpec {
                id: p.id.into(),
                title: p.title.into(),
                zones: vec![ui::DockZone::Right, ui::DockZone::Left],
                layout: ui::Layout {
                    root: p.root,
                    nodes: p
                        .nodes
                        .into_iter()
                        .map(|w| ui::Node { widget: wit_widget(w) })
                        .collect(),
                },
            }],
            workspaces: vec![],
        }
    }

    fn on_event(_event: ui::UiEvent) -> Result<(), PluginError> {
        Ok(())
    }

    fn on_enter(_workspace: String) -> Result<(), PluginError> {
        Ok(())
    }

    fn on_exit(_workspace: String) -> Result<(), PluginError> {
        Ok(())
    }
}

impl exports::craft::plugin::dialog_provider::Guest for Plugin {
    fn update_fields(_entry: String, _values: String) -> Result<String, PluginError> {
        Ok("{}".into())
    }
}

export!(Plugin);
