use part_numbers_app::fake::FakeHost;
use part_numbers_app::host::{HostError, Level};
use part_numbers_core::{METADATA_NAMESPACE, strings as s};
use serde_json::{Value, json};

/// The reply of an entry that must succeed (helpers may not unwrap outside `#[test]`).
fn ok(reply: Result<Value, HostError>) -> Value {
    assert!(reply.is_ok(), "{reply:?}");
    reply.unwrap_or_default()
}

/// A set-up registry owned by this install, with an empty design open.
fn owner() -> FakeHost {
    let mut host = FakeHost::new();
    ok(host.run("set-up", json!({"display_name": "Robin Example"})));
    host.design_token = json!("design-1");
    open_design(&mut host, json!({}), json!({}));
    host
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

/// Makes the open design show what the last `document.metadata.set` wrote, as SolidCraft would.
fn apply_metadata(host: &mut FakeHost) {
    let reply = host.replies.get("document.inspect").cloned().unwrap_or_default();
    let mut metadata = reply["metadata"].clone();
    for (name, args) in host.commands.clone() {
        if name != "document.metadata.set" {
            continue;
        }
        for (key, value) in args["values"].as_object().into_iter().flatten() {
            metadata[key] = value.clone();
        }
    }
    open_design(host, json!({}), metadata);
    host.commands.clear();
}

fn sent<'a>(host: &'a FakeHost, command: &str) -> Vec<&'a Value> {
    host.commands
        .iter()
        .filter(|(name, _)| name == command)
        .map(|(_, args)| args)
        .collect()
}

fn message(err: HostError) -> String {
    match err {
        HostError::InvalidInput { reason, .. } => reason,
        other => format!("not an input error: {other:?}"),
    }
}

/// Assigns a number to the open design and makes the design show it.
fn assign(host: &mut FakeHost, params: Value) -> Value {
    let reply = ok(host.run("assign", params));
    apply_metadata(host);
    reply
}

#[test]
fn assign_needs_a_set_up_registry_this_install_owns() {
    let mut host = FakeHost::new();
    host.design_token = json!("design-1");
    let err = host.run("assign", json!({})).unwrap_err();
    assert_eq!(message(err), s::ERROR_NOT_SET_UP);

    let mut host = owner();
    host.user.remove("install_id");
    let err = host.run("assign", json!({})).unwrap_err();
    assert_eq!(message(err), s::ERROR_OWNED_ELSEWHERE);
    assert!(host.commands.is_empty());
}

#[test]
fn assign_needs_an_open_design() {
    let mut host = owner();
    host.design_token = Value::Null;
    assert_eq!(message(host.run("assign", json!({})).unwrap_err()), s::ERROR_NO_DESIGN);
}

#[test]
fn assign_writes_the_number_into_the_design() {
    let mut host = owner();
    open_design(&mut host, json!({"description": "Bracket"}), json!({}));
    let reply = host.run("assign", json!({})).unwrap();
    let pn = reply["pn"].as_str().unwrap().to_owned();
    assert_eq!(reply["revision"], "01");
    assert_eq!(reply["description"], "Bracket");

    let set = sent(&host, "document.metadata.set");
    assert_eq!(set.len(), 1);
    let values = &set[0]["values"];
    assert_eq!(values["part_number"], pn.as_str());
    assert_eq!(values["revision"], "01");
    assert_eq!(values["description"], "Bracket");
    let data = &values[METADATA_NAMESPACE];
    assert!(data["record_id"].is_u64());
    assert!(data["scheme"]["name"].is_string());
    assert!(data["scheme"]["version"].is_u64());
    // Save As is off by default, and the open design is never renamed.
    assert!(sent(&host, "file.save_as").is_empty());

    // The record and the counter were saved.
    let records: Vec<_> = host.files.keys().filter(|k| k.starts_with("records/")).collect();
    assert_eq!(records.len(), 1);
    assert!(host.files.contains_key("counters.json"));
}

