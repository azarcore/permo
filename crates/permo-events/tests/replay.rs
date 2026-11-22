#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;
use std::path::Path;

use chrono::{TimeZone, Utc};
use permo_core::{
    ActivityId, ActorId, ControlKindId, PermitId, RoleId, SpaceId, TimeWindow, Timestamp,
    WorkTypeId,
};
use permo_events::*;
use permo_mod_permits::Transition;
use permo_mod_zones::SiteModel;
use permo_pack::{
    PackSources, SignableAction, load_pack_from_sources, read_pack_sources, statement_hash,
};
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

fn sources() -> PackSources {
    read_pack_sources(Path::new(FACILITY)).unwrap()
}

fn pin_of(sources: &PackSources) -> PackPin {
    let pack = load_pack_from_sources(sources).unwrap();
    PackPin {
        id: pack.manifest.id.clone(),
        version: pack.manifest.version.to_string(),
        content_hash: content_hash(sources),
    }
}

fn pin() -> PackPin {
    pin_of(&sources())
}

fn resolver() -> MemoryResolver {
    let s = sources();
    MemoryResolver(BTreeMap::from([(pin_of(&s), s)]))
}

fn model_text() -> String {
    std::fs::read_to_string(BUILDING).unwrap()
}

fn site_created() -> EventBody {
    let model = SiteModel::from_toml_str("site_model.toml", &model_text()).unwrap();
    EventBody::SiteCreated {
        site: model.site.as_str().to_string(),
        engine_version: ENGINE_VERSION.into(),
        site_model_toml: model_text(),
        vocabulary_toml: std::fs::read_to_string(VOCAB).unwrap(),
        packs: vec![pin()],
        admins: vec!["root".into()],
    }
}

fn at(h: u32, m: u32) -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 23, h, m, 0).unwrap()
}

fn win(h0: u32, h1: u32) -> TimeWindow {
    TimeWindow::new(at(h0, 0), Some(at(h1, 0))).unwrap()
}

fn plant_room() -> Shape {
    let model = SiteModel::from_toml_str("site_model.toml", &model_text()).unwrap();
    model
        .space_shape(&SpaceId::new("L2-plant-room"))
        .unwrap()
        .clone()
}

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

/// A site under test: the live state plus every event body produced.
struct Log {
    state: SiteState,
    bodies: Vec<EventBody>,
    resolver: MemoryResolver,
}

impl Log {
    fn new() -> Log {
        let resolver = resolver();
        let created = site_created();
        let state = match SiteState::create(&created, &resolver) {
            Ok(s) => s,
            Err(e) => panic!("create: {e:?}"),
        };
        Log {
            state,
            bodies: vec![created],
            resolver,
        }
    }

    /// Runs `command`, signed (if signable) with the active packs'
    /// statement re-authenticated at `now`.
    fn run(&mut self, actor: Option<&str>, now: Timestamp, command: Command) -> EventBody {
        let command = signed(&self.state, command, now);
        self.run_unsigned(actor, now, command)
    }

    /// Runs `command` exactly as given.
    fn run_unsigned(&mut self, actor: Option<&str>, now: Timestamp, command: Command) -> EventBody {
        let env = CommandEnvelope {
            actor: actor.map(ActorId::new),
            now,
            command,
        };
        let body = self.state.execute(env, &self.resolver).unwrap();
        self.bodies.push(body.clone());
        body
    }

    fn grant(&mut self, now: Timestamp, actor: &str, role: &str) -> EventBody {
        self.run(
            Some("root"),
            now,
            Command::GrantRole {
                actor: ActorId::new(actor),
                role: RoleId::new(role),
            },
        )
    }

    fn create(&mut self, now: Timestamp, id: &str, ty: &str, volume: Shape) -> EventBody {
        self.run(
            Some("alice"),
            now,
            Command::CreatePermit {
                permit: PermitId::new(id),
                permit_type: format!("facility-maintenance/{ty}"),
                holder: ActorId::new("alice"),
                volume,
                window: win(8, 12),
            },
        )
    }

    fn transition(&mut self, now: Timestamp, actor: &str, id: &str, t: Transition) -> EventBody {
        self.run(
            Some(actor),
            now,
            Command::Transition {
                permit: PermitId::new(id),
                transition: t,
                signature: None,
            },
        )
    }

    fn state_of(&self, id: &str) -> String {
        dto::state_name(
            &self
                .state
                .runtime
                .permits
                .get(&PermitId::new(id))
                .unwrap()
                .state,
        )
        .to_string()
    }
}

/// `command` with its signature set to the active packs' statement for its
/// action, re-authenticated at `at` (unchanged if not signable).
fn signed(state: &SiteState, mut command: Command, at: Timestamp) -> Command {
    let sig = command
        .signable_action()
        .and_then(|a| state.runtime.site.packs().statement(a))
        .map(|(_, s)| SignatureInput::of(s, at));
    match &mut command {
        Command::Transition { signature, .. }
        | Command::ConfirmControl { signature, .. }
        | Command::ActivatePacks { signature, .. }
        | Command::Override { signature, .. } => *signature = sig,
        _ => {}
    }
    command
}

fn activation_signature(state: &SiteState, at: Timestamp) -> Option<SignatureInput> {
    state
        .runtime
        .site
        .packs()
        .statement(SignableAction::ActivatePacks)
        .map(|(_, s)| SignatureInput::of(s, at))
}

fn outcome(body: &EventBody) -> OutcomeDto {
    match body {
        EventBody::PacksActivated { outcome, .. }
        | EventBody::RoleGranted { outcome, .. }
        | EventBody::RoleRevoked { outcome, .. }
        | EventBody::AreaClosed { outcome, .. }
        | EventBody::AreaReopened { outcome, .. }
        | EventBody::PermitCreated { outcome, .. }
        | EventBody::PermitTransitioned { outcome, .. }
        | EventBody::ControlConfirmed { outcome, .. }
        | EventBody::Ticked { outcome, .. } => outcome.clone(),
        other => panic!("no outcome on {other:?}"),
    }
}

