//! Shared registry (§6.5): several installs, each with its own user storage, write to one folder.
//! Every file must keep one writer and no part number or internal id may repeat, even when an
//! install works from settings that are out of date.

use part_numbers_app::fake::FakeHost;
use part_numbers_app::host::HostError;
use part_numbers_core::Error;
use part_numbers_core::strings as s;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The reply of an entry that must succeed (helpers may not unwrap outside `#[test]`).
fn ok(reply: Result<Value, HostError>) -> Value {
    assert!(reply.is_ok(), "{reply:?}");
    reply.unwrap_or_default()
}

fn message(err: HostError) -> String {
    match err {
        HostError::InvalidInput { reason, .. } => reason,
        other => format!("not an input error: {other:?}"),
    }
}

/// One registry folder and the computers that use it. Each run swaps in one install's user
/// storage and, for a stale install, an older `config.json`, then keeps only what it wrote.
struct Shop {
    host: FakeHost,
    users: BTreeMap<&'static str, BTreeMap<String, Value>>,
    /// The `config.json` an install still sees, when its copy of the folder is behind.
    stale: BTreeMap<&'static str, Vec<u8>>,
    /// Which install wrote each path.
    writers: BTreeMap<String, &'static str>,
    designs: u64,
}

impl Shop {
    fn new() -> Self {
        Shop {
            host: FakeHost::new(),
            users: BTreeMap::new(),
            stale: BTreeMap::new(),
            writers: BTreeMap::new(),
            designs: 0,
        }
    }

    fn run(&mut self, install: &'static str, entry: &str, params: Value) -> Result<Value, HostError> {
        let shared = self.host.files.clone();
        let mut view = shared.clone();
        if let Some(config) = self.stale.get(install) {
            view.insert("config.json".into(), config.clone());
        }
        self.host.files = view.clone();
        self.host.user = self.users.remove(install).unwrap_or_default();
        self.host.now_ms += 1000;
        let result = self.host.run(entry, params);
        self.users.insert(install, std::mem::take(&mut self.host.user));
        let after = std::mem::replace(&mut self.host.files, shared);
        for (path, bytes) in after {
            if view.get(&path) == Some(&bytes) {
                continue;
            }
            if let Some(other) = self.writers.insert(path.clone(), install) {
                assert_eq!(other, install, "{path} has two writers");
            }
            self.host.files.insert(path, bytes);
        }
        result
    }

    /// Opens a new, empty design and assigns it a number.
    fn assign(&mut self, install: &'static str, params: Value) -> Result<Value, HostError> {
        self.designs += 1;
        self.host.design_token = json!(format!("design-{}", self.designs));
        self.host
            .replies
            .insert("document.inspect".into(), json!({"metadata": {}}));
        self.run(install, "assign", params)
    }

    /// Names the install (records are stamped with the name) and shows its install ID.
    fn install_id(&mut self, install: &'static str) -> String {
        ok(self.run(
            install,
            "set-display-name",
            json!({"display_name": format!("ACME {install}")}),
        ));
        let reply = ok(self.run(install, "install-id", json!({})));
        reply["install_id"].as_str().unwrap_or_default().to_owned()
    }

    /// Every record in the folder, from every slot: (id, part number).
    fn records(&self) -> Vec<(u64, String)> {
        let mut out = Vec::new();
        for (path, bytes) in &self.host.files {
            let file = path.rsplit_once("records/").map_or(path.as_str(), |(_, f)| f);
            if !path.contains("records/") || file.contains('/') {
                continue;
            }
            let shard: Value = serde_json::from_slice(bytes).unwrap_or_default();
            for r in shard["records"].as_array().into_iter().flatten() {
                out.push((
                    r["id"].as_u64().unwrap_or(u64::MAX),
                    r["pn"].as_str().unwrap_or_default().to_owned(),
                ));
            }
        }
        out
    }
}

const OWNER: &str = "owner";
const BENCH: &str = "bench";
const LAB: &str = "lab";

/// A shared registry: the owner holds half, the bench 10 % (slot 1) and the lab 10 % (slot 2).
fn shop() -> Shop {
    let mut shop = Shop::new();
    ok(shop.run(OWNER, "set-up", json!({"display_name": "ACME office"})));
    ok(shop.assign(OWNER, json!({})));
    ok(shop.run(OWNER, "share-registry", json!({"share": 50})));
    let bench = shop.install_id(BENCH);
    let lab = shop.install_id(LAB);
    ok(shop.run(
        OWNER,
        "add-member",
        json!({"install_id": bench, "name": "ACME bench", "share": 10}),
    ));
    ok(shop.run(
        OWNER,
        "add-member",
        json!({"install_id": lab, "name": "ACME lab", "share": 10}),
    ));
    shop
}