#[test]
fn assign_twice_keeps_the_number() {
    let mut host = owner();
    let first = assign(&mut host, json!({}));
    let again = host.run("assign", json!({})).unwrap();
    assert_eq!(again["already"], true);
    assert_eq!(again["pn"], first["pn"]);
    assert!(sent(&host, "document.metadata.set").is_empty());
}

#[test]
fn assign_gives_each_design_its_own_number() {
    let mut host = owner();
    let first = assign(&mut host, json!({}));
    open_design(&mut host, json!({}), json!({}));
    let second = assign(&mut host, json!({}));
    assert_ne!(first["pn"], second["pn"]);
}

#[test]
fn assign_takes_a_typed_number_once() {
    let mut host = owner();
    let first = assign(&mut host, json!({}));
    open_design(&mut host, json!({}), json!({}));
    let err = host.run("assign", json!({"pn": first["pn"]})).unwrap_err();
    assert!(message(err).contains("already in the registry"));
}

#[test]
fn assign_refuses_a_turned_off_or_unknown_type() {
    let mut host = owner();
    assert!(host.run("assign", json!({"type": "nope"})).is_err());
    assert!(host.commands.iter().all(|(c, _)| c != "document.metadata.set"));
}

#[test]
fn save_as_follows_the_template() {
    let mut host = owner();
    open_design(&mut host, json!({"description": "Top / cover: v2"}), json!({}));
    let reply = host.run("assign", json!({"save_as": true})).unwrap();
    let pn = reply["pn"].as_str().unwrap();
    let saves = sent(&host, "file.save_as");
    assert_eq!(saves.len(), 1);
    assert_eq!(
        saves[0]["path"],
        format!("grant:registry/{pn}_01_Top _ cover_ v2.solidcraft")
    );
}

#[test]
fn a_registry_template_turns_save_as_on() {
    let mut host = owner();
    let mut config = host.file_json("config.json").unwrap();
    config["save_as_template"] = json!("{pn}-{rev}");
    host.files.insert("config.json".into(), config.to_string().into_bytes());
    let reply = host.run("assign", json!({})).unwrap();
    let pn = reply["pn"].as_str().unwrap();
    assert_eq!(
        sent(&host, "file.save_as")[0]["path"],
        format!("grant:registry/{pn}-01.solidcraft")
    );
    // The user can still say no for one design.
    open_design(&mut host, json!({}), json!({}));
    host.commands.clear();
    host.run("assign", json!({"save_as": false})).unwrap();
    assert!(sent(&host, "file.save_as").is_empty());
}

#[test]
fn revise_and_release_follow_the_revision_rules() {
    let mut host = owner();
    assign(&mut host, json!({}));
    let revised = host.run("revise", json!({})).unwrap();
    assert_eq!(revised["revision"], "02");
    assert_eq!(sent(&host, "document.metadata.set")[0]["values"]["revision"], "02");
    apply_metadata(&mut host);

    let released = host.run("release", json!({})).unwrap();
    assert_eq!(released["revision"], "A");
    assert!(sent(&host, "drawing.sheet.set").is_empty());
    apply_metadata(&mut host);
    assert!(host.run("release", json!({})).is_err(), "nothing left to release");
}

#[test]
fn release_fills_the_drawing_sheet() {
    let mut host = owner();
    open_design(&mut host, json!({"description": "Bracket"}), json!({}));
    let pn = assign(&mut host, json!({}))["pn"].clone();
    host.run("release", json!({"sheet": "Sheet 1", "note": "First issue"}))
        .unwrap();
    let sheet = sent(&host, "drawing.sheet.set");
    assert_eq!(sheet[0]["sheet"], "Sheet 1");
    let overrides = &sheet[0]["title_block_overrides"];
    assert_eq!(overrides["identification_number"], pn);
    assert_eq!(overrides["revision"], "A");
    assert_eq!(overrides["title"], "Bracket");
    let row = &sent(&host, "drawing.revision.add")[0]["set"];
    assert_eq!(row["revision"], "A");
    assert_eq!(row["description"], "First issue");
    assert_eq!(row["designer"], "Robin Example");
    assert_eq!(row["date"], "2025-11-28");
}

