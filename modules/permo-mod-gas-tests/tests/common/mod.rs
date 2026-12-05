#![allow(dead_code)]
use std::collections::BTreeMap;
use std::path::Path;

use permo_core::{ActorId, GasId, Reading, SpaceId, Timestamp};
use permo_mod_gas_tests::{GasBook, GasTest};
use permo_mod_zones::{SiteModel, load_site_model};
use permo_pack::{PackSet, load_pack, load_vocabulary};
use permo_spatial::{Aabb, Shape, Vec3};

const VOCAB: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packs/_vocabulary/hazards.toml"
);
pub const FACILITY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packs/facility-maintenance"
);
/// The facility-maintenance 0.4.0 pack, vendored for golden replays: gases
/// without `mark_floor`, so a report marks leaves only.
pub const FACILITY_0_4: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/permo-events/tests/golden/facility-maintenance-v4"
);
/// A pack that defines no gases.
pub const OTHER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../permo-mod-conflicts/tests/fixtures/other"
);
const SITE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scenarios/sites/demo-building.toml"
);

pub fn packs_from(dirs: &[&str]) -> PackSet {
    let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
    let packs = dirs
        .iter()
        .map(|d| load_pack(Path::new(d)).unwrap())
        .collect();
    PackSet::new(packs, &vocab, vec![]).unwrap()
}

pub fn packs() -> PackSet {
    packs_from(&[FACILITY])
}

/// The demo building: leaves L1-plant-room, L2-plant-room, L2-office and
/// L3-roof-access; L2 plant room is x 0..10, y 0..10, z 4..8 and the L2
/// office x 20..40, y 0..15, z 4..8.
pub fn model() -> SiteModel {
    load_site_model(Path::new(SITE)).unwrap()
}

/// Minutes after a fixed instant.
pub fn ts(m: i64) -> Timestamp {
    chrono::DateTime::from_timestamp(1_800_000_000 + m * 60, 0).unwrap()
}

pub fn sp(id: &str) -> SpaceId {
    SpaceId::new(id)
}

pub fn gid(id: &str) -> GasId {
    GasId::new(id)
}

pub fn tester() -> ActorId {
    ActorId::new("tess")
}

pub fn reading(s: &str) -> Reading {
    s.parse().unwrap()
}

pub fn readings(values: &[(&str, &str)]) -> BTreeMap<GasId, Reading> {
    values.iter().map(|(g, v)| (gid(g), reading(v))).collect()
}

/// A clean four-gas reading.
pub fn clean() -> BTreeMap<GasId, Reading> {
    readings(&[("o2", "20.9"), ("lel", "0"), ("h2s", "0"), ("co", "0")])
}

/// `clean()` with some gases replaced.
pub fn clean_with(values: &[(&str, &str)]) -> BTreeMap<GasId, Reading> {
    let mut r = clean();
    r.extend(readings(values));
    r
}

pub fn record(
    book: &mut GasBook,
    space: &str,
    r: BTreeMap<GasId, Reading>,
    now: Timestamp,
) -> GasTest {
    record_in(&model(), book, space, r, now)
}

/// [`record`] in the site `model`.
pub fn record_in(
    model: &SiteModel,
    book: &mut GasBook,
    space: &str,
    r: BTreeMap<GasId, Reading>,
    now: Timestamp,
) -> GasTest {
    book.record_test(
        model,
        &packs(),
        &sp(space),
        r,
        "Quad meter 7".into(),
        &tester(),
        now,
    )
    .unwrap()
    .clone()
}

pub fn bx(x0: f64, x1: f64, y0: f64, y1: f64, z0: f64, z1: f64) -> Shape {
    Shape::Box(Aabb {
        min: Vec3 {
            x: x0,
            y: y0,
            z: z0,
        },
        max: Vec3 {
            x: x1,
            y: y1,
            z: z1,
        },
    })
}
