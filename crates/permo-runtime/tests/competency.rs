#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Training checks in the site runtime (competency design §5.3): the
//! shared role check of every risk-increasing action, the actions that make
//! the site safer, the admin rule and the holder gates.
//!
//! These tests use the live pack, which carries the requirements of the
//! plan's table, with its general-maintenance permits also letting an
//! issuer cancel, so a lapsed issuer's Cancel can be shown.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use chrono::{NaiveDate, TimeZone, Utc};
use permo_core::{
    ActorId, CertificateId, CourseId, GasId, Need, PermitId, PointId, Reading, RoleId, SpaceId,
    SystemId, SystemNeed, TimeWindow, Timestamp, TrainingRecordId,
};
use permo_mod_competency::CompetencyError;
use permo_mod_isolations::{IsolationPoint, System};
use permo_mod_permits::{ActorContext, PermitError, PermitState, Transition};
use permo_mod_zones::load_site_model;
use permo_pack::{PackSet, load_pack, load_pack_from_sources, load_vocabulary, read_pack_sources};
use permo_runtime::{RuntimeError, SiteRuntime};
use permo_spatial::{Aabb, Shape, Vec3};

const VOCAB: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packs/_vocabulary/hazards.toml"
);
const LIVE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packs/facility-maintenance"
);
/// Pack 0.4.0 (no courses), vendored for golden replays.
const NO_COURSES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../permo-events/tests/golden/facility-maintenance-v4"
);
const BUILDING: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scenarios/sites/demo-building.toml"
);

const HOT: &str = "facility-maintenance/hot-work";
const GENERAL: &str = "facility-maintenance/general-maintenance";
const CONFINED: &str = "facility-maintenance/confined-space-entry";
const HEIGHT: &str = "facility-maintenance/work-at-height";
const PLANT: &str = "L2-plant-room";
const OFFICE: &str = "L2-office";

/// The live pack, with `issuer` added to general-maintenance's
/// cancel roles (the last permit type in the file).
fn course_packs() -> PackSet {
    let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
    let mut sources = read_pack_sources(Path::new(LIVE)).unwrap();
    let types = sources["permit_types.toml"].clone();
    let at = types
        .rfind("cancel = [\"requester\", \"area-authority\"]")
        .unwrap();
    let mut patched = types.clone();
    patched.replace_range(
        at..at + "cancel = [\"requester\", \"area-authority\"]".len(),
        "cancel = [\"requester\", \"area-authority\", \"issuer\"]",
    );
    sources.insert("permit_types.toml".into(), patched);
    PackSet::new(
        vec![load_pack_from_sources(&sources).unwrap()],
        &vocab,
        vec![],
    )
    .unwrap()
}

/// The live pack exactly as shipped.
fn live_packs() -> PackSet {
    let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
    PackSet::new(vec![load_pack(Path::new(LIVE)).unwrap()], &vocab, vec![]).unwrap()
}

fn no_course_packs() -> PackSet {
    let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
    PackSet::new(
        vec![load_pack(Path::new(NO_COURSES)).unwrap()],
        &vocab,
        vec![],
    )
    .unwrap()
}

fn runtime_with(packs: PackSet) -> SiteRuntime {
    SiteRuntime::new(load_site_model(Path::new(BUILDING)).unwrap(), packs).unwrap()
}

fn runtime() -> SiteRuntime {
    runtime_with(course_packs())
}

/// 2026-11-23 at `h:m` UTC.
fn at(h: u32, m: u32) -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 23, h, m, 0).unwrap()
}

/// 2026-11-24 at `h:m` UTC.
fn next_day(h: u32, m: u32) -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 24, h, m, 0).unwrap()
}

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn win(h0: u32, h1: u32) -> TimeWindow {
    TimeWindow::new(at(h0, 0), Some(at(h1, 0))).unwrap()
}

fn pid(s: &str) -> PermitId {
    PermitId::new(s)
}
fn sp(s: &str) -> SpaceId {
    SpaceId::new(s)
}
fn course(s: &str) -> CourseId {
    CourseId::new(s)
}
fn courses(c: &[&str]) -> BTreeSet<CourseId> {
    c.iter().map(|s| course(s)).collect()
}
fn role(s: &str) -> RoleId {
    RoleId::new(s)
}

/// `id` with the granted `roles`, as the runtime sees it at `now`.
fn who(rt: &SiteRuntime, id: &str, roles: &[&str], now: Timestamp) -> ActorContext {
    rt.actor_context(
        &ActorId::new(id),
        roles.iter().map(|r| role(r)).collect(),
        now,
    )
}

/// The competency assessor (no course needed).
fn cara(rt: &SiteRuntime) -> ActorContext {
    who(rt, "cara", &["competency-assessor"], at(6, 0))
}

/// Records `actor` passing `course` on `passed_on`, expiring on `expires`
/// (or the course default), signed by cara at 06:00.
fn train(
    rt: &mut SiteRuntime,
    actor: &str,
    c: &str,
    passed_on: NaiveDate,
    expires: Option<NaiveDate>,
) -> TrainingRecordId {
    let by = cara(rt);
    rt.record_training(
        &by,
        &ActorId::new(actor),
        &course(c),
        passed_on,
        expires,
        "0".repeat(64),
        at(6, 0),
    )
    .unwrap()
}

/// Current training (passed 2025-01-10, the course's default expiry).
fn current(rt: &mut SiteRuntime, actor: &str, c: &str) -> TrainingRecordId {
    train(rt, actor, c, day(2025, 1, 10), None)
}

/// Training that expired on 2024-06-30.
fn lapsed(rt: &mut SiteRuntime, actor: &str, c: &str) -> TrainingRecordId {
    train(rt, actor, c, day(2024, 1, 1), Some(day(2024, 6, 30)))
}

fn readings(values: &[(&str, &str)]) -> BTreeMap<GasId, Reading> {
    values
        .iter()
        .map(|(g, v)| (GasId::new(*g), v.parse().unwrap()))
        .collect()
}
fn clean() -> BTreeMap<GasId, Reading> {
    readings(&[("o2", "20.9"), ("lel", "0"), ("h2s", "0"), ("co", "0")])
}
fn flammable() -> BTreeMap<GasId, Reading> {
    readings(&[("o2", "20.9"), ("lel", "14"), ("h2s", "0"), ("co", "0")])
}

fn space(rt: &SiteRuntime, id: &str) -> Shape {
    rt.model.space_shape(&sp(id)).unwrap().clone()
}

/// A slab of L2 5 m east of the plant room.
fn near_plant_room() -> Shape {
    Shape::Box(Aabb {
        min: Vec3 {
            x: 15.0,
            y: 0.0,
            z: 4.0,
        },
        max: Vec3 {
            x: 16.0,
            y: 10.0,
            z: 8.0,
        },
    })
}