#[test]
fn revise_by_number_leaves_the_open_design_alone() {
    let mut host = owner();
    let pn = assign(&mut host, json!({}))["pn"].clone();
    open_design(&mut host, json!({}), json!({}));
    host.run("revise", json!({"pn": pn})).unwrap();
    assert!(sent(&host, "document.metadata.set").is_empty());
    let err = host.run("revise", json!({"pn": "NOPE-1"})).unwrap_err();
    assert_eq!(message(err), s::unknown_number("NOPE-1"));
    assert_eq!(message(host.run("revise", json!({})).unwrap_err()), s::ERROR_NO_TARGET);
}

#[test]
fn supersede_links_old_and_new() {
    let mut host = owner();
    let old = assign(&mut host, json!({}))["pn"].clone();
    open_design(&mut host, json!({}), json!({}));
    let new = assign(&mut host, json!({}))["pn"].clone();
    let reply = host
        .run(
            "supersede",
            json!({"old": [old], "new": [new], "interchangeability": "one_way", "reason": "Stronger"}),
        )
        .unwrap();
    let changed = reply["changed"].as_array().unwrap();
    assert_eq!(changed.len(), 2);
    assert!(changed.iter().any(|r| r["pn"] == old && r["status"] == "superseded"));
    assert!(host.run("supersede", json!({"old": [old], "new": [old]})).is_err());
    let err = host
        .run("supersede", json!({"old": "NOPE-1", "new": [new]}))
        .unwrap_err();
    assert_eq!(message(err), s::unknown_number("NOPE-1"));
}

#[test]
fn obsolete_and_void_end_a_number() {
    let mut host = owner();
    let a = assign(&mut host, json!({}))["pn"].clone();
    assert_eq!(host.run("obsolete", json!({"pn": a})).unwrap()["status"], "obsolete");
    assert!(host.run("obsolete", json!({"pn": a})).is_err());

    open_design(&mut host, json!({}), json!({}));
    let b = assign(&mut host, json!({}))["pn"].clone();
    assert!(host.run("void", json!({"pn": b})).is_err(), "voiding needs a reason");
    assert_eq!(
        host.run("void", json!({"pn": b, "reason": "Typo"})).unwrap()["status"],
        "void"
    );
    // The number stays taken.
    open_design(&mut host, json!({}), json!({}));
    assert!(host.run("assign", json!({"pn": b})).is_err());
}

#[test]
fn edit_record_changes_free_fields() {
    let mut host = owner();
    assign(&mut host, json!({}));
    let reply = host
        .run(
            "edit-record",
            json!({"description": "Bracket, long", "project": "ACME"}),
        )
        .unwrap();
    assert_eq!(reply["description"], "Bracket, long");
    assert_eq!(reply["changed"], json!(["description", "project"]));
    assert_eq!(
        sent(&host, "document.metadata.set")[0]["values"]["description"],
        "Bracket, long"
    );
    let err = host.run("edit-record", json!({"manufacturer": "ACME"})).unwrap_err();
    assert_eq!(message(err), s::ERROR_PURCHASED_ONLY);
    let err = host.run("edit-record", json!({"file_ref": "a.pdf"})).unwrap_err();
    assert_eq!(message(err), s::ERROR_DOCUMENT_ONLY);
    // An empty value clears the field.
    let reply = host.run("edit-record", json!({"project": ""})).unwrap();
    assert_eq!(reply["changed"], json!(["project"]));
}

