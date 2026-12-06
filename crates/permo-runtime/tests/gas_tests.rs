#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Gas tests wired into permits and the site runtime (gas tests design
//! §5.2–§5.4): the evidence gate, unsafe-air re-checks and suspension, and
//! the override rules.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use chrono::{TimeZone, Utc};
use permo_core::{
    ActivityId, ActorId, CertificateId, ControlKindId, GasId, GasReportId, GasTestId, Need,
    OUTSIDE_ROOMS, PermitId, PointId, Reading, ReasonCode, RoleId, SpaceId, SystemId, SystemNeed,
    TimeWindow, Timestamp, WorkTypeId,
};
use permo_mod_gas_tests::GasError;
use permo_mod_isolations::{IsolationPoint, System};
use permo_mod_permits::{ActorContext, PermitError, PermitState, Transition};
use permo_mod_zones::load_site_model;
use permo_pack::{PackSet, load_pack, load_pack_from_sources, load_vocabulary, read_pack_sources};
use permo_runtime::testing::train;
use permo_runtime::{RuntimeError, SiteRuntime};
use permo_spatial::{Aabb, Shape, Vec3};

const VOCAB: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packs/_vocabulary/hazards.toml"
);
const FACILITY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packs/facility-maintenance"
);
/// The 0.3.0 pack (no gases; `gas-test` signature-confirmed), vendored for
/// golden replays.
const FACILITY_0_3: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../permo-events/tests/golden/facility-maintenance-v3"
);
/// The 0.4.0 pack (gases without `mark_floor`), vendored for golden
/// replays.
const FACILITY_0_4: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../permo-events/tests/golden/facility-maintenance-v4"
);
const BUILDING: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scenarios/sites/demo-building.toml"
);

const CONFINED: &str = "facility-maintenance/confined-space-entry";
const GAS: &str = "facility-maintenance/gas-line-work";
const HOT: &str = "facility-maintenance/hot-work";
const PLANT: &str = "L2-plant-room";
const OFFICE: &str = "L2-office";
const L1_PLANT: &str = "L1-plant-room";

fn packs(dir: &str) -> PackSet {
    let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
    PackSet::new(vec![load_pack(Path::new(dir)).unwrap()], &vocab, vec![]).unwrap()
}

fn runtime_with(dir: &str) -> SiteRuntime {
    let model = load_site_model(Path::new(BUILDING)).unwrap();
    SiteRuntime::new(model, packs(dir)).unwrap()
}

/// The 0.5.0 pack (gases; confined-space entry requires a gas test), with
/// alice trained to hold its hot work and confined-space entries.
fn runtime() -> SiteRuntime {
    let mut rt = runtime_with(FACILITY);
    train(
        &mut rt,
        "alice",
        &["hot-work", "confined-space-entry"],
        at(6, 0),
    );
    rt
}

fn at(h: u32, m: u32) -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 23, h, m, 0).unwrap()
}

fn win(h0: u32, h1: u32) -> TimeWindow {
    TimeWindow::new(at(h0, 0), Some(at(h1, 0))).unwrap()
}

fn actor(id: &str, role: &str) -> ActorContext {
    ActorContext::new(ActorId::new(id), BTreeSet::from([RoleId::new(role)]))
}

fn alice() -> ActorContext {
    actor("alice", "requester")
}
fn carol() -> ActorContext {
    actor("carol", "requester")
}
fn bob() -> ActorContext {
    actor("bob", "area-authority")
}
fn ivan() -> ActorContext {
    actor("ivan", "issuer")
}
fn gus() -> ActorContext {
    actor("gus", "gas-tester")
}
fn oscar() -> ActorContext {
    actor("oscar", "override-authority")
}

fn pid(s: &str) -> PermitId {
    PermitId::new(s)
}
fn sp(s: &str) -> SpaceId {
    SpaceId::new(s)
}
fn gas_test() -> ControlKindId {
    ControlKindId::new("gas-test")
}

fn space(rt: &SiteRuntime, id: &str) -> Shape {
    rt.model.space_shape(&sp(id)).unwrap().clone()
}

/// A slab of L2 at x 15..16, 5 m east of the L2 plant room (x 0..10):
/// within the reach of a flammable atmosphere there.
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

/// The L1 and L2 plant rooms (stacked, x 0..10, y 0..10) in one volume.
fn both_plant_rooms() -> Shape {
    Shape::Box(Aabb {
        min: Vec3 {
            x: 2.0,
            y: 2.0,
            z: 2.0,
        },
        max: Vec3 {
            x: 8.0,
            y: 8.0,
            z: 6.0,
        },
    })
}

