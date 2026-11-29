//! Check registry (§9.2): a read-only scan that reports damaged or inconsistent files.

// Inside cfg(test), so the shared helpers may unwrap.
#[cfg(test)]
mod common;

use common::acme_host;
use part_numbers_app::fake::FakeHost;
use part_numbers_app::host::HostError;
use part_numbers_app::owner;
use part_numbers_core::registry as reg;
use part_numbers_core::strings as s;
use serde_json::{Value, json};
use std::collections::BTreeMap;

// Inside cfg(test), so the helpers may unwrap.
#[cfg(test)]
mod helpers {
    use super::*;

    pub const SHARD: &str = "records/000000-000499.json";

    /// The report lines of a check that ran.
    pub fn check(host: &mut FakeHost) -> (bool, Vec<String>) {
        let reply = host.run("check-registry", json!({}));
        assert!(reply.is_ok(), "{reply:?}");
        let reply = reply.unwrap_or_default();
        let lines = reply["problems"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|l| l.as_str().unwrap_or_default().to_owned())
            .collect();
        (reply["ok"] == json!(true), lines)
    }

    pub fn reason(err: HostError) -> String {
        match err {
            HostError::InvalidInput { reason, .. } => reason,
            other => format!("not an input error: {other:?}"),
        }
    }

    pub fn put_json(host: &mut FakeHost, path: &str, value: &Value) {
        host.files.insert(path.into(), serde_json::to_vec(value).unwrap());
    }

    /// Changes the ACME shard and returns the changed host.
    pub fn edit_shard(edit: impl FnOnce(&mut Vec<Value>)) -> FakeHost {
        let mut host = acme_host();
        let mut shard = host.file_json(SHARD).unwrap();
        edit(shard["records"].as_array_mut().unwrap());
        put_json(&mut host, SHARD, &shard);
        host
    }

