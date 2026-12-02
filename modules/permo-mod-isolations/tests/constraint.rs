#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use permo_core::{
    ActivityId, ActorId, CertificateId, Decision, ModuleId, PointId, ReasonCode, SiteId, SpaceId,
    SystemId, TimeWindow, Timestamp, Verdict, WorkTypeId,
};
use permo_engine::{Activity, CheckRequest, Engine, Site};
use permo_mod_isolations::{IsolationBook, IsolationPoint, IsolationsModule, MODULE_ID, System};
use permo_mod_zones::{SiteModel, Space};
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
const GENERAL: &str = "facility-maintenance/general-maintenance";
const LIVE: &str = "isolations.live";

fn packs() -> PackSet {
    let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
    PackSet::new(
        vec![load_pack(Path::new(FACILITY)).unwrap()],
        &vocab,
        vec![],
    )
    .unwrap()
}

fn levels() -> LevelTable {
    LevelTable::new(vec![Level {
        space: SpaceId::new("L1"),
        z_min: 0.0,
        z_max: 4.0,
    }])
    .unwrap()
}

/// The registry orders modules by dependency: isolations needs permits,
/// which needs conflicts.
fn engine(packs: &PackSet) -> Engine {
    let modules: Vec<Box<dyn Module>> = vec![
        Box::new(IsolationsModule),
        Box::new(permo_mod_permits::PermitsModule),
        Box::new(permo_mod_conflicts::ConflictsModule),
    ];
    ModuleRegistry::new(modules)
        .unwrap()
        .build_engine(packs)
        .unwrap()
}

fn ts(h: i64) -> Timestamp {
    chrono::DateTime::from_timestamp(1_800_000_000 + h * 3600, 0).unwrap()
}

fn bx() -> Shape {
    Shape::Box(Aabb {
        min: Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        max: Vec3 {
            x: 2.0,
            y: 2.0,
            z: 2.0,
        },
    })
}

fn request(live: &[&str]) -> CheckRequest {
    CheckRequest {
        work_type: WorkTypeId::new(GENERAL),
        volume: bx(),
        window: TimeWindow::new(ts(0), Some(ts(4))).unwrap(),
        exclude: None,
        live_systems: live.iter().map(|s| SystemId::new(*s)).collect(),
    }
}

fn check(held: BTreeMap<SystemId, Vec<CertificateId>>, req: &CheckRequest) -> Decision {
    let packs = packs();
    let engine = engine(&packs);
    let mut site = Site::new(SiteId::new("s1"), packs, levels());
    site.set_held_systems(held.clone());
    assert_eq!(site.held_systems(), &held);
    engine.check(&site, req, ts(1))
}

fn locked_out(system: &str, certs: &[&str]) -> ReasonCode {
    ReasonCode::SystemLockedOut {
        system: SystemId::new(system),
        certificates: certs.iter().map(|c| CertificateId::new(*c)).collect(),
    }
}

fn held(entries: &[(&str, &[&str])]) -> BTreeMap<SystemId, Vec<CertificateId>> {
    entries
        .iter()
        .map(|(s, cs)| {
            (
                SystemId::new(*s),
                cs.iter().map(|c| CertificateId::new(*c)).collect(),
            )
        })
        .collect()
}

fn isolation_reasons(d: &Decision) -> Vec<&permo_core::Reason> {
    d.reasons.iter().filter(|r| r.source == LIVE).collect()
}

#[test]
fn module_manifest() {
    let m = IsolationsModule.manifest();
    assert_eq!(m.id.as_str(), MODULE_ID);
    assert_eq!(MODULE_ID, "isolations");
    assert_eq!(m.depends_on.len(), 1);
    assert_eq!(m.depends_on[0].0.as_str(), "permits");
    assert!(m.depends_on[0].1.matches(&semver::Version::new(0, 1, 0)));
    let constraints = IsolationsModule.constraints(&packs());
    assert_eq!(constraints.len(), 1);
    assert_eq!(constraints[0].id(), LIVE);
}

#[test]
fn sr_iso_003_live_need_red_while_held() {
    let d = check(
        held(&[("hvac", &["c1", "c2"]), ("pump", &["c3"])]),
        &request(&["hvac", "lift"]),
    );
    assert_eq!(d.verdict, Verdict::Red);
    let reasons = isolation_reasons(&d);
    assert_eq!(reasons.len(), 1);
    assert_eq!(reasons[0].code, locked_out("hvac", &["c1", "c2"]));
    assert_eq!(
        reasons[0].message,
        "System hvac is locked out under certificate c1, c2"
    );
    assert!(reasons[0].related.is_empty());
}

