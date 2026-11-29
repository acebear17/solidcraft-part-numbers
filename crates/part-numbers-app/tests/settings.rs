//! Settings entries (Stage 5): save-settings, edit-scheme, edit-code-list and edit-types.

// Inside cfg(test), so the shared helpers may unwrap.
#[cfg(test)]
mod common;

use common::acme_host;
use part_numbers_app::fake::FakeHost;
use part_numbers_app::host::HostError;
use part_numbers_app::owner;
use part_numbers_core::strings as s;
use serde_json::{Value, json};

const ENTRIES: [&str; 4] = ["save-settings", "edit-scheme", "edit-code-list", "edit-types"];

fn invalid(e: HostError) -> (String, String) {
    match e {
        HostError::InvalidInput { field, reason } => (field, reason),
        other => ("not invalid input".into(), format!("{other:?}")),
    }
}

fn config(host: &FakeHost) -> Value {
    host.file_json("config.json").unwrap_or(Value::Null)
}

static NULL: Value = Value::Null;

/// The item in `list` whose `key` is `value`, or null.
fn find<'a>(list: &'a Value, key: &str, value: &str) -> &'a Value {
    list.as_array()
        .and_then(|items| items.iter().find(|i| i[key] == value))
        .unwrap_or(&NULL)
}

#[test]
fn save_settings_changes_skip_letters_and_the_template() {
    let mut host = acme_host();
    let reply = host
        .run(
            "save-settings",
            json!({"skip_letters": "ioqsxz", "save_as_template": "{pn}-{rev}"}),
        )
        .unwrap();
    assert_eq!(reply["registry"], "owner");
    let c = config(&host);
    assert_eq!(c["revisions"]["skip"], "IOQSXZ");
    assert_eq!(c["save_as_template"], "{pn}-{rev}");
    host.run("save-settings", json!({"save_as_template": ""})).unwrap();
    assert!(config(&host)["save_as_template"].is_null());
    assert_eq!(config(&host)["revisions"]["skip"], "IOQSXZ");
}