fn create(rt: &mut SiteRuntime, id: &str, ty: &str, holder: &str, volume: Shape, w: TimeWindow) {
    rt.permit_create(pid(id), ty, ActorId::new(holder), volume, w, vec![])
        .unwrap();
}

fn go(
    rt: &mut SiteRuntime,
    actor: &ActorContext,
    id: &str,
    t: Transition,
    now: Timestamp,
) -> Result<PermitState, RuntimeError> {
    rt.permit_transition(actor, &pid(id), t, now)
}

fn state(rt: &SiteRuntime, id: &str) -> PermitState {
    rt.permits.get(&pid(id)).unwrap().state.clone()
}

fn refused(r: Result<impl std::fmt::Debug, RuntimeError>) -> PermitError {
    match r {
        Err(RuntimeError::Permit(e)) => e,
        other => panic!("expected a permit refusal, got {other:?}"),
    }
}

fn training_not_current(r: &str, c: &[&str]) -> PermitError {
    PermitError::TrainingNotCurrent {
        role: role(r),
        courses: courses(c),
    }
}

fn holder_not_current(c: &[&str]) -> PermitError {
    PermitError::HolderTrainingNotCurrent {
        courses: courses(c),
    }
}

fn lv_board() -> System {
    let point = |id: &str, space: &str| IsolationPoint {
        id: PointId::new(id),
        name: id.to_uppercase(),
        space: sp(space),
        method: "Open, lock and tag".into(),
    };
    System {
        id: SystemId::new("lv-board"),
        name: "LV board".into(),
        kind: "electrical".into(),
        serves: vec![sp(OFFICE), sp(PLANT)],
        points: vec![point("b1", PLANT), point("b2", OFFICE)],
        retired: false,
    }
}

/// The shipped pack switches the requirements on: with nobody trained, a
/// hot work holder cannot request and an issuer cannot issue; once each is
/// trained, both go ahead.
#[test]
fn live_pack_requires_training() {
    let mut rt = runtime_with(live_packs());
    create(&mut rt, "hot", HOT, "alice", near_plant_room(), win(8, 12));
    let alice = who(&rt, "alice", &["requester"], at(7, 0));
    let r = go(&mut rt, &alice, "hot", Transition::Request, at(7, 0));
    assert_eq!(refused(r), holder_not_current(&["hot-work"]));
    current(&mut rt, "alice", "hot-work");
    go(&mut rt, &alice, "hot", Transition::Request, at(7, 0)).unwrap();
    let bob = who(&rt, "bob", &["area-authority"], at(7, 30));
    go(&mut rt, &bob, "hot", Transition::Approve, at(7, 30)).unwrap();

    let ivan = who(&rt, "ivan", &["issuer"], at(8, 0));
    let r = go(&mut rt, &ivan, "hot", Transition::Issue, at(8, 0));
    assert_eq!(
        refused(r),
        training_not_current("issuer", &["permit-issuer"])
    );
    current(&mut rt, "ivan", "permit-issuer");
    let ivan = who(&rt, "ivan", &["issuer"], at(8, 0));
    assert_eq!(
        go(&mut rt, &ivan, "hot", Transition::Issue, at(8, 0)).unwrap(),
        PermitState::Active
    );
}

#[test]
fn sr_cmp_001_lapsed_gas_tester_cannot_pass_a_test() {
    let mut rt = runtime();
    lapsed(&mut rt, "gus", "gas-testing");
    let gus = who(&rt, "gus", &["gas-tester"], at(9, 0));
    assert!(!gus.roles.contains(&role("gas-tester")));
    assert!(gus.held.contains(&role("gas-tester")));

    let before = rt.gas.clone();
    let r = rt.record_gas_test(&gus, &sp(PLANT), clean(), "PID-7".into(), at(9, 0));
    assert_eq!(
        refused(r),
        training_not_current("gas-tester", &["gas-testing"])
    );
    assert_eq!(rt.gas, before, "a refused pass changes nothing");

    current(&mut rt, "gus", "gas-testing");
    let gus = who(&rt, "gus", &["gas-tester"], at(9, 5));
    rt.record_gas_test(&gus, &sp(PLANT), clean(), "PID-7".into(), at(9, 5))
        .unwrap();
}

#[test]
fn sr_cmp_002_lapsed_signer_refused_with_courses_named() {
    let mut rt = runtime();
    lapsed(&mut rt, "ivan", "permit-issuer");
    let office = space(&rt, OFFICE);
    create(&mut rt, "p1", GENERAL, "alice", office, win(8, 12));
    let alice = who(&rt, "alice", &["requester"], at(7, 0));
    let bob = who(&rt, "bob", &["area-authority"], at(7, 30));
    go(&mut rt, &alice, "p1", Transition::Request, at(7, 0)).unwrap();
    go(&mut rt, &bob, "p1", Transition::Approve, at(7, 30)).unwrap();

    let ivan = who(&rt, "ivan", &["issuer"], at(8, 0));
    let r = go(&mut rt, &ivan, "p1", Transition::Issue, at(8, 0));
    assert_eq!(
        refused(r),
        training_not_current("issuer", &["permit-issuer"])
    );
    assert_eq!(state(&rt, "p1"), PermitState::Approved { blocked: false });
    assert!(
        !rt.allowed_transitions(&ivan, &pid("p1"), at(8, 0))
            .contains(&permo_pack::TransitionName::Issue)
    );

    // Someone without the role at all is still Forbidden.
    let nobody = who(&rt, "nina", &["requester"], at(8, 0));
    let r = go(&mut rt, &nobody, "p1", Transition::Issue, at(8, 0));
    assert!(matches!(refused(r), PermitError::Forbidden { .. }));
}