#[test]
fn live_need_green_when_not_held() {
    let d = check(held(&[("pump", &["c3"])]), &request(&["hvac"]));
    assert_eq!(d.verdict, Verdict::Green);
    assert!(isolation_reasons(&d).is_empty());
    let d = check(BTreeMap::new(), &request(&["hvac"]));
    assert_eq!(d.verdict, Verdict::Green);
}

#[test]
fn held_from_first_lock() {
    let spaces = ["plant-room", "riser"]
        .into_iter()
        .map(|id| {
            (
                SpaceId::new(id),
                Space {
                    id: SpaceId::new(id),
                    name: id.into(),
                    parent: None,
                    shape: bx(),
                    level: false,
                    tags: BTreeSet::new(),
                },
            )
        })
        .collect();
    let model = SiteModel {
        site: SiteId::new("s1"),
        name: "Site".into(),
        spaces,
    };
    let point = |id: &str| IsolationPoint {
        id: PointId::new(id),
        name: id.into(),
        space: SpaceId::new("riser"),
        method: "Open breaker, lock and tag".into(),
    };
    let mut book = IsolationBook::default();
    book.define_system(
        System {
            id: SystemId::new("hvac"),
            name: "HVAC".into(),
            kind: "electrical".into(),
            serves: vec![SpaceId::new("plant-room")],
            points: vec![point("p1"), point("p2")],
            retired: false,
        },
        &model,
    )
    .unwrap();
    book.plan(CertificateId::new("c1"), vec![SystemId::new("hvac")])
        .unwrap();
    let req = request(&["hvac"]);
    assert_eq!(check(book.held(), &req).verdict, Verdict::Green);

    book.lock_point(
        &CertificateId::new("c1"),
        &SystemId::new("hvac"),
        &PointId::new("p1"),
        &ActorId::new("alice"),
        ts(0),
    )
    .unwrap();
    let d = check(book.held(), &req);
    assert_eq!(d.verdict, Verdict::Red);
    assert_eq!(isolation_reasons(&d)[0].code, locked_out("hvac", &["c1"]));
}

#[test]
fn advisory_check_unaffected() {
    let d = check(held(&[("hvac", &["c1"])]), &request(&[]));
    assert_eq!(d.verdict, Verdict::Green);
    assert!(isolation_reasons(&d).is_empty());
    assert!(
        !d.reasons
            .iter()
            .any(|r| matches!(r.code, ReasonCode::SystemLockedOut { .. }))
    );
}

#[test]
fn duplicate_live_systems_give_one_reason() {
    let d = check(held(&[("hvac", &["c1"])]), &request(&["hvac", "hvac"]));
    assert_eq!(isolation_reasons(&d).len(), 1);
}

#[test]
fn recheck_all_carries_live_systems() {
    let packs = packs();
    let engine = engine(&packs);
    let wt = packs.work_type(&WorkTypeId::new(GENERAL)).unwrap().clone();
    let mut site = Site::new(SiteId::new("s1"), packs, levels());
    site.add_activity(Activity {
        id: ActivityId::new("permit-w1"),
        label: "w1".into(),
        work_type: Some(wt.id.clone()),
        volume: bx(),
        window: TimeWindow::new(ts(0), Some(ts(4))).unwrap(),
        creates: wt.creates.clone(),
        sensitive_to: wt.sensitive_to.clone(),
        source: ModuleId::new("permits"),
        gated: true,
        live_systems: vec![SystemId::new("hvac")],
    })
    .unwrap();

    site.set_held_systems(held(&[("hvac", &["c1"])]));
    let outcomes = engine.recheck_all(&site, ts(1));
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].activity, ActivityId::new("permit-w1"));
    let d = &outcomes[0].decision;
    assert_eq!(d.verdict, Verdict::Red);
    let reasons = isolation_reasons(d);
    assert_eq!(reasons.len(), 1);
    assert_eq!(reasons[0].code, locked_out("hvac", &["c1"]));

    site.set_held_systems(held(&[("pump", &["c2"])]));
    let outcomes = engine.recheck_all(&site, ts(1));
    assert_eq!(outcomes[0].decision.verdict, Verdict::Green);
    assert!(isolation_reasons(&outcomes[0].decision).is_empty());
}
