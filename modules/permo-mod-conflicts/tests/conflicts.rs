#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use permo_core::{
    ActivityId, Control, ControlKindId, Decision, HazardTag, ModuleId, ReasonCode, SiteId, SpaceId,
    TimeWindow, Timestamp, Verdict, WorkTypeId,
};
use permo_engine::{
    Activity, CheckRequest, Constraint, Engine, EvalContext, IndexedActivity, Site,
};
use permo_mod_conflicts::{ConflictsModule, HazardConstraint, MatrixConstraint};
use permo_module::{Module, ModuleRegistry};
use permo_pack::{PackSet, load_pack, load_vocabulary};
use permo_spatial::{Aabb, Level, LevelTable, Shape, Vec3};

const VOCAB: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packs/_vocabulary/hazards.toml"
);
const FACILITY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packs/facility-maintenance"
);
const OTHER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/other");

const HOT: &str = "facility-maintenance/hot-work";
const GAS: &str = "facility-maintenance/gas-line-work";
const GENERAL: &str = "facility-maintenance/general-maintenance";
const TORCH: &str = "other/torch";

fn packs_from(dirs: &[&str]) -> PackSet {
    let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
    let packs = dirs
        .iter()
        .map(|d| load_pack(Path::new(d)).unwrap())
        .collect();
    PackSet::new(packs, &vocab, vec![]).unwrap()
}

fn facility() -> PackSet {
    packs_from(&[FACILITY])
}

/// L1 z 0..4, L2 z 4..8.
fn levels() -> LevelTable {
    LevelTable::new(vec![
        Level {
            space: SpaceId::new("L1"),
            z_min: 0.0,
            z_max: 4.0,
        },
        Level {
            space: SpaceId::new("L2"),
            z_min: 4.0,
            z_max: 8.0,
        },
    ])
    .unwrap()
}

fn engine(packs: &PackSet) -> Engine {
    let module: Box<dyn Module> = Box::new(ConflictsModule);
    ModuleRegistry::new(vec![module])
        .unwrap()
        .build_engine(packs)
        .unwrap()
}

fn ts(h: i64) -> Timestamp {
    chrono::DateTime::from_timestamp(1_800_000_000 + h * 3600, 0).unwrap()
}

fn window() -> TimeWindow {
    TimeWindow::new(ts(0), Some(ts(4))).unwrap()
}

fn bx(x0: f64, x1: f64, z0: f64, z1: f64) -> Shape {
    Shape::Box(Aabb {
        min: Vec3 {
            x: x0,
            y: 0.0,
            z: z0,
        },
        max: Vec3 {
            x: x1,
            y: 2.0,
            z: z1,
        },
    })
}

const L1: (f64, f64) = (0.0, 4.0);
const L2: (f64, f64) = (4.0, 8.0);

/// Existing work, built from the pack's work type definition.
fn work(packs: &PackSet, id: &str, work_type: &str, volume: Shape) -> Activity {
    let wt = packs.work_type(&WorkTypeId::new(work_type)).unwrap();
    Activity {
        id: ActivityId::new(id),
        label: id.to_string(),
        work_type: Some(wt.id.clone()),
        volume,
        window: window(),
        creates: wt.creates.clone(),
        sensitive_to: wt.sensitive_to.clone(),
        source: ModuleId::new("test"),
        gated: false,
        live_systems: Vec::new(),
    }
}

fn request(work_type: &str, volume: Shape) -> CheckRequest {
    CheckRequest {
        work_type: WorkTypeId::new(work_type),
        volume,
        window: window(),
        exclude: None,
        live_systems: Vec::new(),
    }
}

fn check(packs: PackSet, existing: Vec<Activity>, req: &CheckRequest) -> Decision {
    let engine = engine(&packs);
    let mut site = Site::new(SiteId::new("s1"), packs, levels());
    for a in existing {
        site.add_activity(a).unwrap();
    }
    engine.check(&site, req, ts(1))
}

fn codes(d: &Decision) -> Vec<ReasonCode> {
    d.reasons.iter().map(|r| r.code.clone()).collect()
}

fn hazard(tag: &str) -> ReasonCode {
    ReasonCode::HazardConflict {
        tag: HazardTag::new(tag),
    }
}

#[test]
fn module_manifest_and_constraints() {
    let m = ConflictsModule.manifest();
    assert_eq!(m.id, ModuleId::new("conflicts"));
    assert_eq!(m.version, semver::Version::new(0, 1, 0));
    assert!(m.depends_on.is_empty());
    let ids: Vec<String> = ConflictsModule
        .constraints(&facility())
        .iter()
        .map(|c| c.id().to_string())
        .collect();
    assert_eq!(ids, ["conflicts.hazard", "conflicts.matrix"]);
}