/// The L2 plant room (x 0..10) and the unmapped L2 floor east of it, to
/// x 12.
fn plant_room_and_beyond() -> Shape {
    Shape::Box(Aabb {
        min: Vec3 {
            x: 5.0,
            y: 1.0,
            z: 4.5,
        },
        max: Vec3 {
            x: 12.0,
            y: 9.0,
            z: 7.5,
        },
    })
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

/// Flammable gas at 14 % LEL: a fail raising `flammable-atmosphere`.
fn flammable() -> BTreeMap<GasId, Reading> {
    readings(&[("o2", "20.9"), ("lel", "14"), ("h2s", "0"), ("co", "0")])
}

fn pass(rt: &mut SiteRuntime, space: &str, now: Timestamp) -> GasTestId {
    rt.record_gas_test(&gus(), &sp(space), clean(), "PID-7".into(), now)
        .unwrap()
}

fn fail(rt: &mut SiteRuntime, space: &str, now: Timestamp) -> GasTestId {
    rt.record_gas_test(&gus(), &sp(space), flammable(), "PID-7".into(), now)
        .unwrap()
}

fn go(rt: &mut SiteRuntime, who: &ActorContext, id: &str, t: Transition, now: Timestamp) {
    rt.permit_transition(who, &pid(id), t, now)
        .unwrap_or_else(|e| panic!("{id}: {e:?}"));
}

fn state(rt: &SiteRuntime, id: &str) -> PermitState {
    rt.permits.get(&pid(id)).unwrap().state.clone()
}

fn create(rt: &mut SiteRuntime, id: &str, ty: &str, volume: Shape, window: TimeWindow) {
    create_needing(rt, id, ty, volume, window, vec![]);
}

fn create_needing(
    rt: &mut SiteRuntime,
    id: &str,
    ty: &str,
    volume: Shape,
    window: TimeWindow,
    systems: Vec<SystemNeed>,
) {
    rt.permit_create(pid(id), ty, ActorId::new("alice"), volume, window, systems)
        .unwrap();
}

/// Requested and approved at 07:00 / 07:30.
fn approved(rt: &mut SiteRuntime, id: &str, ty: &str, volume: Shape) {
    create(rt, id, ty, volume, win(8, 12));
    go(rt, &alice(), id, Transition::Request, at(7, 0));
    go(rt, &bob(), id, Transition::Approve, at(7, 30));
}

/// Hot work next to the plant room, Active from 08:00.
fn hot_active(rt: &mut SiteRuntime) {
    approved(rt, "hot", HOT, near_plant_room());
    go(rt, &ivan(), "hot", Transition::Issue, at(8, 0));
    assert_eq!(state(rt, "hot"), PermitState::Active);
}

fn suspended_reason(rt: &SiteRuntime, id: &str) -> String {
    match state(rt, id) {
        PermitState::Suspended {
            by_system: true,
            reason,
        } => reason,
        other => panic!("{id}: expected suspended by the system, got {other:?}"),
    }
}

fn gas_control(rt: &SiteRuntime, id: &str) -> permo_mod_permits::AttachedControl {
    rt.permits
        .get(&pid(id))
        .unwrap()
        .controls
        .iter()
        .find(|c| c.control.kind == gas_test())
        .unwrap()
        .clone()
}

fn closure(rt: &mut SiteRuntime, area: &str, volume: Shape, now: Timestamp) {
    rt.close_area(
        ActivityId::new(area),
        "Closed".into(),
        volume,
        win(7, 12),
        now,
    )
    .unwrap();
}

fn override_(rt: &mut SiteRuntime, id: &str, now: Timestamp) -> Result<PermitState, RuntimeError> {
    rt.override_permit(
        &oscar(),
        &pid(id),
        "Burst main".into(),
        "asset-protection".into(),
        120,
        now,
    )
}

#[test]
fn sr_gas_001_issue_refused_without_covering_pass() {
    let mut rt = runtime();
    let volume = space(&rt, PLANT);
    approved(&mut rt, "cse", CONFINED, volume);
    let err = rt
        .permit_transition(&ivan(), &pid("cse"), Transition::Issue, at(8, 0))
        .unwrap_err();
    assert_eq!(
        err,
        RuntimeError::Permit(PermitError::ControlsNotConfirmed(vec![gas_test()]))
    );
    assert_eq!(state(&rt, "cse"), PermitState::Approved { blocked: false });

    // A pass of the plant room confirms the control as evidence.
    let id = pass(&mut rt, PLANT, at(8, 5));
    assert_eq!(id, GasTestId::new("GT-1"));
    let c = gas_control(&rt, "cse");
    assert_eq!(c.confirmed_by, Some(ActorId::new("gus")));
    assert_eq!(c.confirmed_at, Some(at(8, 5)));
    assert_eq!(c.valid_until, Some(at(10, 5)));
    go(&mut rt, &ivan(), "cse", Transition::Issue, at(8, 10));
    assert_eq!(state(&rt, "cse"), PermitState::Active);
}

#[test]
fn permit_spanning_untested_leaf_refused() {
    let mut rt = runtime();
    approved(&mut rt, "cse", CONFINED, both_plant_rooms());
    pass(&mut rt, PLANT, at(7, 45));
    let err = rt
        .permit_transition(&ivan(), &pid("cse"), Transition::Issue, at(8, 0))
        .unwrap_err();
    assert_eq!(
        err,
        RuntimeError::Permit(PermitError::ControlsNotConfirmed(vec![gas_test()]))
    );
    let evidence = rt.gas_evidence(&pid("cse"), at(8, 0)).unwrap();
    assert_eq!(evidence.missing, vec![sp(L1_PLANT)]);
    assert!(!evidence.satisfied());
    assert!(rt.gas_evidence(&pid("nope"), at(8, 0)).is_none());

    pass(&mut rt, L1_PLANT, at(8, 5));
    // The confirmer is the earliest-expiring covering pass's tester.
    let c = gas_control(&rt, "cse");
    assert_eq!(c.confirmed_at, Some(at(7, 45)));
    assert_eq!(c.valid_until, Some(at(9, 45)));
    go(&mut rt, &ivan(), "cse", Transition::Issue, at(8, 10));
}

#[test]
fn issue_refused_for_work_partly_outside_rooms() {
    let mut rt = runtime();
    approved(&mut rt, "cse", CONFINED, plant_room_and_beyond());
    // The plant room's pass covers the room, not the floor beyond it.
    pass(&mut rt, PLANT, at(7, 45));
    let err = rt
        .permit_transition(&ivan(), &pid("cse"), Transition::Issue, at(8, 0))
        .unwrap_err();
    assert_eq!(
        err,
        RuntimeError::Permit(PermitError::ControlsNotConfirmed(vec![gas_test()]))
    );
    let evidence = rt.gas_evidence(&pid("cse"), at(8, 0)).unwrap();
    assert_eq!(evidence.missing, vec![sp(OUTSIDE_ROOMS)]);
    assert_eq!(gas_control(&rt, "cse").confirmed_by, None);
    assert_eq!(state(&rt, "cse"), PermitState::Approved { blocked: false });
    // Nor can an override cover it.
    assert_eq!(
        rt.override_blocked(&oscar(), &pid("cse"), at(8, 0))
            .as_deref(),
        Some("Part of the work is outside the mapped rooms, where no gas test can cover it")
    );
}

#[test]
fn sr_gas_002_fail_suspends_sensitive_active_work_nearby() {
    let mut rt = runtime();
    hot_active(&mut rt);
    let id = fail(&mut rt, PLANT, at(9, 0));
    assert_eq!(id, GasTestId::new("GT-1"));
    let reason = suspended_reason(&rt, "hot");
    assert!(
        reason.contains("Flammable gas 14 % LEL in Level 2 plant room (test GT-1)"),
        "{reason}"
    );
    // The atmosphere is an activity on the site, not an area closure.
    let aid = ActivityId::new("atmosphere:L2-plant-room");
    assert!(rt.site.activity(&aid).is_some());
    assert!(rt.closed_areas().is_empty());
    // New hot work nearby is Red with the atmosphere reason.
    let d = rt.check(
        &WorkTypeId::new(HOT),
        near_plant_room(),
        win(9, 10),
        at(9, 1),
    );
    assert!(d.verdict.is_red(), "{d:?}");
    assert!(d.reasons.iter().any(|r| matches!(
        &r.code,
        ReasonCode::AtmosphereUnsafe { spaces, .. } if spaces == &vec![sp(PLANT)]
    )));
    // Resume stays refused until a pass clears the space.
    let err = rt
        .permit_transition(&ivan(), &pid("hot"), Transition::Resume, at(9, 10))
        .unwrap_err();
    assert!(
        matches!(err, RuntimeError::Permit(PermitError::Blocked(_))),
        "{err:?}"
    );
    pass(&mut rt, PLANT, at(9, 20));
    assert!(rt.site.activity(&aid).is_none());
    go(&mut rt, &ivan(), "hot", Transition::Resume, at(9, 30));
    assert_eq!(state(&rt, "hot"), PermitState::Active);
}

/// Pack 0.4.0 requires gas-line work to name a system it needs isolated:
/// `gas-supply` in the plant room, under the Verified certificate
/// `c-supply` the permit joins.
fn gas_line_active(rt: &mut SiteRuntime) {
    let ian = actor("ian", "isolation-authority");
    rt.define_system(
        &ian,
        System {
            id: SystemId::new("gas-supply"),
            name: "Gas supply".into(),
            kind: "process".into(),
            serves: vec![sp(PLANT)],
            points: vec![IsolationPoint {
                id: PointId::new("v1"),
                name: "Valve 1".into(),
                space: sp(PLANT),
                method: "Close, lock and tag".into(),
            }],
            retired: false,
        },
    )
    .unwrap();
    let c = CertificateId::new("c-supply");
    rt.plan_isolation(&ian, c.clone(), vec![SystemId::new("gas-supply")])
        .unwrap();
    rt.lock_point(
        &ian,
        &c,
        &SystemId::new("gas-supply"),
        &PointId::new("v1"),
        at(6, 0),
    )
    .unwrap();
    rt.verify_isolation(&ian, &c, at(6, 5)).unwrap();
    let volume = space(rt, PLANT);
    create_needing(
        rt,
        "gas",
        GAS,
        volume,
        win(8, 12),
        vec![SystemNeed {
            system: SystemId::new("gas-supply"),
            need: Need::Isolated,
        }],
    );
    rt.join_isolation(&alice(), &c, &pid("gas")).unwrap();
    go(rt, &alice(), "gas", Transition::Request, at(7, 0));
    go(rt, &bob(), "gas", Transition::Approve, at(7, 30));
    go(rt, &ivan(), "gas", Transition::Issue, at(8, 0));
    assert_eq!(state(rt, "gas"), PermitState::Active);
}

#[test]
fn gas_line_repair_continues_beside_fail() {
    let mut rt = runtime();
    gas_line_active(&mut rt);
    // Flammable gas in the plant room: gas-line work is not sensitive to it.
    fail(&mut rt, PLANT, at(9, 0));
    assert_eq!(state(&rt, "gas"), PermitState::Active);
    let d = rt.check(
        &WorkTypeId::new(HOT),
        near_plant_room(),
        win(9, 10),
        at(9, 1),
    );
    assert!(d.verdict.is_red(), "{d:?}");
    // Toxic gas is another matter: everyone breathes the room's air.
    rt.record_gas_test(
        &gus(),
        &sp(PLANT),
        readings(&[("o2", "20.9"), ("lel", "0"), ("h2s", "8"), ("co", "0")]),
        "PID-7".into(),
        at(9, 30),
    )
    .unwrap();
    let reason = suspended_reason(&rt, "gas");
    assert!(reason.contains("(test GT-2)"), "{reason}");
}

#[test]
fn sr_gas_004_fail_and_report_never_refused() {
    let mut rt = runtime();
    hot_active(&mut rt);
    // A requester-only actor reports gas on the whole level.
    let report = rt
        .report_gas(
            &carol(),
            &sp("L2"),
            vec![GasId::new("lel")],
            "Smell of gas by the lift".into(),
            at(9, 0),
        )
        .unwrap();
    assert_eq!(report, GasReportId::new("GR-1"));
    let reason = suspended_reason(&rt, "hot");
    assert!(
        reason.contains("Gas reported in Level 2 (report GR-1)"),
        "{reason}"
    );
    // A failing test while the permit's work was running is recorded too.
    rt.permit_transition(&ivan(), &pid("hot"), Transition::Resume, at(9, 5))
        .unwrap_err();
    assert_eq!(fail(&mut rt, PLANT, at(9, 10)), GasTestId::new("GT-1"));

    // Only malformed input, an unknown space or a caller without a site
    // role is refused.
    let nobody = ActorContext::new(ActorId::new("nobody"), BTreeSet::new());
    assert_eq!(
        rt.report_gas(
            &nobody,
            &sp(PLANT),
            vec![GasId::new("co")],
            String::new(),
            at(9, 20)
        ),
        Err(RuntimeError::NoSiteRole)
    );
    assert_eq!(
        rt.report_gas(
            &carol(),
            &sp("nowhere"),
            vec![GasId::new("co")],
            String::new(),
            at(9, 20)
        ),
        Err(RuntimeError::Gas(GasError::UnknownSpace(sp("nowhere"))))
    );
    assert!(matches!(
        rt.record_gas_test(&carol(), &sp(PLANT), clean(), "PID-7".into(), at(9, 20)),
        Err(RuntimeError::Permit(PermitError::Forbidden { .. }))
    ));
    assert_eq!(rt.gas().tests().len(), 1);
    assert_eq!(rt.gas().reports().len(), 1);
}

/// The L2 corridor: on level 2, outside both of its rooms and more than
/// the toxic reach (10 m) from either.
fn l2_corridor() -> Shape {
    Shape::Box(Aabb {
        min: Vec3 {
            x: 52.0,
            y: 20.0,
            z: 5.0,
        },
        max: Vec3 {
            x: 54.0,
            y: 22.0,
            z: 7.0,
        },
    })
}

fn report_h2s_on_l2(rt: &mut SiteRuntime) {
    rt.report_gas(
        &carol(),
        &sp("L2"),
        vec![GasId::new("h2s")],
        "Smell of eggs by the lifts".into(),
        at(9, 0),
    )
    .unwrap();
}

/// Competency design §5.4: an h2s report on L2 marks the level itself, so
/// hot work in its corridor, outside every room, is Red; a pass of the
/// level clears it. Under pack 0.4.0 (no `mark_floor`) it stays as before.
#[test]
fn sr_gas_013_floor_report_marks_unmodelled_floor() {
    let mut rt = runtime();
    let green = rt.check(&WorkTypeId::new(HOT), l2_corridor(), win(9, 10), at(8, 59));
    assert!(!green.verdict.is_red(), "{green:?}");
    report_h2s_on_l2(&mut rt);
    assert!(
        rt.site
            .activity(&ActivityId::new("atmosphere:L2"))
            .is_some()
    );
    let d = rt.check(&WorkTypeId::new(HOT), l2_corridor(), win(9, 10), at(9, 1));
    assert!(d.verdict.is_red(), "{d:?}");
    assert!(
        d.reasons.iter().any(|r| matches!(
            &r.code,
            ReasonCode::AtmosphereUnsafe { spaces, .. } if spaces == &vec![sp("L2")]
        )),
        "{d:?}"
    );
    // The rooms' passes leave the level marked; the level's own pass
    // clears it.
    pass(&mut rt, PLANT, at(9, 5));
    pass(&mut rt, OFFICE, at(9, 6));
    let d = rt.check(&WorkTypeId::new(HOT), l2_corridor(), win(9, 10), at(9, 7));
    assert!(d.verdict.is_red(), "{d:?}");
    assert_eq!(pass(&mut rt, "L2", at(9, 8)), GasTestId::new("GT-3"));
    assert!(
        rt.site
            .activity(&ActivityId::new("atmosphere:L2"))
            .is_none()
    );
    let d = rt.check(&WorkTypeId::new(HOT), l2_corridor(), win(9, 10), at(9, 9));
    assert!(!d.verdict.is_red(), "{d:?}");

    // Pack 0.4.0: the report marks the rooms only, and the level can't be
    // tested.
    let mut old = runtime_with(FACILITY_0_4);
    report_h2s_on_l2(&mut old);
    assert!(
        old.site
            .activity(&ActivityId::new("atmosphere:L2"))
            .is_none()
    );
    let d = old.check(&WorkTypeId::new(HOT), l2_corridor(), win(9, 10), at(9, 1));
    assert!(!d.verdict.is_red(), "{d:?}");
    assert_eq!(
        old.record_gas_test(&gus(), &sp("L2"), clean(), "PID-7".into(), at(9, 5)),
        Err(RuntimeError::Gas(GasError::UnknownSpace(sp("L2"))))
    );
}

/// A pass of the level never confirms a permit's gas-test control: the
/// rooms of its work still need their own passes.
#[test]
fn floor_pass_never_confirms_a_permit() {
    let mut rt = runtime();
    let volume = space(&rt, PLANT);
    approved(&mut rt, "cse", CONFINED, volume);
    pass(&mut rt, "L2", at(8, 0));
    pass(&mut rt, "building", at(8, 1));
    assert_eq!(gas_control(&rt, "cse").confirmed_by, None);
    let err = rt
        .permit_transition(&ivan(), &pid("cse"), Transition::Issue, at(8, 5))
        .unwrap_err();
    assert_eq!(
        err,
        RuntimeError::Permit(PermitError::ControlsNotConfirmed(vec![gas_test()]))
    );
    pass(&mut rt, PLANT, at(8, 6));
    go(&mut rt, &ivan(), "cse", Transition::Issue, at(8, 7));
    assert_eq!(state(&rt, "cse"), PermitState::Active);
}

#[test]
fn sr_gas_006_override_refused_without_gas_evidence() {
    let mut rt = runtime();
    let volume = space(&rt, PLANT);
    create(&mut rt, "cse", CONFINED, volume, win(8, 12));
    go(&mut rt, &alice(), "cse", Transition::Request, at(7, 0));
    // A closure makes the work Red: an override would normally cover that.
    let volume = space(&rt, PLANT);
    closure(&mut rt, "closed", volume, at(7, 10));
    assert!(!rt.can_override(&oscar(), &pid("cse"), at(7, 20)));
    assert_eq!(
        override_(&mut rt, "cse", at(7, 20)),
        Err(RuntimeError::Permit(PermitError::GasEvidenceMissing {
            spaces: vec![sp(PLANT)]
        }))
    );
    assert_eq!(state(&rt, "cse"), PermitState::Requested);

    // With a valid pass, the override covers the closure (but not the air).
    pass(&mut rt, PLANT, at(7, 30));
    assert!(rt.can_override(&oscar(), &pid("cse"), at(7, 40)));
    let s = override_(&mut rt, "cse", at(7, 40)).unwrap();
    assert!(matches!(s, PermitState::ActiveOverridden { .. }), "{s:?}");
}

#[test]
fn sr_gas_006_override_refused_in_unsafe_air() {
    let mut rt = runtime();
    create(&mut rt, "hot", HOT, near_plant_room(), win(8, 12));
    go(&mut rt, &alice(), "hot", Transition::Request, at(7, 0));
    fail(&mut rt, PLANT, at(7, 10));
    let err = rt
        .permit_transition(&bob(), &pid("hot"), Transition::Approve, at(7, 20))
        .unwrap_err();
    assert!(
        matches!(err, RuntimeError::Permit(PermitError::Blocked(_))),
        "{err:?}"
    );
    assert!(!rt.can_override(&oscar(), &pid("hot"), at(7, 30)));
    assert_eq!(
        override_(&mut rt, "hot", at(7, 30)),
        Err(RuntimeError::Permit(PermitError::AtmosphereUnsafe {
            spaces: vec![sp(PLANT)]
        }))
    );
    assert_eq!(state(&rt, "hot"), PermitState::Requested);
}

/// A slab inside the L2 office at x 20..21: hot work there throws sparks
/// 11 m, into the L2 plant room (x 0..10).
fn office_by_plant_room() -> Shape {
    Shape::Box(Aabb {
        min: Vec3 {
            x: 20.0,
            y: 0.0,
            z: 4.0,
        },
        max: Vec3 {
            x: 21.0,
            y: 10.0,
            z: 8.0,
        },
    })
}

#[test]
fn sr_gas_006_override_refused_for_matrix_gas_test_when_red() {
    let mut rt = runtime();
    // A confined-space entry Active in the plant room, with its pass.
    pass(&mut rt, PLANT, at(7, 0));
    let volume = space(&rt, PLANT);
    approved(&mut rt, "cse", CONFINED, volume);
    go(&mut rt, &ivan(), "cse", Transition::Issue, at(8, 0));
    // Hot work beside it in the never-tested office: the matrix makes it
    // conditional on a gas test, and a closure of the office makes it Red,
    // so the decision carries no controls.
    create(&mut rt, "hot", HOT, office_by_plant_room(), win(8, 12));
    go(&mut rt, &alice(), "hot", Transition::Request, at(8, 5));
    let office = space(&rt, OFFICE);
    closure(&mut rt, "closed", office, at(8, 6));
    assert!(
        rt.permits
            .get(&pid("hot"))
            .unwrap()
            .controls
            .iter()
            .all(|c| c.control.kind != gas_test())
    );
    let before = rt.permits.get(&pid("hot")).unwrap().clone();

    // The override still needs the gas test the matrix requires.
    assert!(!rt.can_override(&oscar(), &pid("hot"), at(8, 10)));
    assert_eq!(
        rt.override_blocked(&oscar(), &pid("hot"), at(8, 10))
            .as_deref(),
        Some("No passing gas test covers Level 2 office")
    );
    assert_eq!(
        override_(&mut rt, "hot", at(8, 10)),
        Err(RuntimeError::Permit(PermitError::GasEvidenceMissing {
            spaces: vec![sp(OFFICE)]
        }))
    );
    // A refused override changes nothing, the attachment included.
    assert_eq!(rt.permits.get(&pid("hot")).unwrap(), &before);

    // With a covering pass of the office, the override is granted, and the
    // control stays attached, confirmed by that pass.
    pass(&mut rt, OFFICE, at(8, 20));
    assert!(rt.can_override(&oscar(), &pid("hot"), at(8, 30)));
    assert_eq!(rt.override_blocked(&oscar(), &pid("hot"), at(8, 30)), None);
    let s = override_(&mut rt, "hot", at(8, 30)).unwrap();
    assert!(matches!(s, PermitState::ActiveOverridden { .. }), "{s:?}");
    assert_eq!(gas_control(&rt, "hot").confirmed_at, Some(at(8, 20)));
}

#[test]
fn sr_gas_006_fail_suspends_overridden_work() {
    let mut rt = runtime();
    create(&mut rt, "hot", HOT, near_plant_room(), win(8, 12));
    go(&mut rt, &alice(), "hot", Transition::Request, at(7, 0));
    closure(&mut rt, "closed", near_plant_room(), at(7, 10));
    let s = override_(&mut rt, "hot", at(8, 0)).unwrap();
    assert!(matches!(s, PermitState::ActiveOverridden { .. }), "{s:?}");
    fail(&mut rt, PLANT, at(8, 30));
    let reason = suspended_reason(&rt, "hot");
    assert!(
        reason.starts_with("override cannot cover unsafe air: ")
            && reason.contains("Flammable gas 14 % LEL in Level 2 plant room (test GT-1)"),
        "{reason}"
    );
}

#[test]
fn sr_gas_007_confined_space_requires_test_recorded_at_creation() {
    let mut rt = runtime_with(FACILITY_0_3);
    let volume = space(&rt, PLANT);
    create(&mut rt, "old", CONFINED, volume, win(8, 12));
    assert!(!rt.permits.get(&pid("old")).unwrap().gas_test_required);
    assert!(rt.permits.get(&pid("old")).unwrap().controls.is_empty());

    rt.activate_packs(packs(FACILITY), at(7, 0)).unwrap();
    // Still in flight, still not required: issued with no gas test.
    go(&mut rt, &alice(), "old", Transition::Request, at(7, 10));
    go(&mut rt, &bob(), "old", Transition::Approve, at(7, 20));
    go(&mut rt, &ivan(), "old", Transition::Issue, at(8, 0));
    assert_eq!(state(&rt, "old"), PermitState::Active);
    assert!(!rt.permits.get(&pid("old")).unwrap().gas_test_required);

    // Created under 0.4.0: required, with the control from creation.
    let volume = space(&rt, OFFICE);
    create(&mut rt, "new", CONFINED, volume, win(8, 12));
    let new = rt.permits.get(&pid("new")).unwrap();
    assert!(new.gas_test_required);
    assert_eq!(new.controls.len(), 1);
    assert_eq!(gas_control(&rt, "new").confirmed_by, None);
}

#[test]
fn sr_gas_009_expiry_suspends_active_and_overridden() {
    let mut rt = runtime();
    // Active, relying on a pass of the plant room until 10:00.
    pass(&mut rt, PLANT, at(8, 0));
    let volume = space(&rt, PLANT);
    approved(&mut rt, "cse", CONFINED, volume);
    go(&mut rt, &ivan(), "cse", Transition::Issue, at(8, 10));
    // Overridden past a closure, relying on a pass of the office until 10:00.
    pass(&mut rt, OFFICE, at(8, 0));
    let volume = space(&rt, OFFICE);
    create(&mut rt, "ovr", CONFINED, volume, win(8, 12));
    go(&mut rt, &alice(), "ovr", Transition::Request, at(8, 1));
    let volume = space(&rt, OFFICE);
    closure(&mut rt, "closed", volume, at(8, 2));
    rt.permit_transition(&bob(), &pid("ovr"), Transition::Approve, at(8, 3))
        .unwrap_err();
    let s = override_(&mut rt, "ovr", at(8, 5)).unwrap();
    assert!(matches!(s, PermitState::ActiveOverridden { .. }), "{s:?}");

    assert!(rt.tick(at(9, 59)).unwrap().is_empty());
    assert_eq!(state(&rt, "cse"), PermitState::Active);
    // A pass whose valid_until equals now is not evidence.
    let changed = rt.tick(at(10, 0)).unwrap();
    assert_eq!(changed, vec![pid("cse"), pid("ovr")]);
    for id in ["cse", "ovr"] {
        assert_eq!(suspended_reason(&rt, id), "control expired: gas-test");
        assert_eq!(gas_control(&rt, id).confirmed_by, None);
    }
}

/// The 0.5.0 pack without its gases (and so without the evidence link),
/// republished as 0.5.1; the statements stay.
fn packs_without_gases() -> PackSet {
    let mut sources = read_pack_sources(Path::new(FACILITY)).unwrap();
    sources.remove("gases.toml");
    let controls = sources["controls.toml"].replace("evidence = \"gas-test\"\n", "");
    sources.insert("controls.toml".into(), controls);
    let types = sources["permit_types.toml"].replace("gas_test = \"required\"\n", "");
    sources.insert("permit_types.toml".into(), types);
    let manifest = sources["pack.toml"].replace("version = \"0.5.0\"", "version = \"0.5.1\"");
    sources.insert("pack.toml".into(), manifest);
    let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
    let pack = load_pack_from_sources(&sources).unwrap();
    assert!(pack.gases.is_empty());
    PackSet::new(vec![pack], &vocab, vec![]).unwrap()
}

#[test]
fn sr_gas_010_activation_keeps_gas_statements_while_unsafe() {
    let mut rt = runtime();
    fail(&mut rt, PLANT, at(7, 0));
    for set in [packs(FACILITY_0_3), packs_without_gases()] {
        assert_eq!(
            rt.activate_packs(set, at(7, 10)),
            Err(RuntimeError::GasStatementsRequired)
        );
        assert_eq!(rt.site.packs().refs(), packs(FACILITY).refs());
    }
    // Once a pass clears the space, the gases may go.
    pass(&mut rt, PLANT, at(7, 20));
    rt.activate_packs(packs_without_gases(), at(7, 30)).unwrap();
}

#[test]
fn activation_refuses_two_gas_packs() {
    let mut rt = runtime();
    let mut sources = read_pack_sources(Path::new(FACILITY)).unwrap();
    let manifest = sources["pack.toml"].replace(
        "id = \"facility-maintenance\"",
        "id = \"other-maintenance\"",
    );
    assert_ne!(manifest, sources["pack.toml"]);
    sources.insert("pack.toml".into(), manifest);
    let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
    let two = PackSet::new(
        vec![
            load_pack(Path::new(FACILITY)).unwrap(),
            load_pack_from_sources(&sources).unwrap(),
        ],
        &vocab,
        vec![],
    )
    .unwrap();
    assert_eq!(
        rt.activate_packs(two, at(7, 0)),
        Err(RuntimeError::GasPacksConflict)
    );
    assert_eq!(rt.site.packs().refs(), packs(FACILITY).refs());
}

#[test]
fn confirm_refused_for_evidence_control() {
    let mut rt = runtime();
    let volume = space(&rt, PLANT);
    approved(&mut rt, "cse", CONFINED, volume);
    assert_eq!(
        rt.confirm_control(&gus(), &pid("cse"), &gas_test(), at(7, 40)),
        Err(RuntimeError::Permit(PermitError::EvidenceLinked))
    );
    assert_eq!(gas_control(&rt, "cse").confirmed_by, None);
    assert!(
        rt.confirmable_controls(&gus(), &pid("cse"), at(7, 40))
            .is_empty()
    );
}

#[test]
fn signature_confirmed_control_kept_until_expiry() {
    let mut rt = runtime_with(FACILITY_0_3);
    let volume = space(&rt, PLANT);
    approved(&mut rt, "cse", CONFINED, volume);
    rt.confirm_control(&gus(), &pid("cse"), &gas_test(), at(7, 45))
        .unwrap();
    rt.activate_packs(packs(FACILITY), at(7, 50)).unwrap();
    // Still confirmed by the signature, though no test covers the room.
    let c = gas_control(&rt, "cse");
    assert_eq!(c.confirmed_by, Some(ActorId::new("gus")));
    assert_eq!(c.valid_until, Some(at(9, 45)));
    go(&mut rt, &ivan(), "cse", Transition::Issue, at(8, 0));
    assert!(rt.tick(at(9, 0)).unwrap().is_empty());
    assert_eq!(state(&rt, "cse"), PermitState::Active);
    assert_eq!(
        gas_control(&rt, "cse").confirmed_by,
        Some(ActorId::new("gus"))
    );
    // After that only test evidence counts.
    assert_eq!(rt.tick(at(9, 45)).unwrap(), vec![pid("cse")]);
    assert_eq!(suspended_reason(&rt, "cse"), "control expired: gas-test");
    pass(&mut rt, PLANT, at(9, 50));
    go(&mut rt, &ivan(), "cse", Transition::Resume, at(9, 55));
    assert_eq!(state(&rt, "cse"), PermitState::Active);
}

/// Oxygen at 25 %: a fail raising `oxygen-enrichment`, to which a
/// confined-space entry is not sensitive (so no Red), but the space is
/// Unsafe.
fn enriched() -> BTreeMap<GasId, Reading> {
    readings(&[("o2", "25"), ("lel", "0"), ("h2s", "0"), ("co", "0")])
}

#[test]
fn legacy_signature_ignored_in_unsafe_air() {
    let mut rt = runtime_with(FACILITY_0_3);
    let volume = space(&rt, PLANT);
    approved(&mut rt, "cse", CONFINED, volume.clone());
    create(&mut rt, "run", CONFINED, volume, win(8, 12));
    go(&mut rt, &alice(), "run", Transition::Request, at(7, 0));
    go(&mut rt, &bob(), "run", Transition::Approve, at(7, 30));
    for id in ["cse", "run"] {
        rt.confirm_control(&gus(), &pid(id), &gas_test(), at(7, 45))
            .unwrap();
    }
    rt.activate_packs(packs(FACILITY), at(7, 50)).unwrap();
    go(&mut rt, &ivan(), "run", Transition::Issue, at(7, 55));
    // The plant room's air turns unsafe: the 0.3.0 signatures, still in
    // date, no longer stand.
    rt.record_gas_test(&gus(), &sp(PLANT), enriched(), "PID-7".into(), at(8, 0))
        .unwrap();
    assert_eq!(
        suspended_reason(&rt, "run"),
        "gas test no longer valid: L2-plant-room"
    );
    for id in ["cse", "run"] {
        assert_eq!(gas_control(&rt, id).confirmed_by, None, "{id}");
    }
    assert_eq!(
        rt.permit_transition(&ivan(), &pid("cse"), Transition::Issue, at(8, 5)),
        Err(RuntimeError::Permit(PermitError::ControlsNotConfirmed(
            vec![gas_test()]
        )))
    );
    // A pass clears the space and is evidence again.
    pass(&mut rt, PLANT, at(8, 10));
    go(&mut rt, &ivan(), "cse", Transition::Issue, at(8, 15));
    assert_eq!(gas_control(&rt, "cse").confirmed_at, Some(at(8, 10)));
}

#[test]
fn evidence_lost_suspends_active_permit() {
    let mut rt = runtime();
    pass(&mut rt, PLANT, at(7, 45));
    let volume = space(&rt, PLANT);
    approved(&mut rt, "cse", CONFINED, volume);
    go(&mut rt, &ivan(), "cse", Transition::Issue, at(8, 0));
    // An incomplete test changes nothing.
    rt.record_gas_test(
        &gus(),
        &sp(PLANT),
        readings(&[("o2", "20.9")]),
        "PID-7".into(),
        at(8, 30),
    )
    .unwrap();
    assert_eq!(state(&rt, "cse"), PermitState::Active);
    // Oxygen enrichment: the entry is not sensitive to it, so no Red; but
    // the space is Unsafe, so the pass is no longer evidence.
    rt.record_gas_test(
        &gus(),
        &sp(PLANT),
        readings(&[("o2", "25"), ("lel", "0"), ("h2s", "0"), ("co", "0")]),
        "PID-7".into(),
        at(9, 0),
    )
    .unwrap();
    assert_eq!(
        suspended_reason(&rt, "cse"),
        "gas test no longer valid: L2-plant-room"
    );
    assert_eq!(gas_control(&rt, "cse").confirmed_by, None);
}

#[test]
fn reopen_refuses_atmosphere_activities() {
    let mut rt = runtime();
    fail(&mut rt, PLANT, at(7, 0));
    let aid = ActivityId::new("atmosphere:L2-plant-room");
    assert_eq!(
        rt.reopen_area(&aid, at(7, 10)),
        Err(RuntimeError::UnknownArea(aid.clone()))
    );
    assert!(rt.site.activity(&aid).is_some());
    assert!(rt.closed_areas().is_empty());
}

#[test]
fn non_evidence_control_expiry_keeps_override() {
    let mut rt = runtime();
    create(&mut rt, "hot", HOT, near_plant_room(), win(8, 12));
    go(&mut rt, &alice(), "hot", Transition::Request, at(5, 0));
    // A fire watch confirmed until 09:30, then an override until 10:00.
    rt.confirm_control(
        &actor("fran", "fire-watch"),
        &pid("hot"),
        &ControlKindId::new("fire-watch"),
        at(5, 30),
    )
    .unwrap();
    closure(&mut rt, "closed", near_plant_room(), at(7, 10));
    override_(&mut rt, "hot", at(8, 0)).unwrap();
    assert!(rt.tick(at(9, 30)).unwrap().is_empty());
    assert!(matches!(
        state(&rt, "hot"),
        PermitState::ActiveOverridden { .. }
    ));
}

/// sr_gas_009's setup: `cse` Active and `ovr` ActiveOverridden, each
/// relying on a pass valid until 10:00.
fn active_and_overridden_until_ten(rt: &mut SiteRuntime) {
    pass(rt, PLANT, at(8, 0));
    let volume = space(rt, PLANT);
    approved(rt, "cse", CONFINED, volume);
    go(rt, &ivan(), "cse", Transition::Issue, at(8, 10));
    pass(rt, OFFICE, at(8, 0));
    let volume = space(rt, OFFICE);
    create(rt, "ovr", CONFINED, volume.clone(), win(8, 12));
    go(rt, &alice(), "ovr", Transition::Request, at(8, 1));
    closure(rt, "closed", volume, at(8, 2));
    override_(rt, "ovr", at(8, 5)).unwrap();
}

#[test]
fn sr_gas_009_expiry_suspends_when_a_command_lands_before_the_tick() {
    let mut rt = runtime();
    active_and_overridden_until_ten(&mut rt);
    // An unrelated command at 10:00, before any tick.
    create(&mut rt, "other", HOT, far_away(), win(10, 12));
    go(&mut rt, &alice(), "other", Transition::Request, at(10, 0));
    assert_eq!(
        suspended_reason(&rt, "cse"),
        "gas test no longer valid: L2-plant-room"
    );
    assert_eq!(
        suspended_reason(&rt, "ovr"),
        "gas test no longer valid: L2-office"
    );
    rt.tick(at(10, 1)).unwrap();
    assert!(matches!(state(&rt, "ovr"), PermitState::Suspended { .. }));
}

/// Hot work in the L3 roof access, far from everything else.
fn far_away() -> Shape {
    Shape::Box(Aabb {
        min: Vec3 {
            x: 49.0,
            y: 24.0,
            z: 9.0,
        },
        max: Vec3 {
            x: 50.0,
            y: 25.0,
            z: 10.0,
        },
    })
}

/// Hot work at x 21..22 of the L2 office (sparks reach 11 m), overridden
/// at 08:10 past a closure of its own area (Red, so its decision lists no
/// controls) before any confined-space entry is planned; then an entry in
/// the L2 plant room (x 0..10, passed at 07:00 until 09:00) is issued
/// beside it at 08:15.
fn overridden_hot_work_then_entry_beside_it(rt: &mut SiteRuntime) {
    pass(rt, PLANT, at(7, 0));
    let hot = office_by_plant_room();
    create(rt, "hot", HOT, hot.clone(), win(8, 12));
    go(rt, &alice(), "hot", Transition::Request, at(8, 5));
    closure(rt, "closed", hot, at(8, 6));
    override_(rt, "hot", at(8, 10)).unwrap();
    assert!(
        rt.permits
            .get(&pid("hot"))
            .unwrap()
            .controls
            .iter()
            .all(|c| c.control.kind != gas_test())
    );
    let volume = space(rt, PLANT);
    create(rt, "cse", CONFINED, volume, win(8, 12));
    go(rt, &alice(), "cse", Transition::Request, at(8, 11));
    go(rt, &bob(), "cse", Transition::Approve, at(8, 12));
    go(rt, &ivan(), "cse", Transition::Issue, at(8, 15));
}

#[test]
fn overridden_work_gaining_an_evidence_control_is_suspended() {
    let mut rt = runtime();
    overridden_hot_work_then_entry_beside_it(&mut rt);
    // The entry's issue made the matrix require a gas test of the
    // overridden hot work. It is still Red (the closure), but an override
    // never covers gas: the office was never tested, so it is suspended at
    // that command, the closure still in place.
    assert!(rt.site.activity(&ActivityId::new("closed")).is_some());
    assert_eq!(gas_control(&rt, "hot").confirmed_by, None);
    assert_eq!(
        suspended_reason(&rt, "hot"),
        "gas test no longer valid: L2-office"
    );
}

#[test]
fn overridden_work_keeps_running_beside_a_new_entry_with_a_covering_pass() {
    let mut rt = runtime();
    pass(&mut rt, OFFICE, at(7, 30));
    overridden_hot_work_then_entry_beside_it(&mut rt);
    assert!(matches!(
        state(&rt, "hot"),
        PermitState::ActiveOverridden { .. }
    ));
    // The control is attached and confirmed by the office pass, so it
    // suspends the work when that pass runs out (09:30).
    assert_eq!(gas_control(&rt, "hot").valid_until, Some(at(9, 30)));
    rt.tick(at(9, 30)).unwrap();
    assert!(matches!(
        state(&rt, "hot"),
        PermitState::Suspended {
            by_system: true,
            ..
        }
    ));
}

#[test]
fn resume_attaching_evidence_control_uses_a_valid_pass() {
    let mut rt = runtime();
    // Hot work in the office, Active, then suspended by a person.
    let hot = Shape::Box(Aabb {
        min: Vec3 {
            x: 30.0,
            y: 0.0,
            z: 4.0,
        },
        max: Vec3 {
            x: 31.0,
            y: 10.0,
            z: 8.0,
        },
    });
    approved(&mut rt, "hot", HOT, hot);
    go(&mut rt, &ivan(), "hot", Transition::Issue, at(8, 0));
    go(
        &mut rt,
        &bob(),
        "hot",
        Transition::Suspend {
            reason: "break".into(),
        },
        at(8, 10),
    );
    // A confined-space entry starts beside it, with a pass of the office.
    pass(&mut rt, OFFICE, at(8, 20));
    let entry = Shape::Box(Aabb {
        min: Vec3 {
            x: 26.0,
            y: 0.0,
            z: 4.0,
        },
        max: Vec3 {
            x: 28.0,
            y: 2.0,
            z: 8.0,
        },
    });
    create(&mut rt, "cse", CONFINED, entry, win(8, 12));
    go(&mut rt, &alice(), "cse", Transition::Request, at(8, 21));
    go(&mut rt, &bob(), "cse", Transition::Approve, at(8, 22));
    go(&mut rt, &ivan(), "cse", Transition::Issue, at(8, 23));
    assert!(
        rt.permits
            .get(&pid("hot"))
            .unwrap()
            .controls
            .iter()
            .all(|c| c.control.kind != gas_test())
    );
    // Resume attaches gas-test itself and succeeds on the first try.
    go(&mut rt, &ivan(), "hot", Transition::Resume, at(8, 30));
    assert_eq!(state(&rt, "hot"), PermitState::Active);
    assert_eq!(gas_control(&rt, "hot").confirmed_at, Some(at(8, 20)));
}

/// Every permit, in id order.
fn all_permits(rt: &SiteRuntime) -> Vec<permo_mod_permits::Permit> {
    rt.permits.permits().cloned().collect()
}

#[test]
fn refused_transition_leaves_state_unchanged() {
    let mut rt = runtime();
    active_and_overridden_until_ten(&mut rt);
    approved(&mut rt, "far", HOT, far_away());
    // At 10:00 both passes have expired: `cse` and `ovr` have lost their
    // evidence, but no command has synced it yet.
    let before = all_permits(&rt);
    let activities: Vec<_> = rt.site.activities().cloned().collect();
    // An unauthorised Issue, an invalid Complete, an Issue of a running
    // permit and a refused override (`cse` is Active): each is refused
    // and leaves every permit exactly as it was (ruling T3-c).
    let refusals = [
        rt.permit_transition(&alice(), &pid("far"), Transition::Issue, at(10, 0)),
        rt.permit_transition(&alice(), &pid("far"), Transition::Complete, at(10, 0)),
        rt.permit_transition(&ivan(), &pid("cse"), Transition::Issue, at(10, 0)),
        override_(&mut rt, "cse", at(10, 0)),
        override_(&mut rt, "far", at(10, 0)),
    ];
    for r in refusals {
        assert!(r.is_err(), "{r:?}");
        assert_eq!(all_permits(&rt), before);
    }
    assert!(rt.site.activities().cloned().eq(activities));
    assert_eq!(state(&rt, "cse"), PermitState::Active);
    // The next accepted command syncs it.
    create(&mut rt, "next", HOT, far_away(), win(10, 12));
    go(&mut rt, &alice(), "next", Transition::Request, at(10, 0));
    assert_eq!(
        suspended_reason(&rt, "cse"),
        "gas test no longer valid: L2-plant-room"
    );
}

#[test]
fn signed_evidence_control_expiry_suspends_at_the_next_command() {
    let mut rt = runtime_with(FACILITY_0_3);
    let volume = space(&rt, PLANT);
    approved(&mut rt, "cse", CONFINED, volume);
    rt.confirm_control(&gus(), &pid("cse"), &gas_test(), at(7, 45))
        .unwrap();
    rt.activate_packs(packs(FACILITY), at(7, 50)).unwrap();
    // Hot work created under pack 0.5.0 needs its holder trained.
    train(&mut rt, "alice", &["hot-work"], at(7, 50));
    go(&mut rt, &ivan(), "cse", Transition::Issue, at(8, 0));
    // The signature stands until 09:45; an unrelated command after that,
    // before any tick, suspends the entry (no covering pass either).
    create(&mut rt, "other", HOT, far_away(), win(10, 12));
    go(&mut rt, &alice(), "other", Transition::Request, at(9, 40));
    assert_eq!(state(&rt, "cse"), PermitState::Active);
    create(&mut rt, "another", HOT, far_away(), win(10, 12));
    go(&mut rt, &alice(), "another", Transition::Request, at(9, 45));
    assert_eq!(
        suspended_reason(&rt, "cse"),
        "gas test no longer valid: L2-plant-room"
    );
    // The signature itself is kept, expired.
    assert_eq!(
        gas_control(&rt, "cse").confirmed_by,
        Some(ActorId::new("gus"))
    );
}
