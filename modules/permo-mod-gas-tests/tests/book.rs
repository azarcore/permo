#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::*;
use permo_core::{ActivityId, GasReportId, GasTestId, HazardTag, ModuleId, PackRef, TimeWindow};
use permo_mod_gas_tests::{
    Atmosphere, GasBook, GasError, MODULE_ID, Outcome, leaf_spaces, leaves_under,
};
use permo_pack::load_pack;

fn tags(t: &[&str]) -> BTreeSet<HazardTag> {
    t.iter().map(|t| HazardTag::new(*t)).collect()
}

fn unsafe_tags(book: &GasBook, space: &str) -> BTreeSet<HazardTag> {
    match book.atmosphere(&sp(space)) {
        Atmosphere::Unsafe { tags, .. } => tags.clone(),
        other => panic!("{space} is not Unsafe: {other:?}"),
    }
}

fn gases() -> Vec<permo_pack::GasDef> {
    load_pack(std::path::Path::new(FACILITY)).unwrap().gases
}

#[test]
fn module_id_is_gas_tests() {
    assert_eq!(MODULE_ID, "gas-tests");
}

#[test]
fn leaf_spaces_and_leaves_under() {
    let m = model();
    let leaves: Vec<_> = leaf_spaces(&m).into_iter().collect();
    assert_eq!(
        leaves,
        [
            sp("L1-plant-room"),
            sp("L2-office"),
            sp("L2-plant-room"),
            sp("L3-roof-access")
        ]
    );
    assert_eq!(
        leaves_under(&m, &sp("L2")),
        [sp("L2-office"), sp("L2-plant-room")]
    );
    assert_eq!(leaves_under(&m, &sp("building")), leaves);
    assert_eq!(leaves_under(&m, &sp("L2-office")), [sp("L2-office")]);
    assert!(leaves_under(&m, &sp("nope")).is_empty());
}

#[test]
fn pass_clears_and_counts_until_expiry() {
    let mut book = GasBook::new();
    assert_eq!(
        book.atmosphere(&sp("L2-plant-room")),
        &Atmosphere::NeverTested
    );
    let t = record(&mut book, "L2-plant-room", clean(), ts(0));
    assert_eq!(t.id, GasTestId::new("GT-1"));
    assert_eq!(t.space, sp("L2-plant-room"));
    assert_eq!(t.outcome, Outcome::Pass);
    assert!(t.raised.is_empty());
    assert_eq!(t.instrument, "Quad meter 7");
    assert_eq!(t.tested_by, tester());
    assert_eq!(t.tested_at, ts(0));
    assert_eq!(
        t.pack,
        PackRef {
            id: "facility-maintenance".into(),
            version: semver::Version::new(0, 5, 0),
        }
    );
    assert_eq!(t.valid_until, Some(ts(120)));
    let clear = Atmosphere::Clear {
        test: GasTestId::new("GT-1"),
        until: ts(120),
    };
    assert_eq!(book.atmosphere(&sp("L2-plant-room")), &clear);
    // The state never looks at the clock: an expired pass is still Clear,
    // only no longer evidence.
    assert!(book.activities(&model()).is_empty());
    let second = record(&mut book, "L2-office", clean(), ts(5));
    assert_eq!(second.id, GasTestId::new("GT-2"));
    assert_eq!(book.tests().len(), 2);
    assert_eq!(book.tests()[0], t);
}

#[test]
fn limits_at_boundaries() {
    let gases = gases();
    let check =
        |gas: &str, value: &str| GasBook::evaluate(&gases, &clean_with(&[(gas, value)])).unwrap();
    let pass = (Outcome::Pass, BTreeSet::new());
    let fail = |gas: &str, tag: &str| {
        (
            Outcome::Fail {
                failed: vec![gid(gas)],
            },
            tags(&[tag]),
        )
    };
    assert_eq!(check("o2", "19.5"), pass);
    assert_eq!(check("o2", "23.5"), pass);
    assert_eq!(check("o2", "19.499"), fail("o2", "oxygen-deficiency"));
    assert_eq!(check("o2", "23.501"), fail("o2", "oxygen-enrichment"));
    assert_eq!(check("lel", "10"), fail("lel", "flammable-atmosphere"));
    assert_eq!(check("lel", "9.999"), pass);
    assert_eq!(check("h2s", "5"), fail("h2s", "toxic-atmosphere"));
    assert_eq!(check("h2s", "4.999"), pass);
    assert_eq!(check("co", "20"), fail("co", "toxic-atmosphere"));
    assert_eq!(check("co", "19.999"), pass);
}