#[test]
fn sr_cnf_001_hot_work_near_gas_line_work_is_red() {
    let p = facility();
    let gas = work(&p, "gas", GAS, bx(0.0, 2.0, L2.0, L2.1));
    let d = check(p, vec![gas], &request(HOT, bx(10.0, 12.0, L2.0, L2.1)));
    assert!(d.verdict.is_red(), "{d:?}");
    let c = codes(&d);
    assert!(c.contains(&hazard("flammable-atmosphere")), "{c:?}");
    assert!(c.contains(&ReasonCode::MatrixForbidden), "{c:?}");
    for r in &d.reasons {
        assert_eq!(r.related, vec![ActivityId::new("gas")]);
        match r.code {
            ReasonCode::MatrixForbidden => assert_eq!(r.source, "conflicts.matrix"),
            _ => assert_eq!(r.source, "conflicts.hazard"),
        }
    }
}

#[test]
fn sr_cnf_002_hot_work_beyond_reach_is_green() {
    let p = facility();
    let gas = work(&p, "gas", GAS, bx(0.0, 2.0, L2.0, L2.1));
    let d = check(p, vec![gas], &request(HOT, bx(40.0, 42.0, L2.0, L2.1)));
    assert_eq!(d.verdict, Verdict::Green, "{d:?}");
    assert!(d.reasons.is_empty(), "{d:?}");
}

#[test]
fn sr_cnf_003_sparks_reach_floor_below() {
    let p = facility();
    // Gas-line-work inside L1, not touching the slab at z 4: only a
    // floors_down reach from L2 can get there.
    let gas = work(&p, "gas", GAS, bx(0.0, 2.0, 0.5, 3.0));
    let d = check(p, vec![gas], &request(HOT, bx(0.0, 2.0, L2.0, L2.1)));
    assert!(d.verdict.is_red(), "{d:?}");
    let c = codes(&d);
    assert!(c.contains(&hazard("sparks")), "{c:?}");
    assert!(!c.contains(&hazard("ignition")), "{c:?}");
}

#[test]
fn work_typed_candidate_is_implicitly_sensitive_to_area_closed() {
    let p = facility();
    let vol = bx(0.0, 2.0, L1.0, L1.1);
    // A hand-built work-typed activity whose sensitive_to omits area-closed.
    let mut a = work(&p, "gm", GENERAL, vol.clone());
    a.sensitive_to = BTreeSet::new();
    let candidate = IndexedActivity {
        activity: a,
        effects: vec![],
        reach_bounds: vol.aabb(),
    };
    // A closure-like request work type creating area-closed.
    let closure = permo_pack::WorkTypeDef {
        id: WorkTypeId::new("facility-maintenance/closure"),
        name: "Closure".into(),
        creates: BTreeSet::from([HazardTag::new("area-closed")]),
        sensitive_to: BTreeSet::new(),
    };
    let req = request(closure.id.as_str(), vol.clone());
    let effects = [(HazardTag::new("area-closed"), vol.clone())];
    let ctx = EvalContext {
        request: &req,
        work_type: &closure,
        request_effects: &effects,
        candidates: vec![&candidate],
        packs: &p,
        now: ts(1),
        held_systems: &BTreeMap::new(),
    };
    let out = HazardConstraint.evaluate(&ctx).unwrap();
    assert!(out.verdict.is_red(), "{out:?}");
    assert_eq!(out.reasons.len(), 1, "{out:?}");
    assert_eq!(out.reasons[0].code, ReasonCode::AreaClosed);
    assert_eq!(out.reasons[0].related, vec![ActivityId::new("gm")]);
}

#[test]
fn sr_cnf_004_gas_reaches_floor_below() {
    let p = facility();
    let gas = work(&p, "gas", GAS, bx(0.0, 2.0, L2.0, L2.1));
    let d = check(p, vec![gas], &request(HOT, bx(0.0, 2.0, 0.5, 3.0)));
    assert!(d.verdict.is_red(), "{d:?}");
    let c = codes(&d);
    assert!(c.contains(&hazard("flammable-atmosphere")), "{c:?}");
    assert!(!c.contains(&hazard("sparks")), "{c:?}");
    assert!(!c.contains(&hazard("ignition")), "{c:?}");
}