#[test]
fn sr_cmp_003_lapse_never_stops_stopping_work() {
    let mut rt = runtime();
    current(&mut rt, "ivan", "permit-issuer");
    lapsed(&mut rt, "iris", "permit-issuer");
    lapsed(&mut rt, "gus", "gas-testing");
    current(&mut rt, "ian", "isolation-authorisation");
    lapsed(&mut rt, "lars", "isolation-authorisation");
    let office = space(&rt, OFFICE);
    for id in ["p1", "p2"] {
        create(&mut rt, id, GENERAL, "alice", office.clone(), win(8, 12));
        let alice = who(&rt, "alice", &["requester"], at(7, 0));
        let bob = who(&rt, "bob", &["area-authority"], at(7, 30));
        go(&mut rt, &alice, id, Transition::Request, at(7, 0)).unwrap();
        go(&mut rt, &bob, id, Transition::Approve, at(7, 30)).unwrap();
    }
    let ivan = who(&rt, "ivan", &["issuer"], at(8, 0));
    go(&mut rt, &ivan, "p1", Transition::Issue, at(8, 0)).unwrap();

    // A lapsed issuer suspends running work and cancels approved work.
    let iris = who(&rt, "iris", &["issuer"], at(8, 10));
    let suspend = Transition::Suspend {
        reason: "smoke".into(),
    };
    assert!(matches!(
        go(&mut rt, &iris, "p1", suspend, at(8, 10)).unwrap(),
        PermitState::Suspended { .. }
    ));
    let signed = rt
        .permits
        .get(&pid("p1"))
        .unwrap()
        .signatures
        .last()
        .cloned();
    assert_eq!(signed.unwrap().role, role("issuer"));
    assert_eq!(
        go(&mut rt, &iris, "p2", Transition::Cancel, at(8, 15)).unwrap(),
        PermitState::Cancelled
    );
    // But cannot resume it.
    let r = go(&mut rt, &iris, "p1", Transition::Resume, at(8, 20));
    assert_eq!(
        refused(r),
        training_not_current("issuer", &["permit-issuer"])
    );

    // A lapsed gas tester records a fail and reports gas.
    let gus = who(&rt, "gus", &["gas-tester"], at(9, 0));
    rt.record_gas_test(&gus, &sp(PLANT), flammable(), "PID-7".into(), at(9, 0))
        .unwrap();
    rt.record_gas_test(
        &gus,
        &sp(PLANT),
        readings(&[("o2", "20.9")]),
        "PID-7".into(),
        at(9, 1),
    )
    .unwrap();
    rt.report_gas(
        &gus,
        &sp(OFFICE),
        vec![GasId::new("h2s")],
        "smell".into(),
        at(9, 2),
    )
    .unwrap();

    // A lapsed isolation authority reports a lost isolation, but cannot
    // plan one.
    let ian = who(&rt, "ian", &["isolation-authority"], at(10, 0));
    let cert = CertificateId::new("C1");
    let board = SystemId::new("lv-board");
    rt.define_system(&ian, lv_board()).unwrap();
    rt.plan_isolation(&ian, cert.clone(), vec![board.clone()])
        .unwrap();
    rt.lock_point(&ian, &cert, &board, &PointId::new("b1"), at(10, 0))
        .unwrap();
    let lars = who(&rt, "lars", &["isolation-authority"], at(10, 5));
    let r = rt.plan_isolation(&lars, CertificateId::new("C2"), vec![board]);
    assert_eq!(
        refused(r),
        training_not_current("isolation-authority", &["isolation-authorisation"])
    );
    rt.report_isolation_lost(&lars, &cert, "tag missing".into(), at(10, 5))
        .unwrap();
}

#[test]
fn sr_cmp_004_admin_needs_role_training() {
    let mut rt = runtime();
    // An admin who also holds gas-tester, with no gas-testing course.
    let ada = who(&rt, "ada", &["site-admin", "gas-tester"], at(9, 0));
    assert!(ada.roles.contains(&role("site-admin")));
    // The admin stands in for the pack roles of its named jobs that have
    // requirements, current or not (in those jobs only), and holds no
    // other pack role.
    let plain = who(&rt, "ada", &["site-admin"], at(9, 0));
    assert!(plain.stand_in.contains_key(&role("gas-tester")));
    assert!(plain.stand_in.contains_key(&role("isolation-authority")));
    assert!(!plain.held.contains(&role("gas-tester")));
    assert!(!plain.in_named_job().roles.contains(&role("gas-tester")));
    assert!(plain.in_named_job().held.contains(&role("gas-tester")));
    assert!(!plain.held.contains(&role("issuer")));
    assert!(!plain.held.contains(&role("fire-watch")));
    assert!(!plain.held.contains(&role("requester")));
    let before = rt.gas.clone();
    let r = rt.record_gas_test(&ada, &sp(PLANT), clean(), "PID-7".into(), at(9, 0));
    assert_eq!(
        refused(r),
        training_not_current("gas-tester", &["gas-testing"])
    );
    assert_eq!(rt.gas, before);
    rt.record_gas_test(&ada, &sp(PLANT), flammable(), "PID-7".into(), at(9, 5))
        .unwrap();

    // Doing the isolation authority's job needs its course too.
    let r = rt.define_system(&ada, lv_board());
    assert_eq!(
        refused(r),
        training_not_current("isolation-authority", &["isolation-authorisation"])
    );

    // With the course current, the admin stands in for the role in its
    // job and passes.
    current(&mut rt, "ada", "gas-testing");
    let admin = who(&rt, "ada", &["site-admin"], at(9, 30));
    assert!(admin.in_named_job().roles.contains(&role("gas-tester")));
    assert!(!admin.roles.contains(&role("gas-tester")));
    rt.record_gas_test(&admin, &sp(OFFICE), clean(), "PID-7".into(), at(9, 30))
        .unwrap();
}

#[test]
fn sr_cmp_005_holder_training_gates() {
    let mut rt = runtime();
    current(&mut rt, "ivan", "permit-issuer");
    // alice holds hot work until 2026-11-23; carol never had it.
    let alice_hot = train(
        &mut rt,
        "alice",
        "hot-work",
        day(2025, 1, 10),
        Some(day(2026, 11, 23)),
    );
    let bob = who(&rt, "bob", &["area-authority"], at(7, 30));

    // Request refused for an untrained holder.
    create(&mut rt, "c1", HOT, "carol", near_plant_room(), win(8, 12));
    let carol = who(&rt, "carol", &["requester"], at(7, 0));
    let r = go(&mut rt, &carol, "c1", Transition::Request, at(7, 0));
    assert_eq!(refused(r), holder_not_current(&["hot-work"]));
    assert_eq!(state(&rt, "c1"), PermitState::Draft);

    // alice's permit goes Active; carol cannot accept it.
    create(&mut rt, "hot", HOT, "alice", near_plant_room(), win(8, 12));
    let alice = who(&rt, "alice", &["requester"], at(7, 0));
    go(&mut rt, &alice, "hot", Transition::Request, at(7, 0)).unwrap();
    go(&mut rt, &bob, "hot", Transition::Approve, at(7, 30)).unwrap();
    let ivan = who(&rt, "ivan", &["issuer"], at(8, 0));
    go(&mut rt, &ivan, "hot", Transition::Issue, at(8, 0)).unwrap();
    let offer = Transition::Handover {
        to: ActorId::new("carol"),
    };
    go(&mut rt, &alice, "hot", offer, at(8, 30)).unwrap();
    let r = go(
        &mut rt,
        &carol,
        "hot",
        Transition::AcceptHandover,
        at(8, 35),
    );
    assert_eq!(refused(r), holder_not_current(&["hot-work"]));
    assert_eq!(
        rt.permits.get(&pid("hot")).unwrap().holder,
        ActorId::new("alice")
    );

    // A second permit of alice's, approved; her training is then withdrawn:
    // Issue and the override are refused.
    create(&mut rt, "h2", HOT, "alice", near_plant_room(), win(8, 12));
    go(&mut rt, &alice, "h2", Transition::Request, at(9, 0)).unwrap();
    go(&mut rt, &bob, "h2", Transition::Approve, at(9, 5)).unwrap();
    rt.withdraw_training(&cara(&rt), &alice_hot, "1".repeat(64), at(9, 10))
        .unwrap();
    let r = go(&mut rt, &ivan, "h2", Transition::Issue, at(9, 15));
    assert_eq!(refused(r), holder_not_current(&["hot-work"]));
    let oscar = who(&rt, "oscar", &["override-authority"], at(9, 20));
    let before = rt.permits.get(&pid("h2")).cloned();
    let r = rt.override_permit(
        &oscar,
        &pid("h2"),
        "fire main".into(),
        "life-safety".into(),
        30,
        at(9, 20),
    );
    assert_eq!(refused(r), holder_not_current(&["hot-work"]));
    assert_eq!(rt.permits.get(&pid("h2")).cloned(), before);
    assert!(!rt.can_override(&oscar, &pid("h2"), at(9, 20)));
}

