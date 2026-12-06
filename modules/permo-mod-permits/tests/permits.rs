#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use std::collections::BTreeSet;
use std::path::Path;

use chrono::{TimeZone, Utc};
use permo_core::{
    ActivityId, ActorId, ControlKindId, CourseId, ModuleId, Need, PermitId, RoleId, SiteId,
    SpaceId, SystemId, SystemNeed, TimeWindow, Timestamp, Verdict, WorkTypeId,
};
use permo_engine::{CheckRequest, Engine, Site};
use permo_mod_conflicts::ConflictsModule;
use permo_mod_permits::{
    ActorContext, Override, OverrideOrigin, PendingHandover, PermitBook, PermitError, PermitState,
    PermitsModule, Transition,
};
use permo_mod_zones::{SiteModel, closure_activity, load_site_model};
use permo_module::{Module, ModuleRegistry};
use permo_pack::{PackSet, TransitionName, load_pack, load_vocabulary};
use permo_spatial::{Aabb, Shape, Vec3};

const VOCAB: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packs/_vocabulary/hazards.toml"
);
const FACILITY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packs/facility-maintenance"
);
const BUILDING: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scenarios/sites/demo-building.toml"
);

const HOT: &str = "facility-maintenance/hot-work";
const GAS: &str = "facility-maintenance/gas-line-work";

struct World {
    site: Site,
    engine: Engine,
    book: PermitBook,
    model: SiteModel,
}