#[test]
fn evaluate_lists_failures_in_pack_order_and_fail_wins() {
    let gases = gases();
    let r = readings(&[("co", "50"), ("o2", "25"), ("lel", "3")]);
    let (outcome, raised) = GasBook::evaluate(&gases, &r).unwrap();
    // h2s is missing, but a failure wins over Incomplete.
    assert_eq!(
        outcome,
        Outcome::Fail {
            failed: vec![gid("o2"), gid("co")]
        }
    );
    assert_eq!(raised, tags(&["oxygen-enrichment", "toxic-atmosphere"]));
    let unknown = readings(&[("ch4", "1")]);
    assert_eq!(
        GasBook::evaluate(&gases, &unknown),
        Err(GasError::UnknownGas(gid("ch4")))
    );
}

#[test]
fn sr_gas_005_missing_reading_never_a_pass() {
    let mut book = GasBook::new();
    let mut r = clean();
    r.remove(&gid("co"));
    let t = record(&mut book, "L2-plant-room", r, ts(0));
    assert_eq!(
        t.outcome,
        Outcome::Incomplete {
            missing: vec![gid("co")]
        }
    );
    assert_eq!(t.valid_until, None);
    assert!(t.raised.is_empty());
    assert_eq!(
        book.atmosphere(&sp("L2-plant-room")),
        &Atmosphere::NeverTested
    );
    let none = record(&mut book, "L2-plant-room", BTreeMap::new(), ts(1));
    assert_eq!(
        none.outcome,
        Outcome::Incomplete {
            missing: vec![gid("o2"), gid("lel"), gid("h2s"), gid("co")]
        }
    );
    assert_eq!(
        book.atmosphere(&sp("L2-plant-room")),
        &Atmosphere::NeverTested
    );
    assert!(
        !book
            .evidence(&model(), &bx(1.0, 2.0, 1.0, 2.0, 5.0, 6.0), ts(2))
            .satisfied()
    );
}

#[test]
fn fail_marks_unsafe_with_failed_tags() {
    let mut book = GasBook::new();
    let t = record(
        &mut book,
        "L2-plant-room",
        clean_with(&[("lel", "14")]),
        ts(0),
    );
    assert_eq!(
        t.outcome,
        Outcome::Fail {
            failed: vec![gid("lel")]
        }
    );
    assert_eq!(t.raised, tags(&["flammable-atmosphere"]));
    assert_eq!(t.valid_until, None);
    assert_eq!(
        book.atmosphere(&sp("L2-plant-room")),
        &Atmosphere::Unsafe {
            tags: tags(&["flammable-atmosphere"]),
            since: ts(0),
            sources: vec!["GT-1".into()],
            label: "Flammable gas 14 % LEL in Level 2 plant room (test GT-1)".into(),
        }
    );
    let o2 = record(&mut book, "L2-office", clean_with(&[("o2", "25")]), ts(1));
    assert_eq!(o2.raised, tags(&["oxygen-enrichment"]));
    assert_eq!(
        unsafe_tags(&book, "L2-office"),
        tags(&["oxygen-enrichment"])
    );
    // A later fail adds its tags and keeps `since`.
    record(
        &mut book,
        "L2-plant-room",
        clean_with(&[("o2", "25")]),
        ts(2),
    );
    assert_eq!(
        book.atmosphere(&sp("L2-plant-room")),
        &Atmosphere::Unsafe {
            tags: tags(&["flammable-atmosphere", "oxygen-enrichment"]),
            since: ts(0),
            sources: vec!["GT-1".into(), "GT-3".into()],
            label: "Oxygen 25 % vol in Level 2 plant room (test GT-3)".into(),
        }
    );
}

