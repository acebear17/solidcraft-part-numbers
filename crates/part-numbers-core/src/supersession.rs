//! Supersession (spec §5): Active → Superseded → Obsolete, plus Void.
//!
//! `supersedes` and `superseded_by` are both stored; every change here writes both ends in one
//! call, and [`check_links`] verifies them when a registry is loaded. Chain walks are bounded so
//! a loop already on disk ends in an error, never a hang.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::{Error, Result};
use crate::record::{Action, Link, LinkMeta, Record, RecordId, Stamp, Status, check_text};

/// Most records a chain walk visits before giving up.
pub const MAX_CHAIN: usize = 1000;

/// Read access to records by id. The registry implements it over its files; tests use a map.
pub trait Lookup {
    fn load(&self, id: RecordId) -> Result<Option<Record>>;
}

impl Lookup for BTreeMap<RecordId, Record> {
    fn load(&self, id: RecordId) -> Result<Option<Record>> {
        Ok(self.get(&id).cloned())
    }
}

fn must_load(lookup: &impl Lookup, id: RecordId) -> Result<Record> {
    lookup.load(id)?.ok_or(Error::RecordMissing(id))
}

fn dedup(ids: &[RecordId]) -> Vec<RecordId> {
    let mut seen = BTreeSet::new();
    ids.iter().copied().filter(|id| seen.insert(*id)).collect()
}

/// Links `olds` to their replacements `news` (1→1, 1→many or many→1).
///
/// Every record must be Active; a link that would close a loop is refused. Returns the changed
/// records, the old ones first, for the caller to write.
pub fn supersede(lookup: &impl Lookup, olds: &[RecordId], news: &[RecordId], meta: &LinkMeta) -> Result<Vec<Record>> {
    let olds = dedup(olds);
    let news = dedup(news);
    if olds.is_empty() || news.is_empty() {
        return Err(Error::NoTargets);
    }
    if olds.len() > 1 && news.len() > 1 {
        return Err(Error::ManyToMany);
    }
    check_text(&meta.reason)?;

    let mut old_records = Vec::with_capacity(olds.len());
    for id in &olds {
        old_records.push(must_load(lookup, *id)?);
    }
    let mut new_records = Vec::with_capacity(news.len());
    for id in &news {
        new_records.push(must_load(lookup, *id)?);
    }
    if let Some(r) = old_records.iter().find(|r| news.contains(&r.id)) {
        return Err(Error::SelfLink(r.pn.clone()));
    }
    if let Some(r) = old_records
        .iter()
        .chain(&new_records)
        .find(|r| r.status != Status::Active)
    {
        return Err(Error::NotActive(r.pn.clone()));
    }

    // A loop appears when a new record already lies behind an old one: walking `supersedes`
    // back from the old records must not reach any new record.
    let mut stack: Vec<RecordId> = olds.clone();
    let mut seen: BTreeSet<RecordId> = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        if seen.len() > MAX_CHAIN {
            return Err(Error::ChainTooLong);
        }
        let record = match old_records.iter().find(|r| r.id == id) {
            Some(r) => r.clone(),
            None => must_load(lookup, id)?,
        };
        if let Some(n) = new_records.iter().find(|n| n.id == id) {
            return Err(Error::Loop(n.pn.clone()));
        }
        stack.extend(record.supersession.supersedes.iter().map(|l| l.id));
    }

    let stamp = Stamp {
        at_ms: meta.at_ms,
        by: meta.by.clone(),
    };
    for old in &mut old_records {
        for new in &new_records {
            old.supersession.superseded_by.push(Link {
                id: new.id,
                meta: meta.clone(),
            });
            old.log(Action::Superseded, &stamp, &new.pn);
        }
        old.status = Status::Superseded;
    }
    for new in &mut new_records {
        for old in &old_records {
            new.supersession.supersedes.push(Link {
                id: old.id,
                meta: meta.clone(),
            });
            new.log(Action::Supersedes, &stamp, &old.pn);
        }
    }
    old_records.extend(new_records);
    Ok(old_records)
}

