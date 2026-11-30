//! Panel entries (Stage 5): search, select-record, set-display-name and offline mode.

// Inside cfg(test), so the shared helpers may unwrap.
#[cfg(test)]
mod common;

use common::{BY, acme_host, fixture_dir};
use part_numbers_app::fake::FakeHost;
use part_numbers_app::host::HostError;
use part_numbers_app::owner;
use part_numbers_core::strings as s;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn reason(e: HostError) -> String {
    match e {
        HostError::InvalidInput { reason, .. } => reason,
        other => format!("not invalid input: {other:?}"),
    }
}

/// The `pn` column of every result row, in order.
fn result_pns(host: &FakeHost) -> Vec<String> {
    (0..)
        .map_while(|i| host.panel_text(&format!("/results/{i}/pn")).map(str::to_owned))
        .collect()
}

fn rows(host: &FakeHost, bind: &str, column: &str) -> Vec<String> {
    (0..)
        .map_while(|i| host.panel_text(&format!("{bind}/{i}/{column}")).map(str::to_owned))
        .collect()
}

/// The value next to `item` in an item/value table.
fn item<'a>(host: &'a FakeHost, bind: &str, item: &str) -> Option<&'a str> {
    (0..)
        .map_while(|i| host.panel_text(&format!("{bind}/{i}/item")).map(|t| (i, t)))
        .find(|(_, t)| *t == item)
        .and_then(|(i, _)| host.panel_text(&format!("{bind}/{i}/value")))
}

#[test]
fn acme_fixture_is_current() {
    let host = acme_host();
    let dir = fixture_dir();
    if std::env::var_os("PN_WRITE_FIXTURES").is_some() {
        for (path, bytes) in &host.files {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, bytes).unwrap();
        }
    }
    let mut on_disk = BTreeMap::new();
    let mut stack = vec![dir.clone()];
    while let Some(folder) = stack.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let rel = path.strip_prefix(&dir).unwrap().to_string_lossy().replace('\\', "/");
                on_disk.insert(rel, std::fs::read(&path).unwrap());
            }
        }
    }
    // Compared as JSON values: a workspace build turns on serde_json's preserve_order (xtask
    // uses it), which changes the key order but not the content.
    let parsed = |files: &BTreeMap<String, Vec<u8>>| -> BTreeMap<String, Value> {
        files
            .iter()
            .map(|(k, v)| (k.clone(), serde_json::from_slice(v).unwrap()))
            .collect()
    };
    assert_eq!(
        parsed(&on_disk),
        parsed(&host.files),
        "part-numbers/tests/fixtures/acme-registry is stale; rerun with PN_WRITE_FIXTURES=1"
    );
}

#[test]
fn search_lists_every_record_newest_first() {
    let mut host = acme_host();
    let reply = host.run("search", json!({})).unwrap();
    assert_eq!(reply["registry"], "owner");
    assert_eq!(reply["results"], 6);
    assert_eq!(reply["display_name"], BY);
    assert_eq!(
        result_pns(&host),
        [
            "ME20-000001",
            "DWG-00005",
            "ASM-00004",
            "PRT-00003",
            "PUR-00002",
            "PRT-00001"
        ]
    );
    assert_eq!(host.panel_text("/results/2/type"), Some(s::TYPE_ASSEMBLY));
    assert_eq!(host.panel_text("/results/1/status"), Some(s::STATUS_OBSOLETE));
    assert_eq!(
        item(&host, "/status", s::STATUS_RESULTS),
        Some(s::results_count(6, false).as_str())
    );
    assert_eq!(item(&host, "/status", s::STATUS_REGISTRY), Some(s::STATUS_READY));
    // The Settings tab shows the shop's settings.
    assert!(rows(&host, "/types", "prefix").contains(&"PUR".to_owned()));
    assert!(rows(&host, "/types", "scheme").contains(&s::scheme_version("Simple", 1)));
    assert!(rows(&host, "/types", "pattern").iter().all(|p| !p.is_empty()));
    assert_eq!(item(&host, "/status", s::STATUS_INSTALL_ID), Some(common::INSTALL));
    assert_eq!(item(&host, "/shop", s::SHOP_TEMPLATE), Some(s::SHOP_NONE));
    // Searching remembers the rows for offline use.
    assert_eq!(host.user["recent_rows"].as_array().map(Vec::len), Some(6));
}