#[test]
fn edit_record_checks_purchased_and_document_fields() {
    let mut host = owner();
    let pn = assign(&mut host, json!({"type": "purchased"}))["pn"].clone();
    let reply = host
        .run("edit-record", json!({"pn": pn, "manufacturer": "ACME", "mpn": "X-1"}))
        .unwrap();
    assert_eq!(reply["changed"], json!(["manufacturer", "mpn"]));

    open_design(&mut host, json!({}), json!({}));
    let doc = assign(&mut host, json!({"type": "document"}))["pn"].clone();
    for bad in ["/etc/passwd", "../up.pdf", "C:\\x.pdf", "a//b.pdf"] {
        let err = host
            .run("edit-record", json!({"pn": doc, "file_ref": bad}))
            .unwrap_err();
        assert_eq!(message(err), s::ERROR_FILE_REF, "{bad}");
    }
    assert!(
        host.run("edit-record", json!({"pn": doc, "file_ref": "specs/a.pdf"}))
            .is_ok()
    );
}

#[test]
fn take_over_makes_this_install_the_owner() {
    let mut host = owner();
    assert_eq!(
        message(host.run("take-over", json!({"confirm": true})).unwrap_err()),
        s::ERROR_ALREADY_OWNER
    );

    host.user.clear();
    let err = host.run("take-over", json!({})).unwrap_err();
    assert_eq!(message(err), s::ERROR_CONFIRM_TAKE_OVER);
    let err = host.run("take-over", json!({"confirm": true})).unwrap_err();
    assert_eq!(message(err), s::ERROR_DISPLAY_NAME);

    let reply = host
        .run("take-over", json!({"confirm": true, "display_name": "Sam Example"}))
        .unwrap();
    assert_eq!(reply["registry"], "owner");
    assert_eq!(
        host.file_json("owner.json").unwrap()["install_id"],
        host.user["install_id"]
    );
    assert!(
        host.logs
            .iter()
            .any(|(l, m)| *l == Level::Warn && m.contains("took over"))
    );
    assert_eq!(host.run("refresh", json!({})).unwrap()["registry"], "owner");

    let mut empty = FakeHost::new();
    assert_eq!(
        message(empty.run("take-over", json!({"confirm": true})).unwrap_err()),
        s::ERROR_NOT_SET_UP
    );
}

fn bom(rows: Value) -> Value {
    json!({"rows": rows, "total_occurrences": 0, "numbered": 0})
}

