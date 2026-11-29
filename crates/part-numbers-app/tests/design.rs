use part_numbers_app::fake::FakeHost;
use part_numbers_app::host::HostError;
use part_numbers_core::{METADATA_NAMESPACE, strings as s};
use serde_json::{Value, json};

/// The reply of an entry that must succeed (helpers may not unwrap outside `#[test]`).
fn ok(reply: Result<Value, HostError>) -> Value {
    assert!(reply.is_ok(), "{reply:?}");
    reply.unwrap_or_default()
}

fn open_design(host: &mut FakeHost, properties: Value, metadata: Value) {
    // SolidCraft keeps the design properties and other tools' keys in one metadata object.
    let mut merged = metadata;
    for (key, value) in properties.as_object().into_iter().flatten() {
        merged[key] = value.clone();
    }
    host.replies
        .insert("document.inspect".into(), json!({"metadata": merged}));
}

/// A set-up registry with two numbered designs; returns the host and both numbers.
fn registry() -> (FakeHost, Vec<Value>) {
    let mut host = FakeHost::new();
    ok(host.run("set-up", json!({"display_name": "Robin Example"})));
    host.design_token = json!("design-1");
    let mut numbers = Vec::new();
    for _ in 0..2 {
        open_design(&mut host, json!({}), json!({}));
        numbers.push(ok(host.run("assign", json!({})))["pn"].clone());
    }
    (host, numbers)
}

/// Opens a design that carries what `assign` wrote for `pn`.
fn open_numbered(host: &mut FakeHost, pn: &Value, revision: &str) {
    let id = record_id(host, pn);
    assert!(id.is_some(), "{pn} has no record");
    open_design(
        host,
        json!({"part_number": pn, "revision": revision}),
        json!({METADATA_NAMESPACE: {"record_id": id}}),
    );
}

fn record_id(host: &FakeHost, pn: &Value) -> Option<u64> {
    let shard = host.file_json("records/000000-000499.json")?;
    let record = shard["records"].as_array()?.iter().find(|r| r["pn"] == *pn)?;
    record["id"].as_u64()
}

fn codes(reply: &Value) -> Vec<&str> {
    let warnings = reply["warnings"].as_array().into_iter().flatten();
    warnings.map(|w| w["code"].as_str().unwrap_or("")).collect()
}

fn check(host: &mut FakeHost) -> Value {
    ok(host.run("check-design", json!({})))
}

#[test]
fn check_design_needs_a_registry_and_a_design() {
    let mut host = FakeHost::new();
    host.design_token = json!("design-1");
    match host.run("check-design", json!({})) {
        Err(HostError::InvalidInput { reason, .. }) => assert_eq!(reason, s::ERROR_NOT_SET_UP),
        other => panic!("{other:?}"),
    }
    let (mut host, _) = registry();
    host.design_token = Value::Null;
    assert!(host.run("check-design", json!({})).is_err());
}

#[test]
fn a_numbered_design_has_no_warnings() {
    let (mut host, pns) = registry();
    open_numbered(&mut host, &pns[0], "01");
    host.commands.clear();
    let reply = check(&mut host);
    assert_eq!(reply["pn"], pns[0]);
    assert_eq!(reply["status"], "active");
    assert!(codes(&reply).is_empty(), "{reply}");
    assert!(host.commands.iter().all(|(c, _)| c == "document.inspect"));
}

#[test]
fn check_design_flags_a_missing_or_unknown_number() {
    let (mut host, pns) = registry();
    open_design(&mut host, json!({}), json!({}));
    assert_eq!(codes(&check(&mut host)), ["no_number"]);

    open_design(&mut host, json!({"part_number": "NOPE-1"}), json!({}));
    let reply = check(&mut host);
    assert_eq!(codes(&reply), ["unknown"]);
    assert_eq!(reply["warnings"][0]["message"], s::check_unknown("NOPE-1"));

    open_design(&mut host, json!({"part_number": pns[0], "revision": "01"}), json!({}));
    assert_eq!(codes(&check(&mut host)), ["not_linked"]);

    let id = record_id(&host, &pns[1]);
    open_design(
        &mut host,
        json!({"part_number": pns[0], "revision": "01"}),
        json!({METADATA_NAMESPACE: {"record_id": id}}),
    );
    assert_eq!(codes(&check(&mut host)), ["mismatch"]);
}

