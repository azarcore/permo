#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod common;

use common::*;
use permo_core::{GasTestId, OUTSIDE_ROOMS};
use permo_mod_gas_tests::{Evidence, GasBook, leaves_overlapping};
use permo_mod_zones::SiteModel;
use permo_spatial::Shape;

/// Inside the L2 plant room only.
fn in_plant_room() -> permo_spatial::Shape {
    bx(2.0, 4.0, 2.0, 4.0, 5.0, 7.0)
}

/// Across the L2 plant room (x 0..10) and the L2 office (x 20..40), and
/// the unmapped level space between them (x 10..20).
fn spanning() -> permo_spatial::Shape {
    bx(5.0, 25.0, 2.0, 4.0, 5.0, 7.0)
}

/// Across the L1 and L2 plant rooms (stacked, x 0..10, y 0..10), and in
/// no other space.
fn both_plant_rooms() -> permo_spatial::Shape {
    bx(2.0, 4.0, 2.0, 4.0, 2.0, 6.0)
}

fn outside() -> permo_core::SpaceId {
    sp(OUTSIDE_ROOMS)
}

/// Every leaf of the demo building, passed at minute 0.
fn all_passed() -> GasBook {
    let mut book = GasBook::new();
    for leaf in [
        "L1-plant-room",
        "L2-plant-room",
        "L2-office",
        "L3-roof-access",
    ] {
        record(&mut book, leaf, clean(), ts(0));
    }
    book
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
    assert_eq!(e.missing, [sp("L2-office"), outside()]);
    assert!(!e.satisfied());
}

#[test]
fn partly_outside_rooms_is_missing() {
    let m = model();
    let book = all_passed();
    // Both rooms passed, but x 10..20 is in no room: never covered.
    let e = book.evidence(&m, &spanning(), ts(1));
    assert_eq!(
        e.covered,
        [
            (sp("L2-office"), GasTestId::new("GT-3"), ts(120)),
            (sp("L2-plant-room"), GasTestId::new("GT-2"), ts(120)),
        ]
    );
    assert_eq!(e.missing, [outside()]);
    assert!(!e.satisfied());
    // Poking 1 cm out of the plant room's side wall.
    let poking = bx(9.0, 10.01, 2.0, 4.0, 5.0, 7.0);
    assert_eq!(book.evidence(&m, &poking, ts(1)).missing, [outside()]);
    // Inside rooms, even across two of them, is covered.
    assert!(book.evidence(&m, &in_plant_room(), ts(1)).satisfied());
    assert!(book.evidence(&m, &both_plant_rooms(), ts(1)).satisfied());
    // Exactly a room, box or cylinder, is inside it.
    for leaf in ["L2-office", "L3-roof-access"] {
        let room = m.space_shape(&sp(leaf)).unwrap().clone();
        assert!(book.evidence(&m, &room, ts(1)).satisfied(), "{leaf}");
    }
    // In the roof-access cylinder (centre 50, 25, radius 3): a box whose
    // corners are inside is covered; one whose corners stick out is not.
    let inside = bx(49.0, 51.0, 24.0, 26.0, 9.0, 10.0);
    assert!(book.evidence(&m, &inside, ts(1)).satisfied());
    let corners_out = bx(47.5, 52.5, 22.5, 27.5, 9.0, 10.0);
    assert_eq!(book.evidence(&m, &corners_out, ts(1)).missing, [outside()]);
    // A cylinder inside the roof access, and one wider than it.
    let cylinder = |radius: f64| Shape::Cylinder {
        center: [50.5, 25.0],
        radius,
        z_min: 9.0,
        z_max: 10.0,
    };
    assert!(book.evidence(&m, &cylinder(2.0), ts(1)).satisfied());
    assert!(!book.evidence(&m, &cylinder(2.8), ts(1)).satisfied());
}

#[test]
fn adjacent_rooms_cover_work_across_their_shared_wall() {
    let m = SiteModel::from_toml_str(
        "adjacent",
        r#"
[site]
id = "adjacent"
name = "Adjacent rooms"

[[space]]
id = "floor"
name = "Floor"
level = true
shape = { type = "box", min = { x = 0, y = 0, z = 0 }, max = { x = 30, y = 10, z = 4 } }

[[space]]
id = "a"
name = "Room A"
parent = "floor"
shape = { type = "box", min = { x = 0, y = 0, z = 0 }, max = { x = 10, y = 10, z = 4 } }

[[space]]
id = "b"
name = "Room B"
parent = "floor"
shape = { type = "box", min = { x = 10, y = 0, z = 0 }, max = { x = 20, y = 5, z = 4 } }

[[space]]
id = "c"
name = "Room C"
parent = "floor"
shape = { type = "box", min = { x = 10, y = 5, z = 0 }, max = { x = 20, y = 10, z = 4 } }
"#,
    )
    .unwrap();
    let mut book = GasBook::new();
    for leaf in ["a", "b", "c"] {
        record_in(&m, &mut book, leaf, clean(), ts(0));
    }
    // Across A and the B/C pair: every part is in some room.
    let across = bx(5.0, 15.0, 2.0, 8.0, 1.0, 3.0);
    let e = book.evidence(&m, &across, ts(1));
    assert!(e.satisfied(), "{e:?}");
    assert_eq!(e.covered.len(), 3);
    // On past room B into the unmapped x 20..30.
    let beyond = bx(15.0, 25.0, 1.0, 4.0, 1.0, 3.0);
    assert_eq!(book.evidence(&m, &beyond, ts(1)).missing, [outside()]);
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
    assert_eq!(e.missing, [sp(OUTSIDE_ROOMS)]);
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
    record(&mut book, "L1-plant-room", clean(), ts(30));
    record(&mut book, "L2-plant-room", clean(), ts(0));
    let e = book.evidence(&model(), &both_plant_rooms(), ts(40));
    assert!(e.satisfied());
    assert_eq!(e.valid_until(), Some(ts(120)));
    assert_eq!(e.covered.len(), 2);
}