fn err(name: &str) -> OutcomeDto {
    OutcomeDto::Error { error: name.into() }
}

fn state(name: &str) -> OutcomeDto {
    OutcomeDto::State { state: name.into() }
}

fn staffed() -> Log {
    let mut log = Log::new();
    log.grant(at(7, 0), "alice", "requester");
    log.grant(at(7, 0), "bob", "area-authority");
    log.grant(at(7, 0), "ivan", "issuer");
    log.grant(at(7, 0), "fran", "fire-watch");
    log
}

/// The gas-leak day: gas-line work goes active, hot work nearby is blocked,
/// the area authority closes the area, the day ticks past the window.
fn gas_leak_day() -> Log {
    let mut log = staffed();
    log.create(at(7, 5), "gas", "gas-line-work", plant_room());
    log.transition(at(7, 10), "alice", "gas", Transition::Request);
    log.transition(at(7, 20), "bob", "gas", Transition::Approve);
    let issued = log.transition(at(8, 0), "ivan", "gas", Transition::Issue);
    assert_eq!(outcome(&issued), state("active"));

    log.create(at(8, 5), "hot", "hot-work", near_plant_room());
    log.transition(at(8, 10), "alice", "hot", Transition::Request);
    let blocked = log.transition(at(8, 15), "bob", "hot", Transition::Approve);
    assert_eq!(outcome(&blocked), err("Blocked"));
    let confirmed = log.run(
        Some("fran"),
        at(8, 20),
        Command::ConfirmControl {
            permit: PermitId::new("hot"),
            control: ControlKindId::new("fire-watch"),
            signature: None,
        },
    );
    assert_eq!(outcome(&confirmed), OutcomeDto::Ok);
    let check = log.run(
        Some("alice"),
        at(8, 25),
        Command::Check {
            work_type: WorkTypeId::new("facility-maintenance/hot-work"),
            volume: near_plant_room(),
            window: win(9, 10),
        },
    );
    let EventBody::CheckRecorded { decision, .. } = &check else {
        panic!("{check:?}");
    };
    assert_eq!(decision.verdict, "red");

    let activated = log.run(
        Some("root"),
        at(8, 30),
        Command::ActivatePacks {
            packs: vec![pin()],
            signature: None,
        },
    );
    assert_eq!(outcome(&activated), OutcomeDto::Ok);

    let closed = log.run(
        Some("bob"),
        at(9, 0),
        Command::CloseArea {
            area: ActivityId::new("closure"),
            label: "Gas leak".into(),
            volume: plant_room(),
            window: win(9, 11),
        },
    );
    assert_eq!(outcome(&closed), OutcomeDto::Ok);
    let EventBody::AreaClosed { rechecks, .. } = &closed else {
        panic!("{closed:?}");
    };
    assert!(
        rechecks.iter().any(|r| r.activity == "permit:gas"),
        "{rechecks:?}"
    );
    let reopened = log.run(
        Some("bob"),
        at(11, 0),
        Command::ReopenArea {
            area: ActivityId::new("closure"),
        },
    );
    assert_eq!(outcome(&reopened), OutcomeDto::Ok);

    let ticked = log.run(None, at(12, 30), Command::Tick);
    assert_eq!(outcome(&ticked), OutcomeDto::Ok);
    let EventBody::Ticked { changed, .. } = &ticked else {
        panic!("{ticked:?}");
    };
    assert!(changed.iter().any(|c| c == "gas"), "{changed:?}");
    log
}

#[test]
fn sr_aud_001_replay_reproduces_every_outcome() {
    let log = gas_leak_day();
    // apply re-executes every body and requires encode(produced) == encode(stored).
    let replayed = match replay(&log.bodies, &log.resolver) {
        Ok(s) => s,
        Err(e) => panic!("replay: {e}"),
    };
    for p in log.state.runtime.permits.permits() {
        let r = replayed.runtime.permits.get(&p.id).unwrap();
        assert_eq!(r.state, p.state, "{}", p.id);
        assert_eq!(r.last_decision, p.last_decision, "{}", p.id);
    }
    assert_eq!(
        replayed.runtime.permits.permits().count(),
        log.state.runtime.permits.permits().count()
    );
    assert_eq!(replayed.roles, log.state.roles);
    assert_eq!(replayed.packs, log.state.packs);
    assert_eq!(replayed.seq, log.state.seq);
    assert_eq!(replayed.seq, i64::try_from(log.bodies.len()).unwrap());
    assert_eq!(replayed.last_now, log.state.last_now);
    assert_eq!(replayed.site, log.state.site);
}

fn position(log: &Log, pred: impl Fn(&EventBody) -> bool) -> usize {
    log.bodies.iter().position(pred).unwrap()
}

#[test]
fn sr_aud_002_altered_outcome_detected() {
    let log = gas_leak_day();

    // An issued permit's outcome rewritten to `approved`.
    let i = position(
        &log,
        |b| matches!(b, EventBody::PermitTransitioned { outcome, .. } if *outcome == state("active")),
    );
    let mut bodies = log.bodies.clone();
    if let EventBody::PermitTransitioned { outcome, .. } = &mut bodies[i] {
        *outcome = state("approved");
    }
    match replay(&bodies, &log.resolver) {
        Err(ReplayError::Divergence { seq, .. }) => {
            assert_eq!(seq, i64::try_from(i).unwrap() + 1);
        }
        Err(e) => panic!("expected Divergence, got {e}"),
        Ok(_) => panic!("altered outcome replayed"),
    }

    // The blocked approval's red verdict rewritten to green.
    let j = position(
        &log,
        |b| matches!(b, EventBody::PermitTransitioned { outcome, .. } if *outcome == err("Blocked")),
    );
    let mut bodies = log.bodies.clone();
    if let EventBody::PermitTransitioned {
        decision: Some(d), ..
    } = &mut bodies[j]
    {
        assert_eq!(d.verdict, "red");
        d.verdict = "green".into();
    }
    match replay(&bodies, &log.resolver) {
        Err(ReplayError::Divergence { seq, .. }) => {
            assert_eq!(seq, i64::try_from(j).unwrap() + 1);
        }
        Err(e) => panic!("expected Divergence, got {e}"),
        Ok(_) => panic!("altered verdict replayed"),
    }
}