#[test]
fn assign_all_numbers_each_unnumbered_component() {
    let mut host = owner();
    host.replies.insert(
        "assembly.bom".into(),
        bom(json!([
            {"part_number": "OLD-1", "description": "Has one", "components": [1]},
            {"part_number": null, "description": "Bolt", "components": [2, 3]},
            {"part_number": "", "description": null, "components": [4, 2]},
        ])),
    );
    let reply = host.run("assign-all", json!({})).unwrap();
    let assigned = reply["assigned"].as_array().unwrap();
    assert_eq!(assigned.len(), 3);
    let sets = sent(&host, "component.metadata.set");
    assert_eq!(
        sets.iter()
            .map(|a| a["component"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [2, 3, 4]
    );
    assert_eq!(sets[0]["description"], "Bolt");
    assert!(sets[0]["values"][METADATA_NAMESPACE]["record_id"].is_u64());
    let pns: std::collections::BTreeSet<_> = sets.iter().map(|a| a["part_number"].to_string()).collect();
    assert_eq!(pns.len(), 3);
}

#[test]
fn assign_all_with_nothing_to_number() {
    let mut host = owner();
    host.replies.insert("assembly.bom".into(), bom(json!([])));
    assert_eq!(host.run("assign-all", json!({})).unwrap()["assigned"], json!([]));
    assert!(host.files.keys().all(|k| !k.starts_with("records/")));
}

#[test]
fn a_cancelled_assign_all_keeps_nothing() {
    let mut host = owner();
    host.replies.insert(
        "assembly.bom".into(),
        bom(json!([{"part_number": null, "components": [2]}])),
    );
    host.cancel = true;
    assert!(matches!(host.run("assign-all", json!({})), Err(HostError::Cancelled)));
    assert!(host.files.keys().all(|k| !k.starts_with("records/")));
}

#[test]
fn assign_asks_before_a_likely_duplicate() {
    let mut host = owner();
    open_design(&mut host, json!({"description": "ACME mounting bracket"}), json!({}));
    let first = assign(&mut host, json!({}));
    let first_pn = first["pn"].as_str().unwrap().to_owned();

    // Case, spacing, punctuation and order do not matter, nor one extra word.
    open_design(&mut host, json!({}), json!({}));
    let files_before = host.files.clone();
    let err = host
        .run("assign", json!({"description": "Bracket, mounting  (acme) steel"}))
        .unwrap_err();
    assert!(matches!(&err, HostError::InvalidInput { field, .. } if field == "confirm"));
    assert_eq!(message(err), s::similar_record(&first_pn, "ACME mounting bracket"));
    assert!(sent(&host, "document.metadata.set").is_empty());
    assert_eq!(host.files, files_before);

    // Confirming assigns the next number as usual.
    let second = assign(
        &mut host,
        json!({"description": "Bracket, mounting (acme) steel", "confirm": true}),
    );
    assert_ne!(second["pn"], first_pn.as_str());

    // No match, no question; a record of another type is not a duplicate.
    open_design(&mut host, json!({}), json!({}));
    assign(&mut host, json!({"description": "ACME shaft"}));
    open_design(&mut host, json!({}), json!({}));
    assign(
        &mut host,
        json!({"description": "ACME mounting bracket", "type": "drawing"}),
    );
}

#[test]
fn void_and_superseded_records_are_not_duplicates() {
    let mut host = owner();
    let voided = assign(&mut host, json!({"description": "ACME bracket"}));
    ok(host.run("void", json!({"pn": voided["pn"], "reason": "Typed twice"})));
    open_design(&mut host, json!({}), json!({}));
    let old = assign(&mut host, json!({"description": "ACME bracket"}));
    open_design(&mut host, json!({}), json!({}));
    let new = assign(&mut host, json!({"description": "ACME shaft"}));
    ok(host.run(
        "supersede",
        json!({"old": old["pn"], "new": new["pn"], "reason": "Stronger"}),
    ));
    open_design(&mut host, json!({}), json!({}));
    assign(&mut host, json!({"description": "ACME bracket"}));
}

#[test]
fn assign_all_asks_once_for_every_likely_duplicate() {
    let mut host = owner();
    let bracket = assign(&mut host, json!({"description": "ACME bracket"}));
    open_design(&mut host, json!({}), json!({}));
    let bolt = assign(&mut host, json!({"description": "M6 bolt"}));
    host.replies.insert(
        "assembly.bom".into(),
        bom(json!([
            {"part_number": null, "description": "Bracket ACME", "components": [2, 3]},
            {"part_number": null, "description": "bolt, M6", "components": [4]},
            {"part_number": null, "description": "M8 bolt", "components": [5]},
        ])),
    );
    let files_before = host.files.clone();
    let err = host.run("assign-all", json!({})).unwrap_err();
    let list = [
        s::similar_component("Bracket ACME", bracket["pn"].as_str().unwrap()),
        s::similar_component("bolt, M6", bolt["pn"].as_str().unwrap()),
    ];
    assert_eq!(message(err), s::similar_components(&list.join(", ")));
    assert!(sent(&host, "component.metadata.set").is_empty());
    assert_eq!(host.files, files_before);

    let reply = ok(host.run("assign-all", json!({"confirm": true})));
    assert_eq!(reply["assigned"].as_array().unwrap().len(), 4);
}

#[test]
fn assign_all_lists_at_most_five_duplicates() {
    let mut host = owner();
    let mut rows = Vec::new();
    for i in 0..7 {
        let description = format!("ACME part {i}");
        open_design(&mut host, json!({}), json!({}));
        assign(&mut host, json!({"description": description}));
        rows.push(json!({"part_number": null, "description": description, "components": [10 + i]}));
    }
    host.replies.insert("assembly.bom".into(), bom(json!(rows)));
    let text = message(host.run("assign-all", json!({})).unwrap_err());
    assert!(text.contains("ACME part 4 ("), "{text}");
    assert!(!text.contains("ACME part 5 ("), "{text}");
    assert!(text.contains(&s::parts_more(2)), "{text}");
}