#[test]
fn search_matches_text_in_number_description_and_maker_fields() {
    let mut host = acme_host();
    host.run("search", json!({"query": "bolt"})).unwrap();
    assert_eq!(result_pns(&host), ["PUR-00002"]);
    host.run("search", json!({"query": "acme supply"})).unwrap();
    assert_eq!(result_pns(&host), ["PUR-00002"]);
    host.run("search", json!({"query": "m6-20"})).unwrap();
    assert_eq!(result_pns(&host), ["PUR-00002"]);
    host.run("search", json!({"query": "prt-0000"})).unwrap();
    assert_eq!(result_pns(&host), ["PRT-00003", "PRT-00001"]);
    let reply = host.run("search", json!({"query": "nothing like this"})).unwrap();
    assert_eq!(reply["results"], 0);
    assert!(result_pns(&host).is_empty());
}

#[test]
fn search_filters_by_type_status_and_project() {
    let mut host = acme_host();
    host.run("search", json!({"type": "assembly"})).unwrap();
    assert_eq!(result_pns(&host), ["ASM-00004"]);
    // The type's name works as well as its key.
    host.run("search", json!({"type": "Assembly"})).unwrap();
    assert_eq!(result_pns(&host), ["ASM-00004"]);
    host.run("search", json!({"type": "", "status": "obsolete"})).unwrap();
    assert_eq!(result_pns(&host), ["DWG-00005"]);
    host.run("search", json!({"status": "Any", "project": "acme-200"}))
        .unwrap();
    assert_eq!(result_pns(&host), ["ME20-000001", "DWG-00005", "ASM-00004"]);
    host.run("search", json!({"project": "ACME-100", "status": "Superseded"}))
        .unwrap();
    assert_eq!(result_pns(&host), ["PRT-00001"]);
}

#[test]
fn search_box_and_filter_picks_change_one_field_and_keep_the_rest() {
    let mut host = acme_host();
    host.run("search", json!({"path": "/search/query", "value": {"text": "bracket"}}))
        .unwrap();
    assert_eq!(result_pns(&host), ["ME20-000001", "PRT-00003", "PRT-00001"]);
    host.run("search", json!({"path": "/filter_project", "row": "ACME-100"}))
        .unwrap();
    assert_eq!(result_pns(&host), ["PRT-00003", "PRT-00001"]);
    assert_eq!(host.panel_text("/search/query"), Some("bracket"));
    assert_eq!(item(&host, "/status", s::FIELD_PROJECT), Some("ACME-100"));
    host.run("search", json!({"path": "/filter_status", "row": s::STATUS_ACTIVE}))
        .unwrap();
    assert_eq!(result_pns(&host), ["PRT-00003"]);
    // The view survives a refresh.
    host.run("refresh", json!({})).unwrap();
    assert_eq!(result_pns(&host), ["PRT-00003"]);
    // Picking the active option again, or Any, clears that filter.
    host.run("search", json!({"path": "/filter_status", "row": s::STATUS_ACTIVE}))
        .unwrap();
    assert_eq!(result_pns(&host), ["PRT-00003", "PRT-00001"]);
    host.run("search", json!({"path": "/filter_project", "row": "*"}))
        .unwrap();
    assert_eq!(result_pns(&host), ["ME20-000001", "PRT-00003", "PRT-00001"]);
    assert_eq!(item(&host, "/status", s::FIELD_PROJECT), None);
}

