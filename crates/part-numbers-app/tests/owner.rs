use part_numbers_app::fake::FakeHost;
use part_numbers_app::host::HostError;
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