#[test]
fn roles_come_from_grants_not_caller() {
    let mut log = Log::new();
    log.grant(at(7, 0), "alice", "requester");
    log.create(at(7, 5), "gas", "gas-line-work", plant_room());
    log.transition(at(7, 10), "alice", "gas", Transition::Request);
    let denied = log.transition(at(7, 15), "alice", "gas", Transition::Approve);
    assert_eq!(outcome(&denied), err("Forbidden"));
    assert_eq!(log.state_of("gas"), "requested");

    log.grant(at(7, 20), "alice", "area-authority");
    let approved = log.transition(at(7, 25), "alice", "gas", Transition::Approve);
    assert_eq!(outcome(&approved), state("approved"));
    assert!(replay(&log.bodies, &log.resolver).is_ok());
}

#[test]
fn non_admin_cannot_grant_or_activate() {
    let mut log = Log::new();
    let granted = log.run(
        Some("bob"),
        at(7, 0),
        Command::GrantRole {
            actor: ActorId::new("bob"),
            role: RoleId::new(SITE_ADMIN),
        },
    );
    assert_eq!(outcome(&granted), err("Forbidden"));
    assert!(!log.state.roles.has(&ActorId::new("bob"), SITE_ADMIN));

    let activated = log.run(
        Some("bob"),
        at(7, 5),
        Command::ActivatePacks {
            packs: vec![pin()],
            signature: None,
        },
    );
    assert_eq!(outcome(&activated), err("Forbidden"));

    let closed = log.run(
        Some("bob"),
        at(7, 10),
        Command::CloseArea {
            area: ActivityId::new("closure"),
            label: "x".into(),
            volume: plant_room(),
            window: win(9, 10),
        },
    );
    assert_eq!(outcome(&closed), err("Forbidden"));
    assert_eq!(log.state.seq, 4);
    assert!(replay(&log.bodies, &log.resolver).is_ok());
}

#[test]
fn last_admin_cannot_be_revoked() {
    let mut log = Log::new();
    let revoke = |actor: &str| Command::RevokeRole {
        actor: ActorId::new(actor),
        role: RoleId::new(SITE_ADMIN),
    };
    let refused = log.run(Some("root"), at(7, 0), revoke("root"));
    assert_eq!(outcome(&refused), err("LastAdmin"));
    assert!(log.state.roles.has(&ActorId::new("root"), SITE_ADMIN));

    log.grant(at(7, 5), "carol", SITE_ADMIN);
    let revoked = log.run(Some("carol"), at(7, 10), revoke("root"));
    assert_eq!(outcome(&revoked), OutcomeDto::Ok);
    assert!(!log.state.roles.has(&ActorId::new("root"), SITE_ADMIN));
    let refused = log.run(Some("carol"), at(7, 15), revoke("carol"));
    assert_eq!(outcome(&refused), err("LastAdmin"));
    assert!(replay(&log.bodies, &log.resolver).is_ok());
}

#[test]
fn command_time_cannot_go_backwards() {
    let mut log = Log::new();
    log.run(None, at(9, 0), Command::Tick);
    let seq = log.state.seq;
    let env = CommandEnvelope {
        actor: None,
        now: at(8, 59),
        command: Command::Tick,
    };
    let rejected = log.state.execute(env, &log.resolver);
    assert_eq!(
        rejected,
        Err(CommandRejected::TimeWentBackwards {
            last: at(9, 0),
            now: at(8, 59),
        })
    );
    assert_eq!(log.state.seq, seq);
    assert_eq!(log.state.last_now, Some(at(9, 0)));

    // A non-tick command without an actor is rejected without an event.
    let env = CommandEnvelope {
        actor: None,
        now: at(9, 5),
        command: Command::ReopenArea {
            area: ActivityId::new("closure"),
        },
    };
    assert_eq!(
        log.state.execute(env, &log.resolver),
        Err(CommandRejected::MissingActor)
    );
    assert_eq!(log.state.seq, seq);
    assert_eq!(log.state.last_now, Some(at(9, 0)));

    // The same instant is allowed (non-decreasing).
    log.run(None, at(9, 0), Command::Tick);
    assert_eq!(log.state.seq, seq + 1);
}

#[test]
fn failed_command_still_recorded_and_replayed() {
    let mut log = staffed();
    log.create(at(7, 5), "gas", "gas-line-work", plant_room());
    log.transition(at(7, 10), "alice", "gas", Transition::Request);
    log.transition(at(7, 20), "bob", "gas", Transition::Approve);
    log.transition(at(8, 0), "ivan", "gas", Transition::Issue);
    log.create(at(8, 5), "hot", "hot-work", near_plant_room());
    log.transition(at(8, 10), "alice", "hot", Transition::Request);
    let seq_before = log.state.seq;
    let blocked = log.transition(at(8, 15), "bob", "hot", Transition::Approve);
    assert_eq!(log.state.seq, seq_before + 1);
    let EventBody::PermitTransitioned {
        outcome, decision, ..
    } = &blocked
    else {
        panic!("{blocked:?}");
    };
    assert_eq!(*outcome, err("Blocked"));
    assert_eq!(decision.as_ref().unwrap().verdict, "red");
    assert_eq!(log.state_of("hot"), "requested");

    let replayed = match replay(&log.bodies, &log.resolver) {
        Ok(s) => s,
        Err(e) => panic!("replay: {e}"),
    };
    assert_eq!(replayed.seq, log.state.seq);
}

#[test]
fn pack_hash_mismatch_refused() {
    let mut altered = sources();
    let matrix = altered["matrix.toml"].replace("forbidden", "allowed");
    altered.insert("matrix.toml".into(), matrix);
    let resolver = MemoryResolver(BTreeMap::from([(pin(), altered)]));
    match SiteState::create(&site_created(), &resolver) {
        Err(ReplayError::PackHashMismatch { .. }) => {}
        Err(e) => panic!("expected PackHashMismatch, got {e}"),
        Ok(_) => panic!("altered pack loaded"),
    }
}