#[test]
fn filter_lists_offer_every_type_status_and_project() {
    let mut host = acme_host();
    host.run("search", json!({"path": "/filter_type", "row": "assembly"}))
        .unwrap();
    assert_eq!(result_pns(&host), ["ASM-00004"]);
    assert_eq!(item(&host, "/status", s::FIELD_TYPE), Some("Assembly"));
    let types = rows(&host, "/filter_type", "name");
    assert_eq!(types[0], s::filter_option(false, s::STATUS_ANY));
    assert!(types.contains(&s::filter_option(true, "Assembly")), "{types:?}");
    assert_eq!(rows(&host, "/filter_type", "id")[0], "*");
    let statuses = rows(&host, "/filter_status", "name");
    assert_eq!(statuses.len(), 5);
    assert_eq!(statuses[0], s::filter_option(true, s::STATUS_ANY));
    assert_eq!(rows(&host, "/filter_project", "id"), ["*", "ACME-100", "ACME-200"]);
}

#[test]
fn search_refuses_an_unknown_status() {
    let mut host = acme_host();
    let e = host.run("search", json!({"status": "lost"})).unwrap_err();
    assert_eq!(reason(e), s::ERROR_UNKNOWN_STATUS);
    assert!(!host.user.contains_key("panel_view"));
}

#[test]
fn select_record_shows_details_decode_history_and_chain() {
    let mut host = acme_host();
    host.run("select-record", json!({"row": "0"})).unwrap();
    assert_eq!(item(&host, "/details", s::COLUMN_NUMBER), Some("PRT-00001"));
    assert_eq!(item(&host, "/details", s::COLUMN_STATUS), Some(s::STATUS_SUPERSEDED));
    assert_eq!(item(&host, "/details", s::DETAIL_PROJECT), Some("ACME-100"));
    assert_eq!(
        item(&host, "/details", s::DETAIL_SCHEME),
        Some(s::scheme_version("Simple", 1).as_str())
    );
    assert_eq!(rows(&host, "/decode", "text"), ["PRT", "-", "00001", "PRT-00001"]);
    assert_eq!(host.panel_text("/decode/0/meaning"), Some("Part"));
    assert_eq!(host.panel_text("/decode/2/segment"), Some(s::SEGMENT_SEQ));
    assert_eq!(rows(&host, "/history", "by"), [BY, BY]);
    assert_eq!(rows(&host, "/history", "note"), ["", "Replaced by PRT-00003"]);
    assert_eq!(host.panel_text("/history/0/date"), Some("2025-11-28"));
    assert_eq!(
        rows(&host, "/chain", "pn"),
        ["PRT-00001".to_owned(), s::indented(1, "PRT-00003")]
    );
    // The newer record shows the same chain.
    host.run("select-record", json!({"id": 2})).unwrap();
    assert_eq!(
        rows(&host, "/chain", "pn"),
        ["PRT-00001".to_owned(), s::indented(1, "PRT-00003")]
    );
    assert_eq!(item(&host, "/details", s::COLUMN_NUMBER), Some("PRT-00003"));
}

#[test]
fn select_record_by_number_decodes_codes() {
    let mut host = acme_host();
    host.run("select-record", json!({"pn": "ME20-000001"})).unwrap();
    assert_eq!(
        rows(&host, "/decode", "text"),
        ["ME", "20", "-", "000001", "ME20-000001"]
    );
    assert_eq!(
        rows(&host, "/decode", "meaning")[..2],
        [s::PRESET_MECHANICAL, s::PRESET_BRACKETS]
    );
    // No supersession, no chain.
    assert!(rows(&host, "/chain", "pn").is_empty());

    host.run("select-record", json!({"id": "1"})).unwrap();
    assert_eq!(item(&host, "/details", s::DETAIL_MANUFACTURER), Some("ACME Fasteners"));
    assert_eq!(item(&host, "/details", s::DETAIL_MPN), Some("ACME-M6-20"));
    assert_eq!(item(&host, "/details", s::DETAIL_SUPPLIER), Some("ACME Supply"));
    assert_eq!(item(&host, "/details", s::COLUMN_REVISION), None);
}

