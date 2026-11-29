use part_numbers_app::fake::FakeHost;
use part_numbers_app::host::HostError;
use part_numbers_core::registry;
use serde_json::json;

#[test]
fn refresh_on_empty_folder_reports_not_set_up() {
    let mut host = FakeHost::new();
    let reply = host.run("refresh", json!({})).unwrap();
    assert_eq!(reply["registry"], "not_set_up");
    assert_eq!(host.panel_text("/status/0/value"), Some("Not set up"));
}

#[test]
fn set_up_claims_the_folder() {
    let mut host = FakeHost::new();
    let reply = host.run("set-up", json!({"display_name": "Robin Example"})).unwrap();
    assert_eq!(reply["registry"], "owner");
    let owner = host.file_json("owner.json").unwrap();
    assert_eq!(owner["install_id"], host.user["install_id"]);
    assert_eq!(host.run("refresh", json!({})).unwrap()["registry"], "owner");
}

#[test]
fn set_up_writes_default_settings_once() {
    let mut host = FakeHost::new();
    host.run("set-up", json!({"display_name": "Robin Example"})).unwrap();
    let config = host.file_json("config.json").unwrap();
    assert_eq!(config["schema_version"], 1);
    let decoded = registry::decode_config(config.to_string().as_bytes()).unwrap();
    assert_eq!(decoded, registry::Config::new());

    // Settings already in the folder are kept; a newer file is refused, not overwritten.
    let mut host = FakeHost::new();
    let mut custom = registry::Config::new();
    custom.save_as_template = Some("{pn}_{rev}".into());
    let bytes = registry::encode("config.json", &custom).unwrap();
    host.files.insert("config.json".into(), bytes.clone());
    host.run("set-up", json!({"display_name": "Robin Example"})).unwrap();
    assert_eq!(host.files.get("config.json"), Some(&bytes));

    let mut host = FakeHost::new();
    host.files
        .insert("config.json".into(), b"{\"schema_version\": 2}".to_vec());
    let err = host
        .run("set-up", json!({"display_name": "Robin Example"}))
        .unwrap_err();
    assert!(matches!(err, HostError::InvalidInput { .. }));
    assert!(!host.files.contains_key("owner.json"));
}

#[test]
fn owner_files_are_checked_like_registry_files() {
    for body in [
        "{\"schema_version\": 2, \"install_id\": \"0123456789abcdef0123456789abcdef\"}",
        "{\"install_id\": \"0123456789abcdef0123456789abcdef\"}",
        "{\"schema_version\": 1, \"install_id\": 7}",
        "[",
    ] {
        let mut host = FakeHost::new();
        host.files.insert("owner.json".into(), body.as_bytes().to_vec());
        let err = host.run("refresh", json!({})).unwrap_err();
        assert!(matches!(err, HostError::InvalidInput { .. }), "{body}");
    }
}

#[test]
fn other_install_is_read_only() {
    let mut host = FakeHost::new();
    host.run("set-up", json!({"display_name": "Robin Example"})).unwrap();
    host.user.clear();
    assert_eq!(host.run("refresh", json!({})).unwrap()["registry"], "read_only");
    let err = host.run("set-up", json!({"display_name": "Sam Example"})).unwrap_err();
    assert!(matches!(err, HostError::InvalidInput { .. }));
}

#[test]
fn set_up_needs_a_name_and_writes_nothing_on_failure() {
    let mut host = FakeHost::new();
    assert!(host.run("set-up", json!({"display_name": "  "})).is_err());
    assert!(host.files.is_empty());
    assert!(host.user.is_empty());
}

#[test]
fn set_up_without_the_folder_is_refused() {
    let mut host = FakeHost::new();
    host.registry_granted = false;
    let err = host
        .run("set-up", json!({"display_name": "Robin Example"}))
        .unwrap_err();
    assert!(matches!(err, HostError::PermissionDenied(_)));
}

#[test]
fn unknown_entry_is_invalid_input() {
    let mut host = FakeHost::new();
    assert!(matches!(
        host.run("nope", json!({})),
        Err(HostError::InvalidInput { .. })
    ));
}