fn world() -> World {
    let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
    let packs = PackSet::new(
        vec![load_pack(Path::new(FACILITY)).unwrap()],
        &vocab,
        vec![],
    )
    .unwrap();
    let model = load_site_model(Path::new(BUILDING)).unwrap();
    let modules: Vec<Box<dyn Module>> = vec![Box::new(ConflictsModule), Box::new(PermitsModule)];
    let engine = ModuleRegistry::new(modules)
        .unwrap()
        .build_engine(&packs)
        .unwrap();
    let site = Site::new(SiteId::new("demo"), packs, model.levels().unwrap());
    World {
        site,
        engine,
        book: PermitBook::new(),
        model,
    }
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
fn fran() -> ActorContext {
    actor("fran", "fire-watch")
}

/// Training: nobody lacks a course (the live pack requires none).
fn trained(_: &ActorId, _: &BTreeSet<CourseId>) -> BTreeSet<CourseId> {
    BTreeSet::new()
}

fn pid(s: &str) -> PermitId {
    PermitId::new(s)
}

fn activity_id(s: &str) -> ActivityId {
    ActivityId::new(format!("permit:{s}"))
}

fn space(w: &World, id: &str) -> Shape {
    w.model.space_shape(&SpaceId::new(id)).unwrap().clone()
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

/// Creates a permit. Pack 0.3.0 requires gas-line and electrical work to
/// name a system it needs isolated (`IsolationRequired` at Request): those
/// permits name `supply` (the isolation gate itself is the caller's, passed
/// to `transition`; these tests pass it open).
fn create(w: &mut World, id: &str, ty: &str, volume: Shape, window: TimeWindow) {
    let systems = if matches!(ty, "gas-line-work" | "electrical-work") {
        vec![SystemNeed {
            system: SystemId::new("supply"),
            need: Need::Isolated,
        }]
    } else {
        Vec::new()
    };
    w.book
        .create(
            &w.site,
            pid(id),
            &format!("facility-maintenance/{ty}"),
            ActorId::new("alice"),
            volume,
            window,
            systems,
        )
        .unwrap();
}

fn go(
    w: &mut World,
    who: &ActorContext,
    id: &str,
    t: Transition,
    now: Timestamp,
) -> Result<PermitState, PermitError> {
    w.book
        .transition(
            &mut w.site,
            &w.engine,
            who,
            &pid(id),
            t,
            now,
            Ok(()),
            &trained,
        )
        .map(|s| {
            assert_eq!(w.book.get(&pid(id)).unwrap().state, s);
            s
        })
}

/// Creates, requests and approves a permit (must succeed).
fn approved(w: &mut World, id: &str, ty: &str, volume: Shape, window: TimeWindow) {
    create(w, id, ty, volume, window);
    go(w, &alice(), id, Transition::Request, at(7, 0)).unwrap();
    let s = go(w, &bob(), id, Transition::Approve, at(7, 30)).unwrap();
    assert_eq!(s, PermitState::Approved { blocked: false });
}

fn state(w: &World, id: &str) -> PermitState {
    w.book.get(&pid(id)).unwrap().state.clone()
}

#[test]
fn module_manifest() {
    let m = PermitsModule.manifest();
    assert_eq!(m.id, ModuleId::new("permits"));
    assert_eq!(m.version, semver::Version::new(0, 1, 0));
    assert_eq!(m.depends_on.len(), 1);
    let (dep, req) = &m.depends_on[0];
    assert_eq!(dep, &ModuleId::new("conflicts"));
    assert_eq!(req, &semver::VersionReq::parse("^0.1").unwrap());
    let w = world();
    assert!(PermitsModule.constraints(w.site.packs()).is_empty());
}

#[test]
fn transition_names() {
    assert_eq!(Transition::Request.name(), TransitionName::Request);
    assert_eq!(
        Transition::Suspend { reason: "x".into() }.name(),
        TransitionName::Suspend
    );
    assert_eq!(
        Transition::Handover {
            to: ActorId::new("x")
        }
        .name(),
        TransitionName::Handover
    );
    assert_eq!(
        Transition::AcceptHandover.name(),
        TransitionName::AcceptHandover
    );
    assert_eq!(
        Transition::WithdrawHandover.name(),
        TransitionName::WithdrawHandover
    );
}

#[test]
fn happy_path_to_closed() {
    let mut w = world();
    let office = space(&w, "L2-office");
    create(&mut w, "p1", "hot-work", office.clone(), win(8, 12));
    assert_eq!(state(&w, "p1"), PermitState::Draft);
    let p = w.book.get(&pid("p1")).unwrap();
    assert_eq!(p.work_type, WorkTypeId::new(HOT));
    assert_eq!(p.holder, ActorId::new("alice"));
    assert!(w.site.activity(&activity_id("p1")).is_none());

    assert_eq!(
        go(&mut w, &alice(), "p1", Transition::Request, at(7, 0)).unwrap(),
        PermitState::Requested
    );
    assert!(w.site.activity(&activity_id("p1")).is_none());

    assert_eq!(
        go(&mut w, &bob(), "p1", Transition::Approve, at(7, 30)).unwrap(),
        PermitState::Approved { blocked: false }
    );
    let a = &w.site.activity(&activity_id("p1")).unwrap().activity;
    assert_eq!(a.label, "p1");
    assert_eq!(a.work_type, Some(WorkTypeId::new(HOT)));
    assert_eq!(a.volume, office);
    assert_eq!(a.window, win(8, 12));
    assert_eq!(a.source, ModuleId::new("permits"));
    assert!(a.gated);
    let wt = w.site.packs().work_type(&WorkTypeId::new(HOT)).unwrap();
    assert_eq!(a.creates, wt.creates);
    assert_eq!(a.sensitive_to, wt.sensitive_to);
    let decision = w.book.get(&pid("p1")).unwrap().last_decision.clone();
    assert_eq!(decision.unwrap().verdict, Verdict::Green);

    assert_eq!(
        go(&mut w, &ivan(), "p1", Transition::Issue, at(8, 0)).unwrap(),
        PermitState::Active
    );
    assert_eq!(
        go(&mut w, &alice(), "p1", Transition::Complete, at(11, 0)).unwrap(),
        PermitState::AwaitingClose
    );
    // Still reserves its space, open-ended, until closed (spec §7.5).
    let a = &w.site.activity(&activity_id("p1")).unwrap().activity;
    assert_eq!(a.window.end, None);
    assert_eq!(
        go(&mut w, &bob(), "p1", Transition::Close, at(11, 30)).unwrap(),
        PermitState::Closed
    );
    assert!(w.site.activity(&activity_id("p1")).is_none());

    let p = w.book.get(&pid("p1")).unwrap();
    let sigs: Vec<(String, String, TransitionName, Timestamp)> = p
        .signatures
        .iter()
        .map(|s| (s.actor.to_string(), s.role.to_string(), s.transition, s.at))
        .collect();
    assert_eq!(
        sigs,
        vec![
            (
                "alice".into(),
                "requester".into(),
                TransitionName::Request,
                at(7, 0)
            ),
            (
                "bob".into(),
                "area-authority".into(),
                TransitionName::Approve,
                at(7, 30)
            ),
            (
                "ivan".into(),
                "issuer".into(),
                TransitionName::Issue,
                at(8, 0)
            ),
            (
                "alice".into(),
                "requester".into(),
                TransitionName::Complete,
                at(11, 0)
            ),
            (
                "bob".into(),
                "area-authority".into(),
                TransitionName::Close,
                at(11, 30)
            ),
        ]
    );
}

#[test]
fn sr_pmt_001_wrong_role_forbidden() {
    let mut w = world();
    let office = space(&w, "L2-office");
    create(&mut w, "p1", "hot-work", office, win(8, 12));
    go(&mut w, &alice(), "p1", Transition::Request, at(7, 0)).unwrap();
    let err = go(&mut w, &alice(), "p1", Transition::Approve, at(7, 30)).unwrap_err();
    assert_eq!(
        err,
        PermitError::Forbidden {
            needed: BTreeSet::from([RoleId::new("area-authority")])
        }
    );
    assert_eq!(state(&w, "p1"), PermitState::Requested);
    assert!(w.site.activity(&activity_id("p1")).is_none());
    assert_eq!(w.book.get(&pid("p1")).unwrap().signatures.len(), 1);
}

#[test]
fn role_check_precedes_transition_validity() {
    let mut w = world();
    let office = space(&w, "L2-office");
    create(&mut w, "p1", "hot-work", office, win(8, 12));
    // Issue from Draft is invalid, but the wrong role is reported first.
    let err = go(&mut w, &alice(), "p1", Transition::Issue, at(7, 0)).unwrap_err();
    assert!(matches!(err, PermitError::Forbidden { .. }), "{err:?}");
    let err = go(&mut w, &ivan(), "p1", Transition::Issue, at(7, 0)).unwrap_err();
    assert_eq!(
        err,
        PermitError::InvalidTransition {
            from: "Draft".into(),
            transition: TransitionName::Issue
        }
    );
}

#[test]
fn unknown_permit_and_type() {
    let mut w = world();
    let office = space(&w, "L2-office");
    let err = go(&mut w, &alice(), "nope", Transition::Request, at(7, 0)).unwrap_err();
    assert_eq!(err, PermitError::UnknownPermit);
    let err = w
        .book
        .create(
            &w.site,
            pid("p1"),
            "facility-maintenance/no-such-type",
            ActorId::new("alice"),
            office,
            win(8, 12),
            Vec::new(),
        )
        .unwrap_err();
    assert_eq!(err, PermitError::UnknownPermitType);
}

#[test]
fn sr_pmt_002_conflicting_approval_blocked() {
    let mut w = world();
    let plant = space(&w, "L2-plant-room");
    approved(&mut w, "gas", "gas-line-work", plant, win(8, 12));
    create(&mut w, "hot", "hot-work", near_plant_room(), win(8, 12));
    go(&mut w, &alice(), "hot", Transition::Request, at(7, 0)).unwrap();
    let err = go(&mut w, &bob(), "hot", Transition::Approve, at(7, 45)).unwrap_err();
    let PermitError::Blocked(d) = err else {
        panic!("expected Blocked, got {err:?}");
    };
    assert!(d.verdict.is_red(), "{d:?}");
    assert_eq!(state(&w, "hot"), PermitState::Requested);
    assert!(w.site.activity(&activity_id("hot")).is_none());
}

#[test]
fn sr_pmt_003_second_of_two_conflicting_requests_blocked() {
    let mut w = world();
    let plant = space(&w, "L2-plant-room");
    create(&mut w, "gas", "gas-line-work", plant, win(8, 12));
    create(&mut w, "hot", "hot-work", near_plant_room(), win(8, 12));
    go(&mut w, &alice(), "gas", Transition::Request, at(7, 0)).unwrap();
    go(&mut w, &alice(), "hot", Transition::Request, at(7, 0)).unwrap();
    // Requested permits do not reserve space: the first approval is green.
    assert_eq!(
        go(&mut w, &bob(), "gas", Transition::Approve, at(7, 30)).unwrap(),
        PermitState::Approved { blocked: false }
    );
    let err = go(&mut w, &bob(), "hot", Transition::Approve, at(7, 31)).unwrap_err();
    assert!(
        matches!(err, PermitError::Blocked(ref d) if d.verdict.is_red()),
        "{err:?}"
    );
    assert_eq!(state(&w, "hot"), PermitState::Requested);
}

/// Two hot works: the second is approved with a fire watch.
fn two_hot_works(w: &mut World) {
    let plant = space(w, "L2-plant-room");
    approved(w, "hot1", "hot-work", plant, win(8, 18));
    create(w, "hot2", "hot-work", near_plant_room(), win(8, 18));
    go(w, &alice(), "hot2", Transition::Request, at(7, 0)).unwrap();
    assert_eq!(
        go(w, &bob(), "hot2", Transition::Approve, at(7, 45)).unwrap(),
        PermitState::Approved { blocked: false }
    );
    let p = w.book.get(&pid("hot2")).unwrap();
    let kinds: Vec<&str> = p.controls.iter().map(|c| c.control.kind.as_str()).collect();
    assert_eq!(kinds, ["fire-watch"]);
    assert!(p.controls[0].confirmed_by.is_none());
    assert!(matches!(
        p.last_decision.as_ref().unwrap().verdict,
        Verdict::Conditional(_)
    ));
}

#[test]
fn sr_pmt_004_issue_requires_confirmed_controls() {
    let mut w = world();
    two_hot_works(&mut w);
    let err = go(&mut w, &ivan(), "hot2", Transition::Issue, at(7, 55)).unwrap_err();
    assert_eq!(
        err,
        PermitError::ControlsNotConfirmed(vec![ControlKindId::new("fire-watch")])
    );
    assert_eq!(state(&w, "hot2"), PermitState::Approved { blocked: false });

    // Only the pack's confirm role may confirm.
    let err = w
        .book
        .confirm_control(
            &ivan(),
            &pid("hot2"),
            &ControlKindId::new("fire-watch"),
            w.site.packs(),
            at(8, 0),
        )
        .unwrap_err();
    assert_eq!(
        err,
        PermitError::Forbidden {
            needed: BTreeSet::from([RoleId::new("fire-watch")])
        }
    );

    w.book
        .confirm_control(
            &fran(),
            &pid("hot2"),
            &ControlKindId::new("fire-watch"),
            w.site.packs(),
            at(8, 0),
        )
        .unwrap();
    let c = &w.book.get(&pid("hot2")).unwrap().controls[0];
    assert_eq!(c.confirmed_by, Some(ActorId::new("fran")));
    assert_eq!(c.confirmed_at, Some(at(8, 0)));
    assert_eq!(c.valid_until, Some(at(12, 0)));

    assert_eq!(
        go(&mut w, &ivan(), "hot2", Transition::Issue, at(8, 5)).unwrap(),
        PermitState::Active
    );
    // The re-check's fire watch matched the attached one; nothing was added.
    assert_eq!(w.book.get(&pid("hot2")).unwrap().controls.len(), 1);
}

#[test]
fn control_expiring_exactly_now_is_expired() {
    let mut w = world();
    two_hot_works(&mut w);
    w.book
        .confirm_control(
            &fran(),
            &pid("hot2"),
            &ControlKindId::new("fire-watch"),
            w.site.packs(),
            at(8, 0),
        )
        .unwrap();
    go(&mut w, &ivan(), "hot2", Transition::Issue, at(8, 0)).unwrap();
    assert_eq!(
        w.book.tick(&mut w.site, &w.engine, at(11, 59)).unwrap(),
        vec![]
    );
    assert_eq!(state(&w, "hot2"), PermitState::Active);
    assert_eq!(
        w.book.tick(&mut w.site, &w.engine, at(12, 0)).unwrap(),
        vec![pid("hot2")]
    );
    assert_eq!(
        state(&w, "hot2"),
        PermitState::Suspended {
            by_system: true,
            reason: "control expired: fire-watch".into()
        }
    );
    // Resume with the control still expired at exactly its valid_until fails.
    let err = go(&mut w, &ivan(), "hot2", Transition::Resume, at(12, 0)).unwrap_err();
    assert_eq!(
        err,
        PermitError::ControlsNotConfirmed(vec![ControlKindId::new("fire-watch")])
    );
    // A fresh confirmation lets the issuer resume.
    w.book
        .confirm_control(
            &fran(),
            &pid("hot2"),
            &ControlKindId::new("fire-watch"),
            w.site.packs(),
            at(12, 5),
        )
        .unwrap();
    assert_eq!(
        go(&mut w, &ivan(), "hot2", Transition::Resume, at(12, 10)).unwrap(),
        PermitState::Active
    );
}

fn closure_over(w: &mut World, room: &str, window: TimeWindow) -> Aabb {
    let volume = space(w, room);
    let bounds = volume.aabb();
    w.site
        .add_activity(closure_activity(
            ActivityId::new("closure"),
            "Closed for survey".into(),
            volume,
            window,
        ))
        .unwrap();
    bounds
}

#[test]
fn sr_pmt_005_recheck_suspends_active_permit() {
    let mut w = world();
    let office = space(&w, "L2-office");
    approved(&mut w, "p1", "hot-work", office, win(8, 12));
    go(&mut w, &ivan(), "p1", Transition::Issue, at(8, 0)).unwrap();

    let changed = closure_over(&mut w, "L2-office", win(9, 10));
    let outcomes = w.engine.recheck_affected(&w.site, &changed, at(9, 0));
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].activity, activity_id("p1"));
    w.book.apply_recheck(&outcomes);

    let PermitState::Suspended { by_system, reason } = state(&w, "p1") else {
        panic!("expected Suspended, got {:?}", state(&w, "p1"));
    };
    assert!(by_system);
    assert!(!reason.is_empty());
    let expected: Vec<String> = outcomes[0]
        .decision
        .reasons
        .iter()
        .map(|r| r.message.clone())
        .collect();
    assert_eq!(reason, expected.join("; "));
    // Suspended work still reserves its space.
    assert!(w.site.activity(&activity_id("p1")).is_some());
    assert_eq!(
        w.book.get(&pid("p1")).unwrap().last_decision.as_ref(),
        Some(&outcomes[0].decision)
    );

    // A green re-check does not resume: that is a human act.
    w.site.remove_activity(&ActivityId::new("closure"));
    let outcomes = w.engine.recheck_all(&w.site, at(9, 30));
    assert_eq!(outcomes[0].decision.verdict, Verdict::Green);
    w.book.apply_recheck(&outcomes);
    assert!(matches!(
        state(&w, "p1"),
        PermitState::Suspended {
            by_system: true,
            ..
        }
    ));
    // Resume is gated: blocked while the closure is back.
    closure_over(&mut w, "L2-office", win(9, 10));
    let err = go(&mut w, &ivan(), "p1", Transition::Resume, at(9, 45)).unwrap_err();
    assert!(matches!(err, PermitError::Blocked(_)), "{err:?}");
    w.site.remove_activity(&ActivityId::new("closure"));
    assert_eq!(
        go(&mut w, &ivan(), "p1", Transition::Resume, at(9, 50)).unwrap(),
        PermitState::Active
    );
}

