//! Fix from registry (§9.3): writes the registry's values back into the open design and its
//! components, as one undoable step, then checks again.

use part_numbers_app::fake::FakeHost;
use part_numbers_app::host::HostError;
use part_numbers_core::{METADATA_NAMESPACE, strings as s};
use serde_json::{Value, json};

/// The reply of an entry that must succeed (helpers may not unwrap outside `#[test]`).
fn ok(reply: Result<Value, HostError>) -> Value {
    assert!(reply.is_ok(), "{reply:?}");
    reply.unwrap_or_default()
}

fn open_design(host: &mut FakeHost, metadata: Value) {
    host.replies
        .insert("document.inspect".into(), json!({"metadata": metadata}));
}

/// A set-up registry with `count` numbers, described "ACME bracket 0", "ACME bracket 1", ...
fn registry(count: usize) -> (FakeHost, Vec<String>) {
    let mut host = FakeHost::new();
    ok(host.run("set-up", json!({"display_name": "Robin Example"})));
    host.design_token = json!("design-1");
    let mut numbers = Vec::new();
    for i in 0..count {
        open_design(&mut host, json!({}));
        let reply = ok(host.run("assign", json!({"description": format!("ACME bracket {i}")})));
        numbers.push(reply["pn"].as_str().unwrap_or_default().to_owned());
    }
    open_design(&mut host, json!({}));
    (host, numbers)
}

fn record(host: &FakeHost, pn: &str) -> Value {
    let shard = host.file_json("records/000000-000499.json").unwrap_or_default();
    let found = shard["records"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["pn"] == pn);
    found.cloned().unwrap_or_default()
}

/// The open design's metadata.
fn design(host: &FakeHost) -> Value {
    host.replies["document.inspect"]["metadata"].clone()
}

/// Gives the open design components `(id, metadata reply)`.
fn components(host: &mut FakeHost, parts: &[(u64, Value)]) {
    let mut nodes = vec![json!({"id": 0, "name": "Design", "parent": null})];
    for (id, reply) in parts {
        let name = format!("Part {id}");
        nodes.push(json!({"id": id, "name": name, "parent": 0}));
        let mut reply = reply.clone();
        reply["component"] = json!(id);
        reply["name"] = json!(name);
        host.replies.insert(format!("component.metadata#{id}"), reply);
    }
    host.replies
        .insert("component.list".into(), json!({"components": nodes}));
}

fn component(host: &FakeHost, id: u64) -> Value {
    host.replies[&format!("component.metadata#{id}")].clone()
}

fn fix(host: &mut FakeHost) -> Value {
    host.commands.clear();
    ok(host.run("fix-from-registry", json!({})))
}

fn writes(host: &FakeHost) -> usize {
    host.commands
        .iter()
        .filter(|(c, _)| c.ends_with(".metadata.set"))
        .count()
}

/// The value next to `item` on the This design tab.
fn design_row<'a>(host: &'a FakeHost, item: &str) -> Vec<&'a str> {
    (0..)
        .map_while(|i| host.panel_text(&format!("/design/{i}/item")).map(|t| (i, t)))
        .filter(|(_, t)| *t == item)
        .filter_map(|(i, _)| host.panel_text(&format!("/design/{i}/value")))
        .collect()
}

fn refused(host: &mut FakeHost) -> String {
    host.commands.clear();
    let reply = host.run("fix-from-registry", json!({}));
    assert_eq!(writes(host), 0, "{:?}", host.commands);
    match reply {
        Err(HostError::InvalidInput { reason, .. }) => reason,
        other => format!("not refused: {other:?}"),
    }
}

