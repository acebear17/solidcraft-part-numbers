use part_numbers_app::fake::FakeHost;
use part_numbers_app::host::HostError;
use part_numbers_app::store::Store;
use serde_json::json;
use support::*;

/// Helpers shared by the tests below.
#[cfg(test)]
mod support {
    use part_numbers_app::fake::FakeHost;
    use part_numbers_app::store::Store;
    use part_numbers_core::record::{Interchangeability, LinkMeta};
    use part_numbers_core::supersession;
    use serde_json::{Value, json};

    pub const HEADER: &str = "part_number,type,description,revision,status,manufacturer\r\n";

    pub fn owner() -> FakeHost {
        let mut host = FakeHost::new();
        host.run("set-up", json!({"display_name": "Robin Example"})).unwrap();
        host
    }

    pub fn put_import(host: &mut FakeHost, rows: &str) {
        host.files
            .insert("import.csv".into(), format!("{HEADER}{rows}").into_bytes());
    }

    pub fn import(host: &mut FakeHost, rows: &str) -> Value {
        put_import(host, rows);
        host.run("import-csv", json!({})).unwrap()
    }

    pub fn file_text(host: &FakeHost, path: &str) -> String {
        String::from_utf8(host.files.get(path).cloned().unwrap_or_default()).unwrap()
    }

    pub fn last_seq(host: &mut FakeHost, key: &str) -> (u64, u64) {
        let mut store = Store::new(host);
        let c = store.counters().unwrap();
        (c.counters.last(key), c.next_id)
    }

    /// Makes `new` the replacement of `old`, as the Supersede entry will.
    pub fn supersede(host: &mut FakeHost, old: &str, new: &str) {
        let mut store = Store::new(host);
        let old = store.find(old).unwrap().unwrap().id;
        let new = store.find(new).unwrap().unwrap().id;
        let meta = LinkMeta {
            interchangeability: Interchangeability::OneWay,
            reason: "stronger".into(),
            at_ms: 1,
            by: "Robin Example".into(),
            use_old_stock_first: false,
        };
        let changed = supersession::supersede(&store, &[old], &[new], &meta).unwrap();
        store.save_records(&changed).unwrap();
        let pending = std::mem::take(&mut host.pending);
        host.files.extend(pending);
    }
}

#[test]
fn import_adds_records_and_moves_the_counter_past_the_highest_number() {
    let mut host = owner();
    let reply = import(
        &mut host,
        "PRT-00042,part,ACME bracket,,,ACME\r\nPRT-00007,Part,ACME plate,B,obsolete,\r\nPUR-00003,purchased,ACME screw,,,\r\n",
    );
    assert_eq!(reply, json!({"imported": 3}));
    assert_eq!(last_seq(&mut host, "Simple"), (42, 3));

    let store = Store::new(&mut host);
    let bracket = store.find("PRT-00042").unwrap().unwrap();
    assert_eq!(bracket.revision.as_deref(), Some("01"));
    assert_eq!(bracket.manufacturer.as_deref(), Some("ACME"));
    assert_eq!(bracket.history.len(), 1);
    let plate = store.find("PRT-00007").unwrap().unwrap();
    assert_eq!(plate.revision.as_deref(), Some("B"));
    assert_eq!(plate.status, part_numbers_core::record::Status::Obsolete);
    assert_eq!(store.find("PUR-00003").unwrap().unwrap().revision, None);
}

#[test]
fn import_never_lowers_a_counter() {
    let mut host = owner();
    import(&mut host, "PRT-00100,part,,,,\r\n");
    import(&mut host, "PRT-00042,part,,,,\r\n");
    assert_eq!(last_seq(&mut host, "Simple"), (100, 2));
}