#[test]
fn recheck_blocks_then_unblocks_approved() {
    let mut w = world();
    let office = space(&w, "L2-office");
    approved(&mut w, "p1", "hot-work", office, win(8, 12));

    let changed = closure_over(&mut w, "L2-office", win(7, 9));
    let outcomes = w.engine.recheck_affected(&w.site, &changed, at(7, 50));
    w.book.apply_recheck(&outcomes);
    assert_eq!(state(&w, "p1"), PermitState::Approved { blocked: true });
    let err = go(&mut w, &ivan(), "p1", Transition::Issue, at(7, 55)).unwrap_err();
    assert!(
        matches!(err, PermitError::Blocked(ref d) if d.verdict.is_red()),
        "{err:?}"
    );
    assert_eq!(state(&w, "p1"), PermitState::Approved { blocked: true });

    w.site.remove_activity(&ActivityId::new("closure"));
    let outcomes = w.engine.recheck_affected(&w.site, &changed, at(7, 58));
    w.book.apply_recheck(&outcomes);
    assert_eq!(state(&w, "p1"), PermitState::Approved { blocked: false });
    assert_eq!(
        go(&mut w, &ivan(), "p1", Transition::Issue, at(8, 0)).unwrap(),
        PermitState::Active
    );
}

#[test]
fn window_end_expires_permit_but_keeps_activity() {
    let mut w = world();
    let plant = space(&w, "L2-plant-room");
    approved(&mut w, "hot", "hot-work", plant, win(8, 12));
    go(&mut w, &ivan(), "hot", Transition::Issue, at(8, 0)).unwrap();

    assert_eq!(
        w.book.tick(&mut w.site, &w.engine, at(11, 59)).unwrap(),
        vec![]
    );
    assert_eq!(
        w.book.tick(&mut w.site, &w.engine, at(12, 0)).unwrap(),
        vec![pid("hot")]
    );
    assert_eq!(state(&w, "hot"), PermitState::Expired);
    // Idempotent: nothing more changes.
    assert_eq!(
        w.book.tick(&mut w.site, &w.engine, at(12, 30)).unwrap(),
        vec![]
    );

    let a = &w.site.activity(&activity_id("hot")).unwrap().activity;
    assert_eq!(a.window, TimeWindow::new(at(8, 0), None).unwrap());
    assert!(a.gated);

    // After the window end the expired permit still blocks conflicting work.
    let req = CheckRequest {
        work_type: WorkTypeId::new(GAS),
        volume: near_plant_room(),
        window: win(13, 14),
        exclude: None,
        live_systems: Vec::new(),
    };
    let d = w.engine.check(&w.site, &req, at(12, 30));
    assert!(d.verdict.is_red(), "{d:?}");

    // An expired permit can only be closed.
    let err = go(&mut w, &ivan(), "hot", Transition::Resume, at(12, 30)).unwrap_err();
    assert!(
        matches!(err, PermitError::InvalidTransition { .. }),
        "{err:?}"
    );
    assert_eq!(
        go(&mut w, &bob(), "hot", Transition::Close, at(13, 0)).unwrap(),
        PermitState::Closed
    );
    assert!(w.site.activity(&activity_id("hot")).is_none());
    assert!(w.engine.check(&w.site, &req, at(13, 0)).verdict.is_green());
}

#[test]
fn inverted_or_empty_window_rejected() {
    let mut w = world();
    let office = space(&w, "L2-office");
    for (id, end) in [("empty", at(8, 0)), ("inverted", at(7, 0))] {
        // The fields are public, so a window can bypass `TimeWindow::new`.
        let bad = TimeWindow {
            start: at(8, 0),
            end: Some(end),
        };
        let err = w
            .book
            .create(
                &w.site,
                pid(id),
                HOT,
                ActorId::new("alice"),
                office.clone(),
                bad,
                Vec::new(),
            )
            .unwrap_err();
        assert_eq!(err, PermitError::InvalidWindow);
        assert!(w.book.get(&pid(id)).is_none());
    }
}

#[test]
fn window_longer_than_max_rejected() {
    let mut w = world();
    let office = space(&w, "L2-office");
    let err = w
        .book
        .create(
            &w.site,
            pid("long"),
            HOT,
            ActorId::new("alice"),
            office.clone(),
            TimeWindow::new(at(6, 0), Some(at(18, 1))).unwrap(),
            Vec::new(),
        )
        .unwrap_err();
    assert_eq!(err, PermitError::WindowTooLong);
    let err = w
        .book
        .create(
            &w.site,
            pid("open"),
            HOT,
            ActorId::new("alice"),
            office.clone(),
            TimeWindow::new(at(6, 0), None).unwrap(),
            Vec::new(),
        )
        .unwrap_err();
    assert_eq!(err, PermitError::WindowTooLong);
    assert!(w.book.get(&pid("long")).is_none());
    // Exactly the maximum (12 h) is allowed.
    w.book
        .create(
            &w.site,
            pid("max"),
            HOT,
            ActorId::new("alice"),
            office,
            win(6, 18),
            Vec::new(),
        )
        .unwrap();
}

fn offer(w: &mut World, permit: &str, to: &str, now: Timestamp) {
    go(
        w,
        &alice(),
        permit,
        Transition::Handover {
            to: ActorId::new(to),
        },
        now,
    )
    .unwrap();
}

fn active_permit(w: &mut World, id: &str) {
    let office = space(w, "L2-office");
    approved(w, id, "hot-work", office, win(8, 12));
    go(w, &ivan(), id, Transition::Issue, at(8, 0)).unwrap();
}

#[test]
fn sr_pmt_008_handover_needs_both_parties() {
    let mut w = world();
    active_permit(&mut w, "p1");
    offer(&mut w, "p1", "carol", at(9, 0));
    // The offer alone moves nothing and is recorded.
    let p = w.book.get(&pid("p1")).unwrap();
    assert_eq!(p.holder, ActorId::new("alice"));
    assert_eq!(
        p.pending_handover,
        Some(PendingHandover {
            to: ActorId::new("carol"),
            offered_by: ActorId::new("alice"),
            offered_at: at(9, 0),
        })
    );
    // Neither the holder nor anyone else but `to` can accept.
    let other = actor("dave", "requester");
    for who in [alice(), other] {
        let err = go(&mut w, &who, "p1", Transition::AcceptHandover, at(9, 1)).unwrap_err();
        assert!(matches!(err, PermitError::Forbidden { .. }), "{err:?}");
    }
    // `to` without the accept role cannot either.
    let no_role = actor("carol", "fire-watch");
    let err = go(&mut w, &no_role, "p1", Transition::AcceptHandover, at(9, 1)).unwrap_err();
    assert!(matches!(err, PermitError::Forbidden { .. }), "{err:?}");
    let p = w.book.get(&pid("p1")).unwrap();
    assert_eq!(p.holder, ActorId::new("alice"));
    assert!(p.pending_handover.is_some());
    // `to` accepts: the holder moves and the offer clears.
    go(&mut w, &carol(), "p1", Transition::AcceptHandover, at(9, 2)).unwrap();
    let p = w.book.get(&pid("p1")).unwrap();
    assert_eq!(p.holder, ActorId::new("carol"));
    assert_eq!(p.pending_handover, None);
    assert_eq!(p.state, PermitState::Active);
    // Nothing left to accept or withdraw.
    for t in [Transition::AcceptHandover, Transition::WithdrawHandover] {
        let err = go(&mut w, &carol(), "p1", t, at(9, 3)).unwrap_err();
        assert!(
            matches!(err, PermitError::InvalidTransition { .. }),
            "{err:?}"
        );
    }
}