    pub fn pn(host: &FakeHost, i: usize) -> String {
        host.file_json(SHARD).unwrap()["records"][i]["pn"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// A shared registry: the owner has a record and one member has assigned one in slot 1.
    pub fn shared() -> (FakeHost, BTreeMap<String, Value>, BTreeMap<String, Value>) {
        let mut host = FakeHost::new();
        host.run("set-up", json!({"display_name": "ACME office"})).unwrap();
        host.design_token = json!("design-1");
        host.replies.insert("document.inspect".into(), json!({"metadata": {}}));
        host.run("assign", json!({})).unwrap();
        host.run("share-registry", json!({"share": 50})).unwrap();
        let owner_user = std::mem::take(&mut host.user);
        host.run("set-display-name", json!({"display_name": "ACME bench"}))
            .unwrap();
        let id = host.run("install-id", json!({})).unwrap()["install_id"].clone();
        let member_user = std::mem::replace(&mut host.user, owner_user);
        host.run(
            "add-member",
            json!({"install_id": id, "name": "ACME bench", "share": 10}),
        )
        .unwrap();
        let owner_user = std::mem::replace(&mut host.user, member_user);
        host.design_token = json!("design-2");
        assert_eq!(host.run("assign", json!({})).unwrap()["pn"], "PRT-50000");
        let member_user = std::mem::take(&mut host.user);
        (host, owner_user, member_user)
    }
}
use helpers::*;

#[test]
fn the_acme_registry_looks_fine_and_nothing_is_written() {
    let mut host = acme_host();
    let before = host.files.clone();
    assert_eq!(check(&mut host), (true, vec![s::CHECK_FINE.to_owned()]));
    assert_eq!(host.files, before);
    assert!(host.logs.iter().any(|(_, l)| l == s::CHECK_FINE));
}

#[test]
fn a_registry_owned_elsewhere_is_checked_read_only() {
    let mut host = acme_host();
    host.user
        .insert(owner::INSTALL_ID_KEY.into(), json!("fedcba9876543210fedcba9876543210"));
    assert_eq!(host.run("refresh", json!({})).unwrap()["registry"], "read_only");
    assert_eq!(check(&mut host), (true, vec![s::CHECK_FINE.to_owned()]));
}

#[test]
fn an_empty_folder_is_not_set_up() {
    let mut host = FakeHost::new();
    let err = host.run("check-registry", json!({})).unwrap_err();
    assert_eq!(reason(err), s::ERROR_NOT_SET_UP);
}

#[test]
fn an_unreachable_folder_is_refused() {
    let mut host = acme_host();
    host.registry_granted = false;
    let err = host.run("check-registry", json!({})).unwrap_err();
    assert_eq!(reason(err), s::ERROR_CHECK_OFFLINE);
}

#[test]
fn a_cancelled_check_stops() {
    let mut host = acme_host();
    host.cancel = true;
    let err = host.run("check-registry", json!({})).unwrap_err();
    assert!(matches!(err, HostError::Cancelled), "{err:?}");
}

#[test]
fn a_damaged_shard_is_named() {
    let mut host = acme_host();
    host.files.insert(SHARD.into(), b"{ not json".to_vec());
    let (ok, lines) = check(&mut host);
    assert!(!ok);
    assert!(lines[0].starts_with(&format!("{SHARD}: cannot be read (")), "{lines:?}");
    // Its records are unknown, so the index is not blamed for them.
    assert_eq!(lines.len(), 1, "{lines:?}");
}

#[test]
fn a_missing_index_bucket_leaves_its_numbers_unindexed() {
    let mut host = acme_host();
    let first = pn(&host, 0);
    let bucket = reg::index_path(reg::bucket_of(&first));
    host.files.remove(&bucket);
    let (ok, lines) = check(&mut host);
    assert!(!ok);
    assert!(lines.contains(&s::check_not_indexed(&bucket, &first)), "{lines:?}");
}

#[test]
fn a_counter_behind_the_records_is_reported() {
    let mut host = acme_host();
    let mut counters = host.file_json(reg::COUNTERS_FILE).unwrap();
    counters["next_id"] = json!(1);
    counters["counters"] = json!({});
    put_json(&mut host, reg::COUNTERS_FILE, &counters);
    let (ok, lines) = check(&mut host);
    assert!(!ok);
    assert!(
        lines.iter().all(|l| l.starts_with("counters.json: counter is behind ")),
        "{lines:?}"
    );
}

#[test]
fn a_number_used_twice_is_reported() {
    let mut host = edit_shard(|records| {
        records[1]["pn"] = records[0]["pn"].clone();
        records[1]["segments"] = records[0]["segments"].clone();
    });
    let first = pn(&host, 0);
    let (ok, lines) = check(&mut host);
    assert!(!ok);
    assert_eq!(lines[0], s::check_duplicate_number(&first), "{lines:?}");
}

#[test]
fn a_link_to_a_missing_record_is_reported() {
    let mut host = edit_shard(|records| {
        records[0]["supersession"]["superseded_by"][0]["id"] = json!(99);
    });
    let (ok, lines) = check(&mut host);
    assert!(!ok);
    assert!(lines.contains(&s::check_missing_link(&pn(&host, 0), 99)), "{lines:?}");
}

#[test]
fn a_replacement_loop_is_reported() {
    let mut host = edit_shard(|records| {
        let back = records[0]["supersession"]["superseded_by"][0].clone();
        let mut back = back;
        back["id"] = json!(0);
        records[2]["supersession"]["superseded_by"] = json!([back]);
    });
    let (ok, lines) = check(&mut host);
    assert!(!ok);
    assert!(
        lines.iter().any(|l| l.ends_with(": replacement chain loops")),
        "{lines:?}"
    );
}

#[test]
fn a_bad_config_is_named_and_the_records_are_still_checked() {
    let mut host = acme_host();
    host.files.insert(reg::CONFIG_FILE.into(), b"[]".to_vec());
    let (ok, lines) = check(&mut host);
    assert!(!ok);
    assert!(lines[0].starts_with("config.json: cannot be read ("), "{lines:?}");
    assert_eq!(lines.len(), 1, "{lines:?}");
}

#[test]
fn a_shared_registry_looks_fine_to_the_owner_and_the_member() {
    let (mut host, owner_user, member_user) = shared();
    assert!(host.files.contains_key("slots/1/counters.json"));
    host.user = owner_user;
    assert_eq!(check(&mut host), (true, vec![s::CHECK_FINE.to_owned()]));
    host.user = member_user;
    assert_eq!(check(&mut host), (true, vec![s::CHECK_FINE.to_owned()]));
}

#[test]
fn a_member_counter_behind_its_records_is_named_by_slot() {
    let (mut host, owner_user, _) = shared();
    host.user = owner_user;
    let path = reg::slot_path(1, reg::COUNTERS_FILE);
    let mut counters = host.file_json(&path).unwrap();
    counters["counters"] = json!({});
    put_json(&mut host, &path, &counters);
    let (ok, lines) = check(&mut host);
    assert!(!ok);
    assert_eq!(lines, vec![s::check_counter_behind(&path, "PRT-50000")]);
}

#[test]
fn a_member_record_outside_its_share_is_reported() {
    let (mut host, owner_user, _) = shared();
    host.user = owner_user;
    // The owner's own shard gets a number from the member's share.
    let mut shard = host.file_json(SHARD).unwrap();
    shard["records"][0]["pn"] = json!("PRT-50001");
    shard["records"][0]["segments"][2] = json!("50001");
    put_json(&mut host, SHARD, &shard);
    let (ok, lines) = check(&mut host);
    assert!(!ok);
    assert!(lines.contains(&s::check_outside_share("PRT-50001")), "{lines:?}");
}
