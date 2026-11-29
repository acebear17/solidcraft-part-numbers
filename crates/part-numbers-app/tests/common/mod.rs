//! The ACME example registry the panel and settings tests share. The same files are checked in
//! at `part-numbers/tests/fixtures/acme-registry` for the real-host cases; `acme_fixture_is_current`
//! in `tests/panel.rs` keeps the two the same (run it with `PN_WRITE_FIXTURES=1` to rewrite them).

#![allow(dead_code)]

use part_numbers_app::fake::FakeHost;
use part_numbers_app::owner;
use part_numbers_app::store::Store;
use part_numbers_core::record::{
    Action, Interchangeability, Link, LinkMeta, Record, SchemeRef, Stamp, Status, Supersession,
};
use part_numbers_core::registry::Config;
use part_numbers_core::scheme::{self, Inputs};
use serde_json::json;
use std::path::PathBuf;

pub const INSTALL: &str = "0123456789abcdef0123456789abcdef";
pub const BY: &str = "Robin Example";

/// One record to issue: type key, prefix, scheme, area codes, description, project, status.
struct Plan {
    record_type: &'static str,
    prefix: &'static str,
    scheme: &'static str,
    codes: &'static [&'static str],
    description: &'static str,
    project: Option<&'static str>,
    revision: Option<&'static str>,
    status: Status,
}

const PLANS: &[Plan] = &[
    Plan {
        record_type: "part",
        prefix: "PRT",
        scheme: scheme::SIMPLE,
        codes: &[],
        description: "ACME mounting bracket",
        project: Some("ACME-100"),
        revision: Some("A"),
        status: Status::Superseded,
    },
    Plan {
        record_type: "purchased",
        prefix: "PUR",
        scheme: scheme::SIMPLE,
        codes: &[],
        description: "M6 hex bolt",
        project: Some("ACME-100"),
        revision: None,
        status: Status::Active,
    },
    Plan {
        record_type: "part",
        prefix: "PRT",
        scheme: scheme::SIMPLE,
        codes: &[],
        description: "ACME mounting bracket, stronger",
        project: Some("ACME-100"),
        revision: Some("A"),
        status: Status::Active,
    },
    Plan {
        record_type: "assembly",
        prefix: "ASM",
        scheme: scheme::SIMPLE,
        codes: &[],
        description: "ACME conveyor frame",
        project: Some("ACME-200"),
        revision: Some("B"),
        status: Status::Active,
    },
    Plan {
        record_type: "drawing",
        prefix: "DWG",
        scheme: scheme::SIMPLE,
        codes: &[],
        description: "ACME conveyor frame drawing",
        project: Some("ACME-200"),
        revision: Some("A"),
        status: Status::Obsolete,
    },
    Plan {
        record_type: "part",
        prefix: "PRT",
        scheme: scheme::MEANINGFUL,
        codes: &["ME", "20"],
        description: "ACME motor bracket",
        project: Some("ACME-200"),
        revision: Some("A"),
        status: Status::Active,
    },
];

fn link(id: u64, at_ms: u64) -> Link {
    Link {
        id,
        meta: LinkMeta {
            interchangeability: Interchangeability::TwoWay,
            reason: "Stronger material".into(),
            at_ms,
            by: BY.into(),
            use_old_stock_first: true,
        },
    }
}

/// A FakeHost holding the ACME registry, set up by install [`INSTALL`] (this host's install).
pub fn acme_host() -> FakeHost {
    let mut host = FakeHost::new();
    let now = host.now_ms;
    {
        let mut store = Store::new(&mut host);
        store.save_config(Config::new()).unwrap();
        let config = store.config().unwrap().clone();
        let mut records = Vec::new();
        for (i, plan) in PLANS.iter().enumerate() {
            let at_ms = now + 60_000 * i as u64;
            let stamp = Stamp { at_ms, by: BY.into() };
            let scheme = config.book.latest(plan.scheme).unwrap().clone();
            let inputs = Inputs {
                codes: plan.codes.iter().map(|c| (*c).to_owned()).collect(),
                type_prefix: plan.prefix.into(),
                project: plan.project.map(Into::into),
                now_ms: at_ms,
                ..Inputs::default()
            };
            let counters = store.counters().unwrap();
            let id = counters.take_id().unwrap();
            let built = scheme
                .issue(&config.book.code_lists, &inputs, &mut counters.counters)
                .unwrap();
            let mut record = Record {
                id,
                pn: built.pn,
                record_type: plan.record_type.into(),
                scheme: SchemeRef {
                    name: scheme.name.clone(),
                    version: scheme.version,
                },
                segments: built.segments,
                description: Some(plan.description.into()),
                project: plan.project.map(Into::into),
                revision: plan.revision.map(Into::into),
                status: plan.status,
                manufacturer: None,
                mpn: None,
                supplier: None,
                file_ref: None,
                supersession: Supersession::default(),
                history: Vec::new(),
            };
            record.log(Action::Issued, &stamp, "");
            records.push(record);
        }
        let later = Stamp {
            at_ms: now + 3_600_000,
            by: BY.into(),
        };
        records[1].manufacturer = Some("ACME Fasteners".into());
        records[1].mpn = Some("ACME-M6-20".into());
        records[1].supplier = Some("ACME Supply".into());
        records[0].supersession.superseded_by.push(link(2, later.at_ms));
        records[0].log(Action::Superseded, &later, "Replaced by PRT-00003");
        records[2].supersession.supersedes.push(link(0, later.at_ms));
        records[2].log(Action::Supersedes, &later, "Replaces PRT-00001");
        records[4].log(Action::Obsoleted, &later, "Frame redrawn");
        store.save_records(&records).unwrap();
        store.save_counters().unwrap();
    }
    owner::write_owner(&mut host, INSTALL, now).unwrap();
    let pending = std::mem::take(&mut host.pending);
    host.files.extend(pending);
    host.user.insert(owner::INSTALL_ID_KEY.into(), json!(INSTALL));
    host.user.insert(owner::DISPLAY_NAME_KEY.into(), json!(BY));
    host
}

/// Where the real-host cases find the ACME registry.
pub fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../part-numbers/tests/fixtures/acme-registry")
}