#[test]
fn non_holder_cannot_offer() {
    let mut w = world();
    active_permit(&mut w, "p1");
    let err = go(
        &mut w,
        &carol(),
        "p1",
        Transition::Handover {
            to: ActorId::new("carol"),
        },
        at(9, 0),
    )
    .unwrap_err();
    assert!(matches!(err, PermitError::Forbidden { .. }), "{err:?}");
    let p = w.book.get(&pid("p1")).unwrap();
    assert_eq!(p.holder, ActorId::new("alice"));
    assert_eq!(p.pending_handover, None);
    let err = go(&mut w, &carol(), "p1", Transition::AcceptHandover, at(9, 1)).unwrap_err();
    assert!(
        matches!(err, PermitError::InvalidTransition { .. }),
        "{err:?}"
    );
}

#[test]
fn self_offer_rejected() {
    let mut w = world();
    active_permit(&mut w, "p1");
    let err = go(
        &mut w,
        &alice(),
        "p1",
        Transition::Handover {
            to: ActorId::new("alice"),
        },
        at(9, 0),
    )
    .unwrap_err();
    assert!(
        matches!(err, PermitError::InvalidTransition { .. }),
        "{err:?}"
    );
    assert_eq!(w.book.get(&pid("p1")).unwrap().pending_handover, None);
}

#[test]
fn offer_cleared_on_complete_and_expiry() {
    let mut w = world();
    active_permit(&mut w, "p1");
    offer(&mut w, "p1", "carol", at(9, 0));
    go(&mut w, &alice(), "p1", Transition::Complete, at(9, 30)).unwrap();
    assert_eq!(w.book.get(&pid("p1")).unwrap().pending_handover, None);
    let err = go(
        &mut w,
        &carol(),
        "p1",
        Transition::AcceptHandover,
        at(9, 31),
    )
    .unwrap_err();
    assert!(
        matches!(err, PermitError::InvalidTransition { .. }),
        "{err:?}"
    );

    let mut w = world();
    active_permit(&mut w, "p2");
    offer(&mut w, "p2", "carol", at(9, 0));
    w.book.tick(&mut w.site, &w.engine, at(13, 0)).unwrap();
    let p = w.book.get(&pid("p2")).unwrap();
    assert_eq!(p.state, PermitState::Expired);
    assert_eq!(p.pending_handover, None);
}

#[test]
fn withdraw_clears_offer() {
    let mut w = world();
    active_permit(&mut w, "p1");
    offer(&mut w, "p1", "carol", at(9, 0));
    // Not the holder: refused, offer stays.
    let err = go(
        &mut w,
        &carol(),
        "p1",
        Transition::WithdrawHandover,
        at(9, 1),
    )
    .unwrap_err();
    assert!(matches!(err, PermitError::Forbidden { .. }), "{err:?}");
    assert!(w.book.get(&pid("p1")).unwrap().pending_handover.is_some());
    go(
        &mut w,
        &alice(),
        "p1",
        Transition::WithdrawHandover,
        at(9, 2),
    )
    .unwrap();
    let p = w.book.get(&pid("p1")).unwrap();
    assert_eq!(p.pending_handover, None);
    assert_eq!(p.holder, ActorId::new("alice"));
    let err = go(&mut w, &carol(), "p1", Transition::AcceptHandover, at(9, 3)).unwrap_err();
    assert!(
        matches!(err, PermitError::InvalidTransition { .. }),
        "{err:?}"
    );
}

#[test]
fn double_offer_rejected() {
    let mut w = world();
    active_permit(&mut w, "p1");
    offer(&mut w, "p1", "carol", at(9, 0));
    let err = go(
        &mut w,
        &alice(),
        "p1",
        Transition::Handover {
            to: ActorId::new("dave"),
        },
        at(9, 1),
    )
    .unwrap_err();
    assert!(
        matches!(err, PermitError::InvalidTransition { .. }),
        "{err:?}"
    );
    let p = w.book.get(&pid("p1")).unwrap();
    assert_eq!(
        p.pending_handover.as_ref().unwrap().to,
        ActorId::new("carol")
    );
}

#[test]
fn cancel_reject_suspend_and_handover() {
    let mut w = world();
    let office = space(&w, "L2-office");
    let plant = space(&w, "L2-plant-room");

    create(&mut w, "draft", "hot-work", office.clone(), win(8, 12));
    assert_eq!(
        go(&mut w, &alice(), "draft", Transition::Cancel, at(7, 0)).unwrap(),
        PermitState::Cancelled
    );

    create(&mut w, "rej", "hot-work", office.clone(), win(8, 12));
    go(&mut w, &alice(), "rej", Transition::Request, at(7, 0)).unwrap();
    assert_eq!(
        go(&mut w, &bob(), "rej", Transition::Reject, at(7, 5)).unwrap(),
        PermitState::Rejected
    );

    approved(&mut w, "can", "hot-work", plant, win(8, 12));
    assert!(w.site.activity(&activity_id("can")).is_some());
    assert_eq!(
        go(&mut w, &bob(), "can", Transition::Cancel, at(7, 40)).unwrap(),
        PermitState::Cancelled
    );
    assert!(w.site.activity(&activity_id("can")).is_none());

    approved(&mut w, "p1", "hot-work", office, win(8, 12));
    go(&mut w, &ivan(), "p1", Transition::Issue, at(8, 0)).unwrap();
    offer(&mut w, "p1", "carol", at(9, 0));
    go(&mut w, &carol(), "p1", Transition::AcceptHandover, at(9, 5)).unwrap();
    let p = w.book.get(&pid("p1")).unwrap();
    assert_eq!(p.holder, ActorId::new("carol"));
    assert_eq!(p.state, PermitState::Active);
    assert_eq!(
        p.signatures.last().unwrap().transition,
        TransitionName::AcceptHandover
    );

    assert_eq!(
        go(
            &mut w,
            &bob(),
            "p1",
            Transition::Suspend {
                reason: "fire alarm test".into()
            },
            at(9, 30)
        )
        .unwrap(),
        PermitState::Suspended {
            by_system: false,
            reason: "fire alarm test".into()
        }
    );
    // Terminal states accept nothing.
    let err = go(&mut w, &alice(), "draft", Transition::Request, at(9, 0)).unwrap_err();
    assert_eq!(
        err,
        PermitError::InvalidTransition {
            from: "Cancelled".into(),
            transition: TransitionName::Request
        }
    );
}

#[test]
fn recheck_conditional_attaches_control_and_suspends_active() {
    let mut w = world();
    let plant = space(&w, "L2-plant-room");
    approved(&mut w, "a", "hot-work", plant, win(8, 18));
    go(&mut w, &ivan(), "a", Transition::Issue, at(8, 0)).unwrap();
    assert!(w.book.get(&pid("a")).unwrap().controls.is_empty());

    create(&mut w, "b", "hot-work", near_plant_room(), win(8, 18));
    go(&mut w, &alice(), "b", Transition::Request, at(8, 30)).unwrap();
    go(&mut w, &bob(), "b", Transition::Approve, at(8, 45)).unwrap();
    let changed = w.site.activity(&activity_id("b")).unwrap().reach_bounds;
    let outcomes = w.engine.recheck_affected(&w.site, &changed, at(9, 0));
    let for_a: Vec<_> = outcomes
        .iter()
        .filter(|o| o.activity == activity_id("a"))
        .cloned()
        .collect();
    assert_eq!(for_a.len(), 1);
    assert!(matches!(for_a[0].decision.verdict, Verdict::Conditional(_)));
    w.book.apply_recheck(&outcomes);

    let p = w.book.get(&pid("a")).unwrap();
    let kinds: Vec<&str> = p.controls.iter().map(|c| c.control.kind.as_str()).collect();
    assert_eq!(kinds, ["fire-watch"]);
    assert!(p.controls[0].confirmed_by.is_none());
    let PermitState::Suspended { by_system, reason } = state(&w, "a") else {
        panic!("expected Suspended, got {:?}", state(&w, "a"));
    };
    assert!(by_system);
    assert!(reason.contains("fire-watch"), "{reason}");
    // The approved permit keeps its single fire watch and stays approved.
    assert_eq!(state(&w, "b"), PermitState::Approved { blocked: false });
    assert_eq!(w.book.get(&pid("b")).unwrap().controls.len(), 1);

    let err = go(&mut w, &ivan(), "a", Transition::Resume, at(9, 5)).unwrap_err();
    assert_eq!(
        err,
        PermitError::ControlsNotConfirmed(vec![ControlKindId::new("fire-watch")])
    );
    w.book
        .confirm_control(
            &fran(),
            &pid("a"),
            &ControlKindId::new("fire-watch"),
            w.site.packs(),
            at(9, 10),
        )
        .unwrap();
    assert_eq!(
        go(&mut w, &ivan(), "a", Transition::Resume, at(9, 15)).unwrap(),
        PermitState::Active
    );
}