#[test]
fn sharing_keeps_slot_zero_where_it_was() {
    let mut shop = shop();
    let config = shop.host.file_json("config.json").unwrap();
    assert_eq!(config["schema_version"], 2);
    assert_eq!(config["shared"]["owner_end"], 500);
    assert_eq!(config["shared"]["members"][0]["slot"], 1);
    assert_eq!(config["shared"]["members"][0]["first"], 500);
    assert_eq!(config["shared"]["members"][1]["first"], 600);
    // The owner's record from before sharing stays where it was, and so do its numbers.
    assert!(shop.host.files.contains_key("records/000000-000499.json"));
    let next = ok(shop.assign(OWNER, json!({})));
    assert_eq!(next["pn"], "PRT-00002");
    assert!(shop.host.files.keys().all(|p| !p.starts_with("slots/0")));
}

#[test]
fn members_write_only_their_own_slot() {
    let mut shop = shop();
    assert_eq!(shop.run(BENCH, "refresh", json!({})).unwrap()["registry"], "member");
    let first = ok(shop.assign(BENCH, json!({})));
    assert_eq!(first["pn"], "PRT-50000");
    assert!(shop.host.files.contains_key("slots/1/counters.json"));
    assert!(shop.host.files.contains_key("slots/1/records/500000-500499.json"));
    let lab = ok(shop.assign(LAB, json!({})));
    assert_eq!(lab["pn"], "PRT-60000");
    for path in shop.writers.iter().filter(|(_, w)| **w == BENCH).map(|(p, _)| p) {
        assert!(path.starts_with("slots/1/"), "{path}");
    }
    // The owner sees every slot's records.
    let err = shop.assign(OWNER, json!({"pn": "PRT-50000"})).unwrap_err();
    assert_eq!(message(err), Error::DuplicateNumber("PRT-50000".into()).to_string());
}

#[test]
fn interleaved_assigns_and_stale_settings_never_repeat_a_number() {
    let mut shop = shop();
    // The lab's copy of the folder still has the settings from before it was added.
    let before_lab = {
        let mut config = shop.host.file_json("config.json").unwrap();
        config["shared"]["members"].as_array_mut().unwrap().pop();
        serde_json::to_vec(&config).unwrap()
    };
    for round in 0..6 {
        ok(shop.assign(OWNER, json!({})));
        ok(shop.assign(BENCH, json!({})));
        ok(shop.assign(LAB, json!({})));
        if round == 2 {
            // The bench is retired, but its copy of the folder has not caught up yet.
            let stale = shop.host.files["config.json"].clone();
            shop.stale.insert(BENCH, stale);
            ok(shop.run(OWNER, "retire-member", json!({"slot": 1, "confirm": true})));
            // An install whose copy has not caught up with being added is read-only, not a writer.
            shop.stale.insert(LAB, before_lab.clone());
            assert_eq!(shop.run(LAB, "refresh", json!({})).unwrap()["registry"], "read_only");
            assert!(shop.assign(LAB, json!({})).is_err());
            shop.stale.remove(LAB);
        }
    }
    // Once its copy catches up, the retired bench writes nothing more.
    shop.stale.remove(BENCH);
    assert_eq!(shop.run(BENCH, "refresh", json!({})).unwrap()["registry"], "read_only");
    assert!(shop.assign(BENCH, json!({})).is_err());
    // A new member gets a fresh share, never the retired one.
    let late = shop.install_id("late");
    ok(shop.run(
        OWNER,
        "add-member",
        json!({"install_id": late, "name": "ACME late", "share": 5}),
    ));
    assert_eq!(ok(shop.assign("late", json!({})))["pn"], "PRT-70000");

    let records = shop.records();
    assert_eq!(records.len(), 1 + 6 + 6 + 6 + 1);
    let ids: BTreeSet<_> = records.iter().map(|(id, _)| *id).collect();
    let pns: BTreeSet<_> = records.iter().map(|(_, pn)| pn.clone()).collect();
    assert_eq!(ids.len(), records.len(), "an id repeats");
    assert_eq!(pns.len(), records.len(), "a part number repeats");
    for (path, writer) in &shop.writers {
        let expected = match *writer {
            BENCH => "slots/1/",
            LAB => "slots/2/",
            "late" => "slots/3/",
            _ => "",
        };
        assert!(path.starts_with(expected), "{writer} wrote {path}");
        if *writer == OWNER {
            assert!(!path.starts_with("slots/"), "{path}");
        }
    }
}