#[test]
fn sr_cmp_006_holder_lapse_stops_resume_not_running_work() {
    let mut rt = runtime();
    current(&mut rt, "ivan", "permit-issuer");
    lapsed(&mut rt, "iris", "permit-issuer");
    // alice's hot-work training lasts through 2026-11-23 only.
    train(
        &mut rt,
        "alice",
        "hot-work",
        day(2025, 1, 10),
        Some(day(2026, 11, 23)),
    );
    let night = TimeWindow::new(at(20, 0), Some(next_day(7, 0))).unwrap();
    create(&mut rt, "hot", HOT, "alice", near_plant_room(), night);
    let alice = who(&rt, "alice", &["requester"], at(19, 0));
    let bob = who(&rt, "bob", &["area-authority"], at(19, 30));
    go(&mut rt, &alice, "hot", Transition::Request, at(19, 0)).unwrap();
    go(&mut rt, &bob, "hot", Transition::Approve, at(19, 30)).unwrap();
    let ivan = who(&rt, "ivan", &["issuer"], at(20, 0));
    go(&mut rt, &ivan, "hot", Transition::Issue, at(20, 0)).unwrap();

    // Past midnight her training has lapsed: the work keeps running.
    rt.tick(next_day(0, 30)).unwrap();
    assert_eq!(state(&rt, "hot"), PermitState::Active);

    // A lapsed issuer can still suspend it.
    let iris = who(&rt, "iris", &["issuer"], next_day(0, 40));
    let suspend = Transition::Suspend {
        reason: "check".into(),
    };
    go(&mut rt, &iris, "hot", suspend, next_day(0, 40)).unwrap();

    // A current issuer cannot resume it to an untrained holder.
    let ivan = who(&rt, "ivan", &["issuer"], next_day(0, 50));
    let r = go(&mut rt, &ivan, "hot", Transition::Resume, next_day(0, 50));
    assert_eq!(refused(r), holder_not_current(&["hot-work"]));
    assert!(matches!(state(&rt, "hot"), PermitState::Suspended { .. }));
}

#[test]
fn sr_cmp_007_no_self_recording() {
    let mut rt = runtime();
    let by = cara(&rt);
    let r = rt.record_training(
        &by,
        &ActorId::new("cara"),
        &course("gas-testing"),
        day(2025, 1, 10),
        None,
        "0".repeat(64),
        at(6, 0),
    );
    assert_eq!(
        r,
        Err(RuntimeError::Competency(CompetencyError::SelfRecording))
    );
    // Nor the admin, for themselves.
    let ada = who(&rt, "ada", &["site-admin"], at(6, 0));
    let r = rt.record_training(
        &ada,
        &ActorId::new("ada"),
        &course("gas-testing"),
        day(2025, 1, 10),
        None,
        "0".repeat(64),
        at(6, 0),
    );
    assert_eq!(
        r,
        Err(RuntimeError::Competency(CompetencyError::SelfRecording))
    );
    // A record of cara's, by the admin, cannot be withdrawn by cara.
    let id = rt
        .record_training(
            &ada,
            &ActorId::new("cara"),
            &course("gas-testing"),
            day(2025, 1, 10),
            None,
            "0".repeat(64),
            at(6, 0),
        )
        .unwrap();
    let r = rt.withdraw_training(&by, &id, "1".repeat(64), at(6, 5));
    assert_eq!(
        r,
        Err(RuntimeError::Competency(CompetencyError::SelfRecording))
    );
    // Someone who is neither assessor nor admin records nothing.
    let alice = who(&rt, "alice", &["requester"], at(6, 0));
    let r = rt.record_training(
        &alice,
        &ActorId::new("bob"),
        &course("gas-testing"),
        day(2025, 1, 10),
        None,
        "0".repeat(64),
        at(6, 0),
    );
    assert!(matches!(refused(r), PermitError::Forbidden { .. }));
    assert_eq!(rt.competency.records().len(), 1);
}

#[test]
fn sr_cmp_008_admin_never_locked_out() {
    let mut rt = runtime();
    // An admin with no training at all.
    let ada = who(&rt, "ada", &["site-admin"], at(6, 0));
    assert!(ada.roles.contains(&role("site-admin")));
    // Records and withdraws training for others.
    let id = rt
        .record_training(
            &ada,
            &ActorId::new("gus"),
            &course("gas-testing"),
            day(2025, 1, 10),
            None,
            "0".repeat(64),
            at(6, 0),
        )
        .unwrap();
    rt.withdraw_training(&ada, &id, "1".repeat(64), at(6, 5))
        .unwrap();
    // Activates packs (pack activation has no role check in the runtime;
    // the site state requires site-admin, which needs no course).
    rt.activate_packs(course_packs(), at(6, 10)).unwrap();
    // Closes and reopens areas (area-authority requires no course).
    rt.may_close_area(&ada).unwrap();
    rt.may_reopen_area(&ada).unwrap();
}