#[test]
fn replay_must_start_with_site_created() {
    let log = gas_leak_day();
    match replay(&log.bodies[1..], &log.resolver) {
        Err(ReplayError::NotSiteCreated) => {}
        Err(e) => panic!("expected NotSiteCreated, got {e}"),
        Ok(_) => panic!("replayed without site_created"),
    }
}

/// The facility pack with a different display name: same id and version,
/// different content hash.
fn renamed_sources() -> PackSources {
    let mut s = sources();
    let manifest = s["pack.toml"].replace("Facility Maintenance", "Facility Maintenance (rev)");
    assert_ne!(manifest, s["pack.toml"]);
    s.insert("pack.toml".into(), manifest);
    s
}

#[test]
fn pack_unavailable_rejected_without_event() {
    let mut log = Log::new();
    let seq = log.state.seq;
    let unknown = PackPin {
        content_hash: "00".repeat(32),
        ..pin()
    };
    let activate = |packs: Vec<PackPin>| CommandEnvelope {
        actor: Some(ActorId::new("root")),
        now: at(7, 0),
        command: Command::ActivatePacks {
            packs,
            signature: None,
        },
    };
    match log
        .state
        .execute(activate(vec![unknown.clone()]), &log.resolver)
    {
        Err(CommandRejected::PackUnavailable { pin: p, .. }) => assert_eq!(p, unknown),
        other => panic!("expected PackUnavailable, got {other:?}"),
    }
    assert_eq!(log.state.seq, seq);
    assert_eq!(log.state.last_now, None);

    // Sources whose hash differs from the pin: also unavailable, no event.
    let renamed = pin_of(&renamed_sources());
    let lying = MemoryResolver(BTreeMap::from([(renamed.clone(), sources())]));
    match log.state.execute(activate(vec![renamed.clone()]), &lying) {
        Err(CommandRejected::PackUnavailable { pin: p, reason }) => {
            assert_eq!(p, renamed);
            assert!(reason.contains("content hash"), "{reason}");
        }
        other => panic!("expected PackUnavailable, got {other:?}"),
    }
    assert_eq!(log.state.seq, seq);
    assert_eq!(log.state.packs, vec![pin()]);

    // Pins are resolved for every actor before authorisation: a non-admin
    // naming an unavailable pin is rejected too, without an event.
    let by_bob = CommandEnvelope {
        actor: Some(ActorId::new("bob")),
        ..activate(vec![unknown.clone()])
    };
    match log.state.execute(by_bob, &log.resolver) {
        Err(CommandRejected::PackUnavailable { pin: p, .. }) => assert_eq!(p, unknown),
        other => panic!("expected PackUnavailable, got {other:?}"),
    }
    assert_eq!(log.state.seq, seq);
}

#[test]
fn sr_aud_008_non_admin_activation_resolves_pins_first() {
    let mut log = Log::new();
    let nope = PackPin {
        id: "nope".into(),
        version: "9.9.9".into(),
        content_hash: "00".repeat(32),
    };
    let env = CommandEnvelope {
        actor: Some(ActorId::new("bob")),
        now: at(7, 0),
        command: Command::ActivatePacks {
            packs: vec![nope.clone()],
            signature: None,
        },
    };
    match log.state.execute(env, &log.resolver) {
        Err(CommandRejected::PackUnavailable { pin, .. }) => assert_eq!(pin, nope),
        other => panic!("expected PackUnavailable, got {other:?}"),
    }
    assert_eq!(log.state.seq, 1);
    assert_eq!(log.state.last_now, None);

    // A valid published pin by a non-admin: a recorded Forbidden.
    let renamed_src = renamed_sources();
    let renamed = pin_of(&renamed_src);
    log.resolver.0.insert(renamed.clone(), renamed_src);
    let forbidden = log.run(
        Some("bob"),
        at(7, 5),
        Command::ActivatePacks {
            packs: vec![renamed],
            signature: None,
        },
    );
    assert_eq!(outcome(&forbidden), err("Forbidden"));
    assert_eq!(log.state.packs, vec![pin()]);
    // Replaying a forbidden activation needs no pack beyond the site's own
    // (the store's resolver loads no pins from forbidden activations).
    let replayed = match replay(&log.bodies, &resolver()) {
        Ok(s) => s,
        Err(e) => panic!("replay: {e}"),
    };
    assert_eq!(replayed.seq, 2);
}

#[test]
fn replay_with_missing_pin_is_replay_error() {
    let mut log = Log::new();
    let renamed_src = renamed_sources();
    let renamed = pin_of(&renamed_src);
    log.resolver.0.insert(renamed.clone(), renamed_src);
    let activated = log.run(
        Some("root"),
        at(7, 0),
        Command::ActivatePacks {
            packs: vec![renamed.clone()],
            signature: None,
        },
    );
    assert_eq!(outcome(&activated), OutcomeDto::Ok);
    assert_eq!(log.state.packs, vec![renamed]);
    assert!(replay(&log.bodies, &log.resolver).is_ok());

    // The same log replayed where the activated pin is not available.
    match replay(&log.bodies, &resolver()) {
        Err(ReplayError::Resolve { seq, .. }) => assert_eq!(seq, 2),
        Err(e) => panic!("expected Resolve, got {e}"),
        Ok(_) => panic!("replayed without the pinned pack"),
    }
}

fn far_box(x: f64) -> Shape {
    Shape::Box(Aabb {
        min: Vec3 { x, y: 0.0, z: 4.0 },
        max: Vec3 {
            x: x + 1.0,
            y: 10.0,
            z: 8.0,
        },
    })
}