#[test]
fn issue_and_resume_refused_after_window_end() {
    let mut w = world();
    let office = space(&w, "L2-office");
    approved(&mut w, "late", "hot-work", office.clone(), win(8, 12));
    let err = go(&mut w, &ivan(), "late", Transition::Issue, at(12, 0)).unwrap_err();
    assert_eq!(
        err,
        PermitError::InvalidTransition {
            from: "Approved".into(),
            transition: TransitionName::Issue
        }
    );
    assert_eq!(state(&w, "late"), PermitState::Approved { blocked: false });

    // Free the space so the second permit needs no fire watch.
    go(&mut w, &bob(), "late", Transition::Cancel, at(12, 1)).unwrap();
    let plant = space(&w, "L2-plant-room");
    approved(&mut w, "p1", "hot-work", plant, win(8, 12));
    go(&mut w, &ivan(), "p1", Transition::Issue, at(8, 0)).unwrap();
    go(
        &mut w,
        &bob(),
        "p1",
        Transition::Suspend {
            reason: "break".into(),
        },
        at(11, 0),
    )
    .unwrap();
    let err = go(&mut w, &ivan(), "p1", Transition::Resume, at(12, 0)).unwrap_err();
    assert_eq!(
        err,
        PermitError::InvalidTransition {
            from: "Suspended".into(),
            transition: TransitionName::Resume
        }
    );
    // Just before the end it is still allowed.
    assert_eq!(
        go(&mut w, &ivan(), "p1", Transition::Resume, at(11, 59)).unwrap(),
        PermitState::Active
    );
}

fn oscar() -> ActorContext {
    actor("oscar", "override-authority")
}

/// Approved hot work near the plant room, blocked by a closure over it.
fn blocked_hot(w: &mut World) {
    approved(w, "hot", "hot-work", near_plant_room(), win(8, 12));
    w.site
        .add_activity(closure_activity(
            ActivityId::new("closure"),
            "Closed".into(),
            near_plant_room(),
            win(8, 12),
        ))
        .unwrap();
    let outcomes = w.engine.recheck_all(&w.site, at(8, 0));
    w.book.apply_recheck(&outcomes);
    assert_eq!(state(w, "hot"), PermitState::Approved { blocked: true });
}

fn override_hot(
    w: &mut World,
    who: &ActorContext,
    reason: &str,
    category: &str,
    minutes: u32,
    now: Timestamp,
) -> Result<PermitState, PermitError> {
    let rules = w.site.packs().override_rules().unwrap();
    w.book.override_permit(
        &mut w.site,
        &w.engine,
        who,
        &pid("hot"),
        reason.into(),
        category.into(),
        minutes,
        &rules,
        now,
        Ok(()),
        &[],
        &trained,
    )
}

#[test]
fn override_limits_enforced() {
    let mut w = world();
    blocked_hot(&mut w);
    let before = w.book.get(&pid("hot")).unwrap().clone();
    let activity = w.site.activity(&activity_id("hot")).cloned();
    let invalid = |e: &PermitError| matches!(e, PermitError::InvalidOverride(_));

    let err = override_hot(&mut w, &ivan(), "fire", "life-safety", 30, at(9, 0)).unwrap_err();
    assert_eq!(
        err,
        PermitError::Forbidden {
            needed: BTreeSet::from([RoleId::new("override-authority")])
        }
    );
    let long = "x".repeat(501);
    for (reason, category, minutes) in [
        ("", "life-safety", 30),
        ("   ", "life-safety", 30),
        (long.as_str(), "life-safety", 30),
        ("fire", "convenience", 30),
        ("fire", "life-safety", 121),
        ("fire", "life-safety", 0),
    ] {
        let err = override_hot(&mut w, &oscar(), reason, category, minutes, at(9, 0)).unwrap_err();
        assert!(invalid(&err), "{reason:?} {category} {minutes}: {err:?}");
    }
    // Not from Draft: a permit must be requested first.
    create(&mut w, "draft", "hot-work", near_plant_room(), win(8, 12));
    let rules = w.site.packs().override_rules().unwrap();
    let err = w
        .book
        .override_permit(
            &mut w.site,
            &w.engine,
            &oscar(),
            &pid("draft"),
            "fire".into(),
            "life-safety".into(),
            30,
            &rules,
            at(9, 0),
            Ok(()),
            &[],
            &trained,
        )
        .unwrap_err();
    assert!(invalid(&err), "{err:?}");
    // Nothing changed.
    assert_eq!(w.book.get(&pid("hot")).unwrap(), &before);
    assert_eq!(w.site.activity(&activity_id("hot")).cloned(), activity);

    // At the limits it is allowed: 500 characters, the pack maximum.
    let reason = "x".repeat(500);
    let s = override_hot(&mut w, &oscar(), &reason, "life-safety", 120, at(9, 0)).unwrap();
    assert_eq!(
        s,
        PermitState::ActiveOverridden {
            override_: Override {
                by: ActorId::new("oscar"),
                reason,
                category: "life-safety".into(),
                signed_at: at(9, 0),
                expires_at: at(11, 0),
                from: OverrideOrigin::Approved,
            }
        }
    );
    assert_eq!(state(&w, "hot"), s);
    // The engine's verdict is unchanged: still Red.
    let last = w.book.get(&pid("hot")).unwrap().last_decision.clone();
    assert!(last.unwrap().verdict.is_red());
}

/// Active hot work near the plant room, suspended by the system by a closure
/// over it.
fn suspended_hot(w: &mut World) {
    approved(w, "hot", "hot-work", near_plant_room(), win(8, 12));
    go(w, &ivan(), "hot", Transition::Issue, at(8, 0)).unwrap();
    w.site
        .add_activity(closure_activity(
            ActivityId::new("closure"),
            "Closed".into(),
            near_plant_room(),
            win(8, 12),
        ))
        .unwrap();
    let outcomes = w.engine.recheck_all(&w.site, at(8, 30));
    w.book.apply_recheck(&outcomes);
    assert!(matches!(
        state(w, "hot"),
        PermitState::Suspended {
            by_system: true,
            ..
        }
    ));
}

/// Active hot work near the plant room; gas-line work in the plant room
/// requested, its approval refused.
fn requested_gas(w: &mut World) {
    let plant = space(w, "L2-plant-room");
    approved(w, "hot", "hot-work", near_plant_room(), win(8, 12));
    go(w, &ivan(), "hot", Transition::Issue, at(8, 0)).unwrap();
    create(w, "gas", "gas-line-work", plant, win(8, 12));
    go(w, &alice(), "gas", Transition::Request, at(8, 30)).unwrap();
    let err = go(w, &bob(), "gas", Transition::Approve, at(8, 45)).unwrap_err();
    assert!(matches!(err, PermitError::Blocked(_)), "{err:?}");
}

fn override_of(w: &mut World, id: &str, minutes: u32, now: Timestamp) -> PermitState {
    let rules = w.site.packs().override_rules().unwrap();
    w.book
        .override_permit(
            &mut w.site,
            &w.engine,
            &oscar(),
            &pid(id),
            "emergency".into(),
            "life-safety".into(),
            minutes,
            &rules,
            now,
            Ok(()),
            &[],
            &trained,
        )
        .unwrap()
}