#[test]
fn no_courses_behaves_as_before() {
    let mut rt = runtime_with(no_course_packs());
    // Nobody has any training; every granted role is usable, nothing is
    // lapsed, and the admin gets no acting role.
    for roles in [
        vec!["site-admin"],
        vec!["site-admin", "gas-tester"],
        vec!["issuer"],
        vec!["gas-tester", "isolation-authority"],
    ] {
        let c = who(&rt, "x", &roles, at(7, 0));
        let granted: BTreeSet<RoleId> = roles.iter().map(|r| role(r)).collect();
        assert_eq!(c, ActorContext::new(ActorId::new("x"), granted));
    }
    // An untrained holder's hot work is requested and issued by an
    // untrained issuer; the admin defines a system and passes a gas test.
    create(&mut rt, "hot", HOT, "carol", near_plant_room(), win(8, 12));
    assert!(
        rt.permits
            .get(&pid("hot"))
            .unwrap()
            .holder_requires
            .is_empty()
    );
    let carol = who(&rt, "carol", &["requester"], at(7, 0));
    let bob = who(&rt, "bob", &["area-authority"], at(7, 30));
    let ivan = who(&rt, "ivan", &["issuer"], at(8, 0));
    go(&mut rt, &carol, "hot", Transition::Request, at(7, 0)).unwrap();
    go(&mut rt, &bob, "hot", Transition::Approve, at(7, 30)).unwrap();
    go(&mut rt, &ivan, "hot", Transition::Issue, at(8, 0)).unwrap();
    let ada = who(&rt, "ada", &["site-admin"], at(8, 30));
    rt.define_system(&ada, lv_board()).unwrap();
    rt.record_gas_test(&ada, &sp(PLANT), clean(), "PID-7".into(), at(8, 30))
        .unwrap();
    // Refusals name the roles exactly as before.
    let nobody = who(&rt, "nina", &["requester"], at(9, 0));
    let r = rt.record_gas_test(&nobody, &sp(PLANT), clean(), "PID-7".into(), at(9, 0));
    assert_eq!(
        refused(r),
        PermitError::Forbidden {
            needed: BTreeSet::from([role("gas-tester"), role("site-admin")])
        }
    );
    let r = rt.define_system(&nobody, lv_board());
    assert_eq!(
        refused(r),
        PermitError::Forbidden {
            needed: BTreeSet::from([role("isolation-authority"), role("site-admin")])
        }
    );
}

#[test]
fn signed_actions_stand_after_lapse() {
    let mut rt = runtime();
    // gus's gas testing lasts through 2026-11-23 only.
    train(
        &mut rt,
        "gus",
        "gas-testing",
        day(2025, 1, 10),
        Some(day(2026, 11, 23)),
    );
    let plant = space(&rt, PLANT);
    let w = TimeWindow::new(at(23, 0), Some(next_day(6, 0))).unwrap();
    create(&mut rt, "cse", CONFINED, "alice", plant, w);
    let gus = who(&rt, "gus", &["gas-tester"], at(23, 30));
    rt.record_gas_test(&gus, &sp(PLANT), clean(), "PID-7".into(), at(23, 30))
        .unwrap();
    // After midnight he can no longer pass a test, but his pass stands.
    let later = who(&rt, "gus", &["gas-tester"], next_day(0, 30));
    assert!(!later.roles.contains(&role("gas-tester")));
    assert!(
        rt.gas_evidence(&pid("cse"), next_day(0, 30))
            .unwrap()
            .satisfied()
    );
}

#[test]
fn acting_admin_can_always_stop_the_work() {
    let mut rt = runtime();
    // ada (admin, no gas-tester grant) holds gas-testing through 2026-11-23.
    train(
        &mut rt,
        "ada",
        "gas-testing",
        day(2025, 1, 10),
        Some(day(2026, 11, 23)),
    );
    let ada = |rt: &SiteRuntime, now| who(rt, "ada", &["site-admin"], now);
    let a = ada(&rt, at(23, 0));
    assert!(a.in_named_job().roles.contains(&role("gas-tester")));
    rt.record_gas_test(&a, &sp(OFFICE), clean(), "PID-7".into(), at(23, 0))
        .unwrap();

    // After the training lapses, the admin still stands in for the role:
    // it records a failing test (making the space unsafe) but cannot pass
    // one.
    let a = ada(&rt, next_day(0, 40));
    assert!(a.in_named_job().held.contains(&role("gas-tester")));
    assert!(!a.in_named_job().roles.contains(&role("gas-tester")));
    rt.record_gas_test(
        &a,
        &sp(OFFICE),
        flammable(),
        "PID-7".into(),
        next_day(0, 40),
    )
    .unwrap();
    let r = rt.record_gas_test(&a, &sp(OFFICE), clean(), "PID-7".into(), next_day(0, 50));
    assert_eq!(
        refused(r),
        training_not_current("gas-tester", &["gas-testing"])
    );
}

/// Owner decision 2026-12-06: the admin stands in only for the roles it
/// always could (gas tester, isolation authority, area authority). Its
/// training gives it no other pack role: with `permit-issuer` and
/// `fire-watch` current but neither role granted, it may not issue a
/// permit nor confirm a fire watch, and holds neither role.
#[test]
fn sr_cmp_004_trained_admin_does_not_stand_in_for_issuer_or_fire_watch() {
    let mut rt = runtime();
    current(&mut rt, "ada", "permit-issuer");
    current(&mut rt, "ada", "fire-watch");
    current(&mut rt, "alice", "hot-work");
    let ada = who(&rt, "ada", &["site-admin"], at(7, 30));
    for r in ["issuer", "fire-watch", "override-authority", "requester"] {
        assert!(!ada.roles.contains(&role(r)), "{r}");
        assert!(!ada.held.contains(&role(r)), "{r}");
        assert!(!ada.lapsed.contains_key(&role(r)), "{r}");
    }
    assert!(ada.stand_in.contains_key(&role("gas-tester")));
    assert!(ada.stand_in.contains_key(&role("isolation-authority")));

    let alice = who(&rt, "alice", &["requester"], at(7, 0));
    let bob = who(&rt, "bob", &["area-authority"], at(7, 10));
    create(&mut rt, "h1", HOT, "alice", near_plant_room(), win(8, 12));
    go(&mut rt, &alice, "h1", Transition::Request, at(7, 0)).unwrap();
    go(&mut rt, &bob, "h1", Transition::Approve, at(7, 10)).unwrap();
    // A second hot work beside the first is approved with a fire watch.
    create(&mut rt, "h2", HOT, "alice", near_plant_room(), win(8, 12));
    go(&mut rt, &alice, "h2", Transition::Request, at(7, 20)).unwrap();
    go(&mut rt, &bob, "h2", Transition::Approve, at(7, 21)).unwrap();

    let ada = who(&rt, "ada", &["site-admin"], at(8, 0));
    let r = go(&mut rt, &ada, "h1", Transition::Issue, at(8, 0));
    assert_eq!(
        refused(r),
        PermitError::Forbidden {
            needed: BTreeSet::from([role("issuer")])
        }
    );
    let fire_watch = permo_core::ControlKindId::new("fire-watch");
    let r = rt.confirm_control(&ada, &pid("h2"), &fire_watch, at(8, 0));
    assert_eq!(
        refused(r),
        PermitError::Forbidden {
            needed: BTreeSet::from([role("fire-watch")])
        }
    );

    // With the grants, the same training lets the admin do both.
    let granted = who(
        &rt,
        "ada",
        &["site-admin", "issuer", "fire-watch"],
        at(8, 5),
    );
    rt.confirm_control(&granted, &pid("h2"), &fire_watch, at(8, 5))
        .unwrap();
    go(&mut rt, &granted, "h2", Transition::Issue, at(8, 5)).unwrap();
}

