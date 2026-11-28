//! The docked panel, declared once.
//!
//! The plugin's `describe()` converts these values to the WIT types, and `cargo xtask ci` checks
//! that `runtime.ui` in `part-numbers/plugin.json` is exactly [`declarations_json`]. Change the panel here,
//! then run `cargo xtask manifest --write`.

use part_numbers_core::strings as s;
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq)]
pub struct Button {
    pub label: &'static str,
    pub entry: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub key: &'static str,
    pub label: &'static str,
    pub unit: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Select {
    None,
    Single,
    Multi,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub bind: &'static str,
    pub row_id: &'static str,
    pub columns: Vec<Column>,
    pub select: Select,
    pub on_select: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Widget {
    Group(Vec<u32>),
    Tabs(Vec<(&'static str, u32)>),
    Toolbar(Vec<Button>),
    Table(Table),
    Text(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub id: &'static str,
    pub title: &'static str,
    pub root: u32,
    pub nodes: Vec<Widget>,
}

/// Table bound at `/status`: one row per item, with `item` and `value` columns.
pub const STATUS_BIND: &str = "/status";

pub fn panel() -> Panel {
    let columns = vec![
        Column {
            key: "item",
            label: s::COLUMN_ITEM,
            unit: None,
        },
        Column {
            key: "value",
            label: s::COLUMN_VALUE,
            unit: None,
        },
    ];
    Panel {
        id: s::PANEL_ID,
        title: s::PANEL_TITLE,
        root: 0,
        nodes: vec![
            Widget::Group(vec![1, 2]),
            Widget::Toolbar(vec![
                Button {
                    label: s::BUTTON_REFRESH,
                    entry: "refresh",
                },
                Button {
                    label: s::BUTTON_SET_UP,
                    entry: "set-up",
                },
            ]),
            Widget::Table(Table {
                bind: STATUS_BIND,
                row_id: "id",
                columns,
                select: Select::None,
                on_select: None,
            }),
        ],
    }
}

fn widget_json(widget: &Widget) -> Value {
    match widget {
        Widget::Group(children) => json!({"group": children}),
        Widget::Tabs(tabs) => {
            json!({"tabs": tabs.iter().map(|(label, child)| json!({"label": label, "child": child})).collect::<Vec<_>>()})
        }
        Widget::Toolbar(buttons) => json!({"toolbar": buttons
            .iter()
            .map(|b| json!({"label": b.label, "icon": null, "entry": b.entry}))
            .collect::<Vec<_>>()}),
        Widget::Table(t) => json!({"table": {
            "bind": t.bind,
            "row_id": t.row_id,
            "columns": t.columns.iter().map(|c| json!({"key": c.key, "label": c.label, "unit": c.unit})).collect::<Vec<_>>(),
            "select": match t.select { Select::None => "none", Select::Single => "single", Select::Multi => "multi" },
            "on_select": t.on_select,
            "on_edit": null,
        }}),
        Widget::Text(text) => json!({"text": text}),
    }
}

/// `runtime.ui` as it must appear in plugin.json.
pub fn declarations_json() -> Value {
    let p = panel();
    json!({
        "ui_version": 1,
        "panels": [{
            "id": p.id,
            "title": p.title,
            "zones": ["right", "left"],
            "layout": {"root": p.root, "nodes": p.nodes.iter().map(|w| json!({"widget": widget_json(w)})).collect::<Vec<_>>()},
        }],
        "workspaces": [],
    })
}

/// Every entry a panel button or table event calls.
pub fn panel_entries() -> Vec<&'static str> {
    let mut out = Vec::new();
    for widget in panel().nodes {
        match widget {
            Widget::Toolbar(buttons) => out.extend(buttons.iter().map(|b| b.entry)),
            Widget::Table(t) => out.extend(t.on_select),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_children_exist() {
        let p = panel();
        let n = p.nodes.len() as u32;
        assert!(p.root < n);
        for w in &p.nodes {
            match w {
                Widget::Group(c) => assert!(c.iter().all(|i| *i < n)),
                Widget::Tabs(t) => assert!(t.iter().all(|(_, i)| *i < n)),
                _ => {}
            }
        }
    }

    #[test]
    fn panel_entries_are_real_entries() {
        for e in panel_entries() {
            assert!(crate::ENTRIES.iter().any(|x| x.name == e), "{e} is not an entry");
        }
    }
}