#[test]
fn writes_to_another_slot_are_refused() {
    let mut shop = shop();
    let bench = ok(shop.assign(BENCH, json!({})));
    let err = shop.run(OWNER, "revise", json!({"pn": bench["pn"]})).unwrap_err();
    assert_eq!(message(err), Error::OtherSlot("PRT-50000".into()).to_string());
    let err = shop.run(BENCH, "revise", json!({"pn": "PRT-00001"})).unwrap_err();
    assert_eq!(message(err), Error::OtherSlot("PRT-00001".into()).to_string());
    let err = shop
        .run(BENCH, "void", json!({"pn": "PRT-00001", "reason": "Typo"}))
        .unwrap_err();
    assert_eq!(message(err), Error::OtherSlot("PRT-00001".into()).to_string());
    // A member changes its own records, in its own slot only.
    ok(shop.run(BENCH, "release", json!({"pn": "PRT-50000"})));
    ok(shop.run(BENCH, "revise", json!({"pn": "PRT-50000"})));
    ok(shop.run(BENCH, "void", json!({"pn": "PRT-50000", "reason": "Typo"})));
    for path in shop.writers.iter().filter(|(_, w)| **w == BENCH).map(|(p, _)| p) {
        assert!(path.starts_with("slots/1/"), "{path}");
    }
}

#[test]
fn typed_numbers_follow_the_shares() {
    let mut shop = shop();
    let err = shop.assign(BENCH, json!({"pn": "PRT-00400"})).unwrap_err();
    assert_eq!(message(err), Error::MemberTyped.to_string());
    let err = shop.assign(OWNER, json!({"pn": "PRT-55000"})).unwrap_err();
    assert_eq!(message(err), Error::InMemberRange("PRT-55000".into()).to_string());
    ok(shop.assign(OWNER, json!({"pn": "PRT-00400"})));
    // Past every share: kept for the owner, and the next share starts after it.
    ok(shop.assign(OWNER, json!({"pn": "PRT-80000"})));
    // The owner's counter stays in the owner's share.
    assert_eq!(ok(shop.assign(OWNER, json!({})))["pn"], "PRT-00401");
    let late = shop.install_id("late");
    ok(shop.run(
        OWNER,
        "add-member",
        json!({"install_id": late, "name": "ACME late", "share": 5}),
    ));
    let config = shop.host.file_json("config.json").unwrap();
    assert_eq!(config["shared"]["members"][2]["first"], 801);
}

#[test]
fn sharing_is_refused_past_the_owner_share_and_for_members() {
    let mut shop = Shop::new();
    ok(shop.run(OWNER, "set-up", json!({"display_name": "ACME office"})));
    ok(shop.assign(OWNER, json!({"pn": "PRT-60000"})));
    let err = shop.run(OWNER, "share-registry", json!({"share": 50})).unwrap_err();
    assert_eq!(message(err), Error::PastOwnerShare.to_string());
    ok(shop.run(OWNER, "share-registry", json!({"share": 70})));
    let err = shop.run(OWNER, "share-registry", json!({"share": 80})).unwrap_err();
    assert_eq!(message(err), Error::AlreadyShared.to_string());

    let bench = shop.install_id(BENCH);
    ok(shop.run(
        OWNER,
        "add-member",
        json!({"install_id": bench, "name": "ACME bench", "share": 10}),
    ));
    let err = shop
        .run(
            BENCH,
            "add-member",
            json!({"install_id": bench, "name": "x", "share": 10}),
        )
        .unwrap_err();
    assert_eq!(message(err), s::ERROR_OWNER_ONLY);
    let err = shop.run(BENCH, "save-settings", json!({})).unwrap_err();
    assert!(matches!(err, HostError::InvalidInput { .. }));
    assert!(!shop.writers.iter().any(|(p, w)| *w == BENCH && p == "config.json"));
}

#[test]
fn members_fix_their_designs_without_writing_the_folder() {
    let mut shop = shop();
    let pn = ok(shop.assign(BENCH, json!({"description": "ACME bracket"})))["pn"].clone();
    shop.host.replies.insert(
        "document.inspect".into(),
        json!({"metadata": {"part_number": pn, "revision": "01", "description": "Old words"}}),
    );
    let files = shop.host.files.clone();
    let reply = ok(shop.run(BENCH, "fix-from-registry", json!({})));
    assert_eq!(reply["fixed"], json!([pn]), "{reply}");
    let metadata = &shop.host.replies["document.inspect"]["metadata"];
    assert_eq!(metadata["description"], "ACME bracket");
    assert_eq!(shop.host.files, files);
}