/// The live pack (with `course_packs`' issuer cancel) where the two pack
/// roles that ship without requirements need a course too, so that their
/// lapse is real: `area-authority` requires `permit-issuer` and `requester`
/// requires `hot-work`.
fn strict_packs() -> PackSet {
    let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
    let mut sources = read_pack_sources(Path::new(LIVE)).unwrap();
    let types = sources["permit_types.toml"].clone();
    let at = types
        .rfind("cancel = [\"requester\", \"area-authority\"]")
        .unwrap();
    let mut patched = types.clone();
    patched.replace_range(
        at..at + "cancel = [\"requester\", \"area-authority\"]".len(),
        "cancel = [\"requester\", \"area-authority\", \"issuer\"]",
    );
    sources.insert("permit_types.toml".into(), patched);
    let roles = sources["roles.toml"].clone();
    let strict = roles
        .replace(
            "id = \"requester\"\nname = \"Requester\"\n",
            "id = \"requester\"\nname = \"Requester\"\nrequires = [\"hot-work\"]\n",
        )
        .replace(
            "id = \"area-authority\"\nname = \"Area authority\"\n",
            "id = \"area-authority\"\nname = \"Area authority\"\nrequires = [\"permit-issuer\"]\n",
        );
    assert_eq!(strict.matches("requires").count(), 6, "{strict}");
    sources.insert("roles.toml".into(), strict);
    PackSet::new(
        vec![load_pack_from_sources(&sources).unwrap()],
        &vocab,
        vec![],
    )
    .unwrap()
}

/// From 20:00 to 07:00 the next day.
fn night() -> TimeWindow {
    TimeWindow::new(at(20, 0), Some(next_day(7, 0))).unwrap()
}

fn lv_board_isolated() -> Vec<SystemNeed> {
    vec![SystemNeed {
        system: SystemId::new("lv-board"),
        need: Need::Isolated,
    }]
}

/// ian (current isolation authority) defines the LV board and verifies
/// certificate `c` over it.
fn verified_lv_board(rt: &mut SiteRuntime, c: &str) {
    current(rt, "ian", "isolation-authorisation");
    let ian = who(rt, "ian", &["isolation-authority"], at(10, 0));
    let cert = CertificateId::new(c);
    let board = SystemId::new("lv-board");
    rt.define_system(&ian, lv_board()).unwrap();
    rt.plan_isolation(&ian, cert.clone(), vec![board.clone()])
        .unwrap();
    for p in ["b1", "b2"] {
        rt.lock_point(&ian, &cert, &board, &PointId::new(p), at(10, 0))
            .unwrap();
    }
    rt.verify_isolation(&ian, &cert, at(10, 5)).unwrap();
}

/// SR-CMP-003, the rest of the list (ruling C13): with the roles that
/// may take them requiring a course and that course lapsed, Reject,
/// Complete, Close, closing an area and leaving an isolation all go
/// through, while the same people's risk-increasing steps are refused.
#[test]
fn sr_cmp_003_lapsed_signer_rejects_completes_closes_and_leaves() {
    let mut rt = runtime_with(strict_packs());
    current(&mut rt, "ann", "permit-issuer");
    current(&mut rt, "ivan", "permit-issuer");
    lapsed(&mut rt, "bob", "permit-issuer");
    // alice's hot work (her requester course) lasts through 2026-11-23.
    train(
        &mut rt,
        "alice",
        "hot-work",
        day(2025, 1, 10),
        Some(day(2026, 11, 23)),
    );
    let office = space(&rt, OFFICE);
    let bob = who(&rt, "bob", &["area-authority"], at(7, 30));
    let alice = who(&rt, "alice", &["requester"], at(7, 0));

    // Reject: bob's lapse is real (he cannot approve), yet he rejects.
    create(&mut rt, "p1", GENERAL, "alice", office.clone(), win(8, 12));
    go(&mut rt, &alice, "p1", Transition::Request, at(7, 0)).unwrap();
    let r = go(&mut rt, &bob, "p1", Transition::Approve, at(7, 30));
    assert_eq!(
        refused(r),
        training_not_current("area-authority", &["permit-issuer"])
    );
    assert_eq!(
        go(&mut rt, &bob, "p1", Transition::Reject, at(7, 31)).unwrap(),
        PermitState::Rejected
    );

    // Leave an isolation: bob, not the holder, makes a draft leave it.
    verified_lv_board(&mut rt, "C1");
    rt.permit_create(
        pid("p3"),
        GENERAL,
        ActorId::new("alice"),
        office.clone(),
        win(12, 14),
        lv_board_isolated(),
    )
    .unwrap();
    let cert = CertificateId::new("C1");
    rt.join_isolation(&alice, &cert, &pid("p3")).unwrap();
    let bob = who(&rt, "bob", &["area-authority"], at(10, 10));
    rt.leave_isolation(&bob, &cert, &pid("p3")).unwrap();
    assert!(
        !rt.isolations
            .certificate(&cert)
            .unwrap()
            .joined
            .contains(&pid("p3"))
    );

    // Close an area: bob may close one (but not reopen it).
    rt.may_close_area(&bob).unwrap();
    rt.close_area(
        permo_core::ActivityId::new("evac"),
        "Evacuated".into(),
        space(&rt, PLANT),
        win(11, 12),
        at(10, 15),
    )
    .unwrap();
    assert_eq!(
        refused(rt.may_reopen_area(&bob)),
        training_not_current("area-authority", &["permit-issuer"])
    );

    // Complete and Close: alice's requester course lapses at midnight
    // while her night work runs; she completes it and bob closes it.
    create(&mut rt, "p2", GENERAL, "alice", office, night());
    let alice = who(&rt, "alice", &["requester"], at(19, 0));
    go(&mut rt, &alice, "p2", Transition::Request, at(19, 0)).unwrap();
    let ann_late = who(&rt, "ann", &["area-authority"], at(19, 30));
    go(&mut rt, &ann_late, "p2", Transition::Approve, at(19, 30)).unwrap();
    let ivan = who(&rt, "ivan", &["issuer"], at(20, 0));
    go(&mut rt, &ivan, "p2", Transition::Issue, at(20, 0)).unwrap();
    let alice = who(&rt, "alice", &["requester"], next_day(1, 0));
    assert!(!alice.roles.contains(&role("requester")));
    assert_eq!(
        go(&mut rt, &alice, "p2", Transition::Complete, next_day(1, 0)).unwrap(),
        PermitState::AwaitingClose
    );
    let bob = who(&rt, "bob", &["area-authority"], next_day(1, 10));
    assert_eq!(
        go(&mut rt, &bob, "p2", Transition::Close, next_day(1, 10)).unwrap(),
        PermitState::Closed
    );
}