#[test]
fn check_design_flags_a_wrong_revision() {
    let (mut host, pns) = registry();
    host.run("revise", json!({"pn": pns[0]})).unwrap();
    open_numbered(&mut host, &pns[0], "01");
    let reply = check(&mut host);
    assert_eq!(codes(&reply), ["revision"]);
    assert_eq!(reply["warnings"][0]["message"], s::check_revision("01", "02"));
}

#[test]
fn check_design_says_what_to_use_instead() {
    let (mut host, pns) = registry();
    host.run("supersede", json!({"old": [pns[0]], "new": [pns[1]]}))
        .unwrap();
    open_numbered(&mut host, &pns[0], "01");
    let reply = check(&mut host);
    assert_eq!(codes(&reply), ["use_instead"]);
    let pn = pns[0].as_str().unwrap();
    let new = pns[1].as_str().unwrap();
    assert_eq!(
        reply["warnings"][0]["message"],
        s::check_use_instead(pn, s::STATUS_WORD_SUPERSEDED, new)
    );
    assert_eq!(
        reply["warnings"][0]["message"],
        format!("{pn} is superseded. Use {new} instead")
    );
}

#[test]
fn check_design_flags_obsolete_and_void_parts() {
    let (mut host, pns) = registry();
    host.run("obsolete", json!({"pn": pns[0]})).unwrap();
    open_numbered(&mut host, &pns[0], "01");
    assert_eq!(codes(&check(&mut host)), ["status"]);

    host.run("void", json!({"pn": pns[1], "reason": "Typo"})).unwrap();
    open_numbered(&mut host, &pns[1], "01");
    let reply = check(&mut host);
    assert_eq!(codes(&reply), ["void"]);
    assert_eq!(reply["status"], "void");
}

#[test]
fn check_design_works_on_a_read_only_install() {
    let (mut host, pns) = registry();
    open_numbered(&mut host, &pns[0], "01");
    host.user.clear();
    assert!(codes(&check(&mut host)).is_empty());
}

/// The value next to `item` on the This design tab.
fn design_row<'a>(host: &'a FakeHost, item: &str) -> Vec<&'a str> {
    (0..)
        .map_while(|i| host.panel_text(&format!("/design/{i}/item")).map(|t| (i, t)))
        .filter(|(_, t)| *t == item)
        .filter_map(|(i, _)| host.panel_text(&format!("/design/{i}/value")))
        .collect()
}

#[test]
fn check_design_shows_its_result_on_the_this_design_tab() {
    let (mut host, pns) = registry();
    open_numbered(&mut host, &pns[0], "01");
    check(&mut host);
    let pn = pns[0].as_str().unwrap_or_default();
    assert_eq!(design_row(&host, s::COLUMN_NUMBER), [pn]);
    assert_eq!(design_row(&host, s::COLUMN_REVISION), ["01"]);
    assert_eq!(design_row(&host, s::COLUMN_STATUS), [s::STATUS_ACTIVE]);
    assert_eq!(design_row(&host, s::DESIGN_RESULT), [s::DESIGN_OK]);
    // The rest of the panel is still filled.
    assert!(host.panel_text("/status/0/value").is_some());

    open_design(&mut host, json!({"part_number": "NOPE-1"}), json!({}));
    check(&mut host);
    assert_eq!(design_row(&host, s::COLUMN_NUMBER), ["NOPE-1"]);
    assert_eq!(design_row(&host, s::DESIGN_WARNING), [s::check_unknown("NOPE-1")]);
    assert!(design_row(&host, s::DESIGN_RESULT).is_empty());
}
