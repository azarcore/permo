#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod common;

use common::*;
use permo_core::GasTestId;
use permo_mod_gas_tests::{Evidence, GasBook, leaves_overlapping};

/// Inside the L2 plant room only.
fn in_plant_room() -> permo_spatial::Shape {
    bx(2.0, 4.0, 2.0, 4.0, 5.0, 7.0)
}

/// Across the L2 plant room (x 0..10) and the L2 office (x 20..40).
fn spanning() -> permo_spatial::Shape {
    bx(5.0, 25.0, 2.0, 4.0, 5.0, 7.0)
}

#[test]
fn covered_by_pass_in_its_space() {
    let mut book = GasBook::new();
    record(&mut book, "L2-plant-room", clean(), ts(0));
    let e = book.evidence(&model(), &in_plant_room(), ts(30));
    assert_eq!(
        e,
        Evidence {
            covered: vec![(sp("L2-plant-room"), GasTestId::new("GT-1"), ts(120))],
            missing: vec![],
        }
    );
    assert!(e.satisfied());
    assert_eq!(e.valid_until(), Some(ts(120)));
}

#[test]
fn permit_spanning_untested_leaf_refused() {
    let mut book = GasBook::new();
    record(&mut book, "L2-plant-room", clean(), ts(0));
    let e = book.evidence(&model(), &spanning(), ts(30));
    assert_eq!(
        e.covered,
        [(sp("L2-plant-room"), GasTestId::new("GT-1"), ts(120))]
    );
    assert_eq!(e.missing, [sp("L2-office")]);
    assert!(!e.satisfied());
}

#[test]
fn pass_expiring_now_is_not_evidence() {
    let mut book = GasBook::new();
    record(&mut book, "L2-plant-room", clean(), ts(0));
    let before = book.evidence(&model(), &in_plant_room(), ts(119));
    assert!(before.satisfied());
    let at = book.evidence(&model(), &in_plant_room(), ts(120));
    assert!(at.covered.is_empty());
    assert_eq!(at.missing, [sp("L2-plant-room")]);
    assert!(!at.satisfied());
    assert_eq!(at.valid_until(), None);
}

#[test]
fn unsafe_leaf_is_missing_even_with_older_pass() {
    let mut book = GasBook::new();
    record(&mut book, "L2-plant-room", clean(), ts(0));
    record(
        &mut book,
        "L2-plant-room",
        clean_with(&[("lel", "14")]),
        ts(10),
    );
    let e = book.evidence(&model(), &in_plant_room(), ts(20));
    assert!(e.covered.is_empty());
    assert_eq!(e.missing, [sp("L2-plant-room")]);
    assert!(!e.satisfied());
}

#[test]
fn volume_outside_any_space_never_covered() {
    let m = model();
    let mut book = GasBook::new();
    for leaf in [
        "L1-plant-room",
        "L2-plant-room",
        "L2-office",
        "L3-roof-access",
    ] {
        record(&mut book, leaf, clean(), ts(0));
    }
    // Outside the building.
    let outside = bx(100.0, 110.0, 0.0, 5.0, 0.0, 3.0);
    assert!(leaves_overlapping(&m, &outside).is_empty());
    let e = book.evidence(&m, &outside, ts(1));
    assert!(e.covered.is_empty());
    assert!(e.missing.is_empty());
    assert!(!e.satisfied());
    assert_eq!(e.valid_until(), None);
    // On L3 above the L2 plant room, touching its ceiling only: inside a
    // level but in no leaf space.
    let touching = bx(0.0, 10.0, 0.0, 10.0, 8.0, 9.0);
    assert!(leaves_overlapping(&m, &touching).is_empty());
    assert!(!book.evidence(&m, &touching, ts(1)).satisfied());
}

#[test]
fn leaves_overlapping_needs_positive_volume() {
    let m = model();
    assert_eq!(
        leaves_overlapping(&m, &in_plant_room()),
        [sp("L2-plant-room")]
    );
    assert_eq!(
        leaves_overlapping(&m, &spanning()),
        [sp("L2-office"), sp("L2-plant-room")]
    );
    // Exactly the L2 plant room: its floor touches the L1 plant room's
    // ceiling, which is not an overlap.
    let room = m.space_shape(&sp("L2-plant-room")).unwrap().clone();
    assert_eq!(leaves_overlapping(&m, &room), [sp("L2-plant-room")]);
    // Into the roof-access cylinder (centre 50, 25, radius 3, z 8..12).
    let roof = bx(49.0, 51.0, 24.0, 26.0, 9.0, 10.0);
    assert_eq!(leaves_overlapping(&m, &roof), [sp("L3-roof-access")]);
}

#[test]
fn valid_until_is_earliest() {
    let mut book = GasBook::new();
    record(&mut book, "L2-office", clean(), ts(30));
    record(&mut book, "L2-plant-room", clean(), ts(0));
    let e = book.evidence(&model(), &spanning(), ts(40));
    assert!(e.satisfied());
    assert_eq!(e.valid_until(), Some(ts(120)));
    assert_eq!(e.covered.len(), 2);
}