#[test]
fn failed_gate_other_than_blocked_records_no_decision() {
    let mut log = staffed();
    log.create(at(7, 5), "hot", "hot-work", near_plant_room());
    log.transition(at(7, 10), "alice", "hot", Transition::Request);
    log.transition(at(7, 20), "bob", "hot", Transition::Approve);
    log.transition(at(8, 0), "ivan", "hot", Transition::Issue);
    log.create(at(8, 5), "hot2", "hot-work", far_box(21.0));
    log.transition(at(8, 10), "alice", "hot2", Transition::Request);
    let approved = log.transition(at(8, 15), "bob", "hot2", Transition::Approve);
    let EventBody::PermitTransitioned { decision, .. } = &approved else {
        panic!("{approved:?}");
    };
    assert_eq!(decision.as_ref().unwrap().verdict, "conditional");

    let issued = log.transition(at(8, 20), "ivan", "hot2", Transition::Issue);
    let EventBody::PermitTransitioned {
        outcome, decision, ..
    } = &issued
    else {
        panic!("{issued:?}");
    };
    assert_eq!(*outcome, err("ControlsNotConfirmed"));
    assert_eq!(*decision, None);
    // The permit still has a last decision; the event must not show it.
    assert!(
        log.state
            .runtime
            .permits
            .get(&PermitId::new("hot2"))
            .unwrap()
            .last_decision
            .is_some()
    );

    // A forbidden gate records no decision either.
    let forbidden = log.transition(at(8, 25), "alice", "hot2", Transition::Issue);
    let EventBody::PermitTransitioned {
        outcome, decision, ..
    } = &forbidden
    else {
        panic!("{forbidden:?}");
    };
    assert_eq!(*outcome, err("Forbidden"));
    assert_eq!(*decision, None);
    assert!(replay(&log.bodies, &log.resolver).is_ok());
}

fn nested_union(depth: usize) -> Shape {
    let mut s = far_box(21.0);
    for _ in 0..depth {
        s = Shape::Union { parts: vec![s] };
    }
    s
}

/// Asserts `command` at `now` is rejected with `InvalidInput`, leaves the
/// state untouched and the log still replays.
fn assert_invalid(log: &mut Log, now: Timestamp, command: Command) {
    let (seq, last_now) = (log.state.seq, log.state.last_now);
    let env = CommandEnvelope {
        actor: Some(ActorId::new("alice")),
        now,
        command,
    };
    match log.state.execute(env, &log.resolver) {
        Err(CommandRejected::InvalidInput { .. }) => {}
        other => panic!("expected InvalidInput, got {other:?}"),
    }
    assert_eq!(log.state.seq, seq);
    assert_eq!(log.state.last_now, last_now);
    assert!(replay(&log.bodies, &log.resolver).is_ok());
}

fn check_of(volume: Shape, window: TimeWindow) -> Command {
    Command::Check {
        work_type: WorkTypeId::new("facility-maintenance/hot-work"),
        volume,
        window,
    }
}

#[test]
fn sr_aud_007_non_finite_volume_rejected_without_event() {
    let mut log = staffed();
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let volume = far_box(bad);
        assert_invalid(&mut log, at(8, 0), check_of(volume.clone(), win(9, 10)));
        assert_invalid(
            &mut log,
            at(8, 0),
            Command::CreatePermit {
                permit: PermitId::new("p"),
                permit_type: "facility-maintenance/hot-work".into(),
                holder: ActorId::new("alice"),
                volume: volume.clone(),
                window: win(9, 10),
            },
        );
        assert_invalid(
            &mut log,
            at(8, 0),
            Command::CloseArea {
                area: ActivityId::new("closure"),
                label: "x".into(),
                volume,
                window: win(9, 10),
            },
        );
    }
}

#[test]
fn sr_aud_007_deep_union_rejected_without_event() {
    let mut log = staffed();
    // 16 levels are accepted and recorded.
    let ok = log.run(
        Some("alice"),
        at(8, 0),
        check_of(nested_union(16), win(9, 10)),
    );
    assert!(matches!(ok, EventBody::CheckRecorded { .. }));
    for depth in [17, 130] {
        assert_invalid(
            &mut log,
            at(8, 5),
            check_of(nested_union(depth), win(9, 10)),
        );
    }
}

#[test]
fn sr_aud_007_out_of_range_year_rejected_without_event() {
    let mut log = staffed();
    let y10000 = Utc.with_ymd_and_hms(10000, 1, 1, 0, 0, 0).unwrap();
    let y1969 = Utc.with_ymd_and_hms(1969, 12, 31, 0, 0, 0).unwrap();
    let far = TimeWindow::new(at(9, 0), Some(y10000)).unwrap();
    assert_invalid(&mut log, at(8, 0), check_of(far_box(21.0), far));
    let early = TimeWindow::new(y1969, Some(at(9, 0))).unwrap();
    assert_invalid(&mut log, at(8, 0), check_of(far_box(21.0), early));
    assert_invalid(&mut log, y10000, check_of(far_box(21.0), win(9, 10)));
    let (seq, last_now) = (log.state.seq, log.state.last_now);
    let tick = CommandEnvelope {
        actor: None,
        now: y10000,
        command: Command::Tick,
    };
    assert!(matches!(
        log.state.execute(tick, &log.resolver),
        Err(CommandRejected::InvalidInput { .. })
    ));
    assert_eq!((log.state.seq, log.state.last_now), (seq, last_now));
    // Year 9999 is still recordable.
    let y9999 = Utc.with_ymd_and_hms(9999, 12, 31, 23, 0, 0).unwrap();
    log.run(None, y9999, Command::Tick);
    assert!(replay(&log.bodies, &log.resolver).is_ok());
}

#[test]
fn replay_refuses_other_engine_version() {
    let EventBody::SiteCreated { engine_version, .. } = site_created() else {
        panic!("site_created");
    };
    assert_eq!(engine_version, ENGINE_VERSION);
    // The safety workflow changed command semantics (ruling S23).
    assert_eq!(ENGINE_VERSION, "0.2.0");
    // Logs written before it ("0.1.0") are refused explicitly.
    for version in ["0.0.0-other", "0.1.0"] {
        let mut other = site_created();
        if let EventBody::SiteCreated { engine_version, .. } = &mut other {
            *engine_version = version.into();
        }
        match SiteState::create(&other, &resolver()) {
            Err(ReplayError::EngineVersion { recorded, running }) => {
                assert_eq!(recorded, version);
                assert_eq!(running, ENGINE_VERSION);
            }
            Err(e) => panic!("expected EngineVersion, got {e}"),
            Ok(_) => panic!("replayed with another engine version"),
        }
    }
}

