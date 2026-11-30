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
    // Only reads: whether it is a preview, the design, then its component list.
    let read = ["plugin.preview", "document.inspect", "component.list"];
    assert!(
        host.commands.iter().all(|(c, _)| read.contains(&c.as_str())),
        "{:?}",
        host.commands
    );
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

#[test]
fn every_panel_update_checks_the_design_again() {
    let (mut host, pns) = registry();
    open_numbered(&mut host, &pns[0], "01");
    ok(host.run("refresh", json!({})));
    assert_eq!(design_row(&host, s::DESIGN_RESULT), [s::DESIGN_OK]);

    // The design changed since; the next panel update says so without pressing Check design.
    open_design(&mut host, json!({}), json!({}));
    ok(host.run("search", json!({"query": ""})));
    assert_eq!(design_row(&host, s::COLUMN_NUMBER), [s::STATUS_NOT_SET]);
    assert_eq!(design_row(&host, s::COLUMN_REVISION), [s::CHECK_NO_REVISION]);
    assert_eq!(design_row(&host, s::DESIGN_WARNING), [s::CHECK_NO_NUMBER]);
}

#[test]
fn with_no_design_open_the_tab_says_so_and_reads_nothing() {
    let (mut host, _) = registry();
    host.design_token = Value::Null;
    host.commands.clear();
    ok(host.run("refresh", json!({})));
    assert_eq!(design_row(&host, s::COLUMN_ITEM), [s::DESIGN_NONE_OPEN]);
    // Only the preview question; no design command.
    let commands: Vec<&str> = host.commands.iter().map(|(c, _)| c.as_str()).collect();
    assert_eq!(commands, ["plugin.preview"]);
}

#[test]
fn without_a_registry_the_tab_shows_only_the_design_itself() {
    let mut host = FakeHost::new();
    host.design_token = json!("design-1");
    open_design(&mut host, json!({"part_number": "ACME-1", "revision": "B"}), json!({}));
    ok(host.run("refresh", json!({})));
    assert_eq!(design_row(&host, s::COLUMN_NUMBER), ["ACME-1"]);
    assert_eq!(design_row(&host, s::COLUMN_REVISION), ["B"]);
    assert!(design_row(&host, s::DESIGN_WARNING).is_empty());
    assert!(design_row(&host, s::DESIGN_RESULT).is_empty());
}

/// Gives the open design components `(id, name, metadata reply)`.
fn components(host: &mut FakeHost, parts: &[(u64, &str, Value)]) {
    let mut nodes = vec![json!({"id": 0, "name": "Design", "parent": null})];
    for (id, name, reply) in parts {
        nodes.push(json!({"id": id, "name": name, "parent": 0}));
        let mut reply = reply.clone();
        reply["component"] = json!(id);
        reply["name"] = json!(name);
        host.replies.insert(format!("component.metadata#{id}"), reply);
    }
    host.replies
        .insert("component.list".into(), json!({"components": nodes}));
}

/// The Components tab as `(component, number, revision, result)` rows.
fn part_rows(host: &FakeHost) -> Vec<[String; 4]> {
    let cell = |i: usize, key: &str| {
        host.panel_text(&format!("/design_parts/{i}/{key}"))
            .unwrap_or("")
            .to_owned()
    };
    (0..)
        .take_while(|i| host.panel_text(&format!("/design_parts/{i}/id")).is_some())
        .map(|i| {
            [
                cell(i, "component"),
                cell(i, "pn"),
                cell(i, "revision"),
                cell(i, "result"),
            ]
        })
        .collect()
}

