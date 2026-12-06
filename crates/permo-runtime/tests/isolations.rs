#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Isolations wired into the permit lifecycle (isolations design §5.2–§5.4).

use std::collections::BTreeSet;
use std::path::Path;

use chrono::{TimeZone, Utc};
use permo_core::{
    ActorId, CertificateId, Need, PermitId, PointId, ReasonCode, RoleId, SpaceId, SystemId,
    SystemNeed, TimeWindow, Timestamp,
};
use permo_mod_isolations::{CertificateState, IsolationError, IsolationPoint, System};
use permo_mod_permits::{ActorContext, PermitError, PermitState, Transition};
use permo_mod_zones::load_site_model;
use permo_pack::{
    PackSet, SignableAction, load_pack, load_pack_from_sources, load_vocabulary, read_pack_sources,
};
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
/// The 0.2.0 pack (no isolation rules), vendored for golden replays.
const FACILITY_0_2: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../permo-events/tests/golden/facility-maintenance"
);
const BUILDING: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scenarios/sites/demo-building.toml"
);

const ELEC: &str = "facility-maintenance/electrical-work";
const GAS: &str = "facility-maintenance/gas-line-work";
const HOT: &str = "facility-maintenance/hot-work";

fn packs(dir: &str) -> PackSet {
    let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
    PackSet::new(vec![load_pack(Path::new(dir)).unwrap()], &vocab, vec![]).unwrap()
}

fn runtime_with(dir: &str) -> SiteRuntime {
    let model = load_site_model(Path::new(BUILDING)).unwrap();
    SiteRuntime::new(model, packs(dir)).unwrap()
}