#[test]
fn override_expiry_returns_to_origin_gate() {
    // From Approved (blocked): back to Approved, blocked iff still Red.
    for conflict_gone in [false, true] {
        let mut w = world();
        blocked_hot(&mut w);
        override_hot(&mut w, &oscar(), "fire", "life-safety", 30, at(9, 0)).unwrap();
        // A Red re-check does not suspend the overridden permit.
        let outcomes = w.engine.recheck_all(&w.site, at(9, 10));
        assert!(outcomes[0].decision.verdict.is_red());
        w.book.apply_recheck(&outcomes);
        assert!(matches!(
            state(&w, "hot"),
            PermitState::ActiveOverridden { .. }
        ));
        if conflict_gone {
            w.site.remove_activity(&ActivityId::new("closure"));
        }
        assert_eq!(
            w.book.tick(&mut w.site, &w.engine, at(9, 29)).unwrap(),
            vec![]
        );
        assert_eq!(
            w.book.tick(&mut w.site, &w.engine, at(9, 30)).unwrap(),
            vec![pid("hot")]
        );
        assert_eq!(
            state(&w, "hot"),
            PermitState::Approved {
                blocked: !conflict_gone
            }
        );
        // The override stays on record after it expired.
        let p = w.book.get(&pid("hot")).unwrap();
        assert_eq!(p.overrides.len(), 1);
        assert_eq!(p.overrides[0].expires_at, at(9, 30));
        assert_eq!(p.overrides[0].from, OverrideOrigin::Approved);
    }

    // From Suspended: back to Suspended by the system; resuming is human.
    for conflict_gone in [false, true] {
        let mut w = world();
        suspended_hot(&mut w);
        override_of(&mut w, "hot", 30, at(9, 0));
        if conflict_gone {
            w.site.remove_activity(&ActivityId::new("closure"));
        }
        assert_eq!(
            w.book.tick(&mut w.site, &w.engine, at(9, 30)).unwrap(),
            vec![pid("hot")]
        );
        let PermitState::Suspended { by_system, reason } = state(&w, "hot") else {
            panic!("expected Suspended, got {:?}", state(&w, "hot"));
        };
        assert!(by_system);
        assert!(reason.starts_with("override expired"), "{reason}");
        assert_eq!(reason.len() > "override expired".len(), !conflict_gone);
    }

    // From Requested: back to Requested, its activity removed.
    let mut w = world();
    requested_gas(&mut w);
    override_of(&mut w, "gas", 30, at(9, 0));
    assert!(w.site.activity(&activity_id("gas")).is_some());
    assert_eq!(
        w.book.tick(&mut w.site, &w.engine, at(9, 30)).unwrap(),
        vec![pid("gas")]
    );
    assert_eq!(state(&w, "gas"), PermitState::Requested);
    assert!(w.site.activity(&activity_id("gas")).is_none());
}

#[test]
fn green_permit_cannot_be_overridden() {
    let mut w = world();
    let office = space(&w, "L2-office");
    let rules = w.site.packs().override_rules().unwrap();
    create(&mut w, "req", "gas-line-work", office.clone(), win(8, 12));
    go(&mut w, &alice(), "req", Transition::Request, at(7, 0)).unwrap();
    approved(
        &mut w,
        "appr",
        "general-maintenance",
        office.clone(),
        win(8, 12),
    );
    approved(
        &mut w,
        "susp",
        "general-maintenance",
        far_east(),
        win(8, 12),
    );
    go(&mut w, &ivan(), "susp", Transition::Issue, at(8, 0)).unwrap();
    go(
        &mut w,
        &bob(),
        "susp",
        Transition::Suspend {
            reason: "break".into(),
        },
        at(8, 30),
    )
    .unwrap();
    for id in ["req", "appr", "susp"] {
        let before = w.book.get(&pid(id)).unwrap().clone();
        let activity = w.site.activity(&activity_id(id)).cloned();
        let err = w
            .book
            .override_permit(
                &mut w.site,
                &w.engine,
                &oscar(),
                &pid(id),
                "fire".into(),
                "life-safety".into(),
                30,
                &rules,
                at(9, 0),
                Ok(()),
                &[],
                &trained,
            )
            .unwrap_err();
        assert_eq!(
            err,
            PermitError::InvalidOverride("verdict is not red; use the normal transition".into()),
            "{id}"
        );
        assert_eq!(w.book.get(&pid(id)).unwrap(), &before, "{id}");
        assert_eq!(w.site.activity(&activity_id(id)).cloned(), activity, "{id}");
    }
}

/// Ruling S13: a permit whose window ends while it is overridden becomes
/// Expired (not back to its origin gate) and its activity stays, open-ended,
/// blocking conflicting work until the permit is closed.
#[test]
fn override_window_end_expires_and_keeps_blocking() {
    let mut w = world();
    let plant = space(&w, "L2-plant-room");
    approved(&mut w, "hot", "hot-work", near_plant_room(), win(8, 12));
    go(&mut w, &ivan(), "hot", Transition::Issue, at(8, 0)).unwrap();
    create(&mut w, "gas", "gas-line-work", plant.clone(), win(8, 10));
    go(&mut w, &alice(), "gas", Transition::Request, at(8, 30)).unwrap();
    let err = go(&mut w, &bob(), "gas", Transition::Approve, at(8, 45)).unwrap_err();
    assert!(matches!(err, PermitError::Blocked(_)), "{err:?}");
    // Overridden until 11:00, past the window end at 10:00.
    let s = override_of(&mut w, "gas", 120, at(9, 0));
    let PermitState::ActiveOverridden { override_ } = s else {
        panic!("{s:?}");
    };
    assert_eq!(override_.expires_at, at(11, 0));

    // The window ends first: Expired, not Requested.
    assert_eq!(
        w.book.tick(&mut w.site, &w.engine, at(10, 0)).unwrap(),
        vec![pid("gas")]
    );
    assert_eq!(state(&w, "gas"), PermitState::Expired);
    let a = &w.site.activity(&activity_id("gas")).unwrap().activity;
    assert_eq!(a.window, TimeWindow::new(at(8, 0), None).unwrap());
    assert!(a.gated);
    // The override's own expiry later changes nothing.
    assert_eq!(
        w.book.tick(&mut w.site, &w.engine, at(11, 0)).unwrap(),
        vec![]
    );
    assert_eq!(state(&w, "gas"), PermitState::Expired);

    // Electrical work next to the gas line, after both the window and the
    // override ended: still Red because of the expired gas permit.
    let electrical = CheckRequest {
        work_type: WorkTypeId::new("facility-maintenance/electrical-work"),
        volume: plant.clone(),
        window: win(11, 12),
        exclude: None,
        live_systems: Vec::new(),
    };
    let d = w.engine.check(&w.site, &electrical, at(11, 5));
    assert_eq!(d.verdict, Verdict::Red, "{d:?}");
    assert!(
        d.reasons
            .iter()
            .any(|r| r.related.contains(&activity_id("gas"))),
        "{d:?}"
    );
    // Only Close lifts it.
    go(&mut w, &bob(), "gas", Transition::Close, at(11, 10)).unwrap();
    assert_eq!(state(&w, "gas"), PermitState::Closed);
    assert!(w.site.activity(&activity_id("gas")).is_none());
    let d = w.engine.check(&w.site, &electrical, at(11, 15));
    assert!(
        !d.reasons
            .iter()
            .any(|r| r.related.contains(&activity_id("gas"))),
        "{d:?}"
    );
}

/// L2 at x 40..41: away from everything else.
fn far_east() -> Shape {
    Shape::Box(Aabb {
        min: Vec3 {
            x: 40.0,
            y: 0.0,
            z: 4.0,
        },
        max: Vec3 {
            x: 41.0,
            y: 10.0,
            z: 8.0,
        },
    })
}

#[test]
fn override_refused_outside_its_states_and_window() {
    let invalid =
        |r: Result<PermitState, PermitError>| matches!(r, Err(PermitError::InvalidOverride(_)));
    let rules_of = |w: &World| w.site.packs().override_rules().unwrap();
    let try_override = |w: &mut World, id: &str, minutes: u32, now: Timestamp| {
        let rules = rules_of(w);
        w.book.override_permit(
            &mut w.site,
            &w.engine,
            &oscar(),
            &pid(id),
            "fire".into(),
            "life-safety".into(),
            minutes,
            &rules,
            now,
            Ok(()),
            &[],
            &trained,
        )
    };

    // Already overridden: no extension while active.
    let mut w = world();
    blocked_hot(&mut w);
    override_of(&mut w, "hot", 30, at(9, 0));
    let before = w.book.get(&pid("hot")).unwrap().clone();
    assert!(invalid(try_override(&mut w, "hot", 60, at(9, 10))));
    assert_eq!(w.book.get(&pid("hot")).unwrap(), &before);

    // Expired (window ended, ticked) and window ended before any tick.
    let mut w = world();
    blocked_hot(&mut w);
    assert!(invalid(try_override(&mut w, "hot", 30, at(12, 0))));
    assert_eq!(state(&w, "hot"), PermitState::Approved { blocked: true });
    w.book.tick(&mut w.site, &w.engine, at(12, 0)).unwrap();
    assert_eq!(state(&w, "hot"), PermitState::Expired);
    assert!(invalid(try_override(&mut w, "hot", 30, at(12, 5))));
    assert_eq!(state(&w, "hot"), PermitState::Expired);
    // Closed.
    go(&mut w, &bob(), "hot", Transition::Close, at(12, 10)).unwrap();
    assert!(invalid(try_override(&mut w, "hot", 30, at(12, 15))));
    assert_eq!(state(&w, "hot"), PermitState::Closed);

    // Cancelled.
    let mut w = world();
    blocked_hot(&mut w);
    go(&mut w, &bob(), "hot", Transition::Cancel, at(8, 5)).unwrap();
    assert!(invalid(try_override(&mut w, "hot", 30, at(8, 10))));
    assert_eq!(state(&w, "hot"), PermitState::Cancelled);

    // An override that would expire at or before the window starts.
    let mut w = world();
    approved(&mut w, "late", "hot-work", near_plant_room(), win(10, 12));
    w.site
        .add_activity(closure_activity(
            ActivityId::new("closure"),
            "Closed".into(),
            near_plant_room(),
            win(10, 12),
        ))
        .unwrap();
    let outcomes = w.engine.recheck_all(&w.site, at(9, 0));
    w.book.apply_recheck(&outcomes);
    assert_eq!(state(&w, "late"), PermitState::Approved { blocked: true });
    let before = w.book.get(&pid("late")).unwrap().clone();
    assert!(invalid(try_override(&mut w, "late", 60, at(9, 0))));
    assert!(invalid(try_override(&mut w, "late", 30, at(9, 0))));
    assert_eq!(w.book.get(&pid("late")).unwrap(), &before);
    assert!(matches!(
        try_override(&mut w, "late", 61, at(9, 0)),
        Ok(PermitState::ActiveOverridden { .. })
    ));
}