#[test]
fn empty_activation_rejected() {
    let mut log = Log::new();
    let env = CommandEnvelope {
        actor: Some(ActorId::new("root")),
        now: at(7, 0),
        command: Command::ActivatePacks {
            packs: vec![],
            signature: None,
        },
    };
    match log.state.execute(env, &log.resolver) {
        Err(CommandRejected::InvalidInput { reason }) => assert_eq!(reason, "no packs"),
        other => panic!("expected InvalidInput, got {other:?}"),
    }
    assert_eq!(log.state.seq, 1);
    assert_eq!(log.state.last_now, None);
    assert_eq!(log.state.packs, vec![pin()]);
}

/// A resolver that logs every pin it is asked for.
struct LoggingResolver {
    inner: MemoryResolver,
    calls: std::cell::RefCell<Vec<PackPin>>,
}

impl SourceResolver for LoggingResolver {
    fn pack_sources(&self, pin: &PackPin) -> Result<PackSources, ResolveError> {
        self.calls.borrow_mut().push(pin.clone());
        self.inner.pack_sources(pin)
    }
}

#[test]
fn load_all_resolves_every_pin() {
    let mut log = Log::new();
    // Sources that hash-match their pin but do not load: a deterministic
    // failure (InvalidPack), not an unavailable pack.
    let mut broken = sources();
    broken.insert("matrix.toml".into(), "[[[ not toml".into());
    let broken_pin = PackPin {
        content_hash: content_hash(&broken),
        ..pin()
    };
    let mut inner = resolver();
    inner.0.insert(broken_pin.clone(), broken);
    let logging = LoggingResolver {
        inner,
        calls: std::cell::RefCell::new(Vec::new()),
    };
    let sig = activation_signature(&log.state, at(7, 0));
    let activate = |packs: Vec<PackPin>| CommandEnvelope {
        actor: Some(ActorId::new("root")),
        now: at(7, 0),
        command: Command::ActivatePacks {
            packs,
            signature: sig.clone(),
        },
    };

    // Every pin is resolved even though the first pack is invalid.
    let body = log
        .state
        .execute(activate(vec![broken_pin.clone(), pin()]), &logging)
        .unwrap();
    assert_eq!(outcome(&body), err("InvalidPack"));
    assert_eq!(*logging.calls.borrow(), vec![broken_pin.clone(), pin()]);
    let seq = log.state.seq;

    // An invalid first pack must not hide an unavailable later one: the
    // command is rejected without an event (a recorded activation only
    // names pins the store can resolve on reopen).
    let unknown = PackPin {
        content_hash: "00".repeat(32),
        ..pin()
    };
    logging.calls.borrow_mut().clear();
    match log.state.execute(
        activate(vec![broken_pin.clone(), unknown.clone()]),
        &logging,
    ) {
        Err(CommandRejected::PackUnavailable { pin: p, .. }) => assert_eq!(p, unknown),
        other => panic!("expected PackUnavailable, got {other:?}"),
    }
    assert_eq!(*logging.calls.borrow(), vec![broken_pin, unknown]);
    assert_eq!(log.state.seq, seq);
}

fn transition_cmd(id: &str, t: Transition, signature: Option<SignatureInput>) -> Command {
    Command::Transition {
        permit: PermitId::new(id),
        transition: t,
        signature,
    }
}

fn statement_signature(log: &Log, action: SignableAction, at: Timestamp) -> SignatureInput {
    let (_, s) = log.state.runtime.site.packs().statement(action).unwrap();
    SignatureInput::of(s, at)
}

fn recorded_signature(body: &EventBody) -> Option<SignatureDto> {
    match body {
        EventBody::PacksActivated { signature, .. }
        | EventBody::PermitTransitioned { signature, .. }
        | EventBody::ControlConfirmed { signature, .. } => signature.clone(),
        other => panic!("not signable: {other:?}"),
    }
}

#[test]
fn sr_sig_001_signable_command_without_signature_recorded_as_error() {
    let mut log = staffed();
    log.create(at(7, 5), "hot", "hot-work", near_plant_room());

    let seq = log.state.seq;
    let unsigned = log.run_unsigned(
        Some("alice"),
        at(7, 10),
        transition_cmd("hot", Transition::Request, None),
    );
    assert_eq!(outcome(&unsigned), err("SignatureRequired"));
    assert_eq!(recorded_signature(&unsigned), None);
    assert_eq!(log.state.seq, seq + 1, "the attempt is recorded");
    assert_eq!(log.state_of("hot"), "draft");

    let confirm = log.run_unsigned(
        Some("fran"),
        at(7, 15),
        Command::ConfirmControl {
            permit: PermitId::new("hot"),
            control: ControlKindId::new("fire-watch"),
            signature: None,
        },
    );
    assert_eq!(outcome(&confirm), err("SignatureRequired"));
    assert_eq!(recorded_signature(&confirm), None);

    let activate = log.run_unsigned(
        Some("root"),
        at(7, 20),
        Command::ActivatePacks {
            packs: vec![pin()],
            signature: None,
        },
    );
    assert_eq!(outcome(&activate), err("SignatureRequired"));
    assert_eq!(recorded_signature(&activate), None);
    let EventBody::PacksActivated { rechecks, .. } = &activate else {
        panic!("{activate:?}");
    };
    assert!(rechecks.is_empty(), "nothing was re-checked");

    // An unauthorised actor without a signature: the signature is checked
    // first, nothing runs.
    let forbidden = log.run_unsigned(
        Some("bob"),
        at(7, 25),
        Command::ActivatePacks {
            packs: vec![pin()],
            signature: None,
        },
    );
    assert_eq!(outcome(&forbidden), err("SignatureRequired"));

    // Signed, the same request goes through.
    let signed = log.transition(at(7, 30), "alice", "hot", Transition::Request);
    assert_eq!(outcome(&signed), state("requested"));
    assert!(replay(&log.bodies, &log.resolver).is_ok());
}

