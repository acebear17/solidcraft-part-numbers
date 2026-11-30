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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Choice,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: FieldKind,
    pub choices: &'static [&'static str],
    /// Entry run when the value changes; `None` makes the field read-only.
    pub on_change: Option<&'static str>,
}

/// A form shows the values at `<bind>/<key>`.
#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    pub bind: &'static str,
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Widget {
    Group(Vec<u32>),
    Tabs(Vec<(&'static str, u32)>),
    Toolbar(Vec<Button>),
    Table(Table),
    Text(&'static str),
    Form(Form),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub id: &'static str,
    pub title: &'static str,
    pub root: u32,
    pub nodes: Vec<Widget>,
}

/// Table bound at `/status`: one row per item, with `item` and `value` columns. It sits above
/// the tabs, so it also carries the Offline badge (§6.6) and the search count.
pub const STATUS_BIND: &str = "/status";
/// Registry tab: the search box over four sub-tabs: results; the type, status and project pick
/// lists; the selected record's details and decode; its history and replacement chain.
pub const SEARCH_BIND: &str = "/search";
pub const FILTER_TYPE_BIND: &str = "/filter_type";
pub const FILTER_STATUS_BIND: &str = "/filter_status";
pub const FILTER_PROJECT_BIND: &str = "/filter_project";
/// The entry the search box and the pick lists run.
pub const SEARCH_ENTRY: &str = "search";
pub const RESULTS_BIND: &str = "/results";
pub const DETAILS_BIND: &str = "/details";
pub const DECODE_BIND: &str = "/decode";
pub const HISTORY_BIND: &str = "/history";
pub const CHAIN_BIND: &str = "/chain";
/// Record tab: the selected record's number in a text field, so it can be selected and copied
/// (the host has no clipboard call for plugins). A read-only field is drawn disabled and cannot
/// be selected, so the field runs `refresh`, which puts the number back.
pub const NUMBER_BIND: &str = "/selected";
/// Settings tab: the personal form, then the shop settings as read-only tables. Each type row
/// shows the latest version of its scheme and that version's pattern.
pub const ME_BIND: &str = "/me";
pub const TYPES_BIND: &str = "/types";
pub const CODES_BIND: &str = "/codes";
pub const SHOP_BIND: &str = "/shop";
/// Settings tab, shared registry (§6.5): one row per slot, the owner first. Picking a row runs
/// `select-member`; Retire member retires the picked one.
pub const MEMBERS_BIND: &str = "/members";
/// Settings tab, under the buttons: what the last Check registry found, one line per row.
/// Check registry writes it alone; every panel update clears it.
pub const CHECK_BIND: &str = "/check";
pub const SELECT_MEMBER_ENTRY: &str = "select-member";
pub const RETIRE_MEMBER_ENTRY: &str = "retire-member";

/// This design tab: what the last check found, one row per item (§7.1).
pub const DESIGN_BIND: &str = "/design";
/// This design tab: one row per component, problems first (§7.1).
pub const PARTS_BIND: &str = "/design_parts";

/// What the This-design tab's button runs.
pub const CHECK_DESIGN_ENTRY: &str = "check-design";
pub const FIX_FROM_REGISTRY_ENTRY: &str = "fix-from-registry";

fn col(key: &'static str, label: &'static str) -> Column {
    Column { key, label, unit: None }
}

fn table(bind: &'static str, columns: Vec<Column>) -> Widget {
    Widget::Table(Table {
        bind,
        row_id: "id",
        columns,
        select: Select::None,
        on_select: None,
    })
}

fn item_value(bind: &'static str) -> Widget {
    table(bind, vec![col("item", s::COLUMN_ITEM), col("value", s::COLUMN_VALUE)])
}

fn text_field(key: &'static str, label: &'static str, on_change: Option<&'static str>) -> Field {
    Field {
        key,
        label,
        kind: FieldKind::Text,
        choices: &[],
        on_change,
    }
}

/// A one-column pick list: each row is an option, the active one marked; picking a row runs
/// `search`, which reads the table's bind from the event path.
fn filter(bind: &'static str, label: &'static str) -> Widget {
    Widget::Table(Table {
        bind,
        row_id: "id",
        columns: vec![col("name", label)],
        select: Select::Single,
        on_select: Some(SEARCH_ENTRY),
    })
}

pub fn panel() -> Panel {
    let nodes = vec![
        // 0
        Widget::Group(vec![1, 2, 3]),
        Widget::Toolbar(vec![Button {
            label: s::BUTTON_REFRESH,
            entry: "refresh",
        }]),
        item_value(STATUS_BIND),
        Widget::Tabs(vec![
            (s::TAB_REGISTRY, 4),
            (s::TAB_THIS_DESIGN, 5),
            (s::TAB_SETTINGS, 6),
        ]),
        // 4: Registry
        Widget::Group(vec![7, 8]),
        // 5: This design
        Widget::Group(vec![9, 27]),
        // 6: Settings. Setting up is done once, so its button lives here, not above the tabs.
        Widget::Group(vec![29, 34, 11, 26]),
        // 7
        Widget::Form(Form {
            bind: SEARCH_BIND,
            fields: vec![text_field("query", s::FIELD_SEARCH, Some(SEARCH_ENTRY))],
        }),
        Widget::Tabs(vec![
            (s::TAB_RESULTS, 15),
            (s::TAB_FILTER, 16),
            (s::TAB_RECORD, 17),
            (s::TAB_HISTORY, 18),
        ]),
        // 9
        Widget::Toolbar(vec![
            Button {
                label: s::BUTTON_CHECK_DESIGN,
                entry: CHECK_DESIGN_ENTRY,
            },
            Button {
                label: s::BUTTON_FIX_FROM_REGISTRY,
                entry: FIX_FROM_REGISTRY_ENTRY,
            },
        ]),
        item_value(DESIGN_BIND),
        // 11
        Widget::Form(Form {
            bind: ME_BIND,
            fields: vec![text_field(
                "display_name",
                s::FIELD_DISPLAY_NAME,
                Some("set-display-name"),
            )],
        }),
        table(
            TYPES_BIND,
            vec![
                col("name", s::COLUMN_NAME),
                col("prefix", s::COLUMN_PREFIX),
                col("scheme", s::COLUMN_SCHEME),
                col("pattern", s::COLUMN_PATTERN),
                col("enabled", s::COLUMN_ENABLED),
            ],
        ),
        table(
            CODES_BIND,
            vec![
                col("code", s::COLUMN_CODE),
                col("description", s::COLUMN_DESCRIPTION),
                col("status", s::COLUMN_STATUS),
            ],
        ),
        item_value(SHOP_BIND),
        // 15: Results
        Widget::Table(Table {
            bind: RESULTS_BIND,
            row_id: "id",
            columns: vec![
                col("pn", s::COLUMN_NUMBER),
                col("type", s::COLUMN_TYPE),
                col("revision", s::COLUMN_REVISION),
                col("status", s::COLUMN_STATUS),
                col("description", s::COLUMN_DESCRIPTION),
            ],
            select: Select::Single,
            on_select: Some("select-record"),
        }),
        // 16: Filter
        Widget::Group(vec![19, 20, 21]),
        // 17: Record
        Widget::Group(vec![30, 22, 23]),
        // 18: History
        Widget::Group(vec![24, 25]),
        // 19
        filter(FILTER_TYPE_BIND, s::FIELD_TYPE),
        filter(FILTER_STATUS_BIND, s::FIELD_STATUS),
        filter(FILTER_PROJECT_BIND, s::FIELD_PROJECT),
        // 22
        item_value(DETAILS_BIND),
        table(
            DECODE_BIND,
            vec![
                col("segment", s::COLUMN_SEGMENT),
                col("text", s::COLUMN_TEXT),
                col("meaning", s::DETAIL_MEANING),
            ],
        ),
        // 24
        table(
            HISTORY_BIND,
            vec![
                col("date", s::COLUMN_DATE),
                col("action", s::COLUMN_ACTION),
                col("by", s::COLUMN_BY),
                col("note", s::COLUMN_NOTE),
            ],
        ),
        table(
            CHAIN_BIND,
            vec![
                col("pn", s::COLUMN_NUMBER),
                col("revision", s::COLUMN_REVISION),
                col("status", s::COLUMN_STATUS),
                col("description", s::COLUMN_DESCRIPTION),
            ],
        ),
        // 26: Settings sub-tabs, so no page runs past the panel's bottom edge.
        Widget::Tabs(vec![
            (s::TAB_TYPES, 12),
            (s::TAB_CODES, 13),
            (s::TAB_OTHER, 14),
            (s::TAB_MEMBERS, 31),
        ]),
        // 27: This design sub-tabs
        Widget::Tabs(vec![(s::TAB_DESIGN, 10), (s::TAB_COMPONENTS, 28)]),
        table(
            PARTS_BIND,
            vec![
                col("component", s::COLUMN_COMPONENT),
                col("pn", s::COLUMN_NUMBER),
                col("revision", s::COLUMN_REVISION),
                col("result", s::COLUMN_RESULT),
            ],
        ),
        // 29
        Widget::Toolbar(vec![
            Button {
                label: s::BUTTON_SET_UP,
                entry: "set-up",
            },
            Button {
                label: s::BUTTON_CHECK_REGISTRY,
                entry: "check-registry",
            },
        ]),
        // 30: the selected number, to copy by hand
        Widget::Form(Form {
            bind: NUMBER_BIND,
            fields: vec![text_field("number", s::FIELD_NUMBER, Some("refresh"))],
        }),
        // 31: Settings > Members
        Widget::Group(vec![32, 33]),
        Widget::Toolbar(vec![Button {
            label: s::BUTTON_RETIRE_MEMBER,
            entry: RETIRE_MEMBER_ENTRY,
        }]),
        Widget::Table(Table {
            bind: MEMBERS_BIND,
            row_id: "id",
            columns: vec![
                col("name", s::COLUMN_NAME),
                col("slot", s::COLUMN_SLOT),
                col("share", s::COLUMN_SHARE),
                col("used", s::COLUMN_USED),
                col("status", s::COLUMN_STATUS),
            ],
            select: Select::Single,
            on_select: Some(SELECT_MEMBER_ENTRY),
        }),
        // 34: Settings, the last Check registry result
        table(CHECK_BIND, vec![col("line", s::COLUMN_LAST_CHECK)]),
    ];
    Panel {
        id: s::PANEL_ID,
        title: s::PANEL_TITLE,
        root: 0,
        nodes,
    }
}

/// Adds `key: value` to a JSON object when `value` is set; the host treats a missing key as none.
fn put(obj: &mut Value, key: &str, value: Option<&str>) {
    if let (Some(v), Some(map)) = (value, obj.as_object_mut()) {
        map.insert(key.into(), json!(v));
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
            .map(|b| json!({"label": b.label, "entry": b.entry}))
            .collect::<Vec<_>>()}),
        Widget::Table(t) => {
            let columns: Vec<Value> = t
                .columns
                .iter()
                .map(|c| {
                    let mut col = json!({"key": c.key, "label": c.label});
                    put(&mut col, "unit", c.unit);
                    col
                })
                .collect();
            let select = match t.select {
                Select::None => "none",
                Select::Single => "single",
                Select::Multi => "multi",
            };
            let mut table = json!({"bind": t.bind, "row_id": t.row_id, "columns": columns, "select": select});
            put(&mut table, "on_select", t.on_select);
            json!({"table": table})
        }
        Widget::Text(text) => json!({"text": text}),
        Widget::Form(f) => {
            let fields: Vec<Value> = f
                .fields
                .iter()
                .map(|x| {
                    let kind = match x.kind {
                        FieldKind::Text => "text",
                        FieldKind::Choice => "choice",
                    };
                    let mut field = json!({"key": x.key, "label": x.label, "kind": kind, "choices": x.choices});
                    put(&mut field, "on_change", x.on_change);
                    field
                })
                .collect();
            json!({"form": {"bind": f.bind, "fields": fields}})
        }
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
    })
}