#[test]
fn override_from_requested_inserts_activity() {
    let mut w = world();
    let plant = space(&w, "L2-plant-room");
    approved(&mut w, "hot", "hot-work", near_plant_room(), win(8, 12));
    go(&mut w, &ivan(), "hot", Transition::Issue, at(8, 0)).unwrap();
    create(&mut w, "gas", "gas-line-work", plant, win(8, 12));
    go(&mut w, &alice(), "gas", Transition::Request, at(8, 30)).unwrap();
    let err = go(&mut w, &bob(), "gas", Transition::Approve, at(8, 45)).unwrap_err();
    assert!(matches!(err, PermitError::Blocked(_)), "{err:?}");
    assert_eq!(state(&w, "gas"), PermitState::Requested);
    assert!(w.site.activity(&activity_id("gas")).is_none());

    let rules = w.site.packs().override_rules().unwrap();
    let s = w
        .book
        .override_permit(
            &mut w.site,
            &w.engine,
            &oscar(),
            &pid("gas"),
            "gas leak".into(),
            "environmental-release".into(),
            60,
            &rules,
            at(9, 0),
            Ok(()),
            &[],
            &trained,
        )
        .unwrap();
    assert!(matches!(s, PermitState::ActiveOverridden { .. }), "{s:?}");
    let a = &w.site.activity(&activity_id("gas")).unwrap().activity;
    assert!(a.gated);
    assert_eq!(a.window, win(8, 12));
    assert!(
        w.book
            .get(&pid("gas"))
            .unwrap()
            .last_decision
            .as_ref()
            .unwrap()
            .verdict
            .is_red()
    );
}

#[test]
fn override_from_requested_suspend_resume_requires_approval() {
    let mut w = world();
    requested_gas(&mut w);
    assert!(!w.book.get(&pid("gas")).unwrap().approved);
    override_of(&mut w, "gas", 60, at(9, 0));
    assert!(!w.book.get(&pid("gas")).unwrap().approved);
    let s = go(
        &mut w,
        &bob(),
        "gas",
        Transition::Suspend {
            reason: "leak contained".into(),
        },
        at(9, 10),
    )
    .unwrap();
    assert!(matches!(
        s,
        PermitState::Suspended {
            by_system: false,
            ..
        }
    ));
    // The conflict goes away: the hot work is completed and closed.
    go(&mut w, &alice(), "hot", Transition::Complete, at(9, 15)).unwrap();
    go(&mut w, &bob(), "hot", Transition::Close, at(9, 16)).unwrap();

    // Resume is refused: the override stood in for an approval only while
    // it lasted.
    let before = w.book.get(&pid("gas")).unwrap().clone();
    let err = go(&mut w, &ivan(), "gas", Transition::Resume, at(9, 20)).unwrap_err();
    assert_eq!(
        err,
        PermitError::InvalidTransition {
            from: "Suspended".into(),
            transition: TransitionName::Resume,
        }
    );
    assert_eq!(w.book.get(&pid("gas")).unwrap(), &before);
    // Its activity keeps blocking while Suspended.
    assert!(w.site.activity(&activity_id("gas")).unwrap().activity.gated);

    // Only the area authority approves; the permit stays Suspended.
    assert!(matches!(
        go(&mut w, &ivan(), "gas", Transition::Approve, at(9, 25)),
        Err(PermitError::Forbidden { .. })
    ));
    let s = go(&mut w, &bob(), "gas", Transition::Approve, at(9, 25)).unwrap();
    assert_eq!(s, before.state);
    let p = w.book.get(&pid("gas")).unwrap();
    assert!(p.approved);
    assert_eq!(
        p.signatures.last().unwrap().transition,
        TransitionName::Approve
    );
    assert!(w.site.activity(&activity_id("gas")).is_some());
    // A second approval is not a valid transition.
    assert!(matches!(
        go(&mut w, &bob(), "gas", Transition::Approve, at(9, 26)),
        Err(PermitError::InvalidTransition { .. })
    ));

    // Now the normal Resume follows (controls confirmed first).
    let kinds: Vec<ControlKindId> = w
        .book
        .get(&pid("gas"))
        .unwrap()
        .controls
        .iter()
        .map(|c| c.control.kind.clone())
        .collect();
    let packs = w.site.packs().clone();
    for k in kinds {
        let role = packs.control(&k).unwrap().confirm_role.clone();
        let who = ActorContext::new(ActorId::new("fran"), BTreeSet::from([role]));
        w.book
            .confirm_control(&who, &pid("gas"), &k, &packs, at(9, 28))
            .unwrap();
    }
    let s = go(&mut w, &ivan(), "gas", Transition::Resume, at(9, 30)).unwrap();
    assert_eq!(s, PermitState::Active);
}

// ---------------------------------------------------------------------------
// Allowed transitions (what a client may offer the caller)
// ---------------------------------------------------------------------------

/// Every transition, with a handover offered to someone who is neither the
/// holder nor any test actor.
fn every_transition() -> Vec<Transition> {
    vec![
        Transition::Request,
        Transition::Approve,
        Transition::Reject,
        Transition::Issue,
        Transition::Suspend {
            reason: "stop".into(),
        },
        Transition::Resume,
        Transition::Complete,
        Transition::Close,
        Transition::Cancel,
        Transition::Handover {
            to: ActorId::new("zed"),
        },
        Transition::AcceptHandover,
        Transition::WithdrawHandover,
    ]
}

/// One permit in every state reachable in the facility pack: the scenario
/// name, the world and the permit's id.
fn reachable_states() -> Vec<(&'static str, World, &'static str)> {
    let mut out = Vec::new();

    let mut w = world();
    let office = space(&w, "L2-office");
    create(&mut w, "p", "hot-work", office, win(8, 12));
    out.push(("draft", w, "p"));

    let mut w = world();
    let office = space(&w, "L2-office");
    create(&mut w, "p", "hot-work", office, win(8, 12));
    go(&mut w, &alice(), "p", Transition::Request, at(7, 0)).unwrap();
    out.push(("requested", w, "p"));

    let mut w = world();
    let office = space(&w, "L2-office");
    approved(&mut w, "p", "hot-work", office, win(8, 12));
    out.push(("approved", w, "p"));

    let mut w = world();
    blocked_hot(&mut w);
    out.push(("approved_blocked", w, "hot"));

    let mut w = world();
    active_permit(&mut w, "p");
    out.push(("active", w, "p"));

    let mut w = world();
    active_permit(&mut w, "p");
    offer(&mut w, "p", "carol", at(8, 30));
    out.push(("active_offered", w, "p"));

    let mut w = world();
    active_permit(&mut w, "p");
    go(
        &mut w,
        &bob(),
        "p",
        Transition::Suspend {
            reason: "pause".into(),
        },
        at(8, 30),
    )
    .unwrap();
    out.push(("suspended", w, "p"));

    let mut w = world();
    active_permit(&mut w, "p");
    go(
        &mut w,
        &bob(),
        "p",
        Transition::Suspend {
            reason: "pause".into(),
        },
        at(8, 30),
    )
    .unwrap();
    offer(&mut w, "p", "carol", at(8, 40));
    out.push(("suspended_offered", w, "p"));

    let mut w = world();
    suspended_hot(&mut w);
    out.push(("suspended_system", w, "hot"));

    let mut w = world();
    requested_gas(&mut w);
    out.push(("requested_blocked", w, "gas"));

    let mut w = world();
    requested_gas(&mut w);
    override_of(&mut w, "gas", 60, at(8, 50));
    out.push(("active_overridden", w, "gas"));

    let mut w = world();
    requested_gas(&mut w);
    override_of(&mut w, "gas", 60, at(8, 50));
    go(
        &mut w,
        &bob(),
        "gas",
        Transition::Suspend {
            reason: "pause".into(),
        },
        at(8, 55),
    )
    .unwrap();
    out.push(("suspended_unapproved", w, "gas"));

    let mut w = world();
    active_permit(&mut w, "p");
    go(&mut w, &alice(), "p", Transition::Complete, at(9, 0)).unwrap();
    out.push(("awaiting_close", w, "p"));

    let mut w = world();
    active_permit(&mut w, "p");
    w.book.tick(&mut w.site, &w.engine, at(12, 0)).unwrap();
    assert_eq!(state(&w, "p"), PermitState::Expired);
    out.push(("expired", w, "p"));

    let mut w = world();
    active_permit(&mut w, "p");
    go(&mut w, &alice(), "p", Transition::Complete, at(9, 0)).unwrap();
    go(&mut w, &bob(), "p", Transition::Close, at(9, 30)).unwrap();
    out.push(("closed", w, "p"));

    let mut w = world();
    let office = space(&w, "L2-office");
    create(&mut w, "p", "hot-work", office, win(8, 12));
    go(&mut w, &alice(), "p", Transition::Request, at(7, 0)).unwrap();
    go(&mut w, &bob(), "p", Transition::Reject, at(7, 10)).unwrap();
    out.push(("rejected", w, "p"));

    let mut w = world();
    let office = space(&w, "L2-office");
    create(&mut w, "p", "hot-work", office, win(8, 12));
    go(&mut w, &alice(), "p", Transition::Cancel, at(7, 10)).unwrap();
    out.push(("cancelled", w, "p"));

    out
}