#[test]
fn hot_work_twice_needs_fire_watch() {
    let p = facility();
    let other = work(&p, "hot-1", HOT, bx(0.0, 2.0, L1.0, L1.1));
    let d = check(p, vec![other], &request(HOT, bx(7.0, 9.0, L1.0, L1.1)));
    let fire_watch = Control {
        kind: ControlKindId::new("fire-watch"),
        params: Default::default(),
    };
    assert_eq!(
        d.verdict,
        Verdict::Conditional(BTreeSet::from([fire_watch])),
        "{d:?}"
    );
    assert_eq!(codes(&d), [ReasonCode::MatrixConditional]);
    assert_eq!(d.reasons[0].related, vec![ActivityId::new("hot-1")]);
}

#[test]
fn sr_cnf_005_area_closed_blocks_everything() {
    let p = facility();
    let closure = Activity {
        id: ActivityId::new("closure"),
        label: "closed area".into(),
        work_type: None,
        volume: bx(0.0, 20.0, L1.0, L1.1),
        window: window(),
        creates: BTreeSet::from([HazardTag::new("area-closed")]),
        sensitive_to: BTreeSet::new(),
        source: ModuleId::new("zones"),
        gated: false,
        live_systems: Vec::new(),
    };
    let d = check(
        p,
        vec![closure],
        &request(GENERAL, bx(5.0, 6.0, L1.0, L1.1)),
    );
    assert!(d.verdict.is_red(), "{d:?}");
    assert_eq!(codes(&d), [ReasonCode::AreaClosed]);
    assert_eq!(d.reasons[0].source, "conflicts.hazard");
    assert_eq!(d.reasons[0].related, vec![ActivityId::new("closure")]);
}

#[test]
fn cross_pack_unspecified_falls_back_to_hazards() {
    let p = packs_from(&[FACILITY, OTHER]);
    let gas = work(&p, "gas", GAS, bx(0.0, 2.0, L2.0, L2.1));
    let d = check(p, vec![gas], &request(TORCH, bx(10.0, 12.0, L2.0, L2.1)));
    assert!(d.verdict.is_red(), "{d:?}");
    let c = codes(&d);
    assert!(c.contains(&hazard("ignition")), "{c:?}");
    assert!(
        !c.iter().any(|c| matches!(
            c,
            ReasonCode::MatrixForbidden | ReasonCode::MatrixConditional
        )),
        "{c:?}"
    );
}

#[test]
fn sr_cnf_006_unknown_work_type_in_matrix_is_red() {
    let p = facility();
    let vol = bx(0.0, 2.0, L1.0, L1.1);
    let wt = p.work_type(&WorkTypeId::new(GENERAL)).unwrap();
    // Candidates whose work type no loaded pack defines (e.g. indexed under a
    // pack that is no longer active): one with a known pack prefix, one with
    // an unknown pack prefix. Neither may fall through to "unspecified".
    let ghost = |id: &str, work_type: &str| IndexedActivity {
        activity: Activity {
            work_type: Some(WorkTypeId::new(work_type)),
            ..work(&p, id, GENERAL, vol.clone())
        },
        effects: vec![],
        reach_bounds: vol.aabb(),
    };
    let same_prefix = ghost("ghost-a", "facility-maintenance/unknown");
    let other_prefix = ghost("ghost-b", "no-such-pack/thing");
    let req = request(GENERAL, bx(1.0, 3.0, L1.0, L1.1));
    let ctx = EvalContext {
        request: &req,
        work_type: wt,
        request_effects: &[],
        candidates: vec![&same_prefix, &other_prefix],
        packs: &p,
        now: ts(1),
        held_systems: &BTreeMap::new(),
    };
    let out = MatrixConstraint.evaluate(&ctx).unwrap();
    assert!(out.verdict.is_red(), "{out:?}");
    assert_eq!(out.reasons.len(), 2, "{out:?}");
    for (r, id) in out.reasons.iter().zip(["ghost-a", "ghost-b"]) {
        assert_eq!(r.code, ReasonCode::UnknownWorkType);
        assert_eq!(r.source, "conflicts.matrix");
        assert_eq!(r.related, vec![ActivityId::new(id)]);
    }
}