#[test]
fn incomplete_never_clears() {
    let mut book = GasBook::new();
    record(
        &mut book,
        "L2-plant-room",
        clean_with(&[("lel", "14")]),
        ts(0),
    );
    let mut no_co = clean();
    no_co.remove(&gid("co"));
    record(&mut book, "L2-plant-room", no_co.clone(), ts(1));
    assert_eq!(
        unsafe_tags(&book, "L2-plant-room"),
        tags(&["flammable-atmosphere"])
    );
    // Incomplete with a failing reading: treated as a fail for its tags.
    no_co.insert(gid("h2s"), reading("6"));
    let t = record(&mut book, "L2-plant-room", no_co, ts(2));
    assert_eq!(
        t.outcome,
        Outcome::Fail {
            failed: vec![gid("h2s")]
        }
    );
    assert_eq!(
        unsafe_tags(&book, "L2-plant-room"),
        tags(&["flammable-atmosphere", "toxic-atmosphere"])
    );
    // And on a space never tested, an Incomplete with a failing reading
    // marks it Unsafe.
    let partial = readings(&[("co", "21")]);
    record(&mut book, "L2-office", partial, ts(3));
    assert_eq!(unsafe_tags(&book, "L2-office"), tags(&["toxic-atmosphere"]));
}

#[test]
fn sr_gas_003_only_a_complete_pass_clears() {
    let mut book = GasBook::new();
    record(&mut book, "L2-plant-room", clean(), ts(0));
    record(
        &mut book,
        "L2-plant-room",
        clean_with(&[("lel", "14"), ("h2s", "6")]),
        ts(10),
    );
    // The earlier pass's expiry changes nothing.
    assert_eq!(
        unsafe_tags(&book, "L2-plant-room"),
        tags(&["flammable-atmosphere", "toxic-atmosphere"])
    );
    // An Incomplete with no failure does not clear.
    record(
        &mut book,
        "L2-plant-room",
        readings(&[("o2", "20.9")]),
        ts(200),
    );
    assert_eq!(
        unsafe_tags(&book, "L2-plant-room"),
        tags(&["flammable-atmosphere", "toxic-atmosphere"])
    );
    // A complete pass clears every tag.
    let pass = record(&mut book, "L2-plant-room", clean(), ts(300));
    assert_eq!(
        book.atmosphere(&sp("L2-plant-room")),
        &Atmosphere::Clear {
            test: pass.id.clone(),
            until: ts(420),
        }
    );
    assert!(book.activities(&model()).is_empty());
}

#[test]
fn fail_never_expires() {
    let mut book = GasBook::new();
    record(
        &mut book,
        "L2-plant-room",
        clean_with(&[("co", "40")]),
        ts(0),
    );
    let acts = book.activities(&model());
    assert_eq!(acts.len(), 1);
    assert_eq!(acts[0].window.end, None);
    assert!(acts[0].window.contains(ts(100_000)));
    assert!(matches!(
        book.atmosphere(&sp("L2-plant-room")),
        Atmosphere::Unsafe { .. }
    ));
    let e = book.evidence(&model(), &bx(1.0, 2.0, 1.0, 2.0, 5.0, 6.0), ts(100_000));
    assert_eq!(e.missing, [sp("L2-plant-room")]);
}