#[test]
fn edit_scheme_adds_a_version_and_keeps_the_old_one() {
    let mut host = acme_host();
    let before = config(&host)["book"]["schemes"].as_array().map(Vec::len).unwrap();
    host.run("edit-scheme", json!({"name": "Simple", "digits": 6})).unwrap();
    let c = config(&host);
    let schemes = c["book"]["schemes"].as_array().unwrap();
    assert_eq!(schemes.len(), before + 1);
    let v2 = schemes
        .iter()
        .find(|v| v["name"] == "Simple" && v["version"] == 2)
        .unwrap();
    assert!(v2.to_string().contains("\"digits\":6"), "{v2}");
    assert!(
        schemes
            .iter()
            .any(|v| v["name"] == "Simple" && v["version"] == 1 && v.to_string().contains("\"digits\":5"))
    );
    host.run("edit-scheme", json!({"name": "Meaningful", "counter": "shared"}))
        .unwrap();
    let c = config(&host);
    assert!(
        c["book"]["schemes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["name"] == "Meaningful" && v["version"] == 2)
    );
}

#[test]
fn edit_scheme_refuses_bad_changes() {
    let mut host = acme_host();
    let cases = [
        (json!({"name": "Simple"}), "request", s::ERROR_NOTHING_TO_CHANGE),
        (json!({"name": "Nope", "digits": 4}), "name", s::ERROR_UNKNOWN_SCHEME),
        (
            json!({"name": "Simple", "counter": "sometimes"}),
            "counter",
            s::ERROR_COUNTER,
        ),
        (
            json!({"name": "Fixed", "segments": [{"kind": "fixed", "text": "X"}], "digits": 3}),
            "digits",
            s::ERROR_DIGITS,
        ),
    ];
    let before = config(&host);
    for (params, field, reason) in cases {
        let (f, r) = invalid(host.run("edit-scheme", params.clone()).unwrap_err());
        assert_eq!((f.as_str(), r.as_str()), (field, reason), "{params}");
    }
    assert_eq!(config(&host), before);
}

#[test]
fn edit_code_list_adds_changes_and_retires_codes() {
    let mut host = acme_host();
    host.run(
        "edit-code-list",
        json!({"list": "Area", "code": "40", "parent": "me", "description": "Housings"}),
    )
    .unwrap();
    let area = |host: &FakeHost| find(&config(host)["book"]["code_lists"], "name", "Area").clone();
    let me = find(&area(&host)["codes"], "value", "ME").clone();
    assert_eq!(find(&me["children"], "value", "40")["description"], "Housings");
    host.run(
        "edit-code-list",
        json!({"list": "Area", "code": "ME", "notes": "ACME shop floor"}),
    )
    .unwrap();
    assert_eq!(find(&area(&host)["codes"], "value", "ME")["notes"], "ACME shop floor");
    host.run(
        "edit-code-list",
        json!({"list": "Area", "code": "40", "parent": "ME", "status": "retired"}),
    )
    .unwrap();
    let me = find(&area(&host)["codes"], "value", "ME").clone();
    assert_eq!(find(&me["children"], "value", "40")["status"], "retired");
}

#[test]
fn edit_code_list_refuses_bad_changes() {
    let mut host = acme_host();
    let before = config(&host);
    let cases = [
        (
            json!({"list": "Area", "code": "10", "parent": "ZZ", "description": "x"}),
            "parent",
            s::ERROR_NO_PARENT,
        ),
        (
            json!({"list": "Area", "code": "ME", "status": "gone"}),
            "status",
            s::ERROR_CODE_STATUS,
        ),
        (
            json!({"list": "Area", "code": "ME", "description": "Mechanical"}),
            "request",
            s::ERROR_NOTHING_TO_CHANGE,
        ),
    ];
    for (params, field, reason) in cases {
        let (f, r) = invalid(host.run("edit-code-list", params.clone()).unwrap_err());
        assert_eq!((f.as_str(), r.as_str()), (field, reason), "{params}");
    }
    assert_eq!(config(&host), before);
}

#[test]
fn edit_types_adds_and_changes_types() {
    let mut host = acme_host();
    host.run(
        "edit-types",
        json!({"key": "fixture", "name": "Fixture", "prefix": "fix", "has_file": false}),
    )
    .unwrap();
    let c = config(&host);
    let t = find(&c["types"], "key", "fixture");
    assert_eq!(t["prefix"], "FIX");
    assert_eq!(t["has_file"], false);
    assert_eq!(t["enabled"], true);
    host.run("edit-types", json!({"key": "drawing", "enabled": false}))
        .unwrap();
    assert_eq!(find(&config(&host)["types"], "key", "drawing")["enabled"], false);
    // The panel's types table shows the new prefix.
    assert!(
        (0..)
            .map_while(|i| host.panel_text(&format!("/types/{i}/prefix")).map(str::to_owned))
            .any(|p| p == "FIX")
    );
}

#[test]
fn edit_types_refuses_bad_changes() {
    let mut host = acme_host();
    let before = config(&host);
    let cases = [
        (json!({"key": "jig", "name": "Jig"}), "key", s::ERROR_NEW_TYPE),
        (json!({"key": "part"}), "request", s::ERROR_NOTHING_TO_CHANGE),
        (
            json!({"key": "part", "enabled": "yes"}),
            "enabled",
            "must be true or false",
        ),
    ];
    for (params, field, reason) in cases {
        let (f, r) = invalid(host.run("edit-types", params.clone()).unwrap_err());
        assert_eq!((f.as_str(), r.as_str()), (field, reason), "{params}");
    }
    assert_eq!(config(&host), before);
}

#[test]
fn save_settings_with_nothing_set_changes_nothing() {
    let mut host = acme_host();
    let (f, r) = invalid(host.run("save-settings", json!({})).unwrap_err());
    assert_eq!((f.as_str(), r.as_str()), ("request", s::ERROR_NOTHING_TO_CHANGE));
}

#[test]
fn settings_need_a_registry_this_install_owns() {
    for entry in ENTRIES {
        let mut host = FakeHost::new();
        let (f, r) = invalid(host.run(entry, json!({"skip_letters": "I"})).unwrap_err());
        assert_eq!((f.as_str(), r.as_str()), ("registry", s::ERROR_NOT_SET_UP), "{entry}");

        let mut host = acme_host();
        host.user
            .insert(owner::INSTALL_ID_KEY.into(), json!("ffffffffffffffffffffffffffffffff"));
        let before = host.files.clone();
        let (f, r) = invalid(host.run(entry, json!({"skip_letters": "I"})).unwrap_err());
        assert_eq!(
            (f.as_str(), r.as_str()),
            ("registry", s::ERROR_OWNED_ELSEWHERE),
            "{entry}"
        );
        assert_eq!(host.files, before);

        let mut host = acme_host();
        host.registry_granted = false;
        let (f, r) = invalid(host.run(entry, json!({"skip_letters": "I"})).unwrap_err());
        assert_eq!((f.as_str(), r.as_str()), ("registry", s::ERROR_OFFLINE), "{entry}");
    }
}