#[test]
fn statement_mismatch_recorded() {
    let mut log = staffed();
    log.create(at(7, 5), "hot", "hot-work", near_plant_room());
    let now = at(7, 10);
    let good = statement_signature(&log, SignableAction::Request, now);
    let wrong_action = statement_signature(&log, SignableAction::Approve, now);
    assert_ne!(good, wrong_action);
    let bad = [
        SignatureInput {
            statement_hash: statement_hash("I agree to something else."),
            ..good.clone()
        },
        SignatureInput {
            statement_version: good.statement_version + 1,
            ..good.clone()
        },
        SignatureInput {
            statement_id: format!("{}-x", good.statement_id),
            ..good.clone()
        },
        wrong_action,
    ];
    for sig in bad {
        let body = log.run_unsigned(
            Some("alice"),
            now,
            transition_cmd("hot", Transition::Request, Some(sig.clone())),
        );
        assert_eq!(outcome(&body), err("StatementMismatch"), "{sig:?}");
        // The presented signature is recorded as given.
        assert_eq!(recorded_signature(&body), Some(SignatureDto::from(&sig)));
        assert_eq!(log.state_of("hot"), "draft");
    }
    let ok = log.run_unsigned(
        Some("alice"),
        now,
        transition_cmd("hot", Transition::Request, Some(good.clone())),
    );
    assert_eq!(outcome(&ok), state("requested"));
    assert_eq!(recorded_signature(&ok), Some(SignatureDto::from(&good)));
    assert!(replay(&log.bodies, &log.resolver).is_ok());
}

#[test]
fn stale_reauthentication_recorded() {
    let mut log = staffed();
    log.create(at(7, 5), "hot", "hot-work", near_plant_room());
    let now = at(7, 10);
    let secs = |s: i64| chrono::TimeDelta::seconds(s);
    for reauth in [
        now - secs(REAUTHENTICATION_WINDOW_SECS) - chrono::TimeDelta::nanoseconds(1),
        now - secs(600),
        now + chrono::TimeDelta::nanoseconds(1),
        now + secs(60),
    ] {
        let sig = statement_signature(&log, SignableAction::Request, reauth);
        let body = log.run_unsigned(
            Some("alice"),
            now,
            transition_cmd("hot", Transition::Request, Some(sig)),
        );
        assert_eq!(outcome(&body), err("ReauthenticationStale"), "{reauth}");
        assert_eq!(log.state_of("hot"), "draft");
    }
    // Both bounds are inclusive.
    let oldest = statement_signature(&log, SignableAction::Request, now - secs(120));
    let body = log.run_unsigned(
        Some("alice"),
        now,
        transition_cmd("hot", Transition::Request, Some(oldest)),
    );
    assert_eq!(outcome(&body), state("requested"));
    let newest = statement_signature(&log, SignableAction::Approve, now);
    let body = log.run_unsigned(
        Some("bob"),
        now,
        transition_cmd("hot", Transition::Approve, Some(newest)),
    );
    assert_eq!(outcome(&body), state("approved"));
    assert!(replay(&log.bodies, &log.resolver).is_ok());
}

#[test]
fn signature_replays_exactly() {
    let log = gas_leak_day();
    let signed: Vec<usize> = log
        .bodies
        .iter()
        .enumerate()
        .filter(|(_, b)| {
            matches!(
                b,
                EventBody::PacksActivated { .. }
                    | EventBody::PermitTransitioned { .. }
                    | EventBody::ControlConfirmed { .. }
            )
        })
        .map(|(i, _)| i)
        .collect();
    assert_eq!(signed.len(), 7, "{signed:?}");
    for &i in &signed {
        let sig = recorded_signature(&log.bodies[i]).expect("every signable event is signed");
        assert_eq!(sig.reauthenticated_at, log.bodies[i].now().unwrap());
        assert_eq!(sig.statement_hash.len(), 64);
    }
    let replayed = replay(&log.bodies, &log.resolver).unwrap();
    assert_eq!(replayed.seq, log.state.seq);

    // Any edit of a recorded signature changes the replayed outcome.
    let edits: [fn(&mut SignatureDto); 4] = [
        |s| s.statement_hash = "00".repeat(32),
        |s| s.statement_version += 1,
        |s| s.statement_id.push('x'),
        |s| s.reauthenticated_at -= chrono::TimeDelta::seconds(121),
    ];
    for &i in &signed {
        for edit in edits {
            let mut bodies = log.bodies.clone();
            match &mut bodies[i] {
                EventBody::PacksActivated { signature, .. }
                | EventBody::PermitTransitioned { signature, .. }
                | EventBody::ControlConfirmed { signature, .. } => {
                    edit(signature.as_mut().unwrap());
                }
                _ => unreachable!(),
            }
            match replay(&bodies, &log.resolver) {
                Err(ReplayError::Divergence { seq, .. }) => {
                    assert_eq!(seq, i64::try_from(i).unwrap() + 1);
                }
                Err(e) => panic!("expected Divergence at {i}, got {e}"),
                Ok(_) => panic!("altered signature at {i} replayed"),
            }
        }
        // Removing a signature diverges too.
        let mut bodies = log.bodies.clone();
        match &mut bodies[i] {
            EventBody::PacksActivated { signature, .. }
            | EventBody::PermitTransitioned { signature, .. }
            | EventBody::ControlConfirmed { signature, .. } => *signature = None,
            _ => unreachable!(),
        }
        assert!(matches!(
            replay(&bodies, &log.resolver),
            Err(ReplayError::Divergence { .. })
        ));
    }
}

fn override_cmd(id: &str, reason: &str, category: &str, minutes: u32) -> Command {
    Command::Override {
        permit: PermitId::new(id),
        reason: reason.into(),
        category: category.into(),
        duration_minutes: minutes,
        signature: None,
    }
}