#[test]
fn a_superseded_design_takes_the_end_of_its_chain() {
    let (mut host, pns) = registry(3);
    ok(host.run("supersede", json!({"old": [pns[0]], "new": [pns[1]]})));
    ok(host.run("supersede", json!({"old": [pns[1]], "new": [pns[2]]})));
    let old = record(&host, &pns[0]);
    open_design(
        &mut host,
        json!({"part_number": pns[0], "revision": "01", "description": "ACME bracket 0",
               "other.tool": {"keep": true}, METADATA_NAMESPACE: {"record_id": old["id"]}}),
    );
    let files_before = host.files.clone();

    let reply = fix(&mut host);
    assert_eq!(reply["fixed"], json!([pns[2]]));
    assert_eq!(reply["summary"], "Fixed 1 part.");
    // One write for the design, nothing written to the registry.
    assert_eq!(writes(&host), 1);
    assert_eq!(host.files, files_before);

    let end = record(&host, &pns[2]);
    let metadata = design(&host);
    assert_eq!(metadata["part_number"], pns[2]);
    assert_eq!(metadata["description"], "ACME bracket 2");
    assert_eq!(metadata["revision"], end["revision"]);
    assert_eq!(metadata[METADATA_NAMESPACE]["record_id"], end["id"]);
    assert_eq!(metadata["other.tool"], json!({"keep": true}));

    // The check ran again on the fixed design.
    assert_eq!(design_row(&host, s::COLUMN_NUMBER), [pns[2].as_str()]);
    assert_eq!(design_row(&host, s::DESIGN_RESULT), [s::DESIGN_OK]);
    assert_eq!(design_row(&host, s::DESIGN_FIXED), ["Fixed 1 part."]);
    assert_eq!(ok(host.run("check-design", json!({})))["warnings"], json!([]));

    // A second run finds nothing to fix.
    let again = fix(&mut host);
    assert_eq!(again["summary"], s::fix_summary(0, &[]));
    assert_eq!(writes(&host), 0);
}

#[test]
fn a_stale_revision_description_or_link_is_rewritten() {
    let (mut host, pns) = registry(2);
    ok(host.run("revise", json!({"pn": pns[0]})));
    let id = record(&host, &pns[0])["id"].clone();
    open_design(
        &mut host,
        json!({"part_number": pns[0], "revision": "01", "description": "Old words",
               METADATA_NAMESPACE: {"record_id": id}}),
    );
    fix(&mut host);
    let metadata = design(&host);
    assert_eq!(metadata["part_number"], pns[0]);
    assert_eq!(metadata["revision"], "02");
    assert_eq!(metadata["description"], "ACME bracket 0");

    // Linked to the wrong record: only the link changes, never the number.
    let other = record(&host, &pns[1])["id"].clone();
    open_design(
        &mut host,
        json!({"part_number": pns[0], "revision": "02", "description": "ACME bracket 0",
               METADATA_NAMESPACE: {"record_id": other}}),
    );
    fix(&mut host);
    let metadata = design(&host);
    assert_eq!(metadata["part_number"], pns[0]);
    assert_eq!(metadata[METADATA_NAMESPACE]["record_id"], id);
    assert_eq!(design_row(&host, s::DESIGN_RESULT), [s::DESIGN_OK]);
}

#[test]
fn void_parts_and_split_chains_are_left_alone() {
    let (mut host, pns) = registry(5);
    // 0 is void; 1 was replaced by 2, which was then made obsolete; 3 was replaced by 2 and 4.
    ok(host.run("void", json!({"pn": pns[0], "reason": "Typo"})));
    ok(host.run("supersede", json!({"old": [pns[1]], "new": [pns[2]]})));
    ok(host.run("supersede", json!({"old": [pns[3]], "new": [pns[4], pns[2]]})));
    ok(host.run("obsolete", json!({"pn": pns[2]})));
    let id = record(&host, &pns[0])["id"].clone();
    let design_values = json!({"part_number": pns[0], "revision": "01",
                               "description": "ACME bracket 0", METADATA_NAMESPACE: {"record_id": id}});
    open_design(&mut host, design_values.clone());
    components(
        &mut host,
        &[
            (1, json!({"part_number": pns[1], "revision": "01"})),
            (2, json!({"part_number": pns[3], "revision": "01"})),
        ],
    );

    let reply = fix(&mut host);
    let void = s::fix_no_replacement(&pns[0], s::STATUS_WORD_VOID);
    let chain = s::fix_no_replacement(&pns[1], s::STATUS_WORD_SUPERSEDED);
    assert_eq!(reply["not_fixable"], json!([void, chain]), "{reply}");
    assert_eq!(reply["fixed"], json!([pns[4]]));
    assert_eq!(
        reply["summary"],
        format!("Fixed 1 part. {} is void and has no replacement. {chain}.", pns[0])
    );
    assert_eq!(design(&host), design_values);
    assert_eq!(component(&host, 1)["part_number"], pns[1]);
    // Of 3's two replacements only 4 is still active.
    assert_eq!(component(&host, 2)["part_number"], pns[4]);
}