/// The callers tried against every state: each single pack role (holder
/// and offered party included), no role, and every role at once.
fn callers() -> Vec<ActorContext> {
    let all: BTreeSet<RoleId> = [
        "requester",
        "area-authority",
        "issuer",
        "fire-watch",
        "gas-tester",
        "override-authority",
    ]
    .into_iter()
    .map(RoleId::new)
    .collect();
    vec![
        alice(),
        carol(),
        bob(),
        ivan(),
        fran(),
        oscar(),
        actor("gus", "gas-tester"),
        ActorContext::new(ActorId::new("nobody"), BTreeSet::new()),
        ActorContext::new(ActorId::new("alice"), all.clone()),
        ActorContext::new(ActorId::new("carol"), all),
    ]
}

#[test]
fn allowed_transitions_match_transition_checks() {
    let mut listed_somewhere = BTreeSet::new();
    for (name, w, id) in reachable_states() {
        // Before and after the window end (08:00–12:00).
        for now in [at(9, 0), at(12, 0), at(13, 0)] {
            for who in callers() {
                let allowed = w
                    .book
                    .allowed_transitions(&w.site, &who, &pid(id), now, &trained);
                for t in every_transition() {
                    let tn = t.name();
                    let mut site = w.site.clone();
                    let mut book = w.book.clone();
                    let res = book.transition(
                        &mut site,
                        &w.engine,
                        &who,
                        &pid(id),
                        t,
                        now,
                        Ok(()),
                        &trained,
                    );
                    let refused = matches!(
                        res,
                        Err(PermitError::Forbidden { .. } | PermitError::InvalidTransition { .. })
                    );
                    assert_eq!(
                        allowed.contains(&tn),
                        !refused,
                        "{name} at {now} for {who:?}: {tn:?} -> {res:?}; listed {allowed:?}"
                    );
                    if !refused {
                        listed_somewhere.insert(tn);
                    }
                }
                // Listed in declaration order, each once.
                let mut sorted = allowed.clone();
                sorted.sort();
                sorted.dedup();
                assert_eq!(allowed, sorted, "{name}");
            }
        }
    }
    // The scenarios exercise every transition at least once.
    assert_eq!(listed_somewhere.len(), 12, "{listed_somewhere:?}");
}

#[test]
fn allowed_transitions_of_unknown_permit_is_empty() {
    let w = world();
    let all = callers().pop().unwrap();
    assert!(
        w.book
            .allowed_transitions(&w.site, &all, &pid("nope"), at(9, 0), &trained)
            .is_empty()
    );
}

#[test]
fn allowed_handover_only_for_holder() {
    let mut w = world();
    active_permit(&mut w, "p1");
    let allowed = |w: &World, who: &ActorContext| {
        w.book
            .allowed_transitions(&w.site, who, &pid("p1"), at(9, 0), &trained)
    };
    // The holder may offer; another requester may not, nor accept or
    // withdraw while nothing is pending.
    assert!(allowed(&w, &alice()).contains(&TransitionName::Handover));
    let carols = allowed(&w, &carol());
    for t in [
        TransitionName::Handover,
        TransitionName::AcceptHandover,
        TransitionName::WithdrawHandover,
    ] {
        assert!(!carols.contains(&t), "{t:?} in {carols:?}");
    }

    offer(&mut w, "p1", "carol", at(9, 0));
    // One offer at a time: the holder may only withdraw it.
    let alices = allowed(&w, &alice());
    assert!(!alices.contains(&TransitionName::Handover), "{alices:?}");
    assert!(alices.contains(&TransitionName::WithdrawHandover));
    assert!(!alices.contains(&TransitionName::AcceptHandover));
    // Only the offered actor may accept it.
    let carols = allowed(&w, &carol());
    assert!(carols.contains(&TransitionName::AcceptHandover));
    assert!(!carols.contains(&TransitionName::WithdrawHandover));
    assert!(!carols.contains(&TransitionName::Handover));
    let daves = allowed(&w, &actor("dave", "requester"));
    assert!(!daves.contains(&TransitionName::AcceptHandover));
}

#[test]
fn required_gas_test_attaches_evidence_control_at_creation() {
    let mut w = world();
    let plant = space(&w, "L2-plant-room");
    create(
        &mut w,
        "cse",
        "confined-space-entry",
        plant.clone(),
        win(8, 12),
    );
    create(&mut w, "hot", "hot-work", near_plant_room(), win(8, 12));
    let cse = w.book.get(&pid("cse")).unwrap();
    assert!(cse.gas_test_required);
    assert_eq!(cse.controls.len(), 1);
    assert_eq!(cse.controls[0].control.kind, ControlKindId::new("gas-test"));
    assert_eq!(cse.controls[0].confirmed_by, None);
    let hot = w.book.get(&pid("hot")).unwrap();
    assert!(!hot.gas_test_required);
    assert!(hot.controls.is_empty());
}

#[test]
fn evidence_control_set_by_evidence_never_by_signature() {
    let mut w = world();
    let plant = space(&w, "L2-plant-room");
    create(&mut w, "cse", "confined-space-entry", plant, win(8, 12));
    let kind = ControlKindId::new("gas-test");
    assert_eq!(
        w.book.confirm_control(
            &actor("gus", "gas-tester"),
            &pid("cse"),
            &kind,
            w.site.packs(),
            at(7, 0)
        ),
        Err(PermitError::EvidenceLinked)
    );
    let pass = (ActorId::new("gus"), at(7, 0), at(9, 0));
    w.book.set_evidence(&pid("cse"), &kind, Some(pass)).unwrap();
    let c = &w.book.get(&pid("cse")).unwrap().controls[0];
    assert!(c.is_confirmed_at(at(8, 59)));
    assert!(!c.is_confirmed_at(at(9, 0)));
    w.book.set_evidence(&pid("cse"), &kind, None).unwrap();
    let c = &w.book.get(&pid("cse")).unwrap().controls[0];
    assert_eq!(
        (c.confirmed_by.clone(), c.confirmed_at, c.valid_until),
        (None, None, None)
    );
    assert_eq!(
        w.book.set_evidence(&pid("nope"), &kind, None),
        Err(PermitError::UnknownPermit)
    );
}

/// The one list of transitions that make the site safer (used by the role
/// check, recorded apply and the effects guard): exactly the stopping and
/// ending transitions.
#[test]
fn reduces_risk_is_the_stopping_transitions() {
    use TransitionName as T;
    let all = [
        T::Request,
        T::Approve,
        T::Reject,
        T::Issue,
        T::Suspend,
        T::Resume,
        T::Complete,
        T::Close,
        T::Cancel,
        T::Handover,
        T::AcceptHandover,
        T::WithdrawHandover,
    ];
    let reducing: Vec<T> = all
        .into_iter()
        .filter(|t| permo_mod_permits::reduces_risk(*t))
        .collect();
    assert_eq!(
        reducing,
        vec![T::Reject, T::Suspend, T::Complete, T::Close, T::Cancel]
    );
}