/// SR-CMP-002, action by action (ruling C13): each risk-increasing
/// role-gated step is refused with `TrainingNotCurrent` naming the role and
/// course when the signer's course has lapsed, and goes through for someone
/// current: approving, offering a handover, confirming a control, every
/// isolation command with a role check (define, plan, lock, verify,
/// remove, retire) and reopening an area. (Request, Issue, Resume and a
/// passing gas test are in `sr_cmp_001` to `sr_cmp_003`; joining an
/// isolation is the holder's own step and has no role check.)
#[test]
fn sr_cmp_002_each_risk_increasing_action_refused_when_lapsed() {
    let mut rt = runtime_with(strict_packs());
    current(&mut rt, "ann", "permit-issuer");
    current(&mut rt, "ivan", "permit-issuer");
    lapsed(&mut rt, "bob", "permit-issuer");
    lapsed(&mut rt, "fiona", "fire-watch");
    current(&mut rt, "fran", "fire-watch");
    lapsed(&mut rt, "lars", "isolation-authorisation");
    train(
        &mut rt,
        "alice",
        "hot-work",
        day(2025, 1, 10),
        Some(day(2026, 11, 23)),
    );
    let alice = who(&rt, "alice", &["requester"], at(7, 0));

    // Approve.
    create(&mut rt, "h1", HOT, "alice", near_plant_room(), win(8, 12));
    go(&mut rt, &alice, "h1", Transition::Request, at(7, 0)).unwrap();
    let bob = who(&rt, "bob", &["area-authority"], at(7, 10));
    let r = go(&mut rt, &bob, "h1", Transition::Approve, at(7, 10));
    assert_eq!(
        refused(r),
        training_not_current("area-authority", &["permit-issuer"])
    );
    let ann = who(&rt, "ann", &["area-authority"], at(7, 15));
    go(&mut rt, &ann, "h1", Transition::Approve, at(7, 15)).unwrap();

    // Confirm a control: a second hot work beside the approved one is
    // approved with a fire watch to confirm.
    create(&mut rt, "h2", HOT, "alice", near_plant_room(), win(8, 12));
    go(&mut rt, &alice, "h2", Transition::Request, at(7, 20)).unwrap();
    go(&mut rt, &ann, "h2", Transition::Approve, at(7, 21)).unwrap();
    let fire_watch = permo_core::ControlKindId::new("fire-watch");
    assert!(
        rt.permits
            .get(&pid("h2"))
            .unwrap()
            .controls
            .iter()
            .any(|c| c.control.kind == fire_watch)
    );
    let fiona = who(&rt, "fiona", &["fire-watch"], at(7, 25));
    let r = rt.confirm_control(&fiona, &pid("h2"), &fire_watch, at(7, 25));
    assert_eq!(
        refused(r),
        training_not_current("fire-watch", &["fire-watch"])
    );
    let fran = who(&rt, "fran", &["fire-watch"], at(7, 26));
    rt.confirm_control(&fran, &pid("h2"), &fire_watch, at(7, 26))
        .unwrap();

    // Offer a handover: alice's requester course lapses at midnight.
    let office = space(&rt, OFFICE);
    create(&mut rt, "gm", GENERAL, "alice", office, night());
    let alice = who(&rt, "alice", &["requester"], at(19, 0));
    go(&mut rt, &alice, "gm", Transition::Request, at(19, 0)).unwrap();
    let ann = who(&rt, "ann", &["area-authority"], at(19, 30));
    go(&mut rt, &ann, "gm", Transition::Approve, at(19, 30)).unwrap();
    let ivan = who(&rt, "ivan", &["issuer"], at(20, 0));
    go(&mut rt, &ivan, "gm", Transition::Issue, at(20, 0)).unwrap();
    let alice = who(&rt, "alice", &["requester"], next_day(0, 30));
    let offer = Transition::Handover {
        to: ActorId::new("carol"),
    };
    let r = go(&mut rt, &alice, "gm", offer, next_day(0, 30));
    assert_eq!(refused(r), training_not_current("requester", &["hot-work"]));

    // The isolation commands: lars (lapsed) is refused each, ian does it.
    current(&mut rt, "ian", "isolation-authorisation");
    let lars = who(&rt, "lars", &["isolation-authority"], at(10, 0));
    let ian = who(&rt, "ian", &["isolation-authority"], at(10, 0));
    let iso = || training_not_current("isolation-authority", &["isolation-authorisation"]);
    let cert = CertificateId::new("C1");
    let board = SystemId::new("lv-board");
    assert_eq!(refused(rt.define_system(&lars, lv_board())), iso());
    rt.define_system(&ian, lv_board()).unwrap();
    assert_eq!(
        refused(rt.plan_isolation(&lars, cert.clone(), vec![board.clone()])),
        iso()
    );
    rt.plan_isolation(&ian, cert.clone(), vec![board.clone()])
        .unwrap();
    assert_eq!(
        refused(rt.lock_point(&lars, &cert, &board, &PointId::new("b1"), at(10, 0))),
        iso()
    );
    for p in ["b1", "b2"] {
        rt.lock_point(&ian, &cert, &board, &PointId::new(p), at(10, 0))
            .unwrap();
    }
    assert_eq!(refused(rt.verify_isolation(&lars, &cert, at(10, 5))), iso());
    rt.verify_isolation(&ian, &cert, at(10, 5)).unwrap();
    assert_eq!(
        refused(rt.remove_isolation(&lars, &cert, at(10, 10))),
        iso()
    );
    rt.remove_isolation(&ian, &cert, at(10, 10)).unwrap();
    assert_eq!(refused(rt.retire_system(&lars, &board)), iso());
    rt.retire_system(&ian, &board).unwrap();

    // Reopen an area.
    let bob = who(&rt, "bob", &["area-authority"], at(10, 20));
    assert_eq!(
        refused(rt.may_reopen_area(&bob)),
        training_not_current("area-authority", &["permit-issuer"])
    );
    let ann = who(&rt, "ann", &["area-authority"], at(10, 20));
    rt.may_reopen_area(&ann).unwrap();
}

/// SR-CMP-005 / H31: a permit created under pack 0.4.0 (no courses)
/// carries no holder courses, and stays exempt from the holder gates after
/// 0.5.0 is activated: its untrained holder's work is requested and issued
/// (by an issuer trained as 0.5.0 requires), while a hot work created
/// after the activation is refused for the same holder.
#[test]
fn sr_cmp_005_permit_from_old_pack_stays_exempt_after_activation() {
    let mut rt = runtime_with(no_course_packs());
    create(&mut rt, "old", HOT, "carol", near_plant_room(), win(8, 12));
    rt.activate_packs(live_packs(), at(6, 30)).unwrap();
    current(&mut rt, "ivan", "permit-issuer");
    assert!(
        rt.permits
            .get(&pid("old"))
            .unwrap()
            .holder_requires
            .is_empty()
    );
    let carol = who(&rt, "carol", &["requester"], at(7, 0));
    go(&mut rt, &carol, "old", Transition::Request, at(7, 0)).unwrap();
    let bob = who(&rt, "bob", &["area-authority"], at(7, 30));
    go(&mut rt, &bob, "old", Transition::Approve, at(7, 30)).unwrap();
    let ivan = who(&rt, "ivan", &["issuer"], at(8, 0));
    assert_eq!(
        go(&mut rt, &ivan, "old", Transition::Issue, at(8, 0)).unwrap(),
        PermitState::Active
    );

    create(&mut rt, "new", HOT, "carol", near_plant_room(), win(8, 12));
    let r = go(&mut rt, &carol, "new", Transition::Request, at(8, 10));
    assert_eq!(refused(r), holder_not_current(&["hot-work"]));
}