#[test]
fn missing_hazard_def_at_evaluation_is_red() {
    let p = facility();
    let wt = p.work_type(&WorkTypeId::new(GAS)).unwrap();
    let req = request(GAS, bx(0.0, 2.0, L1.0, L1.1));
    // A candidate whose effect tag has no definition in the active packs
    // (e.g. a pack deactivated after the activity was indexed).
    let vol = bx(0.0, 2.0, L1.0, L1.1);
    let stale = IndexedActivity {
        activity: Activity {
            work_type: None,
            creates: BTreeSet::from([HazardTag::new("ignition-x")]),
            sensitive_to: BTreeSet::new(),
            ..work(&p, "stale", GAS, vol.clone())
        },
        effects: vec![(HazardTag::new("ignition-x"), vol.clone())],
        reach_bounds: vol.aabb(),
    };
    let wt_with = permo_pack::WorkTypeDef {
        sensitive_to: BTreeSet::from([HazardTag::new("ignition-x")]),
        ..wt.clone()
    };
    let ctx = EvalContext {
        request: &req,
        work_type: &wt_with,
        request_effects: &[],
        candidates: vec![&stale],
        packs: &p,
        now: ts(1),
        held_systems: &BTreeMap::new(),
    };
    let out = HazardConstraint.evaluate(&ctx).unwrap();
    assert!(out.verdict.is_red(), "{out:?}");
    assert_eq!(out.reasons[0].code, ReasonCode::UnknownHazard);
    assert_eq!(out.reasons[0].related, vec![ActivityId::new("stale")]);
    // The matrix constraint ignores activities without a work type.
    let m = MatrixConstraint.evaluate(&ctx).unwrap();
    assert_eq!(m.verdict, Verdict::Green);
}

/// An atmosphere activity of the gas tests module over `volume`.
fn atmosphere(space: &str, tag: &str, label: &str, volume: Shape) -> Activity {
    Activity {
        id: ActivityId::new(format!("atmosphere:{space}")),
        label: label.into(),
        work_type: None,
        volume,
        window: TimeWindow::new(ts(0), None).unwrap(),
        creates: BTreeSet::from([HazardTag::new(tag)]),
        sensitive_to: BTreeSet::new(),
        source: ModuleId::new(permo_core::GAS_TESTS_MODULE),
        gated: false,
        live_systems: Vec::new(),
    }
}

fn atmosphere_unsafe(tag: &str, spaces: &[&str]) -> ReasonCode {
    ReasonCode::AtmosphereUnsafe {
        tag: HazardTag::new(tag),
        spaces: spaces.iter().map(|s| SpaceId::new(*s)).collect(),
    }
}

#[test]
fn sr_gas_002_atmosphere_reds_sensitive_work() {
    let label = "Flammable gas 14 % LEL in Level 2 plant room (test GT-3)";
    let room = || {
        atmosphere(
            "L2-plant-room",
            "flammable-atmosphere",
            label,
            bx(0.0, 10.0, L2.0, L2.1),
        )
    };
    // Hot work beside the room.
    let d = check(
        facility(),
        vec![room()],
        &request(HOT, bx(12.0, 14.0, L2.0, L2.1)),
    );
    assert!(d.verdict.is_red(), "{d:?}");
    assert_eq!(
        codes(&d),
        [atmosphere_unsafe(
            "flammable-atmosphere",
            &["L2-plant-room"]
        )]
    );
    assert_eq!(d.reasons[0].source, "conflicts.hazard");
    assert_eq!(d.reasons[0].message, label);
    assert_eq!(
        d.reasons[0].related,
        vec![ActivityId::new("atmosphere:L2-plant-room")]
    );
    // General maintenance beside toxic air, from two rooms: one reason
    // naming both.
    let toxic = vec![
        atmosphere(
            "L2-office",
            "toxic-atmosphere",
            "Gas reported in Level 2 (report GR-1)",
            bx(20.0, 22.0, L2.0, L2.1),
        ),
        atmosphere(
            "L2-plant-room",
            "toxic-atmosphere",
            "Hydrogen sulphide 6 ppm in Level 2 plant room (test GT-1)",
            bx(0.0, 10.0, L2.0, L2.1),
        ),
    ];
    let d = check(
        facility(),
        toxic,
        &request(GENERAL, bx(14.0, 16.0, L2.0, L2.1)),
    );
    assert!(d.verdict.is_red(), "{d:?}");
    assert_eq!(
        codes(&d),
        [atmosphere_unsafe(
            "toxic-atmosphere",
            &["L2-office", "L2-plant-room"]
        )]
    );
    assert_eq!(
        d.reasons[0].message,
        "Gas reported in Level 2 (report GR-1); Hydrogen sulphide 6 ppm in Level 2 plant room (test GT-1)"
    );
    assert_eq!(
        d.reasons[0].related,
        vec![
            ActivityId::new("atmosphere:L2-office"),
            ActivityId::new("atmosphere:L2-plant-room")
        ]
    );
    // Gas-line work is not sensitive to flammable air.
    let d = check(
        facility(),
        vec![room()],
        &request(GAS, bx(12.0, 14.0, L2.0, L2.1)),
    );
    assert!(
        !codes(&d)
            .iter()
            .any(|c| matches!(c, ReasonCode::AtmosphereUnsafe { .. })),
        "{d:?}"
    );
    assert!(!d.verdict.is_red(), "{d:?}");
}