#[test]
fn select_record_refuses_unknown_records_and_clears_with_no_id() {
    let mut host = acme_host();
    for params in [json!({"id": 99}), json!({"id": "x"}), json!({"pn": "PRT-99999"})] {
        let e = host.run("select-record", params).unwrap_err();
        assert_eq!(reason(e), s::ERROR_NO_RECORD);
    }
    host.run("select-record", json!({"id": 3})).unwrap();
    assert_eq!(host.user["panel_view"]["selected"], 3);
    host.run("select-record", json!({"id": ""})).unwrap();
    assert_eq!(host.user["panel_view"]["selected"], Value::Null);
    assert_eq!(item(&host, "/details", s::COLUMN_NUMBER), None);
}

#[test]
fn select_record_puts_the_number_in_a_field_to_copy() {
    let mut host = acme_host();
    host.run("search", json!({})).unwrap();
    assert_eq!(host.panel_text("/selected/number"), Some(""));
    host.run("select-record", json!({"id": 2})).unwrap();
    assert_eq!(host.panel_text("/selected/number"), Some("PRT-00003"));

    // Typing in the field changes nothing; the next render puts the number back.
    let view = host.user["panel_view"].clone();
    let before = host.files.clone();
    host.run(
        "refresh",
        json!({"path": "/selected/number", "value": {"text": "junk"}}),
    )
    .unwrap();
    assert_eq!(host.panel_text("/selected/number"), Some("PRT-00003"));
    assert_eq!(host.user["panel_view"], view);
    assert_eq!(host.files, before);

    host.run("select-record", json!({"id": ""})).unwrap();
    assert_eq!(host.panel_text("/selected/number"), Some(""));

    // Offline, the number comes from the cache.
    host.run("select-record", json!({"id": 4})).unwrap();
    host.registry_granted = false;
    let reply = host.run("refresh", json!({})).unwrap();
    assert_eq!(reply["registry"], "offline");
    assert_eq!(host.panel_text("/selected/number"), Some("DWG-00005"));
}

#[test]
fn select_record_needs_a_registry() {
    let mut host = FakeHost::new();
    let e = host.run("select-record", json!({"id": 1})).unwrap_err();
    assert_eq!(reason(e), s::ERROR_NOT_SET_UP);
    let reply = host.run("select-record", json!({})).unwrap();
    assert_eq!(reply["registry"], "not_set_up");
}

#[test]
fn read_only_registries_still_search_and_select() {
    let mut host = acme_host();
    host.user
        .insert(owner::INSTALL_ID_KEY.into(), json!("ffffffffffffffffffffffffffffffff"));
    let before = host.files.clone();
    let reply = host.run("search", json!({"query": "frame"})).unwrap();
    assert_eq!(reply["registry"], "read_only");
    assert_eq!(result_pns(&host), ["DWG-00005", "ASM-00004"]);
    host.run("select-record", json!({"pn": "ASM-00004"})).unwrap();
    assert_eq!(item(&host, "/details", s::COLUMN_REVISION), Some("B"));
    assert_eq!(host.files, before, "read-only browsing wrote to the registry");
}

#[test]
fn set_display_name_changes_the_name_for_this_user() {
    let mut host = acme_host();
    let reply = host
        .run(
            "set-display-name",
            json!({"path": "/me/display_name", "value": {"text": " Sam Example "}}),
        )
        .unwrap();
    assert_eq!(reply["display_name"], "Sam Example");
    assert_eq!(host.user[owner::DISPLAY_NAME_KEY], "Sam Example");
    assert_eq!(item(&host, "/status", s::STATUS_DISPLAY_NAME), Some("Sam Example"));
    host.run("set-display-name", json!({"display_name": "Alex Example"}))
        .unwrap();
    assert_eq!(host.user[owner::DISPLAY_NAME_KEY], "Alex Example");

    let e = host.run("set-display-name", json!({"display_name": "  "})).unwrap_err();
    assert_eq!(reason(e), s::ERROR_DISPLAY_NAME);
    assert_eq!(host.user[owner::DISPLAY_NAME_KEY], "Alex Example");
}