/// Owner decision 2026-12-06, narrowed after the final review
/// (SR-CMP-004, spec §5.3): the admin's stand-in role counts only for the
/// named jobs, those that accepted the site admin before competency
/// (closing and reopening areas, for the area authority). Under a pack
/// where `area-authority` requires `permit-issuer`, an admin with that
/// course current and no area-authority grant is refused (`Forbidden`)
/// every other step naming the role: Approve, Reject, Cancel, Suspend and
/// Close, confirming the barrier, and making another's permit leave an
/// isolation (which never accepted the admin). It closes and reopens
/// areas; after its course lapses it still closes one but cannot reopen.
#[test]
fn sr_cmp_004_admin_stands_in_for_area_authority_only_in_named_jobs() {
    let mut rt = runtime_with(strict_packs());
    current(&mut rt, "ann", "permit-issuer");
    current(&mut rt, "ivan", "permit-issuer");
    current(&mut rt, "alice", "hot-work");
    // ada's permit-issuer lasts through 2026-11-23 only.
    train(
        &mut rt,
        "ada",
        "permit-issuer",
        day(2025, 1, 10),
        Some(day(2026, 11, 23)),
    );
    let forbidden = |roles: &[&str]| PermitError::Forbidden {
        needed: roles.iter().map(|r| role(r)).collect(),
    };
    let ada = |rt: &SiteRuntime, now| who(rt, "ada", &["site-admin"], now);
    let alice = who(&rt, "alice", &["requester"], at(7, 0));
    let ann = who(&rt, "ann", &["area-authority"], at(7, 0));
    let a = ada(&rt, at(7, 0));
    assert!(!a.roles.contains(&role("area-authority")));
    assert!(!a.held.contains(&role("area-authority")));
    assert!(a.in_named_job().roles.contains(&role("area-authority")));
    let office = space(&rt, OFFICE);

    // Requested: Approve and Reject refused; Approved: Cancel refused.
    create(&mut rt, "g1", GENERAL, "alice", office.clone(), win(13, 17));
    go(&mut rt, &alice, "g1", Transition::Request, at(7, 0)).unwrap();
    let r = go(&mut rt, &a, "g1", Transition::Approve, at(7, 1));
    assert_eq!(refused(r), forbidden(&["area-authority"]));
    let r = go(&mut rt, &a, "g1", Transition::Reject, at(7, 2));
    assert_eq!(refused(r), forbidden(&["area-authority"]));
    go(&mut rt, &ann, "g1", Transition::Approve, at(7, 3)).unwrap();
    let r = go(&mut rt, &a, "g1", Transition::Cancel, at(7, 4));
    assert_eq!(
        refused(r),
        forbidden(&["area-authority", "issuer", "requester"])
    );
    // Active: Suspend refused; AwaitingClose: Close refused.
    let ivan = who(&rt, "ivan", &["issuer"], at(13, 0));
    go(&mut rt, &ivan, "g1", Transition::Issue, at(13, 0)).unwrap();
    let suspend = Transition::Suspend {
        reason: "check".into(),
    };
    let a = ada(&rt, at(13, 10));
    let r = go(&mut rt, &a, "g1", suspend, at(13, 10));
    assert_eq!(refused(r), forbidden(&["area-authority", "issuer"]));
    assert_eq!(state(&rt, "g1"), PermitState::Active);
    let alice = who(&rt, "alice", &["requester"], at(13, 20));
    go(&mut rt, &alice, "g1", Transition::Complete, at(13, 20)).unwrap();
    let r = go(&mut rt, &a, "g1", Transition::Close, at(13, 30));
    assert_eq!(refused(r), forbidden(&["area-authority"]));
    assert_eq!(state(&rt, "g1"), PermitState::AwaitingClose);

    // The barrier: work at height beside approved work at height.
    let alice = who(&rt, "alice", &["requester"], at(7, 10));
    for id in ["w1", "wah"] {
        create(&mut rt, id, HEIGHT, "alice", office.clone(), win(8, 12));
    }
    go(&mut rt, &alice, "w1", Transition::Request, at(7, 10)).unwrap();
    go(&mut rt, &ann, "w1", Transition::Approve, at(7, 11)).unwrap();
    go(&mut rt, &alice, "wah", Transition::Request, at(7, 12)).unwrap();
    go(&mut rt, &ann, "wah", Transition::Approve, at(7, 13)).unwrap();
    let barrier = permo_core::ControlKindId::new("barrier-erected");
    assert!(
        rt.permits
            .get(&pid("wah"))
            .unwrap()
            .controls
            .iter()
            .any(|c| c.control.kind == barrier)
    );
    let a = ada(&rt, at(7, 14));
    let r = rt.confirm_control(&a, &pid("wah"), &barrier, at(7, 14));
    assert_eq!(refused(r), forbidden(&["area-authority"]));
    rt.confirm_control(&ann, &pid("wah"), &barrier, at(7, 15))
        .unwrap();

    // Leaving an isolation for another's permit never accepted the admin.
    verified_lv_board(&mut rt, "C1");
    rt.permit_create(
        pid("p3"),
        GENERAL,
        ActorId::new("alice"),
        office,
        win(12, 14),
        lv_board_isolated(),
    )
    .unwrap();
    let cert = CertificateId::new("C1");
    rt.join_isolation(&alice, &cert, &pid("p3")).unwrap();
    let a = ada(&rt, at(10, 10));
    let r = rt.leave_isolation(&a, &cert, &pid("p3"));
    assert_eq!(refused(r), forbidden(&["area-authority"]));

    // The named jobs: the admin closes and reopens areas while trained...
    let a = ada(&rt, at(14, 0));
    rt.may_close_area(&a).unwrap();
    rt.may_reopen_area(&a).unwrap();
    // ...and after the lapse still closes one, but cannot reopen it.
    let a = ada(&rt, next_day(0, 30));
    rt.may_close_area(&a).unwrap();
    assert_eq!(
        refused(rt.may_reopen_area(&a)),
        training_not_current("area-authority", &["permit-issuer"])
    );
}