#[test]
fn sr_gas_008_level_report_marks_every_leaf() {
    let mut book = GasBook::new();
    let report = book
        .report(
            &model(),
            &packs(),
            &sp("L2"),
            vec![gid("lel")],
            "Smell of gas by the lifts".into(),
            &tester(),
            ts(0),
        )
        .unwrap()
        .clone();
    assert_eq!(report.id, GasReportId::new("GR-1"));
    assert_eq!(report.space, sp("L2"));
    assert_eq!(report.gases, [gid("lel")]);
    assert_eq!(report.note, "Smell of gas by the lifts");
    assert_eq!(report.reported_by, tester());
    assert_eq!(report.reported_at, ts(0));
    assert_eq!(report.leaves, [sp("L2-office"), sp("L2-plant-room")]);
    assert_eq!(report.raised, tags(&["flammable-atmosphere"]));
    for leaf in ["L2-office", "L2-plant-room"] {
        assert_eq!(
            book.atmosphere(&sp(leaf)),
            &Atmosphere::Unsafe {
                tags: tags(&["flammable-atmosphere"]),
                since: ts(0),
                sources: vec!["GR-1".into()],
                label: "Gas reported in Level 2 (report GR-1)".into(),
            }
        );
    }
    assert_eq!(
        book.atmosphere(&sp("L1-plant-room")),
        &Atmosphere::NeverTested
    );
    // One passing leaf clears only itself.
    record(&mut book, "L2-plant-room", clean(), ts(5));
    assert!(matches!(
        book.atmosphere(&sp("L2-plant-room")),
        Atmosphere::Clear { .. }
    ));
    assert_eq!(
        unsafe_tags(&book, "L2-office"),
        tags(&["flammable-atmosphere"])
    );
    // A reported gas raises the tags of both its limits.
    let o2 = book
        .report(
            &model(),
            &packs(),
            &sp("L2-office"),
            vec![gid("o2")],
            String::new(),
            &tester(),
            ts(6),
        )
        .unwrap();
    assert_eq!(o2.id, GasReportId::new("GR-2"));
    assert_eq!(o2.leaves, [sp("L2-office")]);
    assert_eq!(o2.raised, tags(&["oxygen-deficiency", "oxygen-enrichment"]));
    assert_eq!(
        unsafe_tags(&book, "L2-office"),
        tags(&[
            "flammable-atmosphere",
            "oxygen-deficiency",
            "oxygen-enrichment"
        ])
    );
    assert_eq!(book.reports().len(), 2);
}

/// Under a pack without `mark_floor` (0.4.0); with it, see `floor.rs`.
#[test]
fn test_on_level_refused_without_mark_floor() {
    let mut book = GasBook::new();
    for space in ["L2", "building", "nope"] {
        let r = book.record_test(
            &model(),
            &packs_from(&[FACILITY_0_4]),
            &sp(space),
            clean(),
            "meter".into(),
            &tester(),
            ts(0),
        );
        assert_eq!(r, Err(GasError::UnknownSpace(sp(space))));
    }
    let r = book.report(
        &model(),
        &packs(),
        &sp("nope"),
        vec![gid("lel")],
        String::new(),
        &tester(),
        ts(0),
    );
    assert_eq!(r, Err(GasError::UnknownSpace(sp("nope"))));
    assert!(book.tests().is_empty());
    assert!(book.reports().is_empty());
}

#[test]
fn unknown_gas_refused() {
    let mut book = GasBook::new();
    let r = book.record_test(
        &model(),
        &packs(),
        &sp("L2-office"),
        clean_with(&[("ch4", "1")]),
        "meter".into(),
        &tester(),
        ts(0),
    );
    assert_eq!(r, Err(GasError::UnknownGas(gid("ch4"))));
    let r = book.report(
        &model(),
        &packs(),
        &sp("L2"),
        vec![gid("lel"), gid("ch4")],
        String::new(),
        &tester(),
        ts(0),
    );
    assert_eq!(r, Err(GasError::UnknownGas(gid("ch4"))));
    let r = book.report(
        &model(),
        &packs(),
        &sp("L2"),
        vec![],
        String::new(),
        &tester(),
        ts(0),
    );
    assert_eq!(r, Err(GasError::NoGasNamed));
    assert!(book.tests().is_empty());
    assert!(book.reports().is_empty());
    assert_eq!(book.atmosphere(&sp("L2-office")), &Atmosphere::NeverTested);
}

#[test]
fn pack_without_gases_refuses_tests() {
    let mut book = GasBook::new();
    let other = packs_from(&[OTHER]);
    let r = book.record_test(
        &model(),
        &other,
        &sp("L2-office"),
        clean(),
        "meter".into(),
        &tester(),
        ts(0),
    );
    assert_eq!(r, Err(GasError::NoGases));
    let r = book.report(
        &model(),
        &other,
        &sp("L2"),
        vec![gid("lel")],
        String::new(),
        &tester(),
        ts(0),
    );
    assert_eq!(r, Err(GasError::NoGases));
    assert!(book.tests().is_empty());
    assert!(book.reports().is_empty());
}

