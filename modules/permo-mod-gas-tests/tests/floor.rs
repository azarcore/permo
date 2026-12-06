#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Floor-wide gas reports (competency design §5.4): with `mark_floor`, a
//! report on a level or the site marks that space's own shape too, cleared
//! only by a complete pass of that same space, which is never evidence.
mod common;

use std::collections::BTreeSet;

use common::*;
use permo_core::{ActivityId, GasTestId, HazardTag, OUTSIDE_ROOMS};
use permo_mod_gas_tests::{Atmosphere, GasBook, GasError, Outcome, leaf_spaces};
use permo_mod_zones::SiteModel;
use permo_pack::PackSet;

fn tags(t: &[&str]) -> BTreeSet<HazardTag> {
    t.iter().map(|t| HazardTag::new(*t)).collect()
}

fn report_on(model: &SiteModel, packs: &PackSet, book: &mut GasBook, space: &str, gas: &str) {
    book.report(
        model,
        packs,
        &sp(space),
        vec![gid(gas)],
        "Smell of eggs by the lifts".into(),
        &tester(),
        ts(0),
    )
    .unwrap();
}

fn test_on(
    model: &SiteModel,
    packs: &PackSet,
    book: &mut GasBook,
    space: &str,
    r: std::collections::BTreeMap<permo_core::GasId, permo_core::Reading>,
    now: permo_core::Timestamp,
) -> Result<permo_mod_gas_tests::GasTest, GasError> {
    book.record_test(
        model,
        packs,
        &sp(space),
        r,
        "Quad meter 7".into(),
        &tester(),
        now,
    )
    .cloned()
}

/// The L2 corridor: on level 2 (z 4..8), outside both of its rooms (plant
/// room x 0..10, office x 20..40).
fn corridor() -> permo_spatial::Shape {
    bx(52.0, 54.0, 20.0, 22.0, 5.0, 7.0)
}

fn is_unsafe(book: &GasBook, space: &str) -> bool {
    matches!(book.atmosphere(&sp(space)), Atmosphere::Unsafe { .. })
}

/// The activity of `space`'s atmosphere, if any.
fn activity(book: &GasBook, space: &str) -> Option<permo_engine::Activity> {
    let id = ActivityId::new(format!("atmosphere:{space}"));
    book.activities(&model()).into_iter().find(|a| a.id == id)
}

#[test]
fn sr_gas_013_floor_report_marks_unmodelled_floor() {
    let m = model();
    let mut book = GasBook::new();
    report_on(&m, &packs(), &mut book, "L2", "h2s");
    // Both rooms, and the level itself.
    for space in ["L2", "L2-office", "L2-plant-room"] {
        assert!(is_unsafe(&book, space), "{space}");
    }
    assert_eq!(
        book.atmosphere(&sp("L2")),
        &Atmosphere::Unsafe {
            tags: tags(&["toxic-atmosphere"]),
            since: ts(0),
            sources: vec!["GR-1".into()],
            label: "Gas reported in Level 2 (report GR-1)".into(),
        }
    );
    // The report still lists the leaves only.
    assert_eq!(
        book.reports()[0].leaves,
        [sp("L2-office"), sp("L2-plant-room")]
    );
    // The level's activity is over its own shape, so it covers the
    // corridor, which no room does.
    let level = activity(&book, "L2").unwrap();
    assert_eq!(&level.volume, m.space_shape(&sp("L2")).unwrap());
    assert_eq!(level.creates, tags(&["toxic-atmosphere"]));
    assert_eq!(level.label, "Gas reported in Level 2 (report GR-1)");
    let corridor = corridor();
    let level_box = level.volume.aabb();
    let c = corridor.aabb();
    assert!(level_box.min.x <= c.min.x && c.max.x <= level_box.max.x);
    assert!(level_box.min.z <= c.min.z && c.max.z <= level_box.max.z);
    for room in ["L2-office", "L2-plant-room"] {
        let shape = m.space_shape(&sp(room)).unwrap().aabb();
        assert!(shape.max.x < c.min.x || shape.max.y < c.min.y, "{room}");
    }
    // A report on the site marks the site itself too.
    report_on(&m, &packs(), &mut book, "building", "co");
    assert!(is_unsafe(&book, "building"));
    assert!(is_unsafe(&book, "L1-plant-room"));
    // Levels between the site and the rooms are not marked by it.
    assert!(!is_unsafe(&book, "L1"));
    assert!(!is_unsafe(&book, "L3"));
}