#[test]
fn set_display_name_works_before_set_up_and_offline() {
    let mut host = FakeHost::new();
    host.registry_granted = false;
    let reply = host
        .run("set-display-name", json!({"display_name": "Sam Example"}))
        .unwrap();
    assert_eq!(reply["display_name"], "Sam Example");
    assert_eq!(reply["registry"], "unreachable");
}

#[test]
fn offline_mode_shows_the_cached_rows_read_only() {
    let mut host = acme_host();
    host.run("search", json!({})).unwrap();
    host.registry_granted = false;

    let reply = host.run("refresh", json!({})).unwrap();
    assert_eq!(reply["registry"], "offline");
    assert_eq!(reply["results"], 6);
    assert_eq!(item(&host, "/status", s::STATUS_REGISTRY), Some(s::STATUS_OFFLINE));
    assert_eq!(result_pns(&host).len(), 6);

    // Search runs over the cached rows only.
    let reply = host.run("search", json!({"query": "bracket"})).unwrap();
    assert_eq!(reply["registry"], "offline");
    assert_eq!(result_pns(&host), ["ME20-000001", "PRT-00003", "PRT-00001"]);
    host.run("search", json!({"query": "", "status": "obsolete"})).unwrap();
    assert_eq!(result_pns(&host), ["DWG-00005"]);

    // A cached record shows its summary; anything else is unknown.
    host.run("select-record", json!({"id": 4})).unwrap();
    assert_eq!(item(&host, "/details", s::COLUMN_NUMBER), Some("DWG-00005"));
    assert_eq!(item(&host, "/details", s::DETAIL_CACHED), Some(""));
    assert!(rows(&host, "/history", "by").is_empty());
    let e = host.run("select-record", json!({"id": 42})).unwrap_err();
    assert_eq!(reason(e), s::ERROR_NO_RECORD);

    // Shop settings cannot change offline.
    let e = host.run("save-settings", json!({"skip_letters": "IO"})).unwrap_err();
    assert_eq!(reason(e), s::ERROR_OFFLINE);
}

#[test]
fn an_unreachable_registry_with_no_cache_says_so() {
    let mut host = acme_host();
    host.registry_granted = false;
    let reply = host.run("search", json!({"query": "bracket"})).unwrap();
    assert_eq!(reply["registry"], "unreachable");
    assert_eq!(reply["results"], 0);
    assert_eq!(item(&host, "/status", s::STATUS_REGISTRY), Some(s::STATUS_UNREACHABLE));
    assert!(result_pns(&host).is_empty());
    assert_eq!(item(&host, "/status", s::STATUS_RESULTS), None);
}

#[test]
fn an_empty_folder_after_a_registry_is_offline_not_new() {
    let mut host = acme_host();
    host.run("search", json!({})).unwrap();
    // The drive is not connected: the mount point is there but empty.
    host.files.clear();

    let reply = host.run("refresh", json!({})).unwrap();
    assert_eq!(reply["registry"], "offline");
    assert_eq!(reply["results"], 6);
    host.run("select-record", json!({"id": 4})).unwrap();
    assert_eq!(item(&host, "/details", s::DETAIL_CACHED), Some(""));

    // Setting up there needs the tick, so a new registry is not started by mistake.
    let e = host
        .run("set-up", json!({"display_name": "Robin Example"}))
        .unwrap_err();
    assert_eq!(reason(e), s::ERROR_CONFIRM_NEW_REGISTRY);
    assert!(host.files.is_empty());

    let reply = host
        .run("set-up", json!({"display_name": "Robin Example", "new_registry": true}))
        .unwrap();
    assert_eq!(reply["registry"], "owner");
    assert!(host.files.contains_key("owner.json"));
    assert!(!host.user.contains_key("recent_rows"));
}

#[test]
fn refresh_panel_also_opens_the_panel() {
    let mut host = acme_host();
    assert!(!host.panel_visible);
    host.run("refresh", json!({})).unwrap();
    assert!(host.panel_visible);
}