#[test]
fn normal_activity_keeps_hazard_conflict() {
    let p = facility();
    let gas = work(&p, "gas", GAS, bx(0.0, 2.0, L2.0, L2.1));
    let room = atmosphere(
        "L2-office",
        "flammable-atmosphere",
        "Flammable gas 14 % LEL in Level 2 office (test GT-1)",
        bx(16.0, 18.0, L2.0, L2.1),
    );
    let d = check(p, vec![gas, room], &request(HOT, bx(8.0, 10.0, L2.0, L2.1)));
    assert!(d.verdict.is_red(), "{d:?}");
    let c = codes(&d);
    assert!(c.contains(&hazard("flammable-atmosphere")), "{c:?}");
    assert!(
        c.contains(&atmosphere_unsafe("flammable-atmosphere", &["L2-office"])),
        "{c:?}"
    );
    for r in &d.reasons {
        match &r.code {
            ReasonCode::HazardConflict { .. } | ReasonCode::MatrixForbidden => {
                assert_eq!(r.related, vec![ActivityId::new("gas")]);
            }
            ReasonCode::AtmosphereUnsafe { .. } => {
                assert_eq!(r.related, vec![ActivityId::new("atmosphere:L2-office")]);
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}

#[test]
fn atmosphere_spaces_are_sorted() {
    let p = facility();
    let wt = p.work_type(&WorkTypeId::new(GENERAL)).unwrap();
    let indexed = |space: &str, label: &str, volume: Shape| IndexedActivity {
        activity: atmosphere(space, "toxic-atmosphere", label, volume.clone()),
        effects: vec![(HazardTag::new("toxic-atmosphere"), volume.clone())],
        reach_bounds: volume.aabb(),
    };
    let plant = indexed("L2-plant-room", "plant", bx(0.0, 10.0, L2.0, L2.1));
    let office = indexed("L2-office", "office", bx(8.0, 22.0, L2.0, L2.1));
    let req = request(GENERAL, bx(9.0, 9.5, L2.0, L2.1));
    let ctx = EvalContext {
        request: &req,
        work_type: wt,
        request_effects: &[],
        candidates: vec![&plant, &office],
        packs: &p,
        now: ts(1),
        held_systems: &BTreeMap::new(),
    };
    let out = HazardConstraint.evaluate(&ctx).unwrap();
    assert_eq!(out.reasons.len(), 1, "{out:?}");
    let r = &out.reasons[0];
    assert_eq!(
        r.code,
        atmosphere_unsafe("toxic-atmosphere", &["L2-office", "L2-plant-room"])
    );
    assert_eq!(r.message, "office; plant");
    assert_eq!(
        r.related,
        vec![
            ActivityId::new("atmosphere:L2-office"),
            ActivityId::new("atmosphere:L2-plant-room")
        ]
    );
}

#[test]
fn required_controls_named_when_another_pair_is_forbidden() {
    let p = facility();
    let hot = work(&p, "hot-1", HOT, bx(0.0, 2.0, L1.0, L1.1));
    let gas = work(&p, "gas-1", GAS, bx(12.0, 14.0, L1.0, L1.1));
    let engine = engine(&p);
    let mut site = Site::new(SiteId::new("s1"), p, levels());
    site.add_activity(hot).unwrap();
    site.add_activity(gas).unwrap();
    let req = request(HOT, bx(7.0, 9.0, L1.0, L1.1));
    // Forbidden beside the gas line work: Red, so the decision names no
    // controls; the fire watch the other pair needs is still required.
    let d = engine.check(&site, &req, ts(1));
    assert!(d.verdict.is_red(), "{d:?}");
    assert!(codes(&d).contains(&ReasonCode::MatrixConditional));
    let fire_watch = Control {
        kind: ControlKindId::new("fire-watch"),
        params: Default::default(),
    };
    assert_eq!(
        engine.required_controls(&site, &req, ts(1)),
        BTreeSet::from([fire_watch])
    );
}