/// The latest active replacements of `start` (§5 "Chains"). An Active record resolves to itself;
/// an Obsolete end of a chain is dropped. A loop on disk or a chain over [`MAX_CHAIN`] records
/// is an error.
pub fn resolve(lookup: &impl Lookup, start: RecordId) -> Result<Vec<Record>> {
    let first = must_load(lookup, start)?;
    let mut out: Vec<Record> = Vec::new();
    let mut done: BTreeSet<RecordId> = BTreeSet::new();
    let mut on_path: BTreeSet<RecordId> = BTreeSet::new();
    // (record, index of the next child to visit)
    let mut stack: Vec<(Record, usize)> = vec![(first, 0)];
    on_path.insert(start);
    let mut visited = 1usize;

    while let Some((record, next)) = stack.last_mut() {
        if record.status == Status::Active && !out.iter().any(|r| r.id == record.id) {
            out.push(record.clone());
        }
        let child = record.supersession.superseded_by.get(*next).map(|l| l.id);
        *next = next.saturating_add(1);
        let (id, pn) = (record.id, record.pn.clone());
        match child {
            Some(c) if on_path.contains(&c) => return Err(Error::Loop(pn)),
            Some(c) if done.contains(&c) => {}
            Some(c) => {
                visited = visited.saturating_add(1);
                if visited > MAX_CHAIN {
                    return Err(Error::ChainTooLong);
                }
                on_path.insert(c);
                let loaded = must_load(lookup, c)?;
                stack.push((loaded, 0));
            }
            None => {
                on_path.remove(&id);
                done.insert(id);
                stack.pop();
            }
        }
    }
    Ok(out)
}

/// Marks a record Obsolete, with or without a replacement (§5).
pub fn make_obsolete(record: &mut Record, stamp: &Stamp, note: &str) -> Result<()> {
    check_text(note)?;
    if !matches!(record.status, Status::Active | Status::Superseded) {
        return Err(Error::NotActive(record.pn.clone()));
    }
    record.status = Status::Obsolete;
    record.log(Action::Obsoleted, stamp, note);
    Ok(())
}

/// Voids a number issued by mistake (§2.3). The number stays taken; a reason is required, and a
/// record with supersede links cannot be voided.
pub fn void(record: &mut Record, stamp: &Stamp, reason: &str) -> Result<()> {
    if reason.trim().is_empty() {
        return Err(Error::ReasonRequired);
    }
    check_text(reason)?;
    if record.status == Status::Void {
        return Err(Error::AlreadyVoid(record.pn.clone()));
    }
    if !record.supersession.is_empty() {
        return Err(Error::HasLinks(record.pn.clone()));
    }
    record.status = Status::Void;
    record.log(Action::Voided, stamp, reason);
    Ok(())
}