#[test]
fn floor_pass_clears_only_the_floor_marking() {
    let m = model();
    let mut book = GasBook::new();
    report_on(&m, &packs(), &mut book, "L2", "h2s");

    // An Incomplete test of the level changes nothing.
    let partial = test_on(
        &m,
        &packs(),
        &mut book,
        "L2",
        readings(&[("o2", "20.9"), ("lel", "0"), ("h2s", "0")]),
        ts(1),
    )
    .unwrap();
    assert_eq!(
        partial.outcome,
        Outcome::Incomplete {
            missing: vec![gid("co")]
        }
    );
    assert!(is_unsafe(&book, "L2"));

    // A room's pass clears the room only, never the level.
    record(&mut book, "L2-office", clean(), ts(2));
    assert!(matches!(
        book.atmosphere(&sp("L2-office")),
        Atmosphere::Clear { .. }
    ));
    assert!(is_unsafe(&book, "L2"));

    // A complete pass of the level clears the level only.
    let pass = test_on(&m, &packs(), &mut book, "L2", clean(), ts(3)).unwrap();
    assert_eq!(pass.id, GasTestId::new("GT-3"));
    assert_eq!(pass.space, sp("L2"));
    assert_eq!(pass.outcome, Outcome::Pass);
    assert_eq!(
        book.atmosphere(&sp("L2")),
        &Atmosphere::Clear {
            test: GasTestId::new("GT-3"),
            until: ts(123),
        }
    );
    assert!(is_unsafe(&book, "L2-plant-room"));
    assert!(activity(&book, "L2").is_none());
    assert!(activity(&book, "L2-plant-room").is_some());

    // A failing test of the level marks the level, as a room's would.
    let fail = test_on(
        &m,
        &packs(),
        &mut book,
        "L2",
        clean_with(&[("lel", "14")]),
        ts(4),
    )
    .unwrap();
    assert_eq!(
        fail.outcome,
        Outcome::Fail {
            failed: vec![gid("lel")]
        }
    );
    assert_eq!(
        book.atmosphere(&sp("L2")),
        &Atmosphere::Unsafe {
            tags: tags(&["flammable-atmosphere"]),
            since: ts(4),
            sources: vec!["GT-4".into()],
            label: "Flammable gas 14 % LEL in Level 2 (test GT-4)".into(),
        }
    );
    assert!(matches!(
        book.atmosphere(&sp("L2-office")),
        Atmosphere::Clear { .. }
    ));
}

#[test]
fn floor_pass_is_not_evidence() {
    let m = model();
    let mut book = GasBook::new();
    test_on(&m, &packs(), &mut book, "L2", clean(), ts(0)).unwrap();
    test_on(&m, &packs(), &mut book, "building", clean(), ts(0)).unwrap();
    // Work in a room of the level still needs that room's own pass.
    let in_plant_room = bx(2.0, 4.0, 2.0, 4.0, 5.0, 7.0);
    let e = book.evidence(&m, &in_plant_room, ts(1));
    assert!(!e.satisfied());
    assert!(e.covered.is_empty());
    assert_eq!(e.missing, [sp("L2-plant-room")]);
    // Work on the open floor is outside every room: never evidence.
    let e = book.evidence(&m, &corridor(), ts(1));
    assert!(!e.satisfied());
    assert_eq!(e.missing, [sp(OUTSIDE_ROOMS)]);
    // Once the room passes, the room's pass is the evidence.
    record(&mut book, "L2-plant-room", clean(), ts(2));
    let e = book.evidence(&m, &in_plant_room, ts(3));
    assert!(e.satisfied());
    assert_eq!(
        e.covered,
        [(sp("L2-plant-room"), GasTestId::new("GT-3"), ts(122))]
    );
}

/// The floor marking counts as unsafe air over work on that floor (it
/// voids a legacy signed gas-test control as a room's would).
#[test]
fn floor_marking_is_unsafe_air_over_its_floor() {
    let m = model();
    let mut book = GasBook::new();
    report_on(&m, &packs(), &mut book, "L2", "h2s");
    for room in ["L2-office", "L2-plant-room"] {
        record(&mut book, room, clean(), ts(1));
    }
    assert!(book.unsafe_over(&m, &corridor()));
    assert!(book.unsafe_over(&m, &bx(2.0, 4.0, 2.0, 4.0, 5.0, 7.0)));
    // Level 1 below only touches L2's floor: not over it.
    assert!(!book.unsafe_over(&m, &bx(2.0, 4.0, 2.0, 4.0, 1.0, 4.0)));
    test_on(&m, &packs(), &mut book, "L2", clean(), ts(2)).unwrap();
    assert!(!book.unsafe_over(&m, &corridor()));
}