#[test]
fn more_than_one_replacement_is_not_guessed() {
    let (mut host, pns) = registry(3);
    ok(host.run("supersede", json!({"old": [pns[0]], "new": [pns[1], pns[2]]})));
    open_design(&mut host, json!({"part_number": pns[0], "revision": "01"}));
    let reply = fix(&mut host);
    assert_eq!(
        reply["not_fixable"],
        json!([s::fix_several_replacements(&pns[0], s::STATUS_WORD_SUPERSEDED)])
    );
    assert_eq!(writes(&host), 0);
    assert_eq!(design(&host)["part_number"], pns[0]);
}

#[test]
fn components_are_fixed_in_the_same_step() {
    let (mut host, pns) = registry(3);
    ok(host.run("supersede", json!({"old": [pns[0]], "new": [pns[1]]})));
    let id = |host: &FakeHost, pn: &str| record(host, pn)["id"].clone();
    let good = json!({"part_number": pns[2], "revision": "01", "description": "ACME bracket 2",
                      "metadata": {METADATA_NAMESPACE: {"record_id": id(&host, &pns[2])}}});
    components(
        &mut host,
        &[
            (1, json!({"part_number": pns[0], "revision": "01"})),
            (2, good),
            (
                3,
                json!({"part_number": pns[2], "revision": "01", "description": "Wrong"}),
            ),
            (4, json!({"part_number": "NOPE-1"})),
            (5, json!({})),
        ],
    );
    let reply = fix(&mut host);
    assert_eq!(reply["fixed"], json!([pns[1], pns[2]]));
    assert_eq!(reply["not_fixable"], json!([s::check_unknown("NOPE-1")]));
    assert_eq!(writes(&host), 2);

    let first = component(&host, 1);
    assert_eq!(first["part_number"], pns[1]);
    assert_eq!(first["description"], "ACME bracket 1");
    assert_eq!(first["metadata"][METADATA_NAMESPACE]["record_id"], id(&host, &pns[1]));
    assert_eq!(component(&host, 3)["description"], "ACME bracket 2");
    assert_eq!(component(&host, 4)["part_number"], "NOPE-1");

    // The Components tab now shows every part but the unknown one as fine.
    ok(host.run("refresh", json!({})));
    let rows: Vec<(String, String)> = (0..)
        .map_while(|i| {
            let cell = |key: &str| host.panel_text(&format!("/design_parts/{i}/{key}")).map(str::to_owned);
            Some((cell("pn")?, cell("result")?))
        })
        .collect();
    let numbered: Vec<_> = rows.iter().filter(|(pn, _)| pn.starts_with(&pns[0][..3])).collect();
    assert_eq!(numbered.len(), 3, "{rows:?}");
    assert!(numbered.iter().all(|(_, result)| result == s::DESIGN_OK), "{rows:?}");
}

#[test]
fn a_cancelled_fix_changes_nothing() {
    let (mut host, pns) = registry(2);
    ok(host.run("supersede", json!({"old": [pns[0]], "new": [pns[1]]})));
    let before = json!({"part_number": pns[0], "revision": "01"});
    open_design(&mut host, before.clone());
    components(&mut host, &[(1, json!({"part_number": pns[0]}))]);
    host.cancel = true;
    assert!(matches!(
        host.run("fix-from-registry", json!({})),
        Err(HostError::Cancelled)
    ));
    assert_eq!(design(&host), before);
}

#[test]
fn installs_that_cannot_write_fix_nothing() {
    let mut host = FakeHost::new();
    host.design_token = json!("design-1");
    open_design(&mut host, json!({"part_number": "PRT-1"}));
    assert_eq!(refused(&mut host), s::ERROR_NOT_SET_UP);

    let (mut host, pns) = registry(2);
    ok(host.run("supersede", json!({"old": [pns[0]], "new": [pns[1]]})));
    open_design(&mut host, json!({"part_number": pns[0]}));
    let install = host.user.clone();
    host.user.clear();
    assert_eq!(refused(&mut host), s::ERROR_OWNED_ELSEWHERE);
    host.user = install;

    host.registry_granted = false;
    host.commands.clear();
    assert!(host.run("fix-from-registry", json!({})).is_err());
    assert_eq!(writes(&host), 0);
    host.registry_granted = true;

    host.replies.remove("document.inspect");
    host.design_token = Value::Null;
    assert_eq!(refused(&mut host), s::ERROR_NO_DESIGN);
}