/// Checks that every link has its partner on the other record.
pub fn check_links(records: &[Record]) -> Result<()> {
    let by_id: BTreeMap<RecordId, &Record> = records.iter().map(|r| (r.id, r)).collect();
    for r in records {
        for link in &r.supersession.superseded_by {
            let other = by_id.get(&link.id).ok_or(Error::RecordMissing(link.id))?;
            if !other.supersession.supersedes.iter().any(|l| l.id == r.id) {
                return Err(Error::LinksOutOfSync(r.pn.clone()));
            }
        }
        for link in &r.supersession.supersedes {
            let other = by_id.get(&link.id).ok_or(Error::RecordMissing(link.id))?;
            if !other.supersession.superseded_by.iter().any(|l| l.id == r.id) {
                return Err(Error::LinksOutOfSync(r.pn.clone()));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{Interchangeability, SchemeRef, Supersession};

    fn rec(id: RecordId) -> Record {
        Record {
            id,
            pn: format!("PRT-{id:05}"),
            record_type: "part".into(),
            scheme: SchemeRef {
                name: "Simple".into(),
                version: 1,
            },
            segments: vec![],
            description: None,
            project: None,
            revision: Some("01".into()),
            status: Status::Active,
            manufacturer: None,
            mpn: None,
            supplier: None,
            file_ref: None,
            supersession: Supersession::default(),
            history: vec![],
        }
    }

    fn meta() -> LinkMeta {
        LinkMeta {
            interchangeability: Interchangeability::OneWay,
            reason: "Stronger bracket".into(),
            at_ms: 10,
            by: "ACME designer".into(),
            use_old_stock_first: false,
        }
    }

    fn reg(n: RecordId) -> BTreeMap<RecordId, Record> {
        (1..=n).map(|i| (i, rec(i))).collect()
    }

    fn apply(reg: &mut BTreeMap<RecordId, Record>, olds: &[RecordId], news: &[RecordId]) -> Result<()> {
        for r in supersede(reg, olds, news, &meta())? {
            reg.insert(r.id, r);
        }
        Ok(())
    }

    fn ids(records: &[Record]) -> Vec<RecordId> {
        records.iter().map(|r| r.id).collect()
    }

    #[test]
    fn one_to_one_writes_both_ends() {
        let mut r = reg(2);
        apply(&mut r, &[1], &[2]).unwrap();
        assert_eq!(r[&1].status, Status::Superseded);
        assert_eq!(r[&1].supersession.superseded_by[0].id, 2);
        assert_eq!(r[&2].supersession.supersedes[0].id, 1);
        assert_eq!(r[&2].status, Status::Active);
        assert_eq!(r[&1].history[0].action, Action::Superseded);
        assert_eq!(r[&1].history[0].note, "PRT-00002");
        assert_eq!(r[&2].history[0].action, Action::Supersedes);
        let all: Vec<Record> = r.values().cloned().collect();
        check_links(&all).unwrap();
    }

    #[test]
    fn cardinalities() {
        let mut kit = reg(3);
        apply(&mut kit, &[1], &[2, 3]).unwrap();
        assert_eq!(ids(&resolve(&kit, 1).unwrap()), [2, 3]);

        let mut merge = reg(3);
        apply(&mut merge, &[1, 2], &[3]).unwrap();
        assert_eq!(ids(&resolve(&merge, 1).unwrap()), [3]);
        assert_eq!(ids(&resolve(&merge, 2).unwrap()), [3]);

        assert_eq!(supersede(&reg(4), &[1, 2], &[3, 4], &meta()), Err(Error::ManyToMany));
        assert_eq!(supersede(&reg(1), &[], &[1], &meta()), Err(Error::NoTargets));
        // Duplicates collapse: this is 1→1, not many→many.
        assert!(supersede(&reg(2), &[1, 1], &[2, 2], &meta()).is_ok());
    }

    #[test]
    fn refusals() {
        let r = reg(2);
        assert_eq!(
            supersede(&r, &[1], &[1], &meta()),
            Err(Error::SelfLink("PRT-00001".into()))
        );
        assert_eq!(supersede(&r, &[1], &[9], &meta()), Err(Error::RecordMissing(9)));
        let mut long = meta();
        long.reason = "x".repeat(crate::record::MAX_TEXT + 1);
        assert_eq!(supersede(&r, &[1], &[2], &long), Err(Error::TextTooLong));

        let mut done = reg(3);
        apply(&mut done, &[1], &[2]).unwrap();
        assert_eq!(
            supersede(&done, &[1], &[3], &meta()),
            Err(Error::NotActive("PRT-00001".into()))
        );
    }

    #[test]
    fn chains_resolve_and_loops_are_blocked() {
        let mut r = reg(4);
        apply(&mut r, &[1], &[2]).unwrap();
        apply(&mut r, &[2], &[3]).unwrap();
        assert_eq!(ids(&resolve(&r, 1).unwrap()), [3]);
        assert_eq!(ids(&resolve(&r, 3).unwrap()), [3]);

        // 3 → 1 would close the loop; 1 is Superseded so it is refused before the walk, but a
        // loop through Active records must be caught by the walk itself.
        let mut fresh = reg(2);
        fresh
            .get_mut(&2)
            .unwrap()
            .supersession
            .supersedes
            .push(Link { id: 1, meta: meta() });
        fresh
            .get_mut(&1)
            .unwrap()
            .supersession
            .superseded_by
            .push(Link { id: 2, meta: meta() });
        // Both still Active (hand-made); linking 2 → 1 means 1 lies behind 2.
        assert_eq!(
            supersede(&fresh, &[2], &[1], &meta()),
            Err(Error::Loop("PRT-00001".into()))
        );

        // An obsolete end drops out of the result.
        make_obsolete(
            r.get_mut(&3).unwrap(),
            &Stamp {
                at_ms: 1,
                by: "x".into(),
            },
            "",
        )
        .unwrap();
        assert!(resolve(&r, 1).unwrap().is_empty());
    }

    #[test]
    fn walks_end_on_corrupt_files() {
        // A loop already on disk: 1 → 2 → 1.
        let mut r = reg(2);
        for (a, b) in [(1, 2), (2, 1)] {
            r.get_mut(&a).unwrap().status = Status::Superseded;
            r.get_mut(&a)
                .unwrap()
                .supersession
                .superseded_by
                .push(Link { id: b, meta: meta() });
        }
        assert!(matches!(resolve(&r, 1), Err(Error::Loop(_))));

        // A chain longer than the limit.
        let n = (MAX_CHAIN + 5) as RecordId;
        let mut long = reg(n);
        for i in 1..n {
            let rec = long.get_mut(&i).unwrap();
            rec.status = Status::Superseded;
            rec.supersession.superseded_by.push(Link {
                id: i + 1,
                meta: meta(),
            });
        }
        assert_eq!(resolve(&long, 1), Err(Error::ChainTooLong));

        // A diamond is not a loop: 1 → {2, 3} → 4.
        let mut d = reg(4);
        apply(&mut d, &[1], &[2, 3]).unwrap();
        apply(&mut d, &[2, 3], &[4]).unwrap();
        assert_eq!(ids(&resolve(&d, 1).unwrap()), [4]);

        // Dangling link.
        let mut dangling = reg(1);
        dangling
            .get_mut(&1)
            .unwrap()
            .supersession
            .superseded_by
            .push(Link { id: 9, meta: meta() });
        assert_eq!(resolve(&dangling, 1), Err(Error::RecordMissing(9)));
    }

    #[test]
    fn obsolete_and_void() {
        let s = Stamp {
            at_ms: 3,
            by: "ACME designer".into(),
        };
        let mut a = rec(1);
        make_obsolete(&mut a, &s, "No longer made").unwrap();
        assert_eq!(a.status, Status::Obsolete);
        assert_eq!(make_obsolete(&mut a, &s, ""), Err(Error::NotActive("PRT-00001".into())));

        let mut v = rec(2);
        assert_eq!(void(&mut v, &s, "  "), Err(Error::ReasonRequired));
        void(&mut v, &s, "Issued twice").unwrap();
        assert_eq!(v.status, Status::Void);
        assert_eq!(v.history.last().map(|h| h.action), Some(Action::Voided));
        assert_eq!(void(&mut v, &s, "again"), Err(Error::AlreadyVoid("PRT-00002".into())));

        let mut r = reg(2);
        apply(&mut r, &[1], &[2]).unwrap();
        let mut linked = r[&2].clone();
        assert_eq!(void(&mut linked, &s, "oops"), Err(Error::HasLinks("PRT-00002".into())));
    }

    #[test]
    fn links_out_of_sync() {
        let mut r = reg(2);
        apply(&mut r, &[1], &[2]).unwrap();
        let mut all: Vec<Record> = r.values().cloned().collect();
        all[1].supersession.supersedes.clear();
        assert_eq!(check_links(&all), Err(Error::LinksOutOfSync("PRT-00001".into())));
        all.truncate(1);
        assert_eq!(check_links(&all), Err(Error::RecordMissing(2)));
    }
}