#[test]
fn a_failing_row_writes_nothing_and_every_error_is_listed() {
    let mut host = owner();
    import(&mut host, "PRT-00001,part,,,,\r\n");
    put_import(
        &mut host,
        "PRT-00002,part,,,,\r\nPRT-00001,part,,,,\r\nPRT-00002,part,,,,\r\nXYZ-1,part,,,,\r\nPRT-00003,widget,,,,\r\nPUR-00004,purchased,,B,,\r\nPRT-00005,part,,,superseded,\r\n",
    );
    let before = host.files.clone();
    let reply = host.run("import-csv", json!({})).unwrap();
    assert_eq!(reply["imported"], 0);
    assert_eq!(reply["error_count"], 6);
    let rows: Vec<u64> = reply["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["row"].as_u64().unwrap())
        .collect();
    assert_eq!(rows, [3, 4, 5, 6, 7, 8]);
    assert_eq!(reply["errors"][0]["message"], "PRT-00001 is already in the registry");
    assert_eq!(reply["errors"][1]["message"], "PRT-00002 is also on row 2");
    assert_eq!(reply["errors"][5]["message"], "status must be active, obsolete or void");
    assert_eq!(host.files, before);
    assert!(host.files.contains_key("counters.json"));
}

#[test]
fn import_lists_at_most_fifty_errors() {
    let mut host = owner();
    let rows: String = (0..60).map(|_| "XYZ,part,,,,\r\n").collect();
    let reply = import(&mut host, &rows);
    assert_eq!(reply["error_count"], 60);
    assert_eq!(reply["errors"].as_array().unwrap().len(), 50);
}

#[test]
fn import_refuses_bad_files() {
    let mut host = owner();
    let err = host.run("import-csv", json!({})).unwrap_err();
    assert!(matches!(err, HostError::InvalidInput { .. }));

    host.files
        .insert("import.csv".into(), b"part_number\r\nPRT-00001\r\n".to_vec());
    assert!(matches!(
        host.run("import-csv", json!({})),
        Err(HostError::InvalidInput { .. })
    ));

    let mut big = HEADER.as_bytes().to_vec();
    big.resize(1024 * 1024 + 1, b' ');
    host.files.insert("import.csv".into(), big);
    assert!(matches!(
        host.run("import-csv", json!({})),
        Err(HostError::InvalidInput { .. })
    ));
}

#[test]
fn only_the_owner_imports_or_exports() {
    for entry in ["import-csv", "export-csv", "export-bom"] {
        let mut host = FakeHost::new();
        put_import(&mut host, "PRT-00001,part,,,,\r\n");
        let err = host.run(entry, json!({})).unwrap_err();
        assert!(matches!(err, HostError::InvalidInput { .. }), "{entry}");
        assert_eq!(host.files.len(), 1, "{entry}");

        let mut host = owner();
        host.user.clear();
        put_import(&mut host, "PRT-00001,part,,,,\r\n");
        let before = host.files.clone();
        let err = host.run(entry, json!({})).unwrap_err();
        assert!(matches!(err, HostError::InvalidInput { .. }), "{entry}");
        assert_eq!(host.files, before, "{entry}");
    }
}

#[test]
fn cancel_stops_a_job_before_it_writes() {
    let mut host = owner();
    put_import(&mut host, "PRT-00001,part,,,,\r\n");
    host.cancel = true;
    let before = host.files.clone();
    assert!(matches!(host.run("import-csv", json!({})), Err(HostError::Cancelled)));
    assert_eq!(host.files, before);
}

#[test]
fn export_writes_the_registry_with_formula_cells_protected() {
    let mut host = owner();
    import(
        &mut host,
        "PRT-00001,part,\"=SUM(A1), ACME\",,,\r\nPRT-00002,part,ACME plate,,void,\r\n",
    );
    host.files
        .insert("exports/registry-2.csv".into(), b"stale\r\n".to_vec());
    let reply = host.run("export-csv", json!({})).unwrap();
    assert_eq!(reply, json!({"rows": 2, "files": ["exports/registry.csv"]}));
    let text = file_text(&host, "exports/registry.csv");
    let lines: Vec<&str> = text.split("\r\n").collect();
    assert_eq!(
        lines[0],
        "part_number,type,scheme,scheme_version,description,project,revision,status,manufacturer,mpn,supplier,file_ref,superseded_by,supersedes"
    );
    assert_eq!(lines[1], "PRT-00001,part,Simple,1,\"'=SUM(A1), ACME\",,01,active,,,,,,");
    assert_eq!(lines[2], "PRT-00002,part,Simple,1,ACME plate,,01,void,,,,,,");
    assert_eq!(file_text(&host, "exports/registry-2.csv"), format!("{}\r\n", lines[0]));

    // The export reads back through import unchanged.
    let mut other = owner();
    other.files.insert("import.csv".into(), text.into_bytes());
    assert_eq!(other.run("import-csv", json!({})).unwrap()["imported"], 2);
    let store = Store::new(&mut other);
    let first = store.find("PRT-00001").unwrap().unwrap();
    assert_eq!(first.description.as_deref(), Some("=SUM(A1), ACME"));
}

#[test]
fn export_of_an_empty_registry_is_the_header() {
    let mut host = owner();
    let reply = host.run("export-csv", json!({})).unwrap();
    assert_eq!(reply["rows"], 0);
    assert!(file_text(&host, "exports/registry.csv").starts_with("part_number,type,"));
}

#[test]
fn bom_export_names_the_latest_replacement() {
    let mut host = owner();
    import(
        &mut host,
        "PRT-00001,part,,,,\r\nPRT-00002,part,,,,\r\nPRT-00003,part,,,,\r\nPRT-00004,part,,,obsolete,\r\nPRT-00005,part,,,void,\r\n",
    );
    supersede(&mut host, "PRT-00001", "PRT-00002");
    supersede(&mut host, "PRT-00002", "PRT-00003");

    let export = host.run("export-csv", json!({})).unwrap();
    assert_eq!(export["rows"], 5);
    let registry = file_text(&host, "exports/registry.csv");
    assert!(registry.contains("PRT-00002,part,Simple,1,,,01,superseded,,,,,PRT-00003,PRT-00001\r\n"));

    host.replies.insert(
        "assembly.bom".into(),
        json!({"rows": [
            {"item": 1.0, "part_number": "PRT-00001", "description": "ACME bracket", "revision": "01", "count": 4.0},
            {"item": 2.0, "part_number": "PRT-00003", "quantity": 1200.0, "quantity_unit": "mm", "count": 1.0},
            {"item": 3.0, "part_number": "PRT-00004", "count": 2.0},
            {"item": 4.0, "part_number": "PRT-00005", "quantity_unknown": true, "count": 1.0},
            {"item": 5.0, "part_number": "", "description": "ACME washer", "count": 2.5},
            {"item": 6.0, "part_number": "PRT-99999", "count": 1.0},
        ]}),
    );
    let reply = host.run("export-bom", json!({})).unwrap();
    assert_eq!(reply, json!({"rows": 6, "files": ["exports/bom.csv"]}));
    assert_eq!(host.commands.last().map(|c| c.0.as_str()), Some("assembly.bom"));
    assert_eq!(
        file_text(&host, "exports/bom.csv"),
        "Item,Part number,Description,Revision,Quantity,Superseded by\r\n\
         1,PRT-00001,ACME bracket,01,4,PRT-00003\r\n\
         2,PRT-00003,,,1200 mm,\r\n\
         3,PRT-00004,,,2,Obsolete\r\n\
         4,PRT-00005,,,,Void\r\n\
         5,,ACME washer,,2.5,\r\n\
         6,PRT-99999,,,1,\r\n"
    );
}

#[test]
fn bom_export_refuses_a_reply_without_rows() {
    let mut host = owner();
    let err = host.run("export-bom", json!({})).unwrap_err();
    assert!(matches!(err, HostError::CommandFailed { .. }));
    assert!(!host.files.contains_key("exports/bom.csv"));
}