/// The 0.5.0 pack, with systems `lv-board` (two points) and `gas-supply`,
/// and alice trained to hold hot work.
fn runtime() -> SiteRuntime {
    let mut rt = runtime_with(FACILITY);
    train(&mut rt, "alice", &["hot-work"], at(6, 0));
    rt.define_system(&ian(), lv_board()).unwrap();
    rt.define_system(&ian(), gas_supply()).unwrap();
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
fn ian() -> ActorContext {
    actor("ian", "isolation-authority")
}
fn oscar() -> ActorContext {
    actor("oscar", "override-authority")
}

fn pid(s: &str) -> PermitId {
    PermitId::new(s)
}
fn cid(s: &str) -> CertificateId {
    CertificateId::new(s)
}
fn sid(s: &str) -> SystemId {
    SystemId::new(s)
}

fn point(id: &str, space: &str) -> IsolationPoint {
    IsolationPoint {
        id: PointId::new(id),
        name: id.to_uppercase(),
        space: SpaceId::new(space),
        method: "Open, lock and tag".into(),
    }
}

fn lv_board() -> System {
    System {
        id: sid("lv-board"),
        name: "LV board".into(),
        kind: "electrical".into(),
        serves: vec![SpaceId::new("L2-office"), SpaceId::new("L2-plant-room")],
        points: vec![point("b1", "L2-plant-room"), point("b2", "L2-office")],
        retired: false,
    }
}

fn gas_supply() -> System {
    System {
        id: sid("gas-supply"),
        name: "Gas supply".into(),
        kind: "process".into(),
        serves: vec![SpaceId::new("L2-plant-room")],
        points: vec![point("v1", "L2-plant-room")],
        retired: false,
    }
}

fn needs(system: &str, need: Need) -> Vec<SystemNeed> {
    vec![SystemNeed {
        system: sid(system),
        need,
    }]
}

fn space(rt: &SiteRuntime, id: &str) -> Shape {
    rt.model.space_shape(&SpaceId::new(id)).unwrap().clone()
}

/// A slab of L2 at x 15..16 — 5 m east of the L2 plant room (x 0..10).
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

fn go(rt: &mut SiteRuntime, who: &ActorContext, id: &str, t: Transition, now: Timestamp) {
    rt.permit_transition(who, &pid(id), t, now).unwrap();
}

fn state(rt: &SiteRuntime, id: &str) -> PermitState {
    rt.permits.get(&pid(id)).unwrap().state.clone()
}

fn cert_state(rt: &SiteRuntime, id: &str) -> CertificateState {
    rt.isolations().certificate(&cid(id)).unwrap().state.clone()
}

fn joined(rt: &SiteRuntime, id: &str) -> Vec<PermitId> {
    rt.isolations()
        .certificate(&cid(id))
        .unwrap()
        .joined
        .iter()
        .cloned()
        .collect()
}

/// An electrical permit in the L2 office needing `lv-board` isolated,
/// requested and approved.
fn elec_approved(rt: &mut SiteRuntime, id: &str) {
    let office = space(rt, "L2-office");
    rt.permit_create(
        pid(id),
        ELEC,
        ActorId::new("alice"),
        office,
        win(8, 12),
        needs("lv-board", Need::Isolated),
    )
    .unwrap();
    go(rt, &alice(), id, Transition::Request, at(7, 0));
    go(rt, &bob(), id, Transition::Approve, at(7, 10));
}

/// Certificate `c` over `systems`: planned, every point locked, verified.
fn verified(rt: &mut SiteRuntime, c: &str, systems: &[&str]) {
    rt.plan_isolation(&ian(), cid(c), systems.iter().map(|s| sid(s)).collect())
        .unwrap();
    let points: Vec<(SystemId, PointId)> = rt
        .isolations()
        .certificate(&cid(c))
        .unwrap()
        .points
        .iter()
        .map(|p| (p.system.clone(), p.point.clone()))
        .collect();
    for (s, p) in points {
        rt.lock_point(&ian(), &cid(c), &s, &p, at(7, 20)).unwrap();
    }
    rt.verify_isolation(&ian(), &cid(c), at(7, 30)).unwrap();
}

/// `elec_approved`, then joined to a fresh verified `c1` and issued.
fn elec_active(rt: &mut SiteRuntime, id: &str) {
    elec_approved(rt, id);
    verified(rt, "c1", &["lv-board"]);
    rt.join_isolation(&alice(), &cid("c1"), &pid(id)).unwrap();
    go(rt, &ivan(), id, Transition::Issue, at(8, 0));
    assert_eq!(state(rt, id), PermitState::Active);
}

#[test]
fn sr_iso_001_issue_refused_without_verified_isolation() {
    let mut rt = runtime();
    elec_approved(&mut rt, "elec");
    let refused = |rt: &mut SiteRuntime| {
        rt.permit_transition(&ivan(), &pid("elec"), Transition::Issue, at(8, 0))
            .unwrap_err()
    };
    let not_verified = RuntimeError::Permit(PermitError::IsolationNotVerified {
        systems: vec![sid("lv-board")],
    });

    // No certificate at all.
    assert_eq!(refused(&mut rt), not_verified);
    // Locked (Applied) but not verified: joining is refused, so is Issue.
    rt.plan_isolation(&ian(), cid("c1"), vec![sid("lv-board")])
        .unwrap();
    rt.lock_point(
        &ian(),
        &cid("c1"),
        &sid("lv-board"),
        &PointId::new("b1"),
        at(7, 20),
    )
    .unwrap();
    rt.lock_point(
        &ian(),
        &cid("c1"),
        &sid("lv-board"),
        &PointId::new("b2"),
        at(7, 21),
    )
    .unwrap();
    assert_eq!(cert_state(&rt, "c1"), CertificateState::Applied);
    assert!(matches!(
        rt.join_isolation(&alice(), &cid("c1"), &pid("elec")),
        Err(RuntimeError::Isolation(
            IsolationError::CertificateState { .. }
        ))
    ));
    assert_eq!(refused(&mut rt), not_verified);
    // Verified but not joined.
    rt.verify_isolation(&ian(), &cid("c1"), at(7, 30)).unwrap();
    assert_eq!(refused(&mut rt), not_verified);
    assert!(matches!(state(&rt, "elec"), PermitState::Approved { .. }));
    // Verified and joined: issued.
    rt.join_isolation(&alice(), &cid("c1"), &pid("elec"))
        .unwrap();
    go(&mut rt, &ivan(), "elec", Transition::Issue, at(8, 0));
    assert_eq!(state(&rt, "elec"), PermitState::Active);
}

/// A permit that left a Lost certificate while Suspended is no longer
/// covered: `Resume` is refused until it joins a fresh Verified one.
#[test]
fn sr_iso_001_resume_refused_without_verified_isolation() {
    let mut rt = runtime();
    elec_active(&mut rt, "elec");
    rt.report_isolation_lost(&bob(), &cid("c1"), "breaker found closed".into(), at(9, 0))
        .unwrap();
    rt.leave_isolation(&alice(), &cid("c1"), &pid("elec"))
        .unwrap();
    let err = rt
        .permit_transition(&ivan(), &pid("elec"), Transition::Resume, at(9, 30))
        .unwrap_err();
    assert_eq!(
        err,
        RuntimeError::Permit(PermitError::IsolationNotVerified {
            systems: vec![sid("lv-board")],
        })
    );
    assert!(matches!(
        state(&rt, "elec"),
        PermitState::Suspended {
            by_system: true,
            ..
        }
    ));
    verified(&mut rt, "c2", &["lv-board"]);
    rt.join_isolation(&alice(), &cid("c2"), &pid("elec"))
        .unwrap();
    go(&mut rt, &ivan(), "elec", Transition::Resume, at(9, 45));
    assert_eq!(state(&rt, "elec"), PermitState::Active);
}

#[test]
fn sr_iso_002_lost_isolation_suspends_joined() {
    let mut rt = runtime();
    elec_active(&mut rt, "elec");
    let suspended = rt
        .report_isolation_lost(&bob(), &cid("c1"), "breaker found closed".into(), at(9, 0))
        .unwrap();
    assert_eq!(suspended, vec![pid("elec")]);
    assert_eq!(
        state(&rt, "elec"),
        PermitState::Suspended {
            by_system: true,
            reason: "Isolation c1 reported lost: breaker found closed".into(),
        }
    );
    assert!(matches!(
        cert_state(&rt, "c1"),
        CertificateState::Lost { .. }
    ));
    // The join stays until the permit leaves.
    assert_eq!(joined(&rt, "c1"), vec![pid("elec")]);
}

#[test]
fn sr_iso_004_remove_refused_while_joined() {
    let mut rt = runtime();
    elec_active(&mut rt, "elec");
    let err = rt
        .remove_isolation(&ian(), &cid("c1"), at(9, 0))
        .unwrap_err();
    assert_eq!(
        err,
        RuntimeError::Isolation(IsolationError::PermitsJoined {
            certificate: cid("c1"),
            permits: vec![pid("elec")],
        })
    );
    assert_eq!(cert_state(&rt, "c1"), CertificateState::Verified);
    assert!(rt.site.held_systems().contains_key(&sid("lv-board")));
}

#[test]
fn sr_iso_005_report_lost_never_refused() {
    let mut rt = runtime();
    elec_active(&mut rt, "elec");
    assert_eq!(cert_state(&rt, "c1"), CertificateState::Verified);
    // A requester-only actor (no isolation or area role) may report it.
    let suspended = rt
        .report_isolation_lost(&carol(), &cid("c1"), "lock cut".into(), at(9, 0))
        .unwrap();
    assert_eq!(suspended, vec![pid("elec")]);
    assert!(matches!(
        cert_state(&rt, "c1"),
        CertificateState::Lost { ref by, .. } if by == &ActorId::new("carol")
    ));
    assert!(matches!(
        state(&rt, "elec"),
        PermitState::Suspended {
            by_system: true,
            ..
        }
    ));
    // Reporting it again is not refused either.
    rt.report_isolation_lost(&alice(), &cid("c1"), "again".into(), at(9, 5))
        .unwrap();
}

#[test]
fn resume_refused_while_joined_to_lost() {
    let mut rt = runtime();
    elec_active(&mut rt, "elec");
    rt.report_isolation_lost(&bob(), &cid("c1"), "breaker found closed".into(), at(9, 0))
        .unwrap();
    // A fresh certificate, verified and joined, does not help while the
    // permit is still joined to the lost one.
    verified(&mut rt, "c2", &["lv-board"]);
    rt.join_isolation(&alice(), &cid("c2"), &pid("elec"))
        .unwrap();
    let err = rt
        .permit_transition(&ivan(), &pid("elec"), Transition::Resume, at(9, 30))
        .unwrap_err();
    assert_eq!(
        err,
        RuntimeError::Permit(PermitError::JoinedToLostIsolation {
            certificates: vec![cid("c1")],
        })
    );
    // Leaving a Lost certificate is allowed while Suspended.
    rt.leave_isolation(&alice(), &cid("c1"), &pid("elec"))
        .unwrap();
    go(&mut rt, &ivan(), "elec", Transition::Resume, at(9, 31));
    assert_eq!(state(&rt, "elec"), PermitState::Active);
}

#[test]
fn leave_refused_while_active() {
    let mut rt = runtime();
    elec_active(&mut rt, "elec");
    assert_eq!(
        rt.leave_isolation(&alice(), &cid("c1"), &pid("elec")),
        Err(RuntimeError::Permit(PermitError::LeaveNotAllowed))
    );
    // Work complete (AwaitingClose): the area authority may leave for it.
    go(&mut rt, &alice(), "elec", Transition::Complete, at(10, 0));
    assert_eq!(
        rt.leave_isolation(&carol(), &cid("c1"), &pid("elec")),
        Err(RuntimeError::Permit(PermitError::Forbidden {
            needed: BTreeSet::from([RoleId::new("area-authority")]),
        }))
    );
    rt.leave_isolation(&bob(), &cid("c1"), &pid("elec"))
        .unwrap();
    assert!(joined(&rt, "c1").is_empty());
}

#[test]
fn isolation_commands_need_isolation_authority() {
    let mut rt = runtime();
    let forbidden = |r: Result<(), RuntimeError>| {
        assert!(
            matches!(r, Err(RuntimeError::Permit(PermitError::Forbidden { .. }))),
            "{r:?}"
        );
    };
    forbidden(rt.plan_isolation(&bob(), cid("c1"), vec![sid("lv-board")]));
    forbidden(rt.define_system(&alice(), lv_board()));
    forbidden(rt.retire_system(&alice(), &sid("lv-board")));
    // A site admin may, with the isolation training the pack requires of
    // that job (competency design §5.3).
    train(&mut rt, "sam", &["isolation-authorisation"], at(6, 0));
    let sam = rt.actor_context(
        &ActorId::new("sam"),
        BTreeSet::from([RoleId::new("site-admin")]),
        at(7, 0),
    );
    rt.plan_isolation(&sam, cid("c1"), vec![sid("lv-board")])
        .unwrap();
    forbidden(
        rt.lock_point(
            &bob(),
            &cid("c1"),
            &sid("lv-board"),
            &PointId::new("b1"),
            at(7, 0),
        )
        .map(|_| ()),
    );
    forbidden(rt.verify_isolation(&bob(), &cid("c1"), at(7, 0)));
    forbidden(
        rt.remove_isolation(&bob(), &cid("c1"), at(7, 0))
            .map(|_| ()),
    );
    // Only the permit holder joins.
    elec_approved(&mut rt, "elec");
    verified(&mut rt, "c2", &["lv-board"]);
    assert_eq!(
        rt.join_isolation(&carol(), &cid("c2"), &pid("elec")),
        Err(RuntimeError::NotHolder {
            permit: pid("elec")
        })
    );
    // Reporting a loss needs some role at the site.
    let nobody = ActorContext::new(ActorId::new("nobody"), BTreeSet::new());
    assert_eq!(
        rt.report_isolation_lost(&nobody, &cid("c2"), "x".into(), at(9, 0)),
        Err(RuntimeError::NoSiteRole)
    );
}

#[test]
fn create_refuses_unknown_and_retired_systems() {
    let mut rt = runtime();
    let office = space(&rt, "L2-office");
    let create = |rt: &mut SiteRuntime, id: &str, system: &str| {
        rt.permit_create(
            pid(id),
            ELEC,
            ActorId::new("alice"),
            office.clone(),
            win(8, 12),
            needs(system, Need::Isolated),
        )
    };
    assert_eq!(
        create(&mut rt, "p1", "no-such"),
        Err(RuntimeError::Isolation(IsolationError::UnknownSystem(sid(
            "no-such"
        ))))
    );
    rt.retire_system(&ian(), &sid("gas-supply")).unwrap();
    assert_eq!(
        create(&mut rt, "p1", "gas-supply"),
        Err(RuntimeError::Isolation(IsolationError::SystemRetired(sid(
            "gas-supply"
        ))))
    );
    assert!(rt.permits.get(&pid("p1")).is_none());
}

#[test]
fn sr_iso_006_request_refused_without_isolated_system() {
    let mut rt = runtime();
    let office = space(&rt, "L2-office");
    // Only a live need: still no isolated system.
    rt.permit_create(
        pid("elec"),
        ELEC,
        ActorId::new("alice"),
        office,
        win(8, 12),
        needs("lv-board", Need::Live),
    )
    .unwrap();
    assert_eq!(
        rt.permit_transition(&alice(), &pid("elec"), Transition::Request, at(7, 0)),
        Err(RuntimeError::Permit(PermitError::IsolationRequired))
    );
    assert_eq!(state(&rt, "elec"), PermitState::Draft);
}

#[test]
fn expired_permit_keeps_isolation() {
    let mut rt = runtime();
    elec_active(&mut rt, "elec");
    let changed = rt.tick(at(12, 0)).unwrap();
    assert_eq!(changed, vec![pid("elec")]);
    assert_eq!(state(&rt, "elec"), PermitState::Expired);
    assert_eq!(joined(&rt, "c1"), vec![pid("elec")]);
    assert!(matches!(
        rt.remove_isolation(&ian(), &cid("c1"), at(12, 5)),
        Err(RuntimeError::Isolation(
            IsolationError::PermitsJoined { .. }
        ))
    ));
    // Leaving is not allowed from Expired either (the crew may still be on
    // the equipment); closing releases it.
    assert_eq!(
        rt.leave_isolation(&alice(), &cid("c1"), &pid("elec")),
        Err(RuntimeError::Permit(PermitError::LeaveNotAllowed))
    );
    go(&mut rt, &bob(), "elec", Transition::Close, at(12, 10));
    assert!(joined(&rt, "c1").is_empty());
}

#[test]
fn override_refused_without_isolation() {
    let mut rt = runtime();
    // Hot work near the plant room makes gas-line work there Red.
    rt.permit_create(
        pid("hot"),
        HOT,
        ActorId::new("alice"),
        near_plant_room(),
        win(8, 12),
        vec![],
    )
    .unwrap();
    go(&mut rt, &alice(), "hot", Transition::Request, at(7, 0));
    go(&mut rt, &bob(), "hot", Transition::Approve, at(7, 5));
    go(&mut rt, &ivan(), "hot", Transition::Issue, at(8, 0));
    let plant = space(&rt, "L2-plant-room");
    rt.permit_create(
        pid("gas"),
        GAS,
        ActorId::new("alice"),
        plant,
        win(8, 12),
        needs("gas-supply", Need::Isolated),
    )
    .unwrap();
    go(&mut rt, &alice(), "gas", Transition::Request, at(8, 5));
    assert!(matches!(
        rt.permit_transition(&bob(), &pid("gas"), Transition::Approve, at(8, 10)),
        Err(RuntimeError::Permit(PermitError::Blocked(_)))
    ));
    let over = |rt: &mut SiteRuntime| {
        rt.override_permit(
            &oscar(),
            &pid("gas"),
            "gas leak".into(),
            "environmental-release".into(),
            60,
            at(9, 0),
        )
    };
    assert_eq!(
        over(&mut rt),
        Err(RuntimeError::Permit(PermitError::IsolationNotVerified {
            systems: vec![sid("gas-supply")],
        }))
    );
    assert_eq!(state(&rt, "gas"), PermitState::Requested);
    verified(&mut rt, "cg", &["gas-supply"]);
    rt.join_isolation(&alice(), &cid("cg"), &pid("gas"))
        .unwrap();
    let s = over(&mut rt).unwrap();
    assert!(matches!(s, PermitState::ActiveOverridden { .. }), "{s:?}");
}

#[test]
fn in_flight_permit_unaffected_by_isolation_required() {
    // Created (and one approved) under 0.2.0, which has no isolation rules.
    let mut rt = runtime_with(FACILITY_0_2);
    let office = space(&rt, "L2-office");
    for id in ["approved", "draft"] {
        rt.permit_create(
            pid(id),
            ELEC,
            ActorId::new("alice"),
            office.clone(),
            win(8, 12),
            vec![],
        )
        .unwrap();
    }
    go(&mut rt, &alice(), "approved", Transition::Request, at(7, 0));
    go(&mut rt, &bob(), "approved", Transition::Approve, at(7, 5));

    rt.activate_packs(packs(FACILITY), at(7, 10)).unwrap();

    // In flight: carry on as they are.
    go(&mut rt, &ivan(), "approved", Transition::Issue, at(8, 0));
    assert_eq!(state(&rt, "approved"), PermitState::Active);
    go(&mut rt, &alice(), "draft", Transition::Request, at(8, 1));
    assert_eq!(state(&rt, "draft"), PermitState::Requested);
    // New permits under 0.5.0 need an isolated system.
    rt.permit_create(
        pid("new"),
        ELEC,
        ActorId::new("alice"),
        office,
        win(8, 12),
        vec![],
    )
    .unwrap();
    assert_eq!(
        rt.permit_transition(&alice(), &pid("new"), Transition::Request, at(8, 2)),
        Err(RuntimeError::Permit(PermitError::IsolationRequired))
    );
}

#[test]
fn close_leaves_certificates() {
    let mut rt = runtime();
    elec_active(&mut rt, "elec");
    // A second permit joins in Approved, then is cancelled.
    elec_approved(&mut rt, "other");
    rt.join_isolation(&alice(), &cid("c1"), &pid("other"))
        .unwrap();
    assert_eq!(joined(&rt, "c1"), vec![pid("elec"), pid("other")]);
    // The certificates left are reported with the transition, so the
    // recording event can carry them (design §5.2: same event).
    let done = rt
        .permit_transition_leaving(&alice(), &pid("other"), Transition::Cancel, at(8, 30))
        .unwrap();
    assert_eq!(done.state, PermitState::Cancelled);
    assert_eq!(done.left, vec![cid("c1")]);
    assert_eq!(joined(&rt, "c1"), vec![pid("elec")]);

    go(&mut rt, &alice(), "elec", Transition::Complete, at(10, 0));
    go(&mut rt, &bob(), "elec", Transition::Close, at(10, 30));
    assert_eq!(state(&rt, "elec"), PermitState::Closed);
    assert!(joined(&rt, "c1").is_empty());
    rt.remove_isolation(&ian(), &cid("c1"), at(10, 40)).unwrap();
    assert_eq!(cert_state(&rt, "c1"), CertificateState::Removed);
    assert!(rt.site.held_systems().is_empty());
}

#[test]
fn live_permit_suspended_when_lock_applied() {
    let mut rt = runtime();
    let office = space(&rt, "L2-office");
    rt.permit_create(
        pid("live"),
        HOT,
        ActorId::new("alice"),
        office,
        win(8, 12),
        needs("lv-board", Need::Live),
    )
    .unwrap();
    go(&mut rt, &alice(), "live", Transition::Request, at(7, 0));
    go(&mut rt, &bob(), "live", Transition::Approve, at(7, 5));
    go(&mut rt, &ivan(), "live", Transition::Issue, at(8, 0));
    assert_eq!(state(&rt, "live"), PermitState::Active);

    rt.plan_isolation(&ian(), cid("c1"), vec![sid("lv-board")])
        .unwrap();
    // Planning alone holds nothing.
    assert_eq!(state(&rt, "live"), PermitState::Active);
    let outcomes = rt
        .lock_point(
            &ian(),
            &cid("c1"),
            &sid("lv-board"),
            &PointId::new("b1"),
            at(9, 0),
        )
        .unwrap();
    assert!(outcomes.iter().any(|o| o.decision.verdict.is_red()));
    assert!(matches!(
        state(&rt, "live"),
        PermitState::Suspended {
            by_system: true,
            ..
        }
    ));
    let decision = rt
        .permits
        .get(&pid("live"))
        .unwrap()
        .last_decision
        .clone()
        .unwrap();
    assert!(
        decision.reasons.iter().any(|r| r.code
            == ReasonCode::SystemLockedOut {
                system: sid("lv-board"),
                certificates: vec![cid("c1")],
            }),
        "{decision:?}"
    );
    // Removing the certificate clears the block; resuming is a human act.
    rt.remove_isolation(&ian(), &cid("c1"), at(9, 30)).unwrap();
    go(&mut rt, &ivan(), "live", Transition::Resume, at(9, 31));
    assert_eq!(state(&rt, "live"), PermitState::Active);
}

#[test]
fn joinable_and_leavable_follow_the_commands() {
    let mut rt = runtime();
    elec_approved(&mut rt, "elec");
    // Nothing to join yet: no Verified certificate.
    assert!(rt.joinable_certificates(&alice(), &pid("elec")).is_empty());
    verified(&mut rt, "c1", &["lv-board"]);
    verified(&mut rt, "c-gas", &["gas-supply"]);
    rt.plan_isolation(&ian(), cid("c-draft"), vec![sid("lv-board")])
        .unwrap();
    // Only the holder, only a Verified certificate covering a system the
    // permit needs isolated.
    assert_eq!(
        rt.joinable_certificates(&alice(), &pid("elec")),
        vec![cid("c1")]
    );
    assert!(rt.joinable_certificates(&bob(), &pid("elec")).is_empty());
    assert!(rt.leavable_certificates(&alice(), &pid("elec")).is_empty());
    rt.join_isolation(&alice(), &cid("c1"), &pid("elec"))
        .unwrap();
    assert!(rt.joinable_certificates(&alice(), &pid("elec")).is_empty());
    // Approved: the holder and an area authority may leave; others not.
    assert_eq!(
        rt.leavable_certificates(&alice(), &pid("elec")),
        vec![cid("c1")]
    );
    assert_eq!(
        rt.leavable_certificates(&bob(), &pid("elec")),
        vec![cid("c1")]
    );
    assert!(rt.leavable_certificates(&carol(), &pid("elec")).is_empty());
    // Active: no leaving, until the certificate is lost.
    go(&mut rt, &ivan(), "elec", Transition::Issue, at(8, 0));
    assert!(rt.leavable_certificates(&alice(), &pid("elec")).is_empty());
    rt.report_isolation_lost(&bob(), &cid("c1"), "breaker found closed".into(), at(9, 0))
        .unwrap();
    assert_eq!(
        rt.leavable_certificates(&alice(), &pid("elec")),
        vec![cid("c1")]
    );
    // Unknown permit: nothing.
    assert!(rt.joinable_certificates(&alice(), &pid("nope")).is_empty());
    assert!(rt.leavable_certificates(&alice(), &pid("nope")).is_empty());
}

/// The active pack, republished unchanged as 0.5.1 (a pack bump).
fn packs_0_3_1() -> PackSet {
    let mut sources = read_pack_sources(Path::new(FACILITY)).unwrap();
    let v = "version = \"0.5.0\"";
    assert!(sources["pack.toml"].contains(v));
    let manifest = sources["pack.toml"].replace(v, "version = \"0.5.1\"");
    sources.insert("pack.toml".into(), manifest);
    let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
    let pack = load_pack_from_sources(&sources).unwrap();
    assert_eq!(pack.manifest.version.to_string(), "0.5.1");
    PackSet::new(vec![pack], &vocab, vec![]).unwrap()
}

fn locked_out(systems: &[&str]) -> RuntimeError {
    RuntimeError::Permit(PermitError::SystemLockedOut {
        systems: systems.iter().map(|s| sid(s)).collect(),
    })
}

/// Probe A (ruling R14): live work on a system already locked out is Red
/// with `SystemLockedOut`, and an emergency override refuses to cover it —
/// so an isolated crew can then work on the system without a live crew
/// beside them.
#[test]
fn sr_iso_009_override_refused_for_locked_out_live_work() {
    let mut rt = runtime();
    let office = space(&rt, "L2-office");
    rt.permit_create(
        pid("live"),
        HOT,
        ActorId::new("alice"),
        office,
        win(8, 12),
        needs("lv-board", Need::Live),
    )
    .unwrap();
    go(&mut rt, &alice(), "live", Transition::Request, at(7, 0));
    rt.plan_isolation(&ian(), cid("c1"), vec![sid("lv-board")])
        .unwrap();
    rt.lock_point(
        &ian(),
        &cid("c1"),
        &sid("lv-board"),
        &PointId::new("b1"),
        at(7, 10),
    )
    .unwrap();
    let Err(RuntimeError::Permit(PermitError::Blocked(d))) =
        rt.permit_transition(&bob(), &pid("live"), Transition::Approve, at(7, 15))
    else {
        panic!("approve not blocked");
    };
    assert!(
        d.reasons
            .iter()
            .any(|r| matches!(r.code, ReasonCode::SystemLockedOut { .. })),
        "{d:?}"
    );
    // The UI offers no override, and the override itself is refused.
    assert!(!rt.can_override(&oscar(), &pid("live"), at(7, 20)));
    assert_eq!(
        rt.override_permit(
            &oscar(),
            &pid("live"),
            "urgent live test".into(),
            "environmental-release".into(),
            60,
            at(7, 20),
        ),
        Err(locked_out(&["lv-board"]))
    );
    assert_eq!(state(&rt, "live"), PermitState::Requested);
    // The isolation completes and an isolated crew starts; the live work
    // still cannot run.
    rt.lock_point(
        &ian(),
        &cid("c1"),
        &sid("lv-board"),
        &PointId::new("b2"),
        at(7, 21),
    )
    .unwrap();
    rt.verify_isolation(&ian(), &cid("c1"), at(7, 30)).unwrap();
    elec_approved(&mut rt, "elec");
    rt.join_isolation(&alice(), &cid("c1"), &pid("elec"))
        .unwrap();
    go(&mut rt, &ivan(), "elec", Transition::Issue, at(8, 0));
    assert_eq!(state(&rt, "elec"), PermitState::Active);
    assert_eq!(state(&rt, "live"), PermitState::Requested);
    assert!(!rt.can_override(&oscar(), &pid("live"), at(8, 5)));
}

/// Probe B (ruling R14): a permit overridden for an unrelated conflict that
/// needs a system live is suspended by the system as soon as that system
/// starts being held.
#[test]
fn sr_iso_009_lock_suspends_overridden_live_work() {
    let mut rt = runtime();
    // Hot work near the plant room makes gas-line work there Red.
    rt.permit_create(
        pid("hot"),
        HOT,
        ActorId::new("alice"),
        near_plant_room(),
        win(8, 12),
        vec![],
    )
    .unwrap();
    go(&mut rt, &alice(), "hot", Transition::Request, at(7, 0));
    go(&mut rt, &bob(), "hot", Transition::Approve, at(7, 5));
    go(&mut rt, &ivan(), "hot", Transition::Issue, at(8, 0));
    let plant = space(&rt, "L2-plant-room");
    rt.permit_create(
        pid("gas"),
        GAS,
        ActorId::new("alice"),
        plant,
        win(8, 12),
        vec![
            SystemNeed {
                system: sid("gas-supply"),
                need: Need::Isolated,
            },
            SystemNeed {
                system: sid("lv-board"),
                need: Need::Live,
            },
        ],
    )
    .unwrap();
    go(&mut rt, &alice(), "gas", Transition::Request, at(8, 5));
    // Not offered while the gas supply is not isolated and joined.
    assert!(!rt.can_override(&oscar(), &pid("gas"), at(8, 10)));
    verified(&mut rt, "cg", &["gas-supply"]);
    rt.join_isolation(&alice(), &cid("cg"), &pid("gas"))
        .unwrap();
    assert!(rt.can_override(&oscar(), &pid("gas"), at(8, 10)));
    let s = rt
        .override_permit(
            &oscar(),
            &pid("gas"),
            "gas leak".into(),
            "environmental-release".into(),
            60,
            at(8, 10),
        )
        .unwrap();
    assert!(matches!(s, PermitState::ActiveOverridden { .. }), "{s:?}");

    rt.plan_isolation(&ian(), cid("c-lv"), vec![sid("lv-board")])
        .unwrap();
    let outcomes = rt
        .lock_point(
            &ian(),
            &cid("c-lv"),
            &sid("lv-board"),
            &PointId::new("b1"),
            at(8, 20),
        )
        .unwrap();
    assert!(!outcomes.is_empty());
    let PermitState::Suspended { by_system, reason } = state(&rt, "gas") else {
        panic!("gas not suspended: {:?}", state(&rt, "gas"));
    };
    assert!(by_system);
    assert!(
        reason.contains("lv-board") && reason.contains("c-lv"),
        "{reason}"
    );
    // It cannot be overridden again while the system is held.
    assert!(!rt.can_override(&oscar(), &pid("gas"), at(8, 25)));
    assert_eq!(
        rt.override_permit(
            &oscar(),
            &pid("gas"),
            "gas leak".into(),
            "environmental-release".into(),
            60,
            at(8, 25),
        ),
        Err(locked_out(&["lv-board"]))
    );
}

/// Probe C (ruling R15): a permit created under a pack version that
/// requires isolation for its type stays required after a pack bump.
#[test]
fn sr_iso_006_request_refused_after_pack_bump() {
    let mut rt = runtime();
    let office = space(&rt, "L2-office");
    rt.permit_create(
        pid("elec"),
        ELEC,
        ActorId::new("alice"),
        office,
        win(8, 12),
        vec![],
    )
    .unwrap();
    rt.activate_packs(packs_0_3_1(), at(7, 0)).unwrap();
    assert_eq!(
        rt.permit_transition(&alice(), &pid("elec"), Transition::Request, at(7, 5)),
        Err(RuntimeError::Permit(PermitError::IsolationRequired))
    );
    assert_eq!(state(&rt, "elec"), PermitState::Draft);
}

/// Ruling R16: while any certificate is not Removed, the packs activated
/// must keep the isolation statements (a loss report, a leave and a removal
/// must stay signable).
#[test]
fn sr_iso_010_activation_keeps_isolation_statements() {
    let mut rt = runtime();
    rt.plan_isolation(&ian(), cid("c1"), vec![sid("lv-board")])
        .unwrap();
    assert!(matches!(
        rt.activate_packs(packs(FACILITY_0_2), at(7, 0)),
        Err(RuntimeError::IsolationStatementsMissing)
    ));
    // Unchanged: still the 0.5.0 pack.
    assert!(
        rt.site
            .packs()
            .statement(SignableAction::ReportIsolationLost)
            .is_some()
    );
    // A pack set that keeps them is fine.
    rt.activate_packs(packs_0_3_1(), at(7, 5)).unwrap();
    // Once every certificate is Removed, the statements may go.
    rt.remove_isolation(&ian(), &cid("c1"), at(7, 10)).unwrap();
    rt.activate_packs(packs(FACILITY_0_2), at(7, 15)).unwrap();
}