#[test]
fn the_components_tab_checks_each_component_problems_first() {
    let (mut host, pns) = registry();
    open_numbered(&mut host, &pns[0], "01");
    let id = record_id(&host, &pns[1]);
    let pn = pns[1].as_str().unwrap_or_default();
    components(
        &mut host,
        &[
            (
                3,
                "Bracket",
                json!({"part_number": pn, "revision": "01", "metadata": {METADATA_NAMESPACE: {"record_id": id}}}),
            ),
            (5, "Spacer", json!({"metadata": {}})),
            (7, "Washer", json!({"part_number": "NOPE-9", "metadata": {}})),
        ],
    );
    ok(host.run("refresh", json!({})));
    let rows = part_rows(&host);
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert_eq!(
        rows[0],
        [
            "Spacer".to_owned(),
            String::new(),
            String::new(),
            s::PART_NO_NUMBER.to_owned()
        ]
    );
    assert_eq!(rows[1][0], "Washer");
    assert_eq!(rows[1][3], s::check_unknown("NOPE-9"));
    assert_eq!(
        rows[2],
        [
            "Bracket".to_owned(),
            pn.to_owned(),
            "01".to_owned(),
            s::DESIGN_OK.to_owned()
        ]
    );
    // Each component is read once, by id.
    let asked: Vec<&Value> = host
        .commands
        .iter()
        .filter(|(c, _)| c == "component.metadata")
        .map(|(_, a)| &a["component"])
        .collect();
    assert_eq!(asked, [&json!(3), &json!(5), &json!(7)]);
}

#[test]
fn the_components_tab_flags_a_stale_revision_and_a_moved_number() {
    let (mut host, pns) = registry();
    host.run("revise", json!({"pn": pns[0]})).unwrap();
    open_numbered(&mut host, &pns[1], "01");
    let id0 = record_id(&host, &pns[0]);
    let pn0 = pns[0].as_str().unwrap_or_default();
    let pn1 = pns[1].as_str().unwrap_or_default();
    components(
        &mut host,
        &[
            (
                2,
                "Old",
                json!({"part_number": pn0, "revision": "01", "metadata": {METADATA_NAMESPACE: {"record_id": id0}}}),
            ),
            (
                4,
                "Moved",
                json!({"part_number": pn1, "metadata": {METADATA_NAMESPACE: {"record_id": id0}}}),
            ),
        ],
    );
    ok(host.run("refresh", json!({})));
    let rows = part_rows(&host);
    assert_eq!(rows[0][3], s::part_revision("02"));
    assert_eq!(rows[1][1], pn0);
    assert!(rows[1][3].contains(&s::part_mismatch(pn0)), "{rows:?}");
}

#[test]
fn a_large_assembly_lists_a_capped_number_of_components() {
    let (mut host, _) = registry();
    open_design(&mut host, json!({}), json!({}));
    let parts: Vec<(u64, String)> = (1..=150).map(|i| (i, format!("Part {i}"))).collect();
    let parts: Vec<(u64, &str, Value)> = parts.iter().map(|(i, n)| (*i, n.as_str(), json!({}))).collect();
    components(&mut host, &parts);
    host.commands.clear();
    ok(host.run("refresh", json!({})));
    let rows = part_rows(&host);
    assert_eq!(rows.len(), part_numbers_app::entries::design::MAX_PART_ROWS);
    let shown = rows.len() - 1;
    assert_eq!(rows[shown][0], s::parts_more(150 - shown));
    let asked = host.commands.iter().filter(|(c, _)| c == "component.metadata").count();
    assert_eq!(asked, part_numbers_app::entries::design::MAX_PARTS_CHECKED);
}

#[test]
fn offline_the_components_tab_lists_numbers_without_checking() {
    let mut host = FakeHost::new();
    host.design_token = json!("design-1");
    open_design(&mut host, json!({}), json!({}));
    components(
        &mut host,
        &[(3, "Bracket", json!({"part_number": "ACME-7", "revision": "C"}))],
    );
    ok(host.run("refresh", json!({})));
    assert_eq!(
        part_rows(&host),
        [["Bracket".to_owned(), "ACME-7".to_owned(), "C".to_owned(), String::new()]]
    );
}

#[test]
fn check_design_opens_the_panel_and_logs_a_summary_last() {
    let (mut host, pns) = registry();
    open_numbered(&mut host, &pns[0], "01");
    check(&mut host);
    assert!(host.panel_visible);
    assert_eq!(host.logs.last().map(|(_, l)| l.as_str()), Some(s::CHECK_DESIGN_FINE));

    host.run("revise", json!({"pn": pns[0]})).unwrap();
    open_numbered(&mut host, &pns[0], "01");
    host.logs.clear();
    let reply = check(&mut host);
    let message = reply["warnings"][0]["message"].as_str().unwrap_or("").to_owned();
    assert!(host.logs.iter().any(|(_, l)| *l == message), "{:?}", host.logs);
    assert_eq!(
        host.logs.last().map(|(_, l)| l.clone()),
        Some(s::check_design_summary(1))
    );
}