#[test]
fn level_without_rooms_cleared_by_its_own_test() {
    let m = SiteModel::from_toml_str(
        "roomless",
        r#"
[site]
id = "roomless"
name = "Roomless level"

[[space]]
id = "building"
name = "Building"
shape = { type = "box", min = { x = 0, y = 0, z = 0 }, max = { x = 30, y = 10, z = 8 } }

[[space]]
id = "L1"
name = "Level 1"
parent = "building"
level = true
shape = { type = "box", min = { x = 0, y = 0, z = 0 }, max = { x = 30, y = 10, z = 4 } }

[[space]]
id = "L2"
name = "Level 2"
parent = "building"
level = true
shape = { type = "box", min = { x = 0, y = 0, z = 4 }, max = { x = 30, y = 10, z = 8 } }

[[space]]
id = "L2-store"
name = "Level 2 store"
parent = "L2"
shape = { type = "box", min = { x = 0, y = 0, z = 4 }, max = { x = 10, y = 10, z = 8 } }
"#,
    )
    .unwrap();
    assert!(leaf_spaces(&m).contains(&sp("L1")));
    for pack in [FACILITY, FACILITY_0_4] {
        let packs = packs_from(&[pack]);
        let mut book = GasBook::new();
        report_on(&m, &packs, &mut book, "L1", "h2s");
        // The roomless level is its own (only) leaf, marked once.
        assert_eq!(book.reports()[0].leaves, [sp("L1")]);
        assert_eq!(book.atmospheres().len(), 1, "{pack}");
        assert!(is_unsafe(&book, "L1"));
        test_on(&m, &packs, &mut book, "L1", clean(), ts(1)).unwrap();
        assert!(matches!(
            book.atmosphere(&sp("L1")),
            Atmosphere::Clear { .. }
        ));
        assert!(book.activities(&m).is_empty());
        // Being a leaf, its pass is evidence for work on it.
        let e = book.evidence(&m, &bx(1.0, 2.0, 1.0, 2.0, 1.0, 2.0), ts(2));
        assert!(e.satisfied(), "{pack}: {e:?}");
    }
}

#[test]
fn mark_floor_off_behaves_as_before() {
    let m = model();
    let old = packs_from(&[FACILITY_0_4]);
    let mut book = GasBook::new();
    report_on(&m, &old, &mut book, "L2", "h2s");
    report_on(&m, &old, &mut book, "building", "co");
    // Only leaves are marked; no level or site activity.
    let marked: Vec<_> = book.atmospheres().keys().cloned().collect();
    assert_eq!(
        marked,
        [
            sp("L1-plant-room"),
            sp("L2-office"),
            sp("L2-plant-room"),
            sp("L3-roof-access")
        ]
    );
    assert!(activity(&book, "L2").is_none());
    assert!(activity(&book, "building").is_none());
    // A test on a level or the site is refused, and nothing changes.
    let before = book.clone();
    for space in ["L2", "building"] {
        assert_eq!(
            test_on(&m, &old, &mut book, space, clean(), ts(1)),
            Err(GasError::UnknownSpace(sp(space)))
        );
    }
    assert_eq!(book, before);
    // With mark_floor, an unknown space is still refused.
    assert_eq!(
        test_on(&m, &packs(), &mut book, "nope", clean(), ts(1)),
        Err(GasError::UnknownSpace(sp("nope")))
    );
}

/// Ruling C8: a level marked under a `mark_floor` pack stays testable after
/// a downgrade to a pack without it, so the marking can still be cleared;
/// an unmarked level stays refused.
#[test]
fn marked_floor_testable_after_pack_downgrade() {
    let m = model();
    let old = packs_from(&[FACILITY_0_4]);
    let mut book = GasBook::new();
    report_on(&m, &packs(), &mut book, "L2", "h2s");
    assert!(is_unsafe(&book, "L2"));
    // L3 carries no marking: still refused under the old pack.
    assert_eq!(
        test_on(&m, &old, &mut book, "L3", clean(), ts(1)),
        Err(GasError::UnknownSpace(sp("L3")))
    );
    let pass = test_on(&m, &old, &mut book, "L2", clean(), ts(1)).unwrap();
    assert_eq!(pass.outcome, Outcome::Pass);
    assert!(matches!(
        book.atmosphere(&sp("L2")),
        Atmosphere::Clear { .. }
    ));
    assert!(activity(&book, "L2").is_none());
    // The rooms keep their own markings.
    assert!(is_unsafe(&book, "L2-office"));
}