#[test]
fn override_replays_exactly() {
    let mut log = staffed();
    log.grant(at(7, 0), "oscar", "override-authority");
    log.create(at(7, 5), "hot", "hot-work", near_plant_room());
    log.transition(at(7, 10), "alice", "hot", Transition::Request);
    log.transition(at(7, 20), "bob", "hot", Transition::Approve);
    let closed = log.run(
        Some("bob"),
        at(8, 0),
        Command::CloseArea {
            area: ActivityId::new("closure"),
            label: "Survey".into(),
            volume: near_plant_room(),
            window: win(8, 12),
        },
    );
    assert_eq!(outcome(&closed), OutcomeDto::Ok);
    assert_eq!(log.state_of("hot"), "approved_blocked");

    // Beyond the limits, unsigned, or without the role: recorded errors,
    // the permit unchanged.
    for (actor, command, expected) in [
        (
            "bob",
            override_cmd("hot", "fire", "life-safety", 30),
            "Forbidden",
        ),
        (
            "oscar",
            override_cmd("hot", " ", "life-safety", 30),
            "InvalidOverride",
        ),
        (
            "oscar",
            override_cmd("hot", "fire", "convenience", 30),
            "InvalidOverride",
        ),
        (
            "oscar",
            override_cmd("hot", "fire", "life-safety", 121),
            "InvalidOverride",
        ),
    ] {
        let body = log.run(Some(actor), at(9, 0), command);
        assert_eq!(outcome_of_override(&body), err(expected), "{body:?}");
        assert_eq!(log.state_of("hot"), "approved_blocked");
    }
    let unsigned = log.run_unsigned(
        Some("oscar"),
        at(9, 0),
        override_cmd("hot", "fire", "life-safety", 30),
    );
    assert_eq!(outcome_of_override(&unsigned), err("SignatureRequired"));

    let body = log.run(
        Some("oscar"),
        at(9, 0),
        override_cmd("hot", "fire in the riser", "life-safety", 30),
    );
    let EventBody::PermitOverridden {
        by,
        permit,
        reason,
        category,
        duration_minutes,
        outcome,
        signature,
        rechecks,
        ..
    } = &body
    else {
        panic!("{body:?}");
    };
    assert_eq!(
        (
            by.as_str(),
            permit.as_str(),
            reason.as_str(),
            category.as_str()
        ),
        ("oscar", "hot", "fire in the riser", "life-safety")
    );
    assert_eq!(*duration_minutes, 30);
    assert_eq!(*outcome, state("active_overridden"));
    assert_eq!(signature.as_ref().unwrap().statement_id, "override");
    assert!(
        rechecks
            .iter()
            .any(|r| r.activity == "permit:hot" && r.decision.verdict == "red"),
        "{rechecks:?}"
    );
    assert_eq!(body.kind(), "permit_overridden");
    assert_eq!(body.now(), Some(at(9, 0)));

    // The emergency start: a gas repair whose approval is refused stays
    // Requested and is overridden from there.
    log.create(at(9, 1), "gas", "gas-line-work", plant_room());
    log.transition(at(9, 2), "alice", "gas", Transition::Request);
    let refused = log.transition(at(9, 3), "bob", "gas", Transition::Approve);
    let EventBody::PermitTransitioned {
        outcome: refused, ..
    } = &refused
    else {
        panic!("{refused:?}");
    };
    assert_eq!(*refused, err("Blocked"));
    assert_eq!(log.state_of("gas"), "requested");
    let started = log.run(
        Some("oscar"),
        at(9, 5),
        override_cmd("gas", "gas leak", "environmental-release", 60),
    );
    assert_eq!(outcome_of_override(&started), state("active_overridden"));
    let EventBody::PermitOverridden { rechecks, .. } = &started else {
        panic!("{started:?}");
    };
    assert!(
        rechecks.iter().any(|r| r.activity == "permit:gas"),
        "{rechecks:?}"
    );

    // Before expiry nothing changes; at expiry the tick re-suspends it.
    let quiet = log.run(None, at(9, 15), Command::Tick);
    let EventBody::Ticked { changed, .. } = &quiet else {
        panic!("{quiet:?}");
    };
    assert!(changed.is_empty(), "{changed:?}");
    let expired = log.run(None, at(9, 30), Command::Tick);
    let EventBody::Ticked { changed, .. } = &expired else {
        panic!("{expired:?}");
    };
    assert_eq!(changed, &["hot".to_string()]);
    assert_eq!(log.state_of("hot"), "approved_blocked");
    assert_eq!(log.state_of("gas"), "active_overridden");
    // The gas override expires back to Requested.
    let expired = log.run(None, at(10, 5), Command::Tick);
    let EventBody::Ticked { changed, .. } = &expired else {
        panic!("{expired:?}");
    };
    assert_eq!(changed, &["gas".to_string()]);
    assert_eq!(log.state_of("gas"), "requested");
    assert_eq!(log.state.runtime.overrides().len(), 2);

    let replayed = replay(&log.bodies, &log.resolver).unwrap();
    assert_eq!(replayed.seq, log.state.seq);
    assert_eq!(replayed.runtime.overrides(), log.state.runtime.overrides());

    // An edit that changes the outcome diverges (the inputs themselves are
    // protected by the hash chain).
    let i = log.bodies.iter().position(|b| b == &body).unwrap();
    let edits: [fn(&mut EventBody); 3] = [
        |b| {
            if let EventBody::PermitOverridden {
                duration_minutes, ..
            } = b
            {
                *duration_minutes = 121;
            }
        },
        |b| {
            if let EventBody::PermitOverridden { category, .. } = b {
                *category = "convenience".into();
            }
        },
        |b| {
            if let EventBody::PermitOverridden { outcome, .. } = b {
                *outcome = OutcomeDto::State {
                    state: "active".into(),
                };
            }
        },
    ];
    for edit in edits {
        let mut bodies = log.bodies.clone();
        edit(&mut bodies[i]);
        assert!(
            matches!(
                replay(&bodies, &log.resolver),
                Err(ReplayError::Divergence { .. })
            ),
            "edit replayed"
        );
    }
}

fn outcome_of_override(body: &EventBody) -> OutcomeDto {
    match body {
        EventBody::PermitOverridden { outcome, .. } => outcome.clone(),
        other => panic!("not an override: {other:?}"),
    }
}