#[test]
fn activities_one_per_unsafe_space() {
    let m = model();
    let mut book = GasBook::new();
    record(
        &mut book,
        "L2-plant-room",
        clean_with(&[("lel", "14")]),
        ts(0),
    );
    book.report(
        &m,
        &packs(),
        &sp("L1"),
        vec![gid("h2s")],
        String::new(),
        &tester(),
        ts(1),
    )
    .unwrap();
    record(&mut book, "L2-office", clean(), ts(2));
    let acts = book.activities(&m);
    let ids: Vec<_> = acts.iter().map(|a| a.id.clone()).collect();
    // The level report marks the level itself too (`mark_floor`).
    assert_eq!(
        ids,
        [
            ActivityId::new("atmosphere:L1"),
            ActivityId::new("atmosphere:L1-plant-room"),
            ActivityId::new("atmosphere:L2-plant-room")
        ]
    );
    assert_eq!(&acts[0].volume, m.space_shape(&sp("L1")).unwrap());
    assert_eq!(acts[0].label, "Gas reported in Level 1 (report GR-1)");
    let l1 = &acts[1];
    assert_eq!(l1.label, "Gas reported in Level 1 (report GR-1)");
    assert_eq!(l1.creates, tags(&["toxic-atmosphere"]));
    assert_eq!(&l1.volume, m.space_shape(&sp("L1-plant-room")).unwrap());
    assert_eq!(l1.window, TimeWindow::new(ts(1), None).unwrap());
    let l2 = &acts[2];
    assert_eq!(
        l2.label,
        "Flammable gas 14 % LEL in Level 2 plant room (test GT-1)"
    );
    assert_eq!(l2.creates, tags(&["flammable-atmosphere"]));
    assert_eq!(&l2.volume, m.space_shape(&sp("L2-plant-room")).unwrap());
    assert_eq!(l2.window, TimeWindow::new(ts(0), None).unwrap());
    for a in &acts {
        assert_eq!(a.work_type, None);
        assert!(a.sensitive_to.is_empty());
        assert_eq!(a.source, ModuleId::new("gas-tests"));
        assert!(!a.gated);
        assert!(a.live_systems.is_empty());
    }
    // With several sources the newest one's text is used; the worst gas is
    // the first failed in pack order.
    record(
        &mut book,
        "L2-plant-room",
        clean_with(&[("lel", "30"), ("o2", "25")]),
        ts(3),
    );
    let acts = book.activities(&m);
    assert_eq!(
        acts[2].label,
        "Oxygen 25 % vol in Level 2 plant room (test GT-3)"
    );
    assert_eq!(acts[2].window.start, ts(0));
}

#[test]
fn book_rebuilt_from_parts_equals_the_original() {
    let m = model();
    let mut book = GasBook::new();
    record(
        &mut book,
        "L2-plant-room",
        clean_with(&[("lel", "14")]),
        ts(0),
    );
    book.report(
        &m,
        &packs(),
        &sp("L2"),
        vec![gid("h2s")],
        "Smell by the lifts".into(),
        &tester(),
        ts(1),
    )
    .unwrap();
    record(&mut book, "L1-plant-room", clean(), ts(2));
    record(&mut book, "L2-office", clean(), ts(3));
    let rebuilt = GasBook::from_parts(
        book.tests().to_vec(),
        book.reports().to_vec(),
        book.atmospheres().clone(),
    );
    assert_eq!(rebuilt, book);
    assert_eq!(rebuilt.activities(&m), book.activities(&m));
    assert_eq!(
        rebuilt.activities(&m)[0].label,
        "Gas reported in Level 2 (report GR-1)"
    );
    // The parts are taken as given, never re-derived: the office's pass
    // came after the report, so it is Clear.
    assert!(matches!(
        rebuilt.atmosphere(&sp("L2-office")),
        Atmosphere::Clear { .. }
    ));
    // Three leaves and the level's own marking.
    assert_eq!(rebuilt.atmospheres().len(), 4);
    assert!(matches!(
        rebuilt.atmosphere(&sp("L2")),
        Atmosphere::Unsafe { .. }
    ));
}