/// Every entry a panel button, table or form event calls.
pub fn panel_entries() -> Vec<&'static str> {
    let mut out = Vec::new();
    for widget in panel().nodes {
        match widget {
            Widget::Toolbar(buttons) => out.extend(buttons.iter().map(|b| b.entry)),
            Widget::Table(t) => out.extend(t.on_select),
            Widget::Form(f) => out.extend(f.fields.iter().filter_map(|x| x.on_change)),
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
    fn every_node_but_the_root_has_one_parent() {
        let p = panel();
        let mut parents = vec![0u32; p.nodes.len()];
        for w in &p.nodes {
            let children: Vec<u32> = match w {
                Widget::Group(c) => c.clone(),
                Widget::Tabs(t) => t.iter().map(|(_, i)| *i).collect(),
                _ => continue,
            };
            for c in children {
                parents[c as usize] += 1;
            }
        }
        assert_eq!(parents[0], 0);
        assert!(parents.iter().skip(1).all(|x| *x == 1), "{parents:?}");
    }

    fn buttons(p: &Panel, node: u32) -> Vec<&'static str> {
        match &p.nodes[node as usize] {
            Widget::Toolbar(b) => b.iter().map(|x| x.entry).collect(),
            Widget::Group(c) => c.iter().flat_map(|i| buttons(p, *i)).collect(),
            _ => vec![],
        }
    }

    #[test]
    fn set_up_is_on_the_settings_tab_not_above_the_tabs() {
        let p = panel();
        assert_eq!(buttons(&p, 1), vec!["refresh"]);
        let settings = match &p.nodes[3] {
            Widget::Tabs(t) => t.iter().find(|(l, _)| *l == s::TAB_SETTINGS).map(|(_, i)| *i),
            _ => None,
        };
        assert_eq!(settings.map(|i| buttons(&p, i)), Some(vec!["set-up", "check-registry"]));
    }

    #[test]
    fn the_record_tab_opens_with_an_editable_number_field() {
        let p = panel();
        let first = match &p.nodes[17] {
            Widget::Group(c) => c.first().copied(),
            _ => None,
        };
        let form = first.and_then(|i| match &p.nodes[i as usize] {
            Widget::Form(f) => Some(f),
            _ => None,
        });
        // An editable field, since the host draws read-only ones disabled and unselectable.
        assert_eq!(form.map(|f| f.bind), Some(NUMBER_BIND));
        assert_eq!(form.map(|f| f.fields[0].on_change), Some(Some("refresh")));
    }

    #[test]
    fn members_tab_has_the_table_and_retire_button() {
        let p = panel();
        let members = match &p.nodes[26] {
            Widget::Tabs(t) => t.iter().find(|(l, _)| *l == s::TAB_MEMBERS).map(|(_, i)| *i),
            _ => None,
        };
        let Some(members) = members else {
            panic!("no Members tab");
        };
        assert_eq!(buttons(&p, members), vec![RETIRE_MEMBER_ENTRY]);
        let Widget::Group(children) = &p.nodes[members as usize] else {
            panic!("Members tab is not a group");
        };
        let table = children.iter().find_map(|i| match &p.nodes[*i as usize] {
            Widget::Table(t) if t.bind == MEMBERS_BIND => Some(t),
            _ => None,
        });
        let Some(table) = table else {
            panic!("no members table");
        };
        let keys: Vec<_> = table.columns.iter().map(|c| c.key).collect();
        assert_eq!(keys, ["name", "slot", "share", "used", "status"]);
        assert_eq!(table.select, Select::Single);
        assert_eq!(table.on_select, Some(SELECT_MEMBER_ENTRY));
    }

    #[test]
    fn panel_entries_are_real_entries() {
        for e in panel_entries() {
            assert!(crate::entries().any(|x| x.name == e), "{e} is not an entry");
        }
    }
}
