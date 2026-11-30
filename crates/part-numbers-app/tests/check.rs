//! Check registry (§9.2): a read-only scan that reports damaged or inconsistent files.

// Inside cfg(test), so the shared helpers may unwrap.
#[cfg(test)]
mod common;

use common::acme_host;
use part_numbers_app::entries::check::TABLE_ROWS;
use part_numbers_app::fake::FakeHost;
use part_numbers_app::host::{Datum, Host, HostError, Level};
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
        host.replies.insert("document.inspect".into(), json!({"metadata": {}}));
        assert_eq!(host.run("assign", json!({})).unwrap()["pn"], "PRT-50000");
        let member_user = std::mem::take(&mut host.user);
        (host, owner_user, member_user)
    }

    /// Counts every host call, as the plugin runtime does.
    pub struct Counting<'a> {
        pub host: &'a mut FakeHost,
        pub calls: usize,
    }

    impl Counting<'_> {
        fn tick(&mut self) -> &mut FakeHost {
            self.calls += 1;
            self.host
        }
    }

    impl Host for Counting<'_> {
        fn command(&mut self, command: &str, args: &Value) -> Result<Value, HostError> {
            self.tick().command(command, args)
        }
        fn read_file(&mut self, path: &str) -> Result<Option<Vec<u8>>, HostError> {
            self.tick().read_file(path)
        }
        fn write_file(&mut self, path: &str, data: &[u8]) -> Result<(), HostError> {
            self.tick().write_file(path, data)
        }
        fn user_get(&mut self, key: &str) -> Result<Option<Value>, HostError> {
            self.tick().user_get(key)
        }
        fn user_set(&mut self, key: &str, value: &Value) -> Result<(), HostError> {
            self.tick().user_set(key, value)
        }
        fn user_remove(&mut self, key: &str) -> Result<bool, HostError> {
            self.tick().user_remove(key)
        }
        fn design_token(&mut self) -> Result<Value, HostError> {
            self.tick().design_token()
        }
        fn now_ms(&mut self) -> u64 {
            self.tick().now_ms()
        }
        fn set_panel(&mut self, cells: Vec<Datum>) -> Result<(), HostError> {
            self.tick().set_panel(cells)
        }
        fn update_panel(&mut self, cells: Vec<Datum>) -> Result<(), HostError> {
            self.tick().update_panel(cells)
        }
        fn show_panel(&mut self, visible: bool) -> Result<(), HostError> {
            self.tick().show_panel(visible)
        }
        fn progress(&mut self, fraction: f32, message: &str) {
            self.tick().progress(fraction, message)
        }
        fn cancelled(&mut self) -> bool {
            self.tick().cancelled()
        }
        fn log(&mut self, level: Level, message: &str) {
            self.tick().log(level, message)
        }
    }

    /// The ACME registry with `n` healthy Simple records in place of its own.
    pub fn big(n: u64) -> FakeHost {
        let mut host = acme_host();
        let template = host.file_json(SHARD).unwrap()["records"][1].clone();
        host.files
            .retain(|path, _| !path.starts_with("records/") && !path.starts_with("index/"));
        let mut shards: BTreeMap<u64, Vec<Value>> = BTreeMap::new();
        let mut buckets: BTreeMap<u64, serde_json::Map<String, Value>> = BTreeMap::new();
        for id in 0..n {
            let seq = format!("{:05}", id + 1);
            let pn = format!("PRT-{seq}");
            let mut r = template.clone();
            r["id"] = json!(id);
            r["pn"] = json!(pn);
            r["segments"] = json!(["PRT", "-", seq]);
            r["supersession"] = json!({});
            shards.entry(id / reg::SHARD_SIZE).or_default().push(r);
            buckets.entry(reg::bucket_of(&pn)).or_default().insert(pn, json!(id));
        }
        for (shard, records) in shards {
            let value = json!({"schema_version": 1, "shard": shard, "records": records});
            put_json(&mut host, &reg::shard_path(shard), &value);
        }
        for (bucket, entries) in buckets {
            let value = json!({"schema_version": 1, "bucket": bucket, "entries": entries});
            put_json(&mut host, &reg::index_path(bucket), &value);
        }
        let counters = json!({"schema_version": 1, "next_id": n, "counters": {"Simple": n}});
        put_json(&mut host, reg::COUNTERS_FILE, &counters);
        host
    }

    /// The check's report and how many host calls it made.
    pub fn counted(host: &mut FakeHost) -> (Vec<String>, usize) {
        let mut counting = Counting { host, calls: 0 };
        let reply = part_numbers_app::execute(&mut counting, "check-registry", &json!({})).unwrap();
        let lines = reply["problems"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l.as_str().unwrap().to_owned())
            .collect();
        (lines, counting.calls)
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

#[test]
fn the_check_stays_inside_the_host_call_budget() {
    let (lines, calls) = counted(&mut acme_host());
    assert_eq!(lines, [s::CHECK_FINE]);
    assert!(calls < 64, "{calls} host calls");
    let (mut host, owner_user, member_user) = shared();
    for user in [owner_user, member_user] {
        host.user = user;
        let (lines, calls) = counted(&mut host);
        assert_eq!(lines, [s::CHECK_FINE]);
        assert!(calls < 64, "{calls} host calls");
    }
}

#[test]
fn a_few_hundred_records_are_checked_in_full() {
    let (lines, calls) = counted(&mut big(300));
    assert_eq!(lines, [s::CHECK_FINE]);
    assert!(calls < 256, "{calls} host calls");
}

#[test]
fn a_registry_whose_index_does_not_fit_still_checks_every_record() {
    let n = 2000;
    let mut host = big(n);
    // The counter falls one behind the last number issued.
    let counters = json!({"schema_version": 1, "next_id": n, "counters": {"Simple": n - 1}});
    put_json(&mut host, reg::COUNTERS_FILE, &counters);
    let (lines, calls) = counted(&mut host);
    assert!(calls < 256, "{calls} host calls");
    let unread = (1..=reg::INDEX_BUCKETS as usize).find(|&k| lines[0] == s::check_index_partial(k));
    assert!(unread.is_some(), "{lines:?}");
    assert_eq!(lines[1..], [s::check_counter_behind(reg::COUNTERS_FILE, "PRT-02000")]);
}

#[test]
fn a_registry_too_large_for_one_check_says_so_and_blames_nothing_unread() {
    // The counter claims 200 shards; the missing ones are skipped, which spends the budget.
    let mut host = acme_host();
    let mut counters = host.file_json(reg::COUNTERS_FILE).unwrap();
    counters["next_id"] = json!(200 * reg::SHARD_SIZE);
    put_json(&mut host, reg::COUNTERS_FILE, &counters);
    let (lines, calls) = counted(&mut host);
    assert_eq!(lines, [s::CHECK_INCOMPLETE]);
    assert!(calls < 256, "{calls} host calls");
}

/// The Last check table's lines, in row order, without the blank rows past the report.
fn shown(host: &FakeHost) -> Vec<String> {
    (0..)
        .map_while(|i| host.panel_text(&format!("{}/{i}/line", part_numbers_app::ui::CHECK_BIND)))
        .take_while(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_result_shows_on_the_settings_tab_and_the_rest_of_the_panel_stays() {
    let mut host = acme_host();
    host.run("refresh", json!({})).unwrap();
    let before = host.panel.clone();
    assert!(!before.is_empty());
    check(&mut host);
    assert_eq!(shown(&host), [s::CHECK_FINE]);
    for cell in &before {
        assert!(host.panel.contains(cell), "{cell:?} was lost");
    }
    // The next panel update clears it.
    host.run("refresh", json!({})).unwrap();
    assert!(shown(&host).is_empty());
}

#[test]
fn every_problem_shows_on_the_settings_tab() {
    let mut host = acme_host();
    let mut counters = host.file_json(reg::COUNTERS_FILE).unwrap();
    counters["counters"]["Simple"] = json!(2);
    put_json(&mut host, reg::COUNTERS_FILE, &counters);
    let (ok, lines) = check(&mut host);
    assert!(!ok);
    assert_eq!(shown(&host), lines);
}

/// A report too long for the table, all of it in the run's result and the Messages log.
fn long_report() -> (FakeHost, Vec<String>) {
    let mut host = edit_shard(|records| {
        let link = records[0]["supersession"]["superseded_by"][0].clone();
        let links: Vec<Value> = (90..100)
            .map(|id| {
                let mut l = link.clone();
                l["id"] = json!(id);
                l
            })
            .collect();
        records[0]["supersession"]["superseded_by"] = json!(links);
    });
    let (ok, lines) = check(&mut host);
    assert!(!ok);
    assert!(lines.len() > TABLE_ROWS, "{lines:?}");
    (host, lines)
}

#[test]
fn a_long_report_shows_its_first_lines_and_how_many_more() {
    let (host, lines) = long_report();
    let shown = shown(&host);
    assert_eq!(shown.len(), TABLE_ROWS);
    assert_eq!(shown[..TABLE_ROWS - 1], lines[..TABLE_ROWS - 1]);
    assert_eq!(
        shown[TABLE_ROWS - 1],
        s::check_table_more(lines.len() - (TABLE_ROWS - 1))
    );
}

#[test]
fn a_second_check_leaves_no_line_from_the_first() {
    let (mut host, _) = long_report();
    host.files = acme_host().files;
    let (ok, _) = check(&mut host);
    assert!(ok);
    assert_eq!(shown(&host), [s::CHECK_FINE]);
    // Every row is written each time, so nothing from the first check is left, and no row past
    // the table's exists.
    let bind = part_numbers_app::ui::CHECK_BIND;
    for i in 1..TABLE_ROWS {
        assert_eq!(host.panel_text(&format!("{bind}/{i}/line")), Some(""), "row {i}");
    }
    assert_eq!(host.panel_text(&format!("{bind}/{TABLE_ROWS}/line")), None);
}

#[test]
fn a_preview_checks_nothing() {
    for entry in ["check-registry", "check-design", "refresh"] {
        let mut host = acme_host();
        host.replies.insert("plugin.preview".into(), json!({"preview": true}));
        assert_eq!(host.run(entry, json!({})).unwrap(), Value::Null, "{entry}");
        let asked: Vec<&str> = host.commands.iter().map(|(c, _)| c.as_str()).collect();
        assert_eq!(asked, ["plugin.preview"], "{entry}");
        assert!(host.logs.is_empty(), "{entry}: {:?}", host.logs);
        assert!(!host.panel_visible, "{entry}");
    }
}

#[test]
fn a_check_opens_the_panel_and_its_summary_is_logged_last() {
    let mut host = acme_host();
    check(&mut host);
    assert!(host.panel_visible);

    let (host, lines) = long_report();
    assert!(host.panel_visible);
    let last = host.logs.last().cloned();
    assert_eq!(last, Some((Level::Warn, s::check_registry_summary(lines.len()))));
    // The whole report is in the Messages log too.
    assert!(host.logs.iter().any(|(_, l)| *l == lines.join("\n")));
}
