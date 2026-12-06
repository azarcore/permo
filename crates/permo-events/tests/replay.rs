// The engine-variant build (`test-engine-variant`) runs `tests/breaking.rs`; these
// tests describe the 0.3.0 engine.
#![cfg(not(feature = "test-engine-variant"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use chrono::{TimeZone, Utc};
use permo_core::{
    ActivityId, ActorId, CertificateId, ControlKindId, Need, PermitId, PointId, RoleId, SpaceId,
    SystemId, SystemNeed, TimeWindow, Timestamp, WorkTypeId,
};
use permo_events::*;
use permo_mod_permits::Transition;
use permo_mod_zones::SiteModel;
use permo_pack::{
    PackSources, SignableAction, load_pack_from_sources, read_pack_sources, statement_hash,
};
use permo_spatial::{Aabb, Shape, Vec3};
use sha2::Digest;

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
    site_created_by(ENGINE_VERSION)
}

fn site_created_by(engine: &str) -> EventBody {
    let model = SiteModel::from_toml_str("site_model.toml", &model_text()).unwrap();
    EventBody::SiteCreated {
        site: model.site.as_str().to_string(),
        engine_version: engine.into(),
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
        Log::on(ENGINE_VERSION)
    }

    /// A new site whose `SiteCreated` records `engine`.
    fn on(engine: &str) -> Log {
        let resolver = resolver();
        let created = site_created_by(engine);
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

    /// Grants `actor` `role`, then records the training the active packs
    /// require of it (see `support::training`); the grant is returned.
    fn grant(&mut self, now: Timestamp, actor: &str, role: &str) -> EventBody {
        let granted = self.grant_untrained(now, actor, role);
        let training = support::role_training(&self.state, actor, role, now);
        self.run_all(now, training);
        granted
    }

    /// Grants `actor` `role`, recording no training.
    fn grant_untrained(&mut self, now: Timestamp, actor: &str, role: &str) -> EventBody {
        self.run(
            Some("root"),
            now,
            Command::GrantRole {
                actor: ActorId::new(actor),
                role: RoleId::new(role),
            },
        )
    }

    /// Runs each command with its actor.
    fn run_all(&mut self, now: Timestamp, commands: Vec<(ActorId, Command)>) {
        for (actor, command) in commands {
            self.run(Some(actor.as_str()), now, command);
        }
    }

    /// Creates a permit held by alice, trained as its type's holder needs.
    /// Under a pack requiring isolation for its type, it names `supply` and
    /// joins `c-supply` (set up first by the admin; see `support`); the
    /// `PermitCreated` body is returned.
    fn create(&mut self, now: Timestamp, id: &str, ty: &str, volume: Shape) -> EventBody {
        let permit_type = format!("facility-maintenance/{ty}");
        let training = support::holder_training(&self.state, "alice", &permit_type, now);
        self.run_all(now, training);
        let systems = support::needs_for(&self.state, &permit_type);
        let isolated = !systems.is_empty();
        if isolated {
            let setup = support::supply_setup(&self.state, now);
            self.run_all(now, setup);
        }
        let created = self.run(
            Some("alice"),
            now,
            Command::CreatePermit {
                permit: PermitId::new(id),
                permit_type,
                holder: ActorId::new("alice"),
                volume,
                window: win(8, 12),
                systems,
            },
        );
        if isolated {
            self.run(Some("alice"), now, support::join_supply(id));
        }
        created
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
fn signed(state: &SiteState, command: Command, at: Timestamp) -> Command {
    support::signed(state, command, at)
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
                systems: Vec::new(),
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
fn engine_history_is_ordered_and_ends_with_current() {
    assert_eq!(ENGINE_VERSION, "0.6.0");
    assert_eq!(
        ENGINE_HISTORY,
        &[
            ("0.2.0", Replay::Exact),
            ("0.3.0", Replay::Exact),
            ("0.4.0", Replay::Exact),
            ("0.5.0", Replay::Exact),
            ("0.6.0", Replay::Current)
        ]
    );
    let (last, how) = ENGINE_HISTORY.last().unwrap();
    assert_eq!((*last, *how), (ENGINE_VERSION, Replay::Current));
    assert_eq!(
        ENGINE_HISTORY
            .iter()
            .filter(|(_, r)| *r == Replay::Current)
            .count(),
        1
    );
    assert!(engine_known(MIN_ROLLING_VERSION));
    assert_eq!(MIN_ROLLING_VERSION, "0.3.0");
    for (v, _) in ENGINE_HISTORY {
        assert!(engine_known(v));
        assert_eq!(engine_order(v, v), Some(std::cmp::Ordering::Equal));
    }
    for pair in ENGINE_HISTORY.windows(2) {
        assert_eq!(
            engine_order(pair[0].0, pair[1].0),
            Some(std::cmp::Ordering::Less)
        );
        assert_eq!(
            engine_order(pair[1].0, pair[0].0),
            Some(std::cmp::Ordering::Greater)
        );
    }
    assert!(!engine_known("0.1.0"));
    assert_eq!(engine_order("0.1.0", "0.3.0"), None);
    assert_eq!(engine_order("0.3.0", "9.9.9"), None);
}

/// Only a semver-newer engine is an inability to check; a corrupt,
/// unparseable or older-than-history one is a failure.
#[test]
fn only_a_newer_unknown_engine_is_an_inability() {
    let unknown = |v: &str| ReplayError::UnknownEngine { recorded: v.into() };
    assert!(unknown("9.9.9").is_inability());
    assert!(unknown("0.7.0").is_inability());
    for v in ["0.1.0", "0.0.0-other", "not-a-version", ""] {
        assert!(!unknown(v).is_inability(), "{v}");
    }
}

#[test]
fn sr_eng_013_unknown_or_newer_engine_refused() {
    // Unknown at the start of a log, and newer than the running engine.
    for version in ["0.0.0-other", "0.1.0", "0.7.0", "9.9.9"] {
        match SiteState::create(&site_created_by(version), &resolver()) {
            Err(ReplayError::UnknownEngine { recorded }) => assert_eq!(recorded, version),
            Err(e) => panic!("expected UnknownEngine, got {e}"),
            Ok(_) => panic!("replayed with engine {version}"),
        }
        let log = [site_created_by(version)];
        assert!(matches!(
            replay(&log, &resolver()),
            Err(ReplayError::UnknownEngine { .. })
        ));
    }
    // An upgrade to a version this build does not know, or a made-up
    // upgrade that goes backwards.
    let mut log = Log::on("0.2.0");
    let up = log.state.upgrade(at(7, 0), &log.resolver).unwrap();
    for to in ["0.7.0", "0.1.0"] {
        let mut bad = up.clone();
        if let EventBody::EngineUpgraded { to: t, .. } = &mut bad {
            *t = to.into();
        }
        let bodies = [log.bodies[0].clone(), bad];
        assert!(
            matches!(
                replay(&bodies, &log.resolver),
                Err(ReplayError::UnknownEngine { .. })
            ),
            "{to}"
        );
    }
    // `to` known but not newer than `from`.
    let mut bad = up.clone();
    if let EventBody::EngineUpgraded { to, .. } = &mut bad {
        *to = "0.2.0".into();
    }
    assert!(matches!(
        replay(&[log.bodies[0].clone(), bad], &log.resolver),
        Err(ReplayError::Inconsistent { seq: 2, .. })
    ));
    // `from` must be the site's effective engine.
    let mut bad = up;
    if let EventBody::EngineUpgraded { from, .. } = &mut bad {
        *from = "0.3.0".into();
    }
    assert!(matches!(
        replay(&[log.bodies[0].clone(), bad], &log.resolver),
        Err(ReplayError::Inconsistent { seq: 2, .. })
    ));
}

const GOLDEN: &str = include_str!("golden/zero_two_log.jsonl");
const GOLDEN_PACK: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/golden/facility-maintenance"
);

/// Resolves the golden log's pinned pack from the vendored copy, so the
/// fixture does not move when `packs/facility-maintenance` is edited.
fn golden_resolver() -> MemoryResolver {
    let s = read_pack_sources(Path::new(GOLDEN_PACK)).unwrap();
    MemoryResolver(BTreeMap::from([(pin_of(&s), s)]))
}

/// A site on engine 0.2.0 built by replaying the first `n` events of the
/// golden log (the only way to hold an old-engine site: commands on one are
/// refused).
fn old_site(n: usize) -> Log {
    let bodies = golden_bodies()[..n].to_vec();
    let resolver = golden_resolver();
    let state = replay(&bodies, &resolver).unwrap();
    assert_eq!(state.effective_engine(), "0.2.0");
    Log {
        state,
        bodies,
        resolver,
    }
}

fn golden_bodies() -> Vec<EventBody> {
    // Captured from 0.2.0 code at base commit 5f715aa; must never change.
    let digest = hex::encode(sha2::Sha256::digest(GOLDEN.as_bytes()));
    assert_eq!(
        digest,
        "690cd75707fcba7fe74c68730a310ce8ab348dcdabd81d2ac04f712849cd0139"
    );
    GOLDEN.lines().map(|l| decode(l).unwrap()).collect()
}

#[test]
fn sr_eng_011_zero_two_log_replays_exactly_under_zero_three() {
    let bodies = golden_bodies();
    assert_eq!(bodies.len(), 18);
    let EventBody::SiteCreated { engine_version, .. } = &bodies[0] else {
        panic!("site_created");
    };
    assert_eq!(engine_version, "0.2.0");
    let state = replay(&bodies, &golden_resolver()).unwrap();
    assert_eq!(state.seq, 18);
    assert_eq!(state.effective_engine(), "0.2.0");
    assert!(state.needs_upgrade());
    // A divergence inside the old segment is still caught (exact replay).
    let mut tampered = bodies.clone();
    if let Some(EventBody::Ticked { changed, .. }) = tampered.last_mut() {
        changed.clear();
    }
    assert!(matches!(
        replay(&tampered, &golden_resolver()),
        Err(ReplayError::Divergence { .. })
    ));
}

#[test]
fn sr_eng_012_upgrade_event_rechecks_live_permits_and_replays() {
    // The golden log's first nine events leave the gas permit active.
    let mut log = old_site(9);
    assert_eq!(log.state_of("gas"), "active");
    assert_eq!(log.state.effective_engine(), "0.2.0");
    assert!(log.state.needs_upgrade());

    // Rejected upgrades change nothing.
    let (seq, last_now) = (log.state.seq, log.state.last_now);
    assert!(matches!(
        log.state.upgrade(at(7, 59), &log.resolver),
        Err(CommandRejected::TimeWentBackwards { .. })
    ));
    assert_eq!((log.state.seq, log.state.last_now), (seq, last_now));
    assert!(log.state.needs_upgrade());

    let body = log.state.upgrade(at(8, 5), &log.resolver).unwrap();
    log.bodies.push(body.clone());
    let EventBody::EngineUpgraded {
        from,
        to,
        now,
        rechecks,
        checkpoint,
    } = &body
    else {
        panic!("{body:?}");
    };
    assert_eq!((from.as_str(), to.as_str()), ("0.2.0", ENGINE_VERSION));
    assert_eq!(*checkpoint, log.state.checkpoint());
    assert_eq!(checkpoint.seq, log.state.seq);
    assert_eq!(*now, at(8, 5));
    assert_eq!(body.kind(), "engine_upgraded");
    assert_eq!(body.now(), Some(at(8, 5)));
    assert!(
        rechecks.iter().any(|r| r.activity == "permit:gas"),
        "{rechecks:?}"
    );
    assert_eq!(log.state.effective_engine(), ENGINE_VERSION);
    assert!(!log.state.needs_upgrade());
    assert_eq!(log.state.seq, seq + 1);
    assert_eq!(log.state.last_now, Some(at(8, 5)));
    assert_eq!(log.state_of("gas"), "active");

    // The site carries on under the new engine, and the whole log (0.2.0
    // segment, upgrade, 0.3.0 segment) replays exactly.
    log.transition(
        at(9, 0),
        "ivan",
        "gas",
        Transition::Suspend {
            reason: "test".into(),
        },
    );
    assert_eq!(log.state_of("gas"), "suspended");
    let replayed = replay(&log.bodies, &log.resolver).unwrap();
    assert_eq!(replayed.seq, log.state.seq);
    assert_eq!(replayed.effective_engine(), ENGINE_VERSION);
    assert_eq!(replayed.last_now, log.state.last_now);
    assert_eq!(
        dto::state_name(
            &replayed
                .runtime
                .permits
                .get(&PermitId::new("gas"))
                .unwrap()
                .state
        ),
        "suspended"
    );

    // The recorded re-checks are part of the event: altering them diverges.
    let mut tampered = log.bodies.clone();
    let upgrade_at = tampered
        .iter()
        .position(|b| matches!(b, EventBody::EngineUpgraded { .. }))
        .unwrap();
    if let EventBody::EngineUpgraded { rechecks, .. } = &mut tampered[upgrade_at] {
        rechecks.clear();
    }
    match replay(&tampered, &log.resolver) {
        Err(ReplayError::Divergence { seq, .. }) => assert_eq!(seq, upgrade_at as i64 + 1),
        other => panic!("expected Divergence, got {:?}", other.err()),
    }
    // Replaying the upgrade at a different time diverges too.
    let mut tampered = log.bodies.clone();
    if let EventBody::EngineUpgraded { now, .. } = &mut tampered[upgrade_at] {
        *now = at(8, 6);
    }
    match replay(&tampered, &log.resolver) {
        Err(ReplayError::Divergence { seq, .. }) => assert_eq!(seq, upgrade_at as i64 + 1),
        other => panic!("expected Divergence, got {:?}", other.err()),
    }
}

#[test]
fn command_on_site_needing_upgrade_rejected() {
    let mut log = old_site(9);
    assert!(log.state.needs_upgrade());
    let (seq, last_now) = (log.state.seq, log.state.last_now);
    for command in [
        Command::Tick,
        Command::GrantRole {
            actor: ActorId::new("zed"),
            role: RoleId::new("requester"),
        },
    ] {
        let actor = matches!(command, Command::Tick)
            .then_some(None)
            .unwrap_or(Some("root"));
        let env = CommandEnvelope {
            actor: actor.map(ActorId::new),
            now: at(9, 0),
            command,
        };
        assert!(matches!(
            log.state.execute(env, &log.resolver),
            Err(CommandRejected::InvalidInput { .. })
        ));
    }
    assert_eq!((log.state.seq, log.state.last_now), (seq, last_now));
    // After the upgrade the same command is accepted.
    log.state.upgrade(at(8, 5), &log.resolver).unwrap();
    log.run(None, at(9, 0), Command::Tick);
}

#[test]
fn second_engine_marker_after_valid_upgrade_is_inconsistent() {
    let mut log = old_site(9);
    let up = log.state.upgrade(at(8, 5), &log.resolver).unwrap();
    log.bodies.push(up);
    assert!(replay(&log.bodies, &log.resolver).is_ok());
    for (from, to) in [("0.3.0", "0.3.0"), ("0.3.0", "0.2.0")] {
        let mut bodies = log.bodies.clone();
        bodies.push(EventBody::EngineUpgraded {
            from: from.into(),
            to: to.into(),
            now: at(8, 6),
            rechecks: vec![],
            checkpoint: log.state.checkpoint(),
        });
        assert!(
            matches!(
                replay(&bodies, &log.resolver),
                Err(ReplayError::Inconsistent { seq: 11, .. })
            ),
            "{from}->{to}"
        );
    }
}

#[test]
fn upgrade_when_current_is_rejected() {
    let mut log = Log::new();
    assert_eq!(log.state.effective_engine(), ENGINE_VERSION);
    assert!(!log.state.needs_upgrade());
    let (seq, last_now) = (log.state.seq, log.state.last_now);
    assert!(matches!(
        log.state.upgrade(at(8, 0), &log.resolver),
        Err(CommandRejected::InvalidInput { .. })
    ));
    assert_eq!((log.state.seq, log.state.last_now), (seq, last_now));
    // And after an upgrade there is nothing left to do either.
    let mut old = Log::on("0.2.0");
    old.state.upgrade(at(8, 0), &old.resolver).unwrap();
    assert!(!old.state.needs_upgrade());
    assert!(matches!(
        old.state.upgrade(at(8, 1), &old.resolver),
        Err(CommandRejected::InvalidInput { .. })
    ));
}

#[test]
fn encoding_of_existing_events_unchanged() {
    // Golden bytes captured from a 0.2.0 log before the engine-upgrade
    // machinery: decoding and re-encoding reproduces them exactly.
    let lines: Vec<&str> = GOLDEN.lines().collect();
    for line in &lines {
        assert_eq!(&encode(&decode(line).unwrap()).unwrap(), line);
    }
    assert_eq!(
        lines[1],
        r#"{"kind":"role_granted","by":"root","actor":"alice","role":"requester","now":"2026-11-23T07:00:00Z","outcome":{"result":"ok"}}"#
    );
    assert_eq!(
        lines[17],
        r#"{"kind":"ticked","now":"2026-11-23T12:30:00Z","changed":["gas"],"outcome":{"result":"ok"},"rechecks":[{"activity":"permit:gas","decision":{"verdict":"green","controls":[],"reasons":[],"evaluated_at":"2026-11-23T12:30:00Z","packs":[{"id":"facility-maintenance","version":"0.2.0"}]}}]}"#
    );
    // Re-executing the 0.2.0 log under the running engine reproduces the
    // same bytes.
    let bodies = golden_bodies();
    let replayed = replay(&bodies, &golden_resolver()).unwrap();
    assert_eq!(replayed.seq, lines.len() as i64);
    // The new event is additive: its own encoding.
    let t = at(8, 0);
    let up = EventBody::EngineUpgraded {
        from: "0.2.0".into(),
        to: "0.3.0".into(),
        now: t,
        rechecks: vec![],
        checkpoint: Snapshot {
            engine: "0.3.0".into(),
            seq: 2,
            last_now: Some(t),
            packs: vec![],
            roles: vec![],
            pack_history: vec![],
            signing: vec![],
            permits: vec![],
            activities: vec![],
            isolations: IsolationsRecord::default(),
            gas: GasRecord::default(),
            competency: CompetencyRecord::default(),
        },
    };
    assert_eq!(
        encode(&up).unwrap(),
        r#"{"kind":"engine_upgraded","from":"0.2.0","to":"0.3.0","now":"2026-11-23T08:00:00Z","rechecks":[],"checkpoint":{"engine":"0.3.0","seq":2,"last_now":"2026-11-23T08:00:00Z","packs":[],"roles":[],"pack_history":[],"signing":[],"permits":[],"activities":[]}}"#
    );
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

// ---- effects and recorded apply (engine 0.3.0) ----

const GOLDEN_ZERO_THREE: &str = include_str!("golden/zero_three_log.jsonl");

/// Whether `body`'s kind carries `effects`.
fn carries_effects(body: &EventBody) -> bool {
    !matches!(
        body,
        EventBody::SiteCreated { .. }
            | EventBody::CheckRecorded { .. }
            | EventBody::EngineUpgraded { .. }
    )
}

/// The 0.3.0 day of `golden/zero_three_log.jsonl` (recorded by engine
/// 0.3.0, which this build replays exactly): every kind of effect, ending
/// with the gas-line permit Active (the 0.4.1-test engine refuses gas-line
/// work, see `tests/breaking.rs`).
fn zero_three_day() -> Log {
    golden_day(GOLDEN_ZERO_THREE, ZERO_THREE_SHA, golden_resolver())
}

/// Captured from engine 0.3.0; must never change.
const ZERO_THREE_SHA: &str = "300a57f57018dab152fa084cdb4488ffb9b393ad361167c042926817ef718a49";
const UPGRADED_SHA: &str = "b6bafdb347cf5922699e1cd8eafad9d9834c8d2d1e972e63186a351486599e4b";
const PACK_CHANGE_SHA: &str = "1fc08a6313fd79ed6a9d33d2ec65d9aa4a63ddef3a85a3d0292a83fbbdef00ea";

/// A recorded golden log (pinned by `sha`), replayed: its bodies and the
/// state they rebuild. Replay re-executes every event and requires it to
/// reproduce its recorded bytes.
fn golden_day(text: &str, sha: &str, resolver: MemoryResolver) -> Log {
    assert_eq!(hex::encode(sha2::Sha256::digest(text.as_bytes())), sha);
    let bodies: Vec<EventBody> = text.lines().map(|l| decode(l).unwrap()).collect();
    for (line, body) in text.lines().zip(&bodies) {
        assert_eq!(encode(body).unwrap(), line);
    }
    let state = replay(&bodies, &resolver).unwrap();
    Log {
        state,
        bodies,
        resolver,
    }
}

/// Rebuilds a log from `effects` alone (`apply_recorded`), whatever its
/// segment's engine.
fn recorded(bodies: &[EventBody], resolver: &MemoryResolver) -> Result<SiteState, ReplayError> {
    let mut state = SiteState::create(&bodies[0], resolver)?;
    for body in &bodies[1..] {
        let seq = state.seq + 1;
        state.apply_recorded(body, seq, resolver)?;
    }
    Ok(state)
}

fn effects_at(log: &Log, pred: impl Fn(&EventBody) -> bool) -> &Effects {
    log.bodies
        .iter()
        .find(|b| pred(b))
        .and_then(EventBody::effects)
        .unwrap()
}

#[test]
fn effects_recorded_from_zero_three_and_replay_exactly() {
    let day = zero_three_day();
    assert_eq!(day.state_of("gas"), "active");
    assert_eq!(day.state_of("hot"), "requested");
    for log in [gas_leak_day(), day] {
        for body in &log.bodies {
            assert_eq!(body.effects().is_some(), carries_effects(body), "{body:?}");
        }
        // Exact replay re-computes and compares the effects.
        let replayed = replay(&log.bodies, &log.resolver).unwrap();
        assert!(replayed.same_state(&log.state));
        // Recorded apply alone rebuilds the same state.
        let rebuilt = recorded(&log.bodies, &log.resolver).unwrap();
        assert!(rebuilt.same_state(&log.state));
        // Effects are compared like any other field.
        let i = log
            .bodies
            .iter()
            .position(|b| b.effects().is_some())
            .unwrap();
        let mut tampered = log.bodies.clone();
        if let Some(effects) = tampered[i].effects_mut() {
            effects.signer_role = Some("issuer".into());
        }
        assert!(matches!(
            replay(&tampered, &log.resolver),
            Err(ReplayError::Divergence { .. })
        ));
    }

    let day = zero_three_day();
    fn is_transition(permit: &'static str, t: TransitionDto) -> impl Fn(&EventBody) -> bool {
        move |b: &EventBody| {
            matches!(b, EventBody::PermitTransitioned { permit: p, transition, .. }
                if p == permit && *transition == t)
        }
    }
    // Issue: the permit's new state and decision, the issuer's role.
    let issued = effects_at(&day, is_transition("gas", TransitionDto::Issue));
    let gas = issued.permits.iter().find(|p| p.id == "gas").unwrap();
    assert!(matches!(gas.state, PermitStateRecord::Active));
    assert!(gas.decision.is_some());
    assert!(gas.created.is_none());
    assert_eq!(issued.signer_role.as_deref(), Some("issuer"));
    assert_eq!(issued.packs, day.state.packs);
    // Approve: the permit's activity, with its reach.
    let approved = effects_at(&day, is_transition("gas", TransitionDto::Approve));
    let activity = &approved.activities_added[0];
    assert_eq!(activity.id, "permit:gas");
    assert!(activity.gated);
    assert_eq!(
        activity.reach,
        day.state
            .runtime
            .site
            .activity(&ActivityId::new("permit:gas"))
            .unwrap()
            .reach_bounds
    );
    // Created permits carry their origin; the hot permit's controls.
    let created = effects_at(
        &day,
        |b| matches!(b, EventBody::PermitCreated { permit, .. } if permit == "hot"),
    );
    assert!(created.permits[0].created.is_some());
    assert!(matches!(created.permits[0].state, PermitStateRecord::Draft));
    let confirmed = effects_at(&day, |b| matches!(b, EventBody::ControlConfirmed { .. }));
    assert_eq!(confirmed.permits[0].controls[0].kind, "fire-watch");
    assert_eq!(confirmed.signer_role.as_deref(), Some("fire-watch"));
    // Roles and areas.
    let revoked = effects_at(&day, |b| matches!(b, EventBody::RoleRevoked { .. }));
    assert_eq!(
        revoked.roles_revoked,
        vec![RoleRecord {
            actor: "zed".into(),
            role: "requester".into()
        }]
    );
    assert_eq!(revoked.signer_role.as_deref(), Some(SITE_ADMIN));
    let closed = effects_at(&day, |b| matches!(b, EventBody::AreaClosed { .. }));
    assert_eq!(closed.areas_closed, vec!["closure".to_string()]);
    assert_eq!(closed.signer_role.as_deref(), Some(AREA_AUTHORITY));
    let reopened = effects_at(&day, |b| matches!(b, EventBody::AreaReopened { .. }));
    assert_eq!(reopened.areas_reopened, vec!["closure".to_string()]);
    assert_eq!(reopened.activities_removed, vec!["closure".to_string()]);
}

#[test]
fn effects_absent_on_zero_two_events() {
    // Re-executing a 0.2.0 segment records no effects, so it replays
    // byte-for-byte; the first events after the upgrade record them.
    for body in golden_bodies() {
        assert!(body.effects().is_none(), "{body:?}");
    }
    let mut log = old_site(9);
    let up = log.state.upgrade(at(8, 5), &log.resolver).unwrap();
    assert!(up.effects().is_none());
    log.bodies.push(up);
    let body = log.transition(
        at(9, 0),
        "ivan",
        "gas",
        Transition::Suspend {
            reason: "test".into(),
        },
    );
    let effects = body.effects().unwrap();
    assert!(matches!(
        effects.permits[0].state,
        PermitStateRecord::Suspended {
            by_system: false,
            ..
        }
    ));
    assert!(replay(&log.bodies, &log.resolver).is_ok());
    // A 0.2.0 event given effects no longer replays.
    let mut tampered = golden_bodies();
    if let EventBody::RoleGranted { effects, .. } = &mut tampered[1] {
        *effects = Some(Effects::default());
    }
    assert!(matches!(
        replay(&tampered, &golden_resolver()),
        Err(ReplayError::Divergence { seq: 2, .. })
    ));
}

// ---- checkpoints (spec §9) ----

const GOLDEN_UPGRADED: &str = include_str!("golden/zero_two_upgraded_log.jsonl");

/// A site created on 0.2.0 (the golden log's first nine events, the gas
/// permit Active), upgraded to 0.3.0 at 08:05, then a little 0.3.0 work.
/// (`golden/zero_two_upgraded_log.jsonl`, read by `tests/breaking.rs`, is
/// this day as recorded by engine 0.3.0, upgrading to 0.3.0.)
fn zero_two_upgraded_day() -> Log {
    let mut log = old_site(9);
    let up = log.state.upgrade(at(8, 5), &log.resolver).unwrap();
    log.bodies.push(up);
    log.create(at(8, 10), "hot", "hot-work", near_plant_room());
    log.transition(at(8, 12), "alice", "hot", Transition::Request);
    log.run(None, at(8, 20), Command::Tick);
    log
}

#[test]
fn checkpoint_recorded_and_compared_on_reexecution() {
    let log = zero_two_upgraded_day();
    let up_at = log
        .bodies
        .iter()
        .position(|b| matches!(b, EventBody::EngineUpgraded { .. }))
        .unwrap();
    let EventBody::EngineUpgraded { checkpoint, .. } = &log.bodies[up_at] else {
        panic!("engine_upgraded");
    };
    assert_eq!(checkpoint.seq, up_at as i64 + 1);
    assert_eq!(checkpoint.engine, ENGINE_VERSION);
    assert!(checkpoint.permits.iter().all(|p| p.created.is_some()));
    assert!(checkpoint.activities.iter().any(|a| a.id == "permit:gas"));

    // All segments are re-executed under 0.4.0 (0.2.0 is exact).
    let plan = replay_plan(&log.bodies).unwrap();
    assert_eq!(plan.start_seq, 1);
    assert!(
        plan.segments
            .iter()
            .all(|s| s.mode == SegmentMode::Reexecuted)
    );
    assert_eq!(
        (plan.segments[1].first_seq, plan.segments[1].last_seq),
        (up_at as i64 + 1, log.bodies.len() as i64)
    );
    let replayed = replay(&log.bodies, &log.resolver).unwrap();
    assert!(replayed.same_state(&log.state));

    // The checkpoint is compared byte for byte when the upgrade is re-run.
    let mut tampered = log.bodies.clone();
    if let EventBody::EngineUpgraded { checkpoint, .. } = &mut tampered[up_at] {
        checkpoint.roles.retain(|r| r.actor != "ivan");
    }
    match replay(&tampered, &log.resolver) {
        Err(ReplayError::Divergence { seq, .. }) => assert_eq!(seq, up_at as i64 + 1),
        other => panic!("expected Divergence, got {:?}", other.err()),
    }

    // A checkpoint loads into the same state it was taken from.
    let loaded = SiteState::from_checkpoint(
        &log.bodies[0],
        &log.bodies[up_at],
        up_at as i64 + 1,
        &log.resolver,
    )
    .unwrap();
    let at_upgrade = replay(&log.bodies[..=up_at], &log.resolver).unwrap();
    assert!(loaded.same_state(&at_upgrade));

    // The golden copy read by the engine-variant tests (the same day as
    // recorded by engine 0.3.0) still replays exactly, its checkpoint
    // re-computed byte for byte.
    let golden = golden_day(GOLDEN_UPGRADED, UPGRADED_SHA, golden_resolver());
    assert_eq!(golden.state.effective_engine(), "0.3.0");
    assert_eq!(golden.state.seq, log.state.seq);
}

// ---- the live guard never refuses a legal command (proptest) ----

mod guard {
    use super::*;
    use proptest::prelude::*;

    const TYPES: [&str; 4] = [
        "gas-line-work",
        "hot-work",
        "electrical-work",
        "general-maintenance",
    ];
    /// Picks below 8 name an actor outright (mostly refused); higher picks
    /// choose one holding the role the action needs.
    const ACTORS: [&str; 8] = [
        "root", "alice", "bob", "ivan", "fran", "oscar", "gina", "carl",
    ];
    const CONTROLS: [&str; 3] = ["fire-watch", "gas-test", "barrier-erected"];

    #[derive(Clone, Debug)]
    enum Op {
        Create {
            permit: u8,
            ty: u8,
            place: u8,
        },
        Transition {
            permit: u8,
            t: u8,
            actor: u8,
        },
        Confirm {
            permit: u8,
            control: u8,
            actor: u8,
        },
        Override {
            permit: u8,
            minutes: u8,
        },
        Close {
            place: u8,
        },
        Reopen,
        Tick,
        /// Activates the live pack (false) or the vendored 0.2.1 (true).
        Activate(bool),
    }

    fn place(i: u8) -> Shape {
        match i % 4 {
            0 => plant_room(),
            1 => near_plant_room(),
            2 => far_box(30.0),
            _ => far_box(50.0),
        }
    }

    fn transition(t: u8, to: &str) -> Transition {
        match t % 12 {
            0 => Transition::Request,
            1 => Transition::Approve,
            2 => Transition::Reject,
            3 => Transition::Issue,
            4 => Transition::Suspend {
                reason: "check".into(),
            },
            5 => Transition::Resume,
            6 => Transition::Complete,
            7 => Transition::Close,
            8 => Transition::Cancel,
            9 => Transition::Handover {
                to: ActorId::new(to),
            },
            10 => Transition::AcceptHandover,
            _ => Transition::WithdrawHandover,
        }
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            1 => (0u8..3, 0u8..4, 0u8..4)
                .prop_map(|(permit, ty, place)| Op::Create { permit, ty, place }),
            6 => (0u8..3, 0u8..32, 0u8..32)
                .prop_map(|(permit, t, actor)| Op::Transition { permit, t, actor }),
            2 => (0u8..3, 0u8..3, 0u8..32)
                .prop_map(|(permit, control, actor)| Op::Confirm { permit, control, actor }),
            1 => (0u8..3, 1u8..90).prop_map(|(permit, minutes)| Op::Override { permit, minutes }),
            1 => (0u8..4).prop_map(|place| Op::Close { place }),
            1 => Just(Op::Reopen),
            2 => Just(Op::Tick),
            1 => any::<bool>().prop_map(Op::Activate),
        ]
    }

    /// A transition the lifecycle allows from the permit's state (`t`
    /// varies the choice).
    fn forward(state: &SiteState, id: &PermitId, t: u8, to: &str) -> Transition {
        use permo_mod_permits::PermitState as S;
        let Some(p) = state.runtime.permits.get(id) else {
            return Transition::Request;
        };
        let pick = |options: &[Transition]| options[t as usize % options.len()].clone();
        match &p.state {
            S::Draft => pick(&[
                Transition::Request,
                Transition::Request,
                Transition::Request,
                Transition::Cancel,
            ]),
            S::Requested => pick(&[Transition::Approve, Transition::Approve, Transition::Reject]),
            S::Approved { .. } => pick(&[Transition::Issue, Transition::Issue, Transition::Cancel]),
            S::Active if p.pending_handover.is_some() => {
                pick(&[Transition::AcceptHandover, Transition::WithdrawHandover])
            }
            S::Active => pick(&[
                Transition::Suspend {
                    reason: "check".into(),
                },
                Transition::Complete,
                Transition::Handover {
                    to: ActorId::new(to),
                },
            ]),
            S::Suspended { .. } => pick(&[Transition::Resume, Transition::Approve]),
            S::ActiveOverridden { .. } => pick(&[
                Transition::Suspend {
                    reason: "check".into(),
                },
                Transition::Complete,
            ]),
            _ => Transition::Close,
        }
    }

    fn actor_for(state: &SiteState, permit: &PermitId, t: &Transition, pick: u8) -> String {
        if let Some(a) = ACTORS.get(pick as usize) {
            return (*a).to_string();
        }
        let p = state.runtime.permits.get(permit);
        let holder = p.map_or("alice".to_string(), |p| p.holder.as_str().to_string());
        match t {
            Transition::Request
            | Transition::Complete
            | Transition::Cancel
            | Transition::Handover { .. }
            | Transition::WithdrawHandover => holder,
            Transition::AcceptHandover => p
                .and_then(|p| p.pending_handover.as_ref())
                .map_or("carl".to_string(), |h| h.to.as_str().to_string()),
            Transition::Approve | Transition::Reject | Transition::Close => "bob".into(),
            Transition::Issue | Transition::Resume | Transition::Suspend { .. } => "ivan".into(),
        }
    }

    fn command(state: &SiteState, op: &Op) -> (Option<String>, Command) {
        let pid = |p: u8| PermitId::new(format!("p{p}"));
        match op {
            Op::Create {
                permit,
                ty,
                place: pl,
            } => (
                Some("alice".into()),
                Command::CreatePermit {
                    permit: pid(*permit),
                    permit_type: format!("facility-maintenance/{}", TYPES[*ty as usize % 4]),
                    holder: ActorId::new("alice"),
                    volume: place(*pl),
                    window: win(8, 12),
                    systems: Vec::new(),
                },
            ),
            Op::Transition { permit, t, actor } => {
                let id = pid(*permit);
                let holder = state
                    .runtime
                    .permits
                    .get(&id)
                    .map_or("alice".to_string(), |p| p.holder.as_str().to_string());
                let to = if holder == "alice" { "carl" } else { "alice" };
                let t = if *t < 12 {
                    transition(*t, to)
                } else {
                    forward(state, &id, *t, to)
                };
                let actor = actor_for(state, &id, &t, *actor);
                (
                    Some(actor),
                    Command::Transition {
                        permit: id,
                        transition: t,
                        signature: None,
                    },
                )
            }
            Op::Confirm {
                permit,
                control,
                actor,
            } => (
                Some(match ACTORS.get(*actor as usize) {
                    Some(a) => (*a).to_string(),
                    None => ["fran", "gina", "bob"][*control as usize % 3].to_string(),
                }),
                Command::ConfirmControl {
                    permit: pid(*permit),
                    control: ControlKindId::new(CONTROLS[*control as usize % 3]),
                    signature: None,
                },
            ),
            Op::Override { permit, minutes } => (
                Some("oscar".into()),
                Command::Override {
                    permit: pid(*permit),
                    reason: "emergency".into(),
                    category: "life-safety".into(),
                    duration_minutes: u32::from(*minutes),
                    signature: None,
                },
            ),
            Op::Close { place: pl } => (
                Some("bob".into()),
                Command::CloseArea {
                    area: ActivityId::new("closure"),
                    label: "closed".into(),
                    volume: place(*pl),
                    window: win(8, 11),
                },
            ),
            Op::Reopen => (
                Some("bob".into()),
                Command::ReopenArea {
                    area: ActivityId::new("closure"),
                },
            ),
            Op::Tick => (None, Command::Tick),
            Op::Activate(v2) => {
                let pin = if *v2 {
                    pin_of(&read_pack_sources(Path::new(GOLDEN_PACK_V2)).unwrap())
                } else {
                    pin()
                };
                (
                    Some("root".into()),
                    Command::ActivatePacks {
                        packs: vec![pin],
                        signature: None,
                    },
                )
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(160))]

        /// Random days (overrides, handovers, expiry, rejection and
        /// cancellation included): the guard in `execute` never refuses a
        /// command, and recorded apply rebuilds the executed state.
        #[test]
        fn guard_never_refuses_a_legal_command(
            ops in proptest::collection::vec((op(), 1u32..9), 1..60)
        ) {
            let mut log = staffed();
            let v2 = read_pack_sources(Path::new(GOLDEN_PACK_V2)).unwrap();
            log.resolver.0.insert(pin_of(&v2), v2);
            log.grant(at(7, 0), "oscar", "override-authority");
            log.grant(at(7, 0), "gina", "gas-tester");
            log.grant(at(7, 0), "carl", "requester");
            // alice holds every permit, carl takes some over.
            for holder in ["alice", "carl"] {
                for ty in TYPES {
                    let permit_type = format!("facility-maintenance/{ty}");
                    let training =
                        support::holder_training(&log.state, holder, &permit_type, at(7, 0));
                    log.run_all(at(7, 0), training);
                }
            }
            let mut now = at(7, 50);
            let creates = (0u8..3).map(|permit| {
                (Op::Create { permit, ty: permit, place: permit }, 1)
            });
            for (op, minutes) in creates.chain(ops.iter().cloned()) {
                now += chrono::TimeDelta::minutes(i64::from(minutes));
                let (actor, cmd) = command(&log.state, &op);
                let cmd = signed(&log.state, cmd, now);
                let env = CommandEnvelope {
                    actor: actor.map(ActorId::new),
                    now,
                    command: cmd,
                };
                match log.state.execute(env, &log.resolver) {
                    Ok(body) => log.bodies.push(body),
                    Err(CommandRejected::Unrecordable { reason }) => {
                        prop_assert!(false, "guard refused {op:?}: {reason}");
                    }
                    Err(_) => {}
                }
            }
            let replayed = replay(&log.bodies, &log.resolver).unwrap();
            prop_assert!(replayed.same_state(&log.state));
            let rebuilt = recorded(&log.bodies, &log.resolver).unwrap();
            prop_assert!(rebuilt.same_state(&log.state));
            // The state's checkpoint loads back into the same state. A
            // checkpoint is taken right after the upgrade's re-check synced
            // every permit's gas-test evidence; a tick at the same time does
            // the same (without it, a pass that ran out since the last
            // syncing command fails the checkpoint's gas invariants).
            if let Some(now) = log.state.last_now {
                log.run(None, now, Command::Tick);
                let up = EventBody::EngineUpgraded {
                    from: "0.2.0".into(),
                    to: ENGINE_VERSION.into(),
                    now,
                    rechecks: vec![],
                    checkpoint: log.state.checkpoint(),
                };
                let loaded =
                    SiteState::from_checkpoint(&log.bodies[0], &up, log.state.seq, &log.resolver)
                        .unwrap();
                prop_assert!(loaded.same_state(&log.state));
            }
        }
    }
}

// ---- checkpoints survive pack changes ----

const GOLDEN_PACK_V2: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/golden/facility-maintenance-v2"
);
const GOLDEN_PACK_CHANGE: &str = include_str!("golden/pack_change_log.jsonl");

/// The vendored pack and its 0.2.1, which approves hot work by `issuer`
/// (not `area-authority`) and drops the `general-maintenance` permit type.
fn two_pack_resolver() -> (MemoryResolver, PackPin) {
    let mut resolver = golden_resolver();
    let v2 = read_pack_sources(Path::new(GOLDEN_PACK_V2)).unwrap();
    let pin = pin_of(&v2);
    resolver.0.insert(pin.clone(), v2);
    (resolver, pin)
}

/// The 0.3.0 day of `golden/pack_change_log.jsonl`: a general-maintenance
/// permit is closed and a hot-work permit approved (by `area-authority`)
/// under 0.2.0; then 0.2.1 is activated.
fn pack_change_day() -> Log {
    let (resolver, _) = two_pack_resolver();
    golden_day(GOLDEN_PACK_CHANGE, PACK_CHANGE_SHA, resolver)
}

#[test]
fn checkpoint_survives_pack_changes() {
    let log = pack_change_day();
    assert_eq!(log.state_of("gm"), "closed");
    assert_eq!(log.state_of("hot"), "approved");
    // The active packs no longer know gm's type, nor bob's approval role.
    let packs = log.state.runtime.site.packs();
    assert!(
        packs
            .permit_type("facility-maintenance/general-maintenance")
            .is_none()
    );
    let (_, hot) = packs.permit_type("facility-maintenance/hot-work").unwrap();
    assert!(
        !hot.approvals[&permo_pack::TransitionName::Approve]
            .contains(&RoleId::new("area-authority"))
    );
    // The checkpoint keeps every role that signed and loads back.
    let cp = log.state.checkpoint();
    assert!(
        cp.signing
            .iter()
            .any(|s| s.role == "area-authority"
                && s.transition == permo_pack::TransitionName::Approve)
    );
    let up = EventBody::EngineUpgraded {
        from: "0.2.0".into(),
        to: cp.engine.clone(),
        now: log.state.last_now.unwrap(),
        rechecks: vec![],
        checkpoint: cp,
    };
    let loaded =
        SiteState::from_checkpoint(&log.bodies[0], &up, log.state.seq, &log.resolver).unwrap();
    assert!(loaded.same_state(&log.state));
    assert!(
        replay(&log.bodies, &log.resolver)
            .unwrap()
            .same_state(&log.state)
    );
    assert!(
        recorded(&log.bodies, &log.resolver)
            .unwrap()
            .same_state(&log.state)
    );
    // The day moves on to the running engine; the checkpoint of the
    // upgrade loads back, and the whole log replays.
    let mut log = log;
    let up = log.state.upgrade(at(9, 10), &log.resolver).unwrap();
    log.bodies.push(up);
    assert!(
        replay(&log.bodies, &log.resolver)
            .unwrap()
            .same_state(&log.state)
    );
}

// ---- isolations (engine 0.4.0) ----

const GOLDEN_ZERO_FOUR: &str = include_str!("golden/zero_four_log.jsonl");
/// Recorded by engine 0.4.0 (`zero_four_day`); must never change once 0.4.0
/// is released (re-recorded before release under ruling R17: permits record
/// `isolation_required`).
const ZERO_FOUR_SHA: &str = "1bcd9a128e7c92a84c49dc2fad6d9a2f77290e95f368231bf6c91c8eba9354c3";

fn lv_board() -> SystemDto {
    SystemDto {
        id: "lv-board".into(),
        name: "LV board 2".into(),
        kind: "electrical".into(),
        serves: vec!["L2-office".into(), "L2-plant-room".into()],
        points: vec![
            PointDto {
                id: "b1".into(),
                name: "Breaker 2.4".into(),
                space: "L2-plant-room".into(),
                method: "Open breaker 2.4, lock and tag".into(),
            },
            PointDto {
                id: "b2".into(),
                name: "Isolator 2.1".into(),
                space: "L2-office".into(),
                method: "Open isolator, lock and tag".into(),
            },
        ],
    }
}

fn cid(s: &str) -> CertificateId {
    CertificateId::new(s)
}

fn sid(s: &str) -> SystemId {
    SystemId::new(s)
}

impl Log {
    /// Creates a permit held by alice naming `systems` exactly.
    fn create_with(
        &mut self,
        now: Timestamp,
        id: &str,
        ty: &str,
        volume: Shape,
        systems: Vec<SystemNeed>,
    ) -> EventBody {
        self.run(
            Some("alice"),
            now,
            Command::CreatePermit {
                permit: PermitId::new(id),
                permit_type: format!("facility-maintenance/{ty}"),
                holder: ActorId::new("alice"),
                volume,
                window: win(8, 12),
                systems,
            },
        )
    }

    /// Plans `c` over `lv-board`, locks both points and verifies it (ian).
    fn verified_lv(&mut self, h: u32, c: &str) {
        let c = cid(c);
        self.run(
            Some("ian"),
            at(h, 0),
            Command::PlanIsolation {
                certificate: c.clone(),
                systems: vec![sid("lv-board")],
                signature: None,
            },
        );
        for (m, point) in [(1, "b1"), (2, "b2")] {
            self.run(
                Some("ian"),
                at(h, m),
                Command::LockPoint {
                    certificate: c.clone(),
                    system: sid("lv-board"),
                    point: PointId::new(point),
                    signature: None,
                },
            );
        }
        self.run(
            Some("ian"),
            at(h, 3),
            Command::VerifyIsolation {
                certificate: c,
                signature: None,
            },
        );
    }

    fn join(&mut self, now: Timestamp, c: &str, permit: &str) -> EventBody {
        self.run(
            Some("alice"),
            now,
            Command::JoinIsolation {
                certificate: cid(c),
                permit: PermitId::new(permit),
                signature: None,
            },
        )
    }
}

fn office() -> Shape {
    let model = SiteModel::from_toml_str("site_model.toml", &model_text()).unwrap();
    model
        .space_shape(&SpaceId::new("L2-office"))
        .unwrap()
        .clone()
}

/// The 0.4.0 day of `golden/zero_four_log.jsonl` (recorded by engine
/// 0.4.0 from [`isolation_day`], which this build replays exactly).
fn zero_four_day() -> Log {
    let sources = read_pack_sources(Path::new(GOLDEN_PACK_V3)).unwrap();
    let resolver = MemoryResolver(BTreeMap::from([(pin_of(&sources), sources)]));
    golden_day(GOLDEN_ZERO_FOUR, ZERO_FOUR_SHA, resolver)
}

/// The day behind `golden/zero_four_log.jsonl`, run on the running engine:
/// every isolation event kind. An electrical permit `E1` (lv-board
/// isolated) and a live-work permit `T1` (lv-board live): the first lock
/// suspends T1; E1 is issued under certificate C1, suspended when C1 is
/// reported lost, leaves it, resumes under C2 and is closed (leaving C2 in
/// the same event); both certificates are removed and T1 resumes. No
/// gas-line work, so the test variant replays it exactly too.
fn isolation_day() -> Log {
    let mut log = vendored_v3_log();
    for (actor, role) in [
        ("alice", "requester"),
        ("bob", "area-authority"),
        ("ivan", "issuer"),
        ("fran", "fire-watch"),
    ] {
        log.grant(at(7, 0), actor, role);
    }
    log.grant(at(7, 0), "ian", "isolation-authority");
    let define = |system: SystemDto| Command::DefineSystem {
        system,
        signature: None,
    };
    log.run(Some("ian"), at(7, 1), define(lv_board()));
    let mut pump = lv_board();
    pump.id = "old-pump".into();
    pump.name = "Old pump".into();
    pump.kind = "mechanical".into();
    log.run(Some("ian"), at(7, 2), define(pump));
    log.run(
        Some("ian"),
        at(7, 3),
        Command::RetireSystem {
            system: sid("old-pump"),
            signature: None,
        },
    );
    let need = |n: Need| {
        vec![SystemNeed {
            system: sid("lv-board"),
            need: n,
        }]
    };
    log.create_with(
        at(7, 5),
        "E1",
        "electrical-work",
        office(),
        need(Need::Isolated),
    );
    log.transition(at(7, 6), "alice", "E1", Transition::Request);
    log.transition(at(7, 7), "bob", "E1", Transition::Approve);
    log.create_with(
        at(7, 10),
        "T1",
        "general-maintenance",
        office(),
        need(Need::Live),
    );
    log.transition(at(7, 11), "alice", "T1", Transition::Request);
    log.transition(at(7, 12), "bob", "T1", Transition::Approve);
    log.transition(at(8, 0), "ivan", "T1", Transition::Issue);
    assert_eq!(log.state_of("T1"), "active");

    log.verified_lv(8, "C1");
    assert_eq!(log.state_of("T1"), "suspended_system");
    log.join(at(8, 5), "C1", "E1");
    log.transition(at(8, 10), "ivan", "E1", Transition::Issue);
    assert_eq!(log.state_of("E1"), "active");

    let lost = log.run(
        Some("alice"),
        at(9, 0),
        Command::ReportIsolationLost {
            certificate: cid("C1"),
            reason: "Breaker 2.4 found closed".into(),
            signature: None,
        },
    );
    assert_eq!(outcome_any(&lost), OutcomeDto::Ok);
    assert_eq!(log.state_of("E1"), "suspended_system");
    log.run(
        Some("alice"),
        at(9, 5),
        Command::LeaveIsolation {
            certificate: cid("C1"),
            permit: PermitId::new("E1"),
            signature: None,
        },
    );
    log.verified_lv(10, "C2");
    log.join(at(10, 5), "C2", "E1");
    log.transition(at(10, 10), "ivan", "E1", Transition::Resume);
    assert_eq!(log.state_of("E1"), "active");
    log.transition(at(11, 0), "alice", "E1", Transition::Complete);
    let closed = log.transition(at(11, 5), "bob", "E1", Transition::Close);
    let EventBody::PermitTransitioned { left, .. } = &closed else {
        panic!("{closed:?}");
    };
    assert_eq!(left, &vec!["C2".to_string()]);
    for (m, c) in [(10, "C2"), (11, "C1")] {
        let removed = log.run(
            Some("ian"),
            at(11, m),
            Command::RemoveIsolation {
                certificate: cid(c),
                signature: None,
            },
        );
        assert_eq!(outcome_any(&removed), OutcomeDto::Ok);
    }
    log.transition(at(11, 15), "ivan", "T1", Transition::Resume);
    assert_eq!(log.state_of("T1"), "active");
    log.run(None, at(11, 20), Command::Tick);
    log
}

/// Pack facility-maintenance 0.3.0 (isolations), vendored so the golden
/// 0.4.0 log keeps resolving whatever later versions of the pack change.
const GOLDEN_PACK_V3: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/golden/facility-maintenance-v3"
);

/// The vocabulary the 0.3.0 pack shipped with (the golden 0.4.0 log embeds it).
const GOLDEN_VOCAB_V3: &str = include_str!("golden/vocabulary-v3.toml");

/// A site on the running engine pinned to the vendored pack 0.3.0.
fn vendored_v3_log() -> Log {
    let sources = read_pack_sources(Path::new(GOLDEN_PACK_V3)).unwrap();
    let pin = pin_of(&sources);
    assert_eq!(pin.version, "0.3.0");
    let resolver = MemoryResolver(BTreeMap::from([(pin.clone(), sources)]));
    let model = SiteModel::from_toml_str("site_model.toml", &model_text()).unwrap();
    let created = EventBody::SiteCreated {
        site: model.site.as_str().to_string(),
        engine_version: ENGINE_VERSION.into(),
        site_model_toml: model_text(),
        vocabulary_toml: GOLDEN_VOCAB_V3.to_string(),
        packs: vec![pin],
        admins: vec!["root".into()],
    };
    let state = SiteState::create(&created, &resolver).unwrap();
    Log {
        state,
        bodies: vec![created],
        resolver,
    }
}

const ISOLATION_KINDS: [&str; 9] = [
    "system_defined",
    "system_retired",
    "isolation_planned",
    "point_locked",
    "isolation_verified",
    "isolation_joined",
    "isolation_left",
    "isolation_removed",
    "isolation_lost",
];

#[test]
fn zero_three_log_replays_exactly_under_0_6_0() {
    let mut day = zero_three_day();
    assert_eq!(day.state.effective_engine(), "0.3.0");
    // Every event is re-executed and reproduces its recorded bytes.
    let plan = replay_plan(&day.bodies).unwrap();
    assert_eq!(plan.start_seq, 1);
    assert!(
        plan.segments
            .iter()
            .all(|s| s.mode == SegmentMode::Reexecuted)
    );
    // The checkpoint round trip holds (and records no isolations).
    let cp = day.state.checkpoint();
    assert!(cp.isolations.is_empty());
    let up = EventBody::EngineUpgraded {
        from: "0.2.0".into(),
        to: cp.engine.clone(),
        now: day.state.last_now.unwrap(),
        rechecks: vec![],
        checkpoint: cp,
    };
    assert!(!encode(&up).unwrap().contains("isolations"));
    let loaded =
        SiteState::from_checkpoint(&day.bodies[0], &up, day.state.seq, &day.resolver).unwrap();
    assert!(loaded.same_state(&day.state));
    // Upgrading to 0.6.0 is recorded and replays; the 0.3.0 gas permit
    // carries on (named no systems, in flight under the old pack).
    let up = day.state.upgrade(at(11, 30), &day.resolver).unwrap();
    day.bodies.push(up);
    assert_eq!(day.state.effective_engine(), "0.6.0");
    assert_eq!(day.state_of("gas"), "active");
    let replayed = replay(&day.bodies, &day.resolver).unwrap();
    assert!(replayed.same_state(&day.state));
}

#[test]
fn isolation_events_replay_exactly() {
    let day = zero_four_day();
    let kinds: BTreeSet<&str> = day.bodies.iter().map(EventBody::kind).collect();
    for kind in ISOLATION_KINDS {
        assert!(kinds.contains(kind), "{kind} missing");
    }
    for body in &day.bodies {
        assert_eq!(decode(&encode(body).unwrap()).unwrap(), *body);
        if ISOLATION_KINDS.contains(&body.kind()) {
            assert!(body.effects().is_some(), "{body:?}");
            assert!(
                !matches!(outcome_any(body), OutcomeDto::Error { .. }),
                "{body:?}"
            );
        }
    }
    let replayed = replay(&day.bodies, &day.resolver).unwrap();
    assert!(replayed.same_state(&day.state));
    // The running engine records the same day byte for byte, but for the
    // engine its `site_created` names (the golden 0.4.0 log is read by the
    // engine-variant tests too).
    let live = isolation_day();
    let text: String = live
        .bodies
        .iter()
        .map(|b| encode(b).unwrap() + "\n")
        .collect();
    let named = format!("\"engine_version\":\"{ENGINE_VERSION}\"");
    assert!(text.contains(&named));
    assert_eq!(
        text.replacen(&named, "\"engine_version\":\"0.4.0\"", 1),
        GOLDEN_ZERO_FOUR
    );
}

/// The outcome of any event kind with one.
fn outcome_any(body: &EventBody) -> OutcomeDto {
    let v = serde_json::to_value(body).unwrap();
    serde_json::from_value(v["outcome"].clone()).unwrap()
}

fn effects_of<'a>(log: &'a Log, kind: &str, nth: usize) -> &'a Effects {
    log.bodies
        .iter()
        .filter(|b| b.kind() == kind)
        .nth(nth)
        .and_then(EventBody::effects)
        .unwrap()
}

#[test]
fn isolation_effects_rebuild_state() {
    let day = zero_four_day();
    // Applied as recorded, the log rebuilds exactly the re-executed state:
    // the isolation book, the held systems, permits' systems and the live
    // systems of their activities.
    let rebuilt = recorded(&day.bodies, &day.resolver).unwrap();
    assert!(rebuilt.same_state(&day.state));
    assert_eq!(rebuilt.runtime.isolations, day.state.runtime.isolations);
    // Prefixes too (certificates held and joined mid-day).
    for n in 2..day.bodies.len() {
        let prefix = &day.bodies[..n];
        let a = recorded(prefix, &day.resolver).unwrap();
        let b = replay(prefix, &day.resolver).unwrap();
        assert!(a.same_state(&b), "prefix {n}");
    }
    // What the effects carry.
    let defined = effects_of(&day, "system_defined", 0);
    assert_eq!(defined.systems.len(), 1);
    assert_eq!(defined.systems[0].id, "lv-board");
    assert!(!defined.systems[0].retired);
    assert_eq!(defined.signer_role.as_deref(), Some(ISOLATION_AUTHORITY));
    let retired = effects_of(&day, "system_retired", 0);
    assert!(retired.systems[0].retired);
    let created = day
        .bodies
        .iter()
        .find(|b| matches!(b, EventBody::PermitCreated { permit, .. } if permit == "E1"))
        .and_then(EventBody::effects)
        .unwrap();
    let origin = created.permits[0].created.as_ref().unwrap();
    assert_eq!(origin.systems[0].system, sid("lv-board"));
    let first_lock = effects_of(&day, "point_locked", 0);
    let c1 = &first_lock.certificates[0];
    assert_eq!(c1.points[0].locked_by.as_deref(), Some("ian"));
    assert!(matches!(c1.state, CertificateStateRecord::Draft));
    // The first lock re-checked T1 (live work) and suspended it.
    assert!(first_lock.permits.iter().any(|p| p.id == "T1"
        && matches!(
            p.state,
            PermitStateRecord::Suspended {
                by_system: true,
                ..
            }
        )));
    // T1's activity (added on approval) carries its live systems.
    let approved_t1 = day
        .bodies
        .iter()
        .find(|b| matches!(b, EventBody::PermitTransitioned { permit, transition: TransitionDto::Approve, .. } if permit == "T1"))
        .and_then(EventBody::effects)
        .unwrap();
    let activity = &approved_t1.activities_added[0];
    assert_eq!(activity.live_systems, vec!["lv-board".to_string()]);
    let joined = effects_of(&day, "isolation_joined", 0);
    assert_eq!(joined.certificates[0].joined, vec!["E1".to_string()]);
    assert_eq!(joined.signer_role, None);
    let lost = effects_of(&day, "isolation_lost", 0);
    assert!(matches!(
        lost.certificates[0].state,
        CertificateStateRecord::Lost { .. }
    ));
    assert!(lost.permits.iter().any(|p| p.id == "E1"));
    let closed = day
        .bodies
        .iter()
        .find(|b| matches!(b, EventBody::PermitTransitioned { permit, transition: TransitionDto::Close, .. } if permit == "E1"))
        .and_then(EventBody::effects)
        .unwrap();
    assert_eq!(closed.certificates[0].id, "C2");
    assert!(closed.certificates[0].joined.is_empty());
    assert!(day.state.runtime.site.held_systems().is_empty());
}

#[test]
fn checkpoint_carries_isolations() {
    let day = zero_four_day();
    // A checkpoint taken mid-day (C1 lost and joined, C2 verified) and at
    // the end both load back into exactly the state they were taken from.
    let mid = day
        .bodies
        .iter()
        .position(|b| b.kind() == "isolation_joined" && matches!(b, EventBody::IsolationJoined { certificate, .. } if certificate == "C2"))
        .unwrap();
    for n in [mid + 1, day.bodies.len()] {
        let state = replay(&day.bodies[..n], &day.resolver).unwrap();
        let cp = state.checkpoint();
        assert_eq!(
            cp.isolations
                .systems
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>(),
            vec!["lv-board", "old-pump"]
        );
        assert_eq!(cp.isolations.certificates.len(), 2);
        let up = EventBody::EngineUpgraded {
            from: "0.3.0".into(),
            to: cp.engine.clone(),
            now: state.last_now.unwrap(),
            rechecks: vec![],
            checkpoint: cp,
        };
        assert!(encode(&up).unwrap().contains("\"isolations\""));
        let loaded =
            SiteState::from_checkpoint(&day.bodies[0], &up, state.seq, &day.resolver).unwrap();
        assert!(loaded.same_state(&state), "checkpoint at {n}");
        assert_eq!(
            loaded.runtime.site.held_systems(),
            state.runtime.site.held_systems()
        );
    }
    // A checkpoint whose held certificate locks a point its system does
    // not have is refused.
    let state = replay(&day.bodies[..=mid], &day.resolver).unwrap();
    let mut cp = state.checkpoint();
    cp.isolations.certificates[1].points[0].point = "b9".into();
    let up = EventBody::EngineUpgraded {
        from: "0.3.0".into(),
        to: cp.engine.clone(),
        now: state.last_now.unwrap(),
        rechecks: vec![],
        checkpoint: cp,
    };
    assert!(matches!(
        SiteState::from_checkpoint(&day.bodies[0], &up, state.seq, &day.resolver),
        Err(ReplayError::Inconsistent { .. })
    ));
    // A checkpoint whose certificate names a permit that does not exist is
    // refused.
    let state = replay(&day.bodies[..=mid], &day.resolver).unwrap();
    let mut cp = state.checkpoint();
    cp.isolations.certificates[1].joined = vec!["nobody".into()];
    let up = EventBody::EngineUpgraded {
        from: "0.3.0".into(),
        to: cp.engine.clone(),
        now: state.last_now.unwrap(),
        rechecks: vec![],
        checkpoint: cp,
    };
    assert!(matches!(
        SiteState::from_checkpoint(&day.bodies[0], &up, state.seq, &day.resolver),
        Err(ReplayError::Inconsistent { .. })
    ));
}

#[test]
fn tampered_certificate_effects_rejected() {
    let day = zero_four_day();
    let nth = |kind: &str, n: usize| {
        day.bodies
            .iter()
            .enumerate()
            .filter(|(_, b)| b.kind() == kind)
            .nth(n)
            .map(|(i, _)| i)
            .unwrap()
    };
    type Tamper = Box<dyn Fn(&mut Effects)>;
    let cases: Vec<(usize, Tamper)> = vec![
        // A lock recorded by someone else.
        (
            nth("point_locked", 0),
            Box::new(|fx: &mut Effects| {
                fx.certificates[0].points[0].locked_by = Some("bob".into());
            }),
        ),
        // A planned certificate already Verified (an impossible jump).
        (
            nth("isolation_planned", 0),
            Box::new(|fx: &mut Effects| {
                fx.certificates[0].state = CertificateStateRecord::Verified;
            }),
        ),
        // A join recorded on another (unknown) certificate.
        (
            nth("isolation_joined", 0),
            Box::new(|fx: &mut Effects| {
                fx.certificates[0].id = "C9".into();
            }),
        ),
        // A certificate changed by an event that does not concern it.
        (
            nth("isolation_verified", 0),
            Box::new(|fx: &mut Effects| {
                let mut other = fx.certificates[0].clone();
                other.id = "C0".into();
                fx.certificates.insert(0, other);
            }),
        ),
        // A retired system revived by an unrelated event.
        (
            nth("isolation_planned", 0),
            Box::new(|fx: &mut Effects| {
                fx.systems.push(SystemRecord {
                    id: "old-pump".into(),
                    name: "Old pump".into(),
                    kind: "mechanical".into(),
                    serves: vec!["L2-office".into()],
                    points: vec![],
                    retired: false,
                });
            }),
        ),
        // A loss that keeps the certificate Verified.
        (
            nth("isolation_lost", 0),
            Box::new(|fx: &mut Effects| {
                fx.certificates[0].state = CertificateStateRecord::Verified;
            }),
        ),
        // A close that leaves the permit joined.
        (
            nth("permit_transitioned", 0)
                .max(
                    day.bodies
                        .iter()
                        .position(|b| matches!(b, EventBody::PermitTransitioned { left, .. } if !left.is_empty()))
                        .unwrap(),
                ),
            Box::new(|fx: &mut Effects| {
                fx.certificates[0].joined = vec!["E1".into()];
            }),
        ),
        // A removal recorded by a role that may not remove.
        (
            nth("isolation_removed", 0),
            Box::new(|fx: &mut Effects| {
                fx.signer_role = Some("issuer".into());
            }),
        ),
        // A live-work permit's activity recorded without its live systems.
        (
            day.bodies
                .iter()
                .position(|b| {
                    matches!(b, EventBody::PermitTransitioned { permit, transition: TransitionDto::Approve, .. } if permit == "T1")
                })
                .unwrap(),
            Box::new(|fx: &mut Effects| {
                fx.activities_added[0].live_systems = vec![];
            }),
        ),
    ];
    for (i, tamper) in cases {
        let mut bodies = day.bodies.clone();
        tamper(bodies[i].effects_mut().unwrap());
        let kind = bodies[i].kind();
        match recorded(&bodies, &day.resolver) {
            Err(ReplayError::Inconsistent { seq, .. }) => {
                assert_eq!(seq, i as i64 + 1, "{kind}")
            }
            other => panic!("{kind}: expected Inconsistent, got {:?}", other.err()),
        }
        assert!(
            matches!(
                replay(&bodies, &day.resolver),
                Err(ReplayError::Divergence { .. })
            ),
            "{kind}"
        );
    }
}

/// Events forged after the C1 loss report's predecessor (C1 Verified,
/// E1 Active and joined to it): each is refused on recorded apply
/// (`Inconsistent`) and diverges on replay, mirroring the runtime rules.
#[test]
fn forged_isolation_events_rejected() {
    let day = zero_four_day();
    let lost_at = day
        .bodies
        .iter()
        .position(|b| b.kind() == "isolation_lost")
        .unwrap();
    let prefix = &day.bodies[..lost_at];
    let state = replay(prefix, &day.resolver).unwrap();
    assert_eq!(
        dto::state_name(
            &state
                .runtime
                .permits
                .get(&PermitId::new("E1"))
                .unwrap()
                .state
        ),
        "active"
    );
    let now = state.last_now.unwrap();
    let c1 = state.runtime.isolations.certificate(&cid("C1")).unwrap();
    let lv = state.runtime.isolations.system(&sid("lv-board")).unwrap();
    let effects = |f: &dyn Fn(&mut Effects)| {
        let mut fx = Effects {
            packs: state.packs.clone(),
            ..Effects::default()
        };
        f(&mut fx);
        Some(fx)
    };
    let mut renamed = SystemRecord::from(lv);
    renamed.name = "LV board (renamed)".into();
    let mut retired = SystemRecord::from(lv);
    retired.retired = true;
    let mut left = CertificateRecord::from(c1);
    left.joined.clear();
    let forged = vec![
        // An Active permit leaving a certificate that is not Lost
        // (`LeaveNotAllowed`).
        EventBody::IsolationLeft {
            by: "alice".into(),
            certificate: "C1".into(),
            permit: "E1".into(),
            now,
            outcome: OutcomeDto::Ok,
            rechecks: vec![],
            signature: None,
            effects: effects(&|fx| fx.certificates = vec![left.clone()]),
        },
        // Redefining a system a certificate covers (`SystemHeld`).
        EventBody::SystemDefined {
            by: "ian".into(),
            system: SystemDto {
                id: renamed.id.clone(),
                name: renamed.name.clone(),
                kind: renamed.kind.clone(),
                serves: renamed.serves.clone(),
                points: renamed.points.clone(),
            },
            now,
            outcome: OutcomeDto::Ok,
            rechecks: vec![],
            signature: None,
            effects: effects(&|fx| {
                fx.systems = vec![renamed.clone()];
                fx.signer_role = Some(ISOLATION_AUTHORITY.into());
            }),
        },
        // Retiring a system a certificate covers (`SystemHeld`).
        EventBody::SystemRetired {
            by: "ian".into(),
            system: "lv-board".into(),
            now,
            outcome: OutcomeDto::Ok,
            rechecks: vec![],
            signature: None,
            effects: effects(&|fx| {
                fx.systems = vec![retired.clone()];
                fx.signer_role = Some(ISOLATION_AUTHORITY.into());
            }),
        },
    ];
    for body in forged {
        let kind = body.kind();
        let mut bodies = prefix.to_vec();
        bodies.push(body);
        match recorded(&bodies, &day.resolver) {
            Err(ReplayError::Inconsistent { seq, .. }) => {
                assert_eq!(seq, bodies.len() as i64, "{kind}")
            }
            other => panic!("{kind}: expected Inconsistent, got {:?}", other.err()),
        }
        assert!(
            matches!(
                replay(&bodies, &day.resolver),
                Err(ReplayError::Divergence { .. })
            ),
            "{kind}"
        );
    }
}

// ---- final review: override vs lockout, pack bumps, gate invariants ----

/// Probe B (ruling R14) as a recorded day: hot work Active near the plant
/// room; gas-line work (supply isolated and joined, `lv-board` live) is
/// overridden past the conflict; the first lock on `lv-board` suspends it
/// by the system, and a further override is refused (`SystemLockedOut`).
fn overridden_live_day() -> Log {
    let mut log = staffed();
    log.grant(at(7, 0), "oscar", "override-authority");
    log.grant(at(7, 0), "ian", "isolation-authority");
    log.run(
        Some("ian"),
        at(7, 1),
        Command::DefineSystem {
            system: lv_board(),
            signature: None,
        },
    );
    log.create(at(7, 5), "hot", "hot-work", near_plant_room());
    log.transition(at(7, 6), "alice", "hot", Transition::Request);
    log.transition(at(7, 7), "bob", "hot", Transition::Approve);
    log.transition(at(8, 0), "ivan", "hot", Transition::Issue);
    let setup = support::supply_setup(&log.state, at(8, 1));
    log.run_all(at(8, 1), setup);
    log.create_with(
        at(8, 2),
        "gas",
        "gas-line-work",
        plant_room(),
        vec![
            SystemNeed {
                system: sid(support::SUPPLY),
                need: Need::Isolated,
            },
            SystemNeed {
                system: sid("lv-board"),
                need: Need::Live,
            },
        ],
    );
    log.run(Some("alice"), at(8, 3), support::join_supply("gas"));
    log.transition(at(8, 4), "alice", "gas", Transition::Request);
    let over = log.run(
        Some("oscar"),
        at(8, 5),
        override_cmd("gas", "gas leak", "environmental-release", 60),
    );
    assert_eq!(outcome_of_override(&over), state("active_overridden"));
    log.run(
        Some("ian"),
        at(8, 10),
        Command::PlanIsolation {
            certificate: cid("C-lv"),
            systems: vec![sid("lv-board")],
            signature: None,
        },
    );
    let locked = log.run(
        Some("ian"),
        at(8, 11),
        Command::LockPoint {
            certificate: cid("C-lv"),
            system: sid("lv-board"),
            point: PointId::new("b1"),
            signature: None,
        },
    );
    assert_eq!(outcome_any(&locked), OutcomeDto::Ok);
    assert_eq!(log.state_of("gas"), "suspended_system");
    let again = log.run(
        Some("oscar"),
        at(8, 12),
        override_cmd("gas", "gas leak", "environmental-release", 60),
    );
    assert_eq!(outcome_of_override(&again), err("SystemLockedOut"));
    assert_eq!(log.state_of("gas"), "suspended_system");
    log
}

/// The index of the `nth` body of `kind`.
fn nth_of(log: &Log, kind: &str, n: usize) -> usize {
    log.bodies
        .iter()
        .enumerate()
        .filter(|(_, b)| b.kind() == kind)
        .nth(n)
        .map(|(i, _)| i)
        .unwrap()
}

/// Each tampered log is refused on recorded apply (`Inconsistent` at the
/// tampered event, its reason containing `why`) and diverges on replay.
fn assert_tamper_rejected(log: &Log, i: usize, bodies: Vec<EventBody>, why: &str) {
    let kind = bodies[i].kind();
    match recorded(&bodies, &log.resolver) {
        Err(ReplayError::Inconsistent { seq, reason }) => {
            assert_eq!(seq, i as i64 + 1, "{kind}: {reason}");
            assert!(reason.contains(why), "{kind}: {reason}");
        }
        other => panic!("{kind}: expected Inconsistent, got {:?}", other.err()),
    }
    assert!(
        matches!(
            replay(&bodies, &log.resolver),
            Err(ReplayError::Divergence { .. })
        ),
        "{kind}"
    );
}

#[test]
fn sr_iso_009_lockout_suspends_override_and_replays() {
    let day = overridden_live_day();
    let replayed = replay(&day.bodies, &day.resolver).unwrap();
    assert!(replayed.same_state(&day.state));
    let rebuilt = recorded(&day.bodies, &day.resolver).unwrap();
    assert!(rebuilt.same_state(&day.state));
    // The lock's effects carry the suspension.
    let lock = nth_of(&day, "point_locked", 1);
    let fx = day.bodies[lock].effects().unwrap();
    assert!(fx.permits.iter().any(|p| p.id == "gas"
        && matches!(
            p.state,
            PermitStateRecord::Suspended {
                by_system: true,
                ..
            }
        )));
    // Omitting the suspension leaves an override covering live work on a
    // locked-out system.
    let mut bodies = day.bodies.clone();
    bodies[lock]
        .effects_mut()
        .unwrap()
        .permits
        .retain(|p| p.id != "gas");
    assert_tamper_rejected(&day, lock, bodies, "locked out");
    // An overridden permit is not suspended by a re-check without a lockout.
    let over = nth_of(&day, "permit_overridden", 0);
    let mut bodies = day.bodies.clone();
    for p in &mut bodies[over].effects_mut().unwrap().permits {
        if p.id == "gas" {
            p.state = PermitStateRecord::Suspended {
                by_system: true,
                reason: "forged".into(),
            };
        }
    }
    assert_tamper_rejected(&day, over, bodies, "not a lifecycle change");
}

#[test]
fn sr_iso_006_isolation_required_recorded_at_creation() {
    let day = zero_four_day();
    let created = day
        .bodies
        .iter()
        .position(|b| matches!(b, EventBody::PermitCreated { permit, .. } if permit == "E1"))
        .unwrap();
    let origin = day.bodies[created].effects().unwrap().permits[0]
        .created
        .clone()
        .unwrap();
    assert!(origin.isolation_required);
    // T1 (general maintenance) needs none: the field is omitted.
    let t1 = day
        .bodies
        .iter()
        .find(|b| matches!(b, EventBody::PermitCreated { permit, .. } if permit == "T1"))
        .unwrap();
    assert!(!encode(t1).unwrap().contains("isolation_required"));
    // A creation recorded without the requirement its pack sets is refused.
    let mut bodies = day.bodies.clone();
    let fx = bodies[created].effects_mut().unwrap();
    fx.permits[0].created.as_mut().unwrap().isolation_required = false;
    assert_tamper_rejected(&day, created, bodies, "not the one the command created");
    // So is a checkpoint carrying a permit without it.
    let mut cp = day.state.checkpoint();
    let e1 = cp.permits.iter_mut().find(|p| p.id == "E1").unwrap();
    e1.created.as_mut().unwrap().isolation_required = false;
    let up = EventBody::EngineUpgraded {
        from: "0.3.0".into(),
        to: cp.engine.clone(),
        now: day.state.last_now.unwrap(),
        rechecks: vec![],
        checkpoint: cp,
    };
    assert!(matches!(
        SiteState::from_checkpoint(&day.bodies[0], &up, day.state.seq, &day.resolver),
        Err(ReplayError::Inconsistent { reason, .. }) if reason.contains("isolation_required")
    ));
}

#[test]
fn sr_iso_011_gate_invariants_pin_recorded_logs() {
    let day = zero_four_day();
    // A loss report that does not suspend the Active permit joined to it.
    let lost = nth_of(&day, "isolation_lost", 0);
    let mut bodies = day.bodies.clone();
    bodies[lost]
        .effects_mut()
        .unwrap()
        .permits
        .retain(|p| p.id != "E1");
    assert_tamper_rejected(&day, lost, bodies, "isolation gate");
    // A close whose `left` list misses the certificate the permit joined.
    let close = day
        .bodies
        .iter()
        .position(|b| matches!(b, EventBody::PermitTransitioned { permit, transition: TransitionDto::Close, .. } if permit == "E1"))
        .unwrap();
    let mut bodies = day.bodies.clone();
    let EventBody::PermitTransitioned { left, effects, .. } = &mut bodies[close] else {
        unreachable!()
    };
    left.clear();
    effects.as_mut().unwrap().certificates.clear();
    assert_tamper_rejected(&day, close, bodies, "still joined");
}

#[test]
fn sr_iso_010_activation_refused_without_isolation_statements() {
    let mut day = overridden_live_day();
    let v2 = read_pack_sources(Path::new(GOLDEN_PACK)).unwrap();
    let old = pin_of(&v2);
    day.resolver.0.insert(old.clone(), v2);
    let refused = day.run(
        Some("root"),
        at(9, 0),
        Command::ActivatePacks {
            packs: vec![old.clone()],
            signature: None,
        },
    );
    assert_eq!(outcome_any(&refused), err("IsolationStatementsMissing"));
    assert_eq!(day.state.packs, vec![pin()]);
    // Forged as accepted: refused on recorded apply, diverges on replay.
    let i = day.bodies.len() - 1;
    let mut bodies = day.bodies.clone();
    let EventBody::PacksActivated {
        outcome, effects, ..
    } = &mut bodies[i]
    else {
        unreachable!()
    };
    *outcome = OutcomeDto::Ok;
    let fx = effects.as_mut().unwrap();
    fx.packs = vec![old];
    fx.signer_role = Some("site-admin".into());
    assert_tamper_rejected(&day, i, bodies, "isolation statement");
}

// ---- gas tests (engine 0.5.0) ----

#[test]
fn zero_four_log_replays_exactly_under_0_6_0() {
    let mut day = zero_four_day();
    assert_eq!(day.state.effective_engine(), "0.4.0");
    // Every event is re-executed and reproduces its recorded bytes.
    let plan = replay_plan(&day.bodies).unwrap();
    assert_eq!(plan.start_seq, 1);
    assert!(
        plan.segments
            .iter()
            .all(|s| s.mode == SegmentMode::Reexecuted)
    );
    // Applied as recorded it rebuilds the same state.
    let rebuilt = recorded(&day.bodies, &day.resolver).unwrap();
    assert!(rebuilt.same_state(&day.state));
    // The checkpoint round trip holds and records no gas.
    let cp = day.state.checkpoint();
    assert!(cp.gas.is_empty());
    let up = EventBody::EngineUpgraded {
        from: "0.3.0".into(),
        to: cp.engine.clone(),
        now: day.state.last_now.unwrap(),
        rechecks: vec![],
        checkpoint: cp,
    };
    let text = encode(&up).unwrap();
    assert!(!text.contains("\"gas\"") && !text.contains("gas_test_required"));
    assert!(!text.contains("competency") && !text.contains("holder_requires"));
    let loaded =
        SiteState::from_checkpoint(&day.bodies[0], &up, day.state.seq, &day.resolver).unwrap();
    assert!(loaded.same_state(&day.state));
    // Upgrading to 0.6.0 is recorded and replays.
    let up = day.state.upgrade(at(11, 30), &day.resolver).unwrap();
    day.bodies.push(up);
    assert_eq!(day.state.effective_engine(), "0.6.0");
    assert_eq!(day.state_of("T1"), "active");
    let replayed = replay(&day.bodies, &day.resolver).unwrap();
    assert!(replayed.same_state(&day.state));
}

const GOLDEN_ZERO_FIVE: &str = include_str!("golden/zero_five_log.jsonl");
/// Recorded by engine 0.5.0 (`gas_day`); must never change once 0.5.0 is
/// released.
const ZERO_FIVE_SHA: &str = "2f40b2cc7eefaa356f847139ea0b8f2d82a708793f55ed6c1eaaa8b55f68b3b4";

/// Pack facility-maintenance 0.4.0 (gases), vendored so the golden 0.5.0
/// log keeps resolving whatever later versions of the pack change.
const GOLDEN_PACK_V4: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/golden/facility-maintenance-v4"
);

/// The vocabulary the 0.4.0 pack shipped with (the golden 0.5.0 log embeds it).
const GOLDEN_VOCAB_V4: &str = include_str!("golden/vocabulary-v4.toml");

/// A site on the running engine pinned to the vendored pack 0.4.0.
fn vendored_v4_log() -> Log {
    let sources = read_pack_sources(Path::new(GOLDEN_PACK_V4)).unwrap();
    let pin = pin_of(&sources);
    assert_eq!(pin.version, "0.4.0");
    let resolver = MemoryResolver(BTreeMap::from([(pin.clone(), sources)]));
    let model = SiteModel::from_toml_str("site_model.toml", &model_text()).unwrap();
    let created = EventBody::SiteCreated {
        site: model.site.as_str().to_string(),
        engine_version: ENGINE_VERSION.into(),
        site_model_toml: model_text(),
        vocabulary_toml: GOLDEN_VOCAB_V4.to_string(),
        packs: vec![pin],
        admins: vec!["root".into()],
    };
    let state = SiteState::create(&created, &resolver).unwrap();
    Log {
        state,
        bodies: vec![created],
        resolver,
    }
}

/// An L2 slab `x0..x0+1` across the office (x 20..40).
fn office_slab(x0: f64) -> Shape {
    Shape::Box(Aabb {
        min: Vec3 {
            x: x0,
            y: 0.0,
            z: 4.0,
        },
        max: Vec3 {
            x: x0 + 1.0,
            y: 10.0,
            z: 8.0,
        },
    })
}

fn gas_readings(values: &[(&str, &str)]) -> BTreeMap<permo_core::GasId, permo_core::Reading> {
    values
        .iter()
        .map(|(g, v)| (permo_core::GasId::new(*g), v.parse().unwrap()))
        .collect()
}

const CLEAN: [(&str, &str); 4] = [("o2", "20.9"), ("lel", "0"), ("h2s", "0"), ("co", "0")];

impl Log {
    /// A gas test by gus at `now`.
    fn gas_test(&mut self, now: Timestamp, space: &str, values: &[(&str, &str)]) -> EventBody {
        self.run(
            Some("gus"),
            now,
            Command::RecordGasTest {
                space: SpaceId::new(space),
                readings: gas_readings(values),
                instrument: "PID-7".into(),
                signature: None,
            },
        )
    }

    fn report_gas(
        &mut self,
        now: Timestamp,
        actor: &str,
        space: &str,
        gases: &[&str],
    ) -> EventBody {
        self.run(
            Some(actor),
            now,
            Command::ReportGas {
                space: SpaceId::new(space),
                gases: gases.iter().map(|g| permo_core::GasId::new(*g)).collect(),
                note: "Smell of gas".into(),
                signature: None,
            },
        )
    }
}

/// The 0.5.0 day behind `golden/zero_five_log.jsonl`: both gas event kinds.
/// A confined-space entry `CSE` in the plant room (a gas test required) is
/// issued on pass GT-1 (until 09:10), and hot work `HOT` in the office
/// (which the entry makes need a gas test) on pass GT-2 (until 09:11); a
/// confined-space entry `OVR` in the office is overridden past a closure
/// on GT-2. The 09:10 tick suspends CSE; an incomplete test at 09:11
/// changes no atmosphere but suspends HOT and OVR, whose pass just expired;
/// a fail makes the office Unsafe; passes clear it and cover the plant room
/// again, and HOT and CSE resume. A gas report on all of L2 suspends them
/// (unsafe air); a report on an unknown space is recorded refused; a pass
/// clears the plant room alone.
fn gas_day() -> Log {
    let mut log = vendored_v4_log();
    for (actor, role) in [
        ("alice", "requester"),
        ("bob", "area-authority"),
        ("ivan", "issuer"),
        ("gus", "gas-tester"),
        ("oscar", "override-authority"),
    ] {
        log.grant(at(7, 0), actor, role);
    }
    log.create_with(at(7, 5), "HOT", "hot-work", office_slab(20.0), vec![]);
    log.transition(at(7, 6), "alice", "HOT", Transition::Request);
    log.transition(at(7, 7), "bob", "HOT", Transition::Approve);
    log.gas_test(at(7, 10), "L2-plant-room", &CLEAN);
    log.gas_test(at(7, 11), "L2-office", &CLEAN);
    log.create_with(
        at(7, 15),
        "CSE",
        "confined-space-entry",
        plant_room(),
        vec![],
    );
    log.transition(at(7, 16), "alice", "CSE", Transition::Request);
    log.transition(at(7, 17), "bob", "CSE", Transition::Approve);
    log.transition(at(8, 0), "ivan", "HOT", Transition::Issue);
    log.transition(at(8, 1), "ivan", "CSE", Transition::Issue);
    assert_eq!(log.state_of("HOT"), "active");
    assert_eq!(log.state_of("CSE"), "active");
    log.create_with(
        at(8, 10),
        "OVR",
        "confined-space-entry",
        office_slab(30.0),
        vec![],
    );
    log.transition(at(8, 11), "alice", "OVR", Transition::Request);
    log.run(
        Some("bob"),
        at(8, 12),
        Command::CloseArea {
            area: ActivityId::new("office-closed"),
            label: "Office closed".into(),
            volume: office_slab(30.0),
            window: win(8, 12),
        },
    );
    let over = log.run(
        Some("oscar"),
        at(8, 13),
        override_cmd("OVR", "burst main", "asset-protection", 120),
    );
    assert_eq!(outcome_of_override(&over), state("active_overridden"));
    assert_eq!(log.state_of("HOT"), "active");

    log.run(None, at(9, 10), Command::Tick);
    assert_eq!(log.state_of("CSE"), "suspended_system");
    assert_eq!(log.state_of("HOT"), "active");
    log.gas_test(at(9, 11), "L2-office", &[("o2", "20.9")]);
    assert_eq!(log.state_of("HOT"), "suspended_system");
    assert_eq!(log.state_of("OVR"), "suspended_system");
    let fail = [("o2", "20.9"), ("lel", "14"), ("h2s", "0"), ("co", "0")];
    log.gas_test(at(9, 20), "L2-office", &fail);
    log.gas_test(at(9, 30), "L2-office", &CLEAN);
    log.gas_test(at(9, 31), "L2-plant-room", &CLEAN);
    log.transition(at(9, 35), "ivan", "HOT", Transition::Resume);
    log.transition(at(9, 36), "ivan", "CSE", Transition::Resume);
    assert_eq!(log.state_of("HOT"), "active");
    assert_eq!(log.state_of("CSE"), "active");

    let reported = log.report_gas(at(10, 0), "alice", "L2", &["h2s"]);
    assert_eq!(outcome_any(&reported), OutcomeDto::Ok);
    for id in ["HOT", "CSE"] {
        assert_eq!(log.state_of(id), "suspended_system", "{id}");
    }
    let refused = log.report_gas(at(10, 1), "alice", "L9", &["h2s"]);
    assert_eq!(outcome_any(&refused), err("UnknownSpace"));
    log.gas_test(at(10, 5), "L2-plant-room", &CLEAN);
    log.run(None, at(10, 10), Command::Tick);
    log
}

const GAS_KINDS: [&str; 2] = ["gas_test_recorded", "gas_reported"];

#[test]
fn gas_events_replay_exactly() {
    let day = gas_day();
    let kinds: BTreeSet<&str> = day.bodies.iter().map(EventBody::kind).collect();
    for kind in GAS_KINDS {
        assert!(kinds.contains(kind), "{kind} missing");
    }
    for body in &day.bodies {
        assert_eq!(decode(&encode(body).unwrap()).unwrap(), *body);
        if GAS_KINDS.contains(&body.kind()) {
            assert!(body.effects().is_some(), "{body:?}");
        }
    }
    let replayed = replay(&day.bodies, &day.resolver).unwrap();
    assert!(replayed.same_state(&day.state));
    // The running engine records the golden 0.5.0 log byte for byte, but
    // for the engine its `site_created` names.
    let text: String = day
        .bodies
        .iter()
        .map(|b| encode(b).unwrap() + "\n")
        .collect();
    let named = format!("\"engine_version\":\"{ENGINE_VERSION}\"");
    assert!(text.contains(&named));
    assert_eq!(
        text.replacen(&named, "\"engine_version\":\"0.5.0\"", 1),
        GOLDEN_ZERO_FIVE
    );
    assert_eq!(
        hex::encode(sha2::Sha256::digest(GOLDEN_ZERO_FIVE.as_bytes())),
        ZERO_FIVE_SHA
    );
    // Read back, the golden log replays exactly, to the same site state
    // but for the engine its segment names.
    let golden = golden_day(GOLDEN_ZERO_FIVE, ZERO_FIVE_SHA, day.resolver.clone());
    assert_eq!(golden.state.effective_engine(), "0.5.0");
    let (mut read, live) = (golden.state.checkpoint(), day.state.checkpoint());
    read.engine = live.engine.clone();
    assert_eq!(read, live);
}

#[test]
fn zero_five_log_replays_exactly_under_0_6_0() {
    let mut day = zero_five_day();
    assert_eq!(day.state.effective_engine(), "0.5.0");
    // Every event is re-executed and reproduces its recorded bytes.
    let plan = replay_plan(&day.bodies).unwrap();
    assert_eq!(plan.start_seq, 1);
    assert!(
        plan.segments
            .iter()
            .all(|s| s.mode == SegmentMode::Reexecuted)
    );
    // Applied as recorded it rebuilds the same state, the signers of pack
    // 0.4.0 (no courses) re-derived from the recorded state.
    let rebuilt = recorded(&day.bodies, &day.resolver).unwrap();
    assert!(rebuilt.same_state(&day.state));
    // The checkpoint round trip holds and records no training.
    let cp = day.state.checkpoint();
    assert!(cp.competency.is_empty());
    let text = encode(&upgraded_with(&day.state, cp.clone())).unwrap();
    assert!(!text.contains("competency") && !text.contains("holder_requires"));
    let loaded = load_checkpoint(&day, &day.state, cp).unwrap();
    assert!(loaded.same_state(&day.state));
    // Upgrading to 0.6.0 is recorded and replays.
    let up = day.state.upgrade(at(11, 30), &day.resolver).unwrap();
    day.bodies.push(up);
    assert_eq!(day.state.effective_engine(), "0.6.0");
    let replayed = replay(&day.bodies, &day.resolver).unwrap();
    assert!(replayed.same_state(&day.state));
}

/// Competency design §5.4 under the live pack (`mark_floor`): a report on
/// L2 marks the level itself beside its rooms, and only a pass of the
/// level clears that marking. The effects record the level's atmosphere
/// in the existing shape, and the log replays and rebuilds exactly.
#[test]
fn floor_report_and_test_record_and_replay() {
    let mut log = Log::new();
    log.grant(at(7, 0), "alice", "requester");
    log.grant(at(7, 0), "gus", "gas-tester");
    let reported = log.report_gas(at(9, 0), "alice", "L2", &["h2s"]);
    assert_eq!(outcome_any(&reported), OutcomeDto::Ok);
    let fx = reported.effects().unwrap();
    assert_eq!(fx.gas_reports[0].leaves, ["L2-office", "L2-plant-room"]);
    let spaces: Vec<&str> = fx.atmospheres.iter().map(|a| a.space.as_str()).collect();
    assert_eq!(spaces, ["L2", "L2-office", "L2-plant-room"]);
    let room = log.gas_test(at(9, 4), "L2-office", &CLEAN);
    let spaces: Vec<&str> = room
        .effects()
        .unwrap()
        .atmospheres
        .iter()
        .map(|a| a.space.as_str())
        .collect();
    assert_eq!(spaces, ["L2-office"]);
    let floor = log.gas_test(at(9, 5), "L2", &CLEAN);
    let fx = floor.effects().unwrap();
    assert_eq!(fx.gas_tests[0].space, "L2");
    assert_eq!(fx.atmospheres.len(), 1);
    assert_eq!(fx.atmospheres[0].space, "L2");
    assert!(matches!(
        fx.atmospheres[0].state,
        AtmosphereStateRecord::Clear { .. }
    ));
    let replayed = replay(&log.bodies, &log.resolver).unwrap();
    assert!(replayed.same_state(&log.state));
    let rebuilt = recorded(&log.bodies, &log.resolver).unwrap();
    assert!(rebuilt.same_state(&log.state));
    assert_eq!(rebuilt.runtime.gas, log.state.runtime.gas);
}

/// The 0.5.0 day of `golden/zero_five_log.jsonl`, replayed.
fn zero_five_day() -> Log {
    let sources = read_pack_sources(Path::new(GOLDEN_PACK_V4)).unwrap();
    let resolver = MemoryResolver(BTreeMap::from([(pin_of(&sources), sources)]));
    golden_day(GOLDEN_ZERO_FIVE, ZERO_FIVE_SHA, resolver)
}

/// The index of the body `pred` picks.
fn index_of(log: &Log, pred: impl Fn(&EventBody) -> bool) -> usize {
    log.bodies.iter().position(pred).unwrap()
}

fn created_permit(id: &'static str) -> impl Fn(&EventBody) -> bool {
    move |b| matches!(b, EventBody::PermitCreated { permit, .. } if permit == id)
}

/// The gas test recorded as `id`.
fn test_event(id: &'static str) -> impl Fn(&EventBody) -> bool {
    move |b| matches!(b, EventBody::GasTestRecorded { test: Some(t), .. } if t == id)
}

fn permit_record<'a>(fx: &'a Effects, id: &str) -> &'a PermitRecord {
    fx.permits.iter().find(|p| p.id == id).unwrap()
}

fn suspended_reason(record: &PermitRecord) -> &str {
    match &record.state {
        PermitStateRecord::Suspended {
            by_system: true,
            reason,
        } => reason,
        other => panic!("{}: {other:?}", record.id),
    }
}

#[test]
fn gas_effects_rebuild_state() {
    let day = zero_five_day();
    // Applied as recorded, the log rebuilds exactly the re-executed state,
    // gas book included, and so does every prefix.
    let rebuilt = recorded(&day.bodies, &day.resolver).unwrap();
    assert!(rebuilt.same_state(&day.state));
    assert_eq!(rebuilt.runtime.gas, day.state.runtime.gas);
    for n in 2..day.bodies.len() {
        let prefix = &day.bodies[..n];
        let a = recorded(prefix, &day.resolver).unwrap();
        let b = replay(prefix, &day.resolver).unwrap();
        assert!(a.same_state(&b), "prefix {n}");
    }
    // A pass: the whole test and the leaf it clears; signed by the tester.
    let fx = day.bodies[index_of(&day, test_event("GT-1"))]
        .effects()
        .unwrap();
    let test = &fx.gas_tests[0];
    assert_eq!(test.id, "GT-1");
    assert_eq!(test.outcome, GasOutcomeRecord::Pass);
    assert_eq!(test.valid_until, Some(at(9, 10)));
    assert_eq!(test.pack.version, "0.4.0");
    assert_eq!(fx.signer_role.as_deref(), Some("gas-tester"));
    assert_eq!(
        fx.atmospheres,
        vec![AtmosphereRecord {
            space: "L2-plant-room".into(),
            state: AtmosphereStateRecord::Clear {
                test: "GT-1".into(),
                until: at(9, 10),
            },
        }]
    );
    // A fail: Unsafe with its label, and its atmosphere activity added.
    let fx = day.bodies[index_of(&day, test_event("GT-4"))]
        .effects()
        .unwrap();
    assert!(matches!(
        &fx.gas_tests[0].outcome,
        GasOutcomeRecord::Fail { failed } if failed == &vec!["lel".to_string()]
    ));
    assert!(matches!(
        &fx.atmospheres[0].state,
        AtmosphereStateRecord::Unsafe { label, .. }
            if label == "Flammable gas 14 % LEL in Level 2 office (test GT-4)"
    ));
    assert_eq!(fx.activities_added[0].id, "atmosphere:L2-office");
    // An incomplete test changes no atmosphere, but its evidence sync
    // suspends running work whose pass just expired, overridden work
    // included (carried in the event's effects).
    let fx = day.bodies[index_of(&day, test_event("GT-3"))]
        .effects()
        .unwrap();
    assert!(fx.atmospheres.is_empty());
    for id in ["HOT", "OVR"] {
        assert_eq!(
            suspended_reason(permit_record(fx, id)),
            "gas test no longer valid: L2-office"
        );
    }
    // The tick's effects carry the permit it suspends.
    let tick = index_of(&day, |b| matches!(b, EventBody::Ticked { .. }));
    let fx = day.bodies[tick].effects().unwrap();
    assert_eq!(
        suspended_reason(permit_record(fx, "CSE")),
        "control expired: gas-test"
    );
    // A level report marks both L2 leaves; a refused one records nothing.
    let reports: Vec<&EventBody> = day
        .bodies
        .iter()
        .filter(|b| b.kind() == "gas_reported")
        .collect();
    let fx = reports[0].effects().unwrap();
    assert_eq!(fx.gas_reports[0].id, "GR-1");
    assert_eq!(
        fx.gas_reports[0].leaves,
        vec!["L2-office".to_string(), "L2-plant-room".to_string()]
    );
    assert_eq!(fx.atmospheres.len(), 2);
    assert_eq!(fx.signer_role, None);
    let fx = reports[1].effects().unwrap();
    assert!(fx.gas_reports.is_empty() && fx.atmospheres.is_empty() && fx.permits.is_empty());
    // Permits record `gas_test_required` at creation (omitted when false).
    let cse = index_of(&day, created_permit("CSE"));
    let origin = day.bodies[cse].effects().unwrap().permits[0]
        .created
        .clone()
        .unwrap();
    assert!(origin.gas_test_required);
    let hot = &day.bodies[index_of(&day, created_permit("HOT"))];
    assert!(!encode(hot).unwrap().contains("gas_test_required"));
    assert!(
        rebuilt
            .runtime
            .permits
            .get(&PermitId::new("CSE"))
            .unwrap()
            .gas_test_required
    );
    // A creation recorded without the requirement its pack sets is refused.
    let mut bodies = day.bodies.clone();
    let fx = bodies[cse].effects_mut().unwrap();
    fx.permits[0].created.as_mut().unwrap().gas_test_required = false;
    assert_tamper_rejected(&day, cse, bodies, "not the one the command created");
}

/// A checkpoint of `state` as an `EngineUpgraded` body.
fn upgraded_with(state: &SiteState, checkpoint: Snapshot) -> EventBody {
    EventBody::EngineUpgraded {
        from: "0.4.0".into(),
        to: checkpoint.engine.clone(),
        now: state.last_now.unwrap(),
        rechecks: vec![],
        checkpoint,
    }
}

fn load_checkpoint(day: &Log, state: &SiteState, cp: Snapshot) -> Result<SiteState, ReplayError> {
    let up = upgraded_with(state, cp);
    SiteState::from_checkpoint(&day.bodies[0], &up, state.seq, &day.resolver)
}

#[test]
fn checkpoint_carries_gas() {
    let day = zero_five_day();
    // Taken with the office Unsafe, and at the end: both load back into
    // exactly the state they were taken from.
    let unsafe_office = index_of(&day, test_event("GT-4")) + 1;
    for n in [unsafe_office, day.bodies.len()] {
        let state = replay(&day.bodies[..n], &day.resolver).unwrap();
        let cp = state.checkpoint();
        assert!(!cp.gas.tests.is_empty());
        assert_eq!(
            cp.gas
                .tests
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            (1..=state.runtime.gas.tests().len())
                .map(|i| format!("GT-{i}"))
                .collect::<Vec<_>>()
        );
        let cse = cp.permits.iter().find(|p| p.id == "CSE").unwrap();
        assert!(cse.created.as_ref().unwrap().gas_test_required);
        assert!(
            encode(&upgraded_with(&state, cp.clone()))
                .unwrap()
                .contains("\"gas\"")
        );
        let loaded = load_checkpoint(&day, &state, cp).unwrap();
        assert!(loaded.same_state(&state), "checkpoint at {n}");
        assert_eq!(loaded.runtime.gas, state.runtime.gas);
    }
    let state = replay(&day.bodies[..unsafe_office], &day.resolver).unwrap();
    let refused = |f: &dyn Fn(&mut Snapshot), why: &str| {
        let mut cp = state.checkpoint();
        f(&mut cp);
        match load_checkpoint(&day, &state, cp) {
            Err(ReplayError::Inconsistent { reason, .. }) => {
                assert!(reason.contains(why), "{why}: {reason}")
            }
            other => panic!("{why}: expected Inconsistent, got {:?}", other.err()),
        }
    };
    // A Clear atmosphere naming a test that is not its pass.
    refused(
        &|cp| {
            let a = cp
                .gas
                .atmospheres
                .iter_mut()
                .find(|a| a.space == "L2-plant-room")
                .unwrap();
            a.state = AtmosphereStateRecord::Clear {
                test: "GT-4".into(),
                until: at(12, 0),
            };
        },
        "names no matching test",
    );
    // An Unsafe space without its atmosphere activity.
    refused(
        &|cp| cp.activities.retain(|a| a.id != "atmosphere:L2-office"),
        "atmosphere activities",
    );
    // Tests out of sequence.
    refused(&|cp| cp.gas.tests.swap(0, 1), "out of sequence");
    // A permit without the gas test requirement its pack sets.
    refused(
        &|cp| {
            let cse = cp.permits.iter_mut().find(|p| p.id == "CSE").unwrap();
            cse.created.as_mut().unwrap().gas_test_required = false;
        },
        "gas_test_required",
    );
}

#[test]
fn tampered_gas_outcome_rejected() {
    let day = zero_five_day();
    let fail = index_of(&day, test_event("GT-4"));
    let pass = index_of(&day, test_event("GT-1"));
    let report = index_of(&day, |b| b.kind() == "gas_reported");
    let closed = index_of(&day, |b| b.kind() == "area_closed");
    let failed = day.bodies[fail].effects().unwrap().gas_tests[0].clone();
    type Tamper = Box<dyn Fn(&mut Effects)>;
    let cases: Vec<(usize, Tamper, &str)> = vec![
        // A fail recorded as a pass.
        (
            fail,
            Box::new(|fx| fx.gas_tests[0].outcome = GasOutcomeRecord::Pass),
            "outcome contradicts its readings",
        ),
        // A fail that raises nothing.
        (
            fail,
            Box::new(|fx| fx.gas_tests[0].raised.clear()),
            "outcome contradicts its readings",
        ),
        // Judged under another pack version.
        (
            fail,
            Box::new(|fx| fx.gas_tests[0].pack.version = "0.3.0".into()),
            "not the active gas pack",
        ),
        // A test id that is not the next one.
        (
            fail,
            Box::new(|fx| fx.gas_tests[0].id = "GT-9".into()),
            "is not the next test",
        ),
        // A pass valid for longer than the pack allows.
        (
            pass,
            Box::new(|fx| fx.gas_tests[0].valid_until = Some(at(12, 0))),
            "expiry contradicts",
        ),
        // A fail that leaves its space Clear.
        (
            fail,
            Box::new(|fx| {
                fx.atmospheres[0].state = AtmosphereStateRecord::Clear {
                    test: "GT-4".into(),
                    until: at(12, 0),
                }
            }),
            "atmospheres contradict",
        ),
        // A report marking fewer leaves than it covers.
        (
            report,
            Box::new(|fx| fx.gas_reports[0].leaves.pop().map(|_| ()).unwrap()),
            "not the one the command recorded",
        ),
        // A gas test recorded by another actor.
        (
            pass,
            Box::new(|fx| fx.gas_tests[0].tested_by = "alice".into()),
            "not the one the command recorded",
        ),
        // Signed by a role that does not test.
        (
            pass,
            Box::new(|fx| fx.signer_role = Some("requester".into())),
            "role",
        ),
        // A test slipped into an event that records none.
        (
            closed,
            Box::new(move |fx| fx.gas_tests.push(failed.clone())),
            "without a gas command",
        ),
    ];
    for (i, tamper, why) in cases {
        let mut bodies = day.bodies.clone();
        tamper(bodies[i].effects_mut().unwrap());
        assert_tamper_rejected(&day, i, bodies, why);
    }
}

#[test]
fn sr_gas_009_invariants_pin_recorded_logs() {
    let day = zero_five_day();
    // A tick that leaves Active the entry whose pass expired.
    let tick = index_of(&day, |b| matches!(b, EventBody::Ticked { .. }));
    let mut bodies = day.bodies.clone();
    let EventBody::Ticked {
        changed, effects, ..
    } = &mut bodies[tick]
    else {
        unreachable!()
    };
    changed.retain(|id| id != "CSE");
    effects.as_mut().unwrap().permits.retain(|p| p.id != "CSE");
    assert_tamper_rejected(&day, tick, bodies, "without valid gas-test evidence");
    // A gas command that leaves overridden work running without evidence.
    let incomplete = index_of(&day, test_event("GT-3"));
    let mut bodies = day.bodies.clone();
    bodies[incomplete]
        .effects_mut()
        .unwrap()
        .permits
        .retain(|p| p.id != "OVR");
    assert_tamper_rejected(&day, incomplete, bodies, "without valid gas-test evidence");
    // Overridden work recorded in unsafe air.
    let over = index_of(&day, |b| b.kind() == "permit_overridden");
    let unsafe_air = ReasonDto {
        code: "atmosphere-unsafe:toxic-atmosphere:L2-office".into(),
        source: "conflicts".into(),
        message: "Gas reported in Level 2 office (report GR-1)".into(),
        related: vec!["atmosphere:L2-office".into()],
    };
    let mut bodies = day.bodies.clone();
    let fx = bodies[over].effects_mut().unwrap();
    for p in &mut fx.permits {
        if p.id == "OVR" {
            p.decision
                .as_mut()
                .unwrap()
                .reasons
                .push(unsafe_air.clone());
        }
    }
    assert_tamper_rejected(&day, over, bodies, "unsafe air");
    let state = replay(&day.bodies[..=over], &day.resolver).unwrap();
    assert_eq!(
        dto::state_name(
            &state
                .runtime
                .permits
                .get(&PermitId::new("OVR"))
                .unwrap()
                .state
        ),
        "active_overridden"
    );
    // Checkpoints meet the same invariants: overridden work in unsafe air,
    // and running work whose evidence-linked control is unconfirmed.
    let refused = |f: &dyn Fn(&mut Snapshot)| {
        let mut cp = state.checkpoint();
        f(&mut cp);
        load_checkpoint(&day, &state, cp).err()
    };
    let e = refused(&|cp| {
        let ovr = cp.permits.iter_mut().find(|p| p.id == "OVR").unwrap();
        ovr.decision
            .as_mut()
            .unwrap()
            .reasons
            .push(unsafe_air.clone());
    });
    assert!(
        matches!(&e, Some(ReplayError::Inconsistent { reason, .. }) if reason.contains("unsafe air")),
        "{e:?}"
    );
    let e = refused(&|cp| {
        let cse = cp.permits.iter_mut().find(|p| p.id == "CSE").unwrap();
        for c in &mut cse.controls {
            c.confirmed_by = None;
            c.confirmed_at = None;
            c.valid_until = None;
        }
    });
    assert!(
        matches!(&e, Some(ReplayError::Inconsistent { reason, .. }) if reason.contains("without valid gas-test evidence")),
        "{e:?}"
    );
}

/// Hazards whose reach runs floors below (sparks, flammable and toxic
/// atmosphere) on L1, the lowest level, reach "every floor below": the
/// recorded reach must stay finite, or the event cannot be encoded and the
/// command is refused as unrecordable (Task 7a). Hot work on L1 is
/// approved, then a failing LEL test in the L1 plant room and a gas report
/// on all of L1 record, and the day replays exactly.
#[test]
fn floors_down_hazard_on_lowest_level_is_recordable() {
    let mut log = Log::new();
    for (actor, role) in [
        ("alice", "requester"),
        ("bob", "area-authority"),
        ("gus", "gas-tester"),
    ] {
        log.grant(at(7, 0), actor, role);
    }
    let training = support::holder_training(
        &log.state,
        "alice",
        "facility-maintenance/hot-work",
        at(7, 0),
    );
    log.run_all(at(7, 0), training);
    let l1_corner = Shape::Box(Aabb {
        min: Vec3 {
            x: 50.0,
            y: 20.0,
            z: 0.0,
        },
        max: Vec3 {
            x: 52.0,
            y: 22.0,
            z: 4.0,
        },
    });
    log.create_with(at(7, 5), "HOT1", "hot-work", l1_corner, vec![]);
    log.transition(at(7, 6), "alice", "HOT1", Transition::Request);
    let approved = log.transition(at(7, 7), "bob", "HOT1", Transition::Approve);
    assert_eq!(outcome(&approved), state("approved"));

    let fail = [("o2", "20.9"), ("lel", "14"), ("h2s", "0"), ("co", "0")];
    let failed = log.gas_test(at(7, 10), "L1-plant-room", &fail);
    assert_eq!(outcome_any(&failed), OutcomeDto::Ok);
    let reported = log.report_gas(at(7, 11), "alice", "L1", &["h2s"]);
    assert_eq!(outcome_any(&reported), OutcomeDto::Ok);

    // Every recorded reach is finite; the floors-down ones stop at the
    // sentinel below the building.
    let reaches: Vec<Aabb> = log
        .bodies
        .iter()
        .filter_map(EventBody::effects)
        .flat_map(|fx| fx.activities_added.iter().map(|a| a.reach))
        .collect();
    assert!(reaches.len() >= 3, "{reaches:?}");
    for r in &reaches {
        assert!(
            [r.min.x, r.min.y, r.min.z, r.max.x, r.max.y, r.max.z]
                .iter()
                .all(|v| v.is_finite()),
            "{r:?}"
        );
    }
    assert!(
        reaches
            .iter()
            .any(|r| r.min.z == -permo_spatial::UNBOUNDED_EXTENT),
        "{reaches:?}"
    );

    for body in &log.bodies {
        assert_eq!(decode(&encode(body).unwrap()).unwrap(), *body);
    }
    let replayed = replay(&log.bodies, &log.resolver).unwrap();
    assert!(replayed.same_state(&log.state));
    let rebuilt = recorded(&log.bodies, &log.resolver).unwrap();
    assert!(rebuilt.same_state(&log.state));
}

/// Gas tests ruling F5: area ids starting `atmosphere:` are reserved for
/// the gas tests' atmosphere activities, so no closure can take the id a
/// later fail or report needs (which would refuse it as a duplicate).
#[test]
fn closure_named_like_atmosphere_cannot_block_a_fail() {
    let mut log = staffed();
    log.grant(at(7, 0), "gus", "gas-tester");
    let office = SiteModel::from_toml_str("demo", &model_text())
        .unwrap()
        .space_shape(&SpaceId::new("L2-office"))
        .unwrap()
        .clone();
    // Even the area authority's closure is rejected, recording nothing.
    let seq = log.state.seq;
    let env = CommandEnvelope {
        actor: Some(ActorId::new("bob")),
        now: at(7, 30),
        command: Command::CloseArea {
            area: ActivityId::new("atmosphere:L2-office"),
            label: "Office".into(),
            volume: office,
            window: win(8, 12),
        },
    };
    match log.state.execute(env, &log.resolver) {
        Err(CommandRejected::InvalidInput { reason }) => {
            assert!(reason.contains("atmosphere:"), "{reason}");
        }
        other => panic!("expected InvalidInput, got {other:?}"),
    }
    assert_eq!(log.state.seq, seq);
    assert!(log.state.runtime.closed_areas().is_empty());
    // The fail and the report are recorded, and the office's air is unsafe.
    let failed = log.run(
        Some("gus"),
        at(8, 0),
        Command::RecordGasTest {
            space: SpaceId::new("L2-office"),
            readings: [("o2", "20.9"), ("lel", "14"), ("h2s", "0"), ("co", "0")]
                .into_iter()
                .map(|(g, v)| (permo_core::GasId::new(g), v.parse().unwrap()))
                .collect(),
            instrument: "PID-7".into(),
            signature: None,
        },
    );
    let EventBody::GasTestRecorded { outcome, .. } = &failed else {
        panic!("{failed:?}");
    };
    assert_eq!(outcome, &OutcomeDto::Ok, "{failed:?}");
    let reported = log.run(
        Some("alice"),
        at(8, 5),
        Command::ReportGas {
            space: SpaceId::new("L2-office"),
            gases: vec![permo_core::GasId::new("h2s")],
            note: String::new(),
            signature: None,
        },
    );
    let EventBody::GasReported { outcome, .. } = &reported else {
        panic!("{reported:?}");
    };
    assert_eq!(outcome, &OutcomeDto::Ok, "{reported:?}");
    assert!(
        log.state
            .runtime
            .site
            .activity(&ActivityId::new("atmosphere:L2-office"))
            .is_some()
    );
    assert!(replay(&log.bodies, &log.resolver).is_ok());
}

// ---- engine 0.6.0: training records ----

const GOLDEN_ZERO_SIX: &str = include_str!("golden/zero_six_log.jsonl");
/// Recorded by engine 0.6.0 (`training_day`); must never change once 0.6.0
/// is released.
const ZERO_SIX_SHA: &str = "bfc942023ad615d6220453c5e0c91ed1195a51006fa0056cc626b0436522c84c";

/// Pack facility-maintenance 0.5.0 with its course requirements (roles
/// `issuer`, `fire-watch`, `gas-tester`, `isolation-authority`; holders of
/// hot work and confined-space entry), vendored so the golden 0.6.0 log
/// keeps resolving whatever later versions of the pack change.
const GOLDEN_PACK_V5: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/golden/facility-maintenance-v5"
);

/// A site on the running engine pinned to the vendored pack 0.5.0 (its
/// vocabulary is unchanged since pack 0.4.0).
fn vendored_v5_log() -> Log {
    let sources = read_pack_sources(Path::new(GOLDEN_PACK_V5)).unwrap();
    let pin = pin_of(&sources);
    assert_eq!(pin.version, "0.5.0");
    let resolver = MemoryResolver(BTreeMap::from([(pin.clone(), sources)]));
    let model = SiteModel::from_toml_str("site_model.toml", &model_text()).unwrap();
    let created = EventBody::SiteCreated {
        site: model.site.as_str().to_string(),
        engine_version: ENGINE_VERSION.into(),
        site_model_toml: model_text(),
        vocabulary_toml: GOLDEN_VOCAB_V4.to_string(),
        packs: vec![pin],
        admins: vec!["root".into()],
    };
    let state = SiteState::create(&created, &resolver).unwrap();
    Log {
        state,
        bodies: vec![created],
        resolver,
    }
}

fn date(s: &str) -> chrono::NaiveDate {
    s.parse().unwrap()
}

impl Log {
    /// `by` records `trainee` passing `course` on `passed_on`.
    fn record_training(
        &mut self,
        now: Timestamp,
        by: &str,
        trainee: &str,
        course: &str,
        passed_on: &str,
    ) -> EventBody {
        self.run(
            Some(by),
            now,
            Command::RecordTraining {
                actor: ActorId::new(trainee),
                course: permo_core::CourseId::new(course),
                passed_on: date(passed_on),
                expires_on: None,
                certificate_sha256: text_hash(&format!("{course} certificate of {trainee}")),
                signature: None,
            },
        )
    }

    fn withdraw_training(&mut self, now: Timestamp, by: &str, record: &str) -> EventBody {
        self.run(Some(by), now, withdraw_cmd(record))
    }
}

fn withdraw_cmd(record: &str) -> Command {
    Command::WithdrawTraining {
        record: permo_core::TrainingRecordId::new(record),
        reason_sha256: text_hash("Certificate found to be forged"),
        signature: None,
    }
}

/// The 0.6.0 day behind `golden/zero_six_log.jsonl`, under the vendored
/// pack 0.5.0 with course requirements: both training event kinds. Four
/// recordings are refused (the assessor recording herself, an issuer
/// recording, an unknown course, a pass in the future). cara records
/// ivan's issuer training (TR-1), gus's gas testing (TR-2), and the admin
/// alice's confined-space entry with an explicit expiry (TR-3). The admin
/// cannot define a system before its isolation training (TR-4), then
/// defines one as the isolation authority. gus's pass clears the plant
/// room and a confined-space entry `CSE` held by alice is requested,
/// approved and issued. cara withdraws ivan's training: he can still
/// suspend the entry but not resume it, and a second withdrawal is
/// refused. With his training renewed (TR-5), the resume is refused for
/// the holder once alice's training is withdrawn, and goes through once it
/// is recorded again (TR-6).
fn training_day() -> Log {
    let mut log = vendored_v5_log();
    for (actor, role) in [
        ("alice", "requester"),
        ("bob", "area-authority"),
        ("ivan", "issuer"),
        ("gus", "gas-tester"),
        ("cara", "competency-assessor"),
    ] {
        log.grant_untrained(at(7, 0), actor, role);
    }
    let refused = [
        (
            at(7, 1),
            "cara",
            "cara",
            "gas-testing",
            "2026-01-15",
            "SelfRecording",
        ),
        (
            at(7, 2),
            "ivan",
            "ivan",
            "permit-issuer",
            "2026-01-15",
            "Forbidden",
        ),
        (
            at(7, 3),
            "cara",
            "gus",
            "crane-driving",
            "2026-01-15",
            "UnknownCourse",
        ),
        (
            at(7, 4),
            "cara",
            "gus",
            "gas-testing",
            "2026-11-24",
            "BadTrainingDates",
        ),
    ];
    for (now, by, trainee, course, passed, error) in refused {
        let body = log.record_training(now, by, trainee, course, passed);
        assert_eq!(outcome_any(&body), err(error), "{course}");
    }
    assert!(log.state.runtime.competency.records().is_empty());
    log.record_training(at(7, 5), "cara", "ivan", "permit-issuer", "2026-01-15");
    log.record_training(at(7, 6), "cara", "gus", "gas-testing", "2025-06-01");
    let tr3 = log.run(
        Some("root"),
        at(7, 7),
        Command::RecordTraining {
            actor: ActorId::new("alice"),
            course: permo_core::CourseId::new("confined-space-entry"),
            passed_on: date("2026-02-01"),
            expires_on: Some(date("2027-02-01")),
            certificate_sha256: text_hash("CSE-0117"),
            signature: None,
        },
    );
    assert_eq!(outcome_any(&tr3), OutcomeDto::Ok);
    let define = Command::DefineSystem {
        system: lv_board(),
        signature: None,
    };
    let untrained = log.run(Some("root"), at(7, 8), define.clone());
    assert_eq!(outcome_any(&untrained), err("TrainingNotCurrent"));
    log.record_training(
        at(7, 9),
        "cara",
        "root",
        "isolation-authorisation",
        "2026-03-01",
    );
    let defined = log.run(Some("root"), at(7, 10), define);
    assert_eq!(outcome_any(&defined), OutcomeDto::Ok);

    log.gas_test(at(7, 15), "L2-plant-room", &CLEAN);
    log.create_with(
        at(7, 16),
        "CSE",
        "confined-space-entry",
        plant_room(),
        vec![],
    );
    log.transition(at(7, 17), "alice", "CSE", Transition::Request);
    log.transition(at(7, 18), "bob", "CSE", Transition::Approve);
    log.transition(at(8, 0), "ivan", "CSE", Transition::Issue);
    assert_eq!(log.state_of("CSE"), "active");

    let withdrawn = log.withdraw_training(at(8, 5), "cara", "TR-1");
    assert_eq!(outcome_any(&withdrawn), OutcomeDto::Ok);
    let suspended = log.run(
        Some("ivan"),
        at(8, 10),
        Command::Transition {
            permit: PermitId::new("CSE"),
            transition: Transition::Suspend {
                reason: "Issuer training withdrawn".into(),
            },
            signature: None,
        },
    );
    assert_eq!(outcome(&suspended), state("suspended"));
    let resume = log.transition(at(8, 15), "ivan", "CSE", Transition::Resume);
    assert_eq!(outcome(&resume), err("TrainingNotCurrent"));
    let again = log.withdraw_training(at(8, 16), "cara", "TR-1");
    assert_eq!(outcome_any(&again), err("AlreadyWithdrawn"));

    log.record_training(at(8, 20), "cara", "ivan", "permit-issuer", "2026-11-20");
    log.withdraw_training(at(8, 21), "cara", "TR-3");
    let resume = log.transition(at(8, 22), "ivan", "CSE", Transition::Resume);
    assert_eq!(outcome(&resume), err("HolderTrainingNotCurrent"));
    log.record_training(
        at(8, 25),
        "cara",
        "alice",
        "confined-space-entry",
        "2026-11-23",
    );
    let resume = log.transition(at(8, 30), "ivan", "CSE", Transition::Resume);
    assert_eq!(outcome(&resume), state("active"));
    log.run(None, at(8, 40), Command::Tick);
    log
}

const TRAINING_KINDS: [&str; 2] = ["training_recorded", "training_withdrawn"];

#[test]
fn training_events_replay_exactly() {
    let day = training_day();
    let kinds: BTreeSet<&str> = day.bodies.iter().map(EventBody::kind).collect();
    for kind in TRAINING_KINDS {
        assert!(kinds.contains(kind), "{kind} missing");
    }
    for body in &day.bodies {
        assert_eq!(decode(&encode(body).unwrap()).unwrap(), *body);
        if TRAINING_KINDS.contains(&body.kind()) {
            assert!(body.effects().is_some(), "{body:?}");
        }
    }
    let replayed = replay(&day.bodies, &day.resolver).unwrap();
    assert!(replayed.same_state(&day.state));
    // The golden 0.6.0 log.
    let text: String = day
        .bodies
        .iter()
        .map(|b| encode(b).unwrap() + "\n")
        .collect();
    assert_eq!(text, GOLDEN_ZERO_SIX);
    assert_eq!(
        hex::encode(sha2::Sha256::digest(GOLDEN_ZERO_SIX.as_bytes())),
        ZERO_SIX_SHA
    );
    // Read back, the golden log replays exactly.
    let golden = zero_six_day();
    assert!(golden.state.same_state(&day.state));
}

/// The 0.6.0 day of `golden/zero_six_log.jsonl`, replayed.
fn zero_six_day() -> Log {
    let sources = read_pack_sources(Path::new(GOLDEN_PACK_V5)).unwrap();
    let resolver = MemoryResolver(BTreeMap::from([(pin_of(&sources), sources)]));
    golden_day(GOLDEN_ZERO_SIX, ZERO_SIX_SHA, resolver)
}

/// The `training_recorded` event that recorded `id`.
fn training_event(id: &'static str) -> impl Fn(&EventBody) -> bool {
    move |b| matches!(b, EventBody::TrainingRecorded { record: Some(r), .. } if r == id)
}

#[test]
fn training_effects_rebuild_state() {
    let day = zero_six_day();
    // Applied as recorded, the log rebuilds exactly the re-executed state,
    // training records included, and so does every prefix.
    let rebuilt = recorded(&day.bodies, &day.resolver).unwrap();
    assert!(rebuilt.same_state(&day.state));
    assert_eq!(rebuilt.runtime.competency, day.state.runtime.competency);
    for n in 2..day.bodies.len() {
        let prefix = &day.bodies[..n];
        let a = recorded(prefix, &day.resolver).unwrap();
        let b = replay(prefix, &day.resolver).unwrap();
        assert!(a.same_state(&b), "prefix {n}");
    }
    // A recording: the whole record, its default expiry resolved, signed
    // by the assessor.
    let fx = day.bodies[index_of(&day, training_event("TR-1"))]
        .effects()
        .unwrap();
    assert_eq!(fx.signer_role.as_deref(), Some("competency-assessor"));
    assert_eq!(
        fx.training,
        vec![TrainingRecordRecord {
            id: "TR-1".into(),
            actor: "ivan".into(),
            course: "permit-issuer".into(),
            passed_on: date("2026-01-15"),
            expires_on: date("2028-01-14"),
            certificate_sha256: text_hash("permit-issuer certificate of ivan"),
            recorded_by: "cara".into(),
            recorded_at: at(7, 5),
            withdrawn: None,
        }]
    );
    // The admin records as the site admin (admin-only actions need no
    // training).
    let fx = day.bodies[index_of(&day, training_event("TR-3"))]
        .effects()
        .unwrap();
    assert_eq!(fx.signer_role.as_deref(), Some("site-admin"));
    assert_eq!(fx.training[0].expires_on, date("2027-02-01"));
    // A withdrawal carries the record whole, withdrawn.
    let withdrawal = index_of(&day, |b| b.kind() == "training_withdrawn");
    let fx = day.bodies[withdrawal].effects().unwrap();
    assert_eq!(fx.training[0].id, "TR-1");
    assert_eq!(
        fx.training[0].withdrawn,
        Some(WithdrawalRecord {
            by: "cara".into(),
            at: at(8, 5),
            reason_sha256: text_hash("Certificate found to be forged"),
        })
    );
    // A refused training command changes nothing: its effects carry only
    // the packs.
    for body in day.bodies.iter().filter(|b| {
        TRAINING_KINDS.contains(&b.kind()) && matches!(outcome_any(b), OutcomeDto::Error { .. })
    }) {
        let fx = body.effects().unwrap();
        assert_eq!(
            *fx,
            Effects {
                packs: fx.packs.clone(),
                ..Effects::default()
            },
            "{body:?}"
        );
    }
    // The permit records its holder's courses at creation.
    let cse = index_of(&day, created_permit("CSE"));
    let origin = day.bodies[cse].effects().unwrap().permits[0]
        .created
        .clone()
        .unwrap();
    assert_eq!(origin.holder_requires, ["confined-space-entry"]);
    let holder_requires = &rebuilt
        .runtime
        .permits
        .get(&PermitId::new("CSE"))
        .unwrap()
        .holder_requires;
    assert_eq!(holder_requires.len(), 1);
    // A creation recorded without the holder courses its pack sets is
    // refused.
    let mut bodies = day.bodies.clone();
    let fx = bodies[cse].effects_mut().unwrap();
    fx.permits[0]
        .created
        .as_mut()
        .unwrap()
        .holder_requires
        .clear();
    assert_tamper_rejected(&day, cse, bodies, "not the one the command created");
}

/// Ruling (a): when the admin does a pack role's job and that role
/// requires courses, the recorded signer role is the pack role (here the
/// isolation authority, with the admin's isolation training); under a pack
/// whose role requires none it stays `site-admin`, as before competency.
/// Recorded apply holds the admin to the same rule.
#[test]
fn admin_signs_as_the_pack_role_that_requires_courses() {
    let day = zero_six_day();
    let defined = index_of(&day, |b| {
        matches!(
            b,
            EventBody::SystemDefined {
                outcome: OutcomeDto::Ok,
                ..
            }
        )
    });
    let fx = day.bodies[defined].effects().unwrap();
    assert_eq!(fx.signer_role.as_deref(), Some("isolation-authority"));
    // Recorded as the site admin, the definition is refused.
    let mut bodies = day.bodies.clone();
    bodies[defined].effects_mut().unwrap().signer_role = Some("site-admin".into());
    assert_tamper_rejected_on_apply(&day, defined, bodies, "isolation authority role");
    // Recorded before the admin's isolation training, it is refused.
    let tr4 = index_of(&day, training_event("TR-4"));
    let mut bodies = day.bodies.clone();
    let training = bodies.remove(tr4);
    bodies.insert(defined, training);
    match recorded(&bodies, &day.resolver) {
        Err(ReplayError::Inconsistent { seq, reason }) => {
            assert_eq!(seq, defined as i64, "{reason}");
            assert!(reason.contains("without its training current"), "{reason}");
        }
        other => panic!("expected Inconsistent, got {:?}", other.err()),
    }
    // Under pack 0.4.0 (no courses), the admin's definition is signed
    // `site-admin`, exactly as before.
    let mut log = vendored_v4_log();
    let body = log.run(
        Some("root"),
        at(7, 0),
        Command::DefineSystem {
            system: lv_board(),
            signature: None,
        },
    );
    assert_eq!(outcome_any(&body), OutcomeDto::Ok);
    assert_eq!(
        body.effects().unwrap().signer_role.as_deref(),
        Some("site-admin")
    );
    let rebuilt = recorded(&log.bodies, &log.resolver).unwrap();
    assert!(rebuilt.same_state(&log.state));
}

/// `command` by `actor` executed on `state` at `now` (signed when it is a
/// signable action).
fn executed(state: &mut SiteState, actor: &str, command: Command, now: Timestamp) -> EventBody {
    let command = signed(state, command, now);
    let env = CommandEnvelope {
        actor: Some(ActorId::new(actor)),
        now,
        command,
    };
    state
        .execute(env, &MemoryResolver(BTreeMap::new()))
        .unwrap()
}

/// Owner decision 2026-12-06 (SR-CMP-004): the admin stands in only for
/// the gas tester, isolation authority and area authority. A log in which
/// the admin, with `permit-issuer` current but no issuer grant, issues the
/// confined-space permit (the issue taken from a copy of the site where it
/// was granted the role) is refused on recorded apply: the admin does not
/// hold the issuer role.
#[test]
fn sr_cmp_004_recorded_admin_issue_without_grant_rejected() {
    let day = zero_six_day();
    // ivan's issue of CSE at 08:00.
    let issue = index_of(&day, |b| {
        matches!(b, EventBody::PermitTransitioned { .. }) && b.now() == Some(at(8, 0))
    });
    let now = day.bodies[issue].now().unwrap();
    // cara records the admin's issuer training just before the issue.
    let mut site = replay(&day.bodies[..issue], &day.resolver).unwrap();
    let training = executed(
        &mut site,
        "cara",
        Command::RecordTraining {
            actor: ActorId::new("root"),
            course: permo_core::CourseId::new("permit-issuer"),
            passed_on: date("2026-01-15"),
            expires_on: None,
            certificate_sha256: text_hash("permit-issuer certificate of root"),
            signature: None,
        },
        now,
    );
    assert_eq!(outcome_any(&training), OutcomeDto::Ok);
    let issue_cmd = Command::Transition {
        permit: PermitId::new("CSE"),
        transition: Transition::Issue,
        signature: None,
    };
    // Live, the trained admin is refused the issue without the grant.
    let refused = executed(&mut site.clone(), "root", issue_cmd.clone(), now);
    assert_eq!(outcome_any(&refused), err("Forbidden"));
    // With the grant (in a copy), the admin issues.
    let mut granted = site.clone();
    let grant = executed(
        &mut granted,
        "root",
        Command::GrantRole {
            actor: ActorId::new("root"),
            role: RoleId::new("issuer"),
        },
        now,
    );
    assert_eq!(outcome_any(&grant), OutcomeDto::Ok);
    let forged = executed(&mut granted, "root", issue_cmd, now);
    assert_eq!(outcome(&forged), state("active"));
    assert_eq!(
        forged.effects().unwrap().signer_role.as_deref(),
        Some("issuer")
    );
    let mut bodies = day.bodies[..issue].to_vec();
    bodies.push(training);
    bodies.push(forged);
    assert_tamper_rejected_on_apply(&day, issue + 1, bodies, "does not hold role issuer");
}

/// A new site under the live pack changed so that `area-authority`
/// requires `permit-issuer` (the shipped pack's requires none).
fn strict_area_log() -> Log {
    let mut s = sources();
    let roles = s["roles.toml"].replace(
        "id = \"area-authority\"\nname = \"Area authority\"\n",
        "id = \"area-authority\"\nname = \"Area authority\"\nrequires = [\"permit-issuer\"]\n",
    );
    assert_ne!(roles, s["roles.toml"]);
    s.insert("roles.toml".into(), roles);
    let strict = pin_of(&s);
    let resolver = MemoryResolver(BTreeMap::from([(strict.clone(), s)]));
    let mut created = site_created();
    if let EventBody::SiteCreated { packs, .. } = &mut created {
        *packs = vec![strict];
    }
    let state = SiteState::create(&created, &resolver).unwrap();
    Log {
        state,
        bodies: vec![created],
        resolver,
    }
}

/// Owner decision 2026-12-06, narrowed after the final review
/// (SR-CMP-004): the admin's stand-in role counts only for the named jobs.
/// Under a pack where `area-authority` requires `permit-issuer`, the admin
/// with that course current but no area-authority grant is refused an
/// approval live, and a log in which it approves (the approval taken from
/// a copy of the site where it was granted the role) is refused on
/// recorded apply: the admin does not hold the area authority role.
#[test]
fn sr_cmp_004_recorded_admin_approve_via_stand_in_rejected() {
    let mut log = strict_area_log();
    log.grant(at(7, 0), "alice", "requester");
    let training = support::role_training(&log.state, "root", "area-authority", at(7, 0));
    assert!(!training.is_empty());
    log.run_all(at(7, 0), training);
    log.create(at(7, 5), "gm", "general-maintenance", plant_room());
    log.transition(at(7, 10), "alice", "gm", Transition::Request);
    let now = at(7, 20);
    let approve = Command::Transition {
        permit: PermitId::new("gm"),
        transition: Transition::Approve,
        signature: None,
    };
    // Live, the trained admin is refused the approval without the grant.
    let refused = executed(&mut log.state.clone(), "root", approve.clone(), now);
    assert_eq!(outcome_any(&refused), err("Forbidden"));
    // With the grant (in a copy), the admin approves.
    let mut granted = log.state.clone();
    let grant = executed(
        &mut granted,
        "root",
        Command::GrantRole {
            actor: ActorId::new("root"),
            role: RoleId::new("area-authority"),
        },
        now,
    );
    assert_eq!(outcome_any(&grant), OutcomeDto::Ok);
    let forged = executed(&mut granted, "root", approve, now);
    assert_eq!(outcome(&forged), state("approved"));
    assert_eq!(
        forged.effects().unwrap().signer_role.as_deref(),
        Some("area-authority")
    );
    let mut bodies = log.bodies.clone();
    bodies.push(forged);
    let i = bodies.len() - 1;
    assert_tamper_rejected_on_apply(&log, i, bodies, "does not hold role area-authority");
}

/// A tampered log refused on recorded apply (`Inconsistent` at event `i`,
/// the reason containing `why`). Its decisions may still replay (a
/// recorded signer role is not an input), so replay is not checked.
fn assert_tamper_rejected_on_apply(log: &Log, i: usize, bodies: Vec<EventBody>, why: &str) {
    let kind = bodies[i].kind();
    match recorded(&bodies, &log.resolver) {
        Err(ReplayError::Inconsistent { seq, reason }) => {
            assert_eq!(seq, i as i64 + 1, "{kind}: {reason}");
            assert!(reason.contains(why), "{kind}: {reason}");
        }
        other => panic!("{kind}: expected Inconsistent, got {:?}", other.err()),
    }
}

/// `bodies` with a genuine withdrawal of training record `record` by cara,
/// executed on the state just before event `i` at that event's time,
/// inserted before it.
fn with_withdrawal_before(day: &Log, i: usize, record: &str) -> Vec<EventBody> {
    let mut state = replay(&day.bodies[..i], &day.resolver).unwrap();
    let now = day.bodies[i].now().unwrap();
    let command = signed(&state, withdraw_cmd(record), now);
    let env = CommandEnvelope {
        actor: Some(ActorId::new("cara")),
        now,
        command,
    };
    let forged = state.execute(env, &day.resolver).unwrap();
    assert_eq!(outcome_any(&forged), OutcomeDto::Ok);
    let mut bodies = day.bodies.clone();
    bodies.insert(i, forged);
    bodies
}

/// Competency design §5.3 (SR-CMP-009): replay and recorded apply check
/// training from the recorded state at each event's time. A log in which
/// the gas tester's record is withdrawn before his pass is refused at the
/// pass (recorded apply: the signer's training was not current; replay:
/// the pass now diverges as `TrainingNotCurrent`); likewise a resume after
/// the holder's training was withdrawn (the holder gate).
#[test]
fn sr_cmp_009_recorded_action_by_untrained_signer_rejected() {
    let day = zero_six_day();
    let pass = index_of(&day, test_event("GT-1"));
    let bodies = with_withdrawal_before(&day, pass, "TR-2");
    assert_tamper_rejected(&day, pass + 1, bodies, "without its training current");
    // The holder gate: alice's renewed record withdrawn before the resume.
    let resumed = day.bodies.len() - 2;
    assert!(matches!(
        &day.bodies[resumed],
        EventBody::PermitTransitioned { outcome: OutcomeDto::State { state }, .. } if state == "active"
    ));
    let bodies = with_withdrawal_before(&day, resumed, "TR-6");
    assert_tamper_rejected(&day, resumed + 1, bodies, "lacks current training");
    // A risk-reducing action stands without training: ivan's suspend
    // after his record was withdrawn is in the genuine log, which applies.
    assert!(recorded(&day.bodies, &day.resolver).is_ok());
}

/// SR-CMP-009 for training that ran out by date (not withdrawn): a log in
/// which gus's gas-testing record (TR-2) is genuinely recorded as expiring
/// on 2026-11-22, the day before his pass, is refused at the pass. Recorded
/// apply finds his training not current at the pass's time; replay finds
/// the pass now refused.
#[test]
fn sr_cmp_009_recorded_action_after_expiry_rejected() {
    let day = zero_six_day();
    let tr2 = index_of(&day, training_event("TR-2"));
    let pass = index_of(&day, test_event("GT-1"));
    assert!(tr2 < pass);
    let mut state = replay(&day.bodies[..tr2], &day.resolver).unwrap();
    let now = day.bodies[tr2].now().unwrap();
    let command = Command::RecordTraining {
        actor: ActorId::new("gus"),
        course: permo_core::CourseId::new("gas-testing"),
        passed_on: date("2025-06-01"),
        expires_on: Some(date("2026-11-22")),
        certificate_sha256: text_hash("gas-testing certificate of gus"),
        signature: None,
    };
    let env = CommandEnvelope {
        actor: Some(ActorId::new("cara")),
        now,
        command: signed(&state, command, now),
    };
    let expiring = state.execute(env, &day.resolver).unwrap();
    assert_eq!(outcome_any(&expiring), OutcomeDto::Ok);
    let mut bodies = day.bodies.clone();
    bodies[tr2] = expiring;
    // Everything up to the pass still applies.
    assert!(recorded(&bodies[..pass], &day.resolver).is_ok());
    assert_tamper_rejected(&day, pass, bodies, "without its training current");
}

#[test]
fn tampered_training_effects_rejected() {
    let day = zero_six_day();
    let tr1 = index_of(&day, training_event("TR-1"));
    let withdrawal = index_of(&day, |b| b.kind() == "training_withdrawn");
    let granted = index_of(&day, |b| b.kind() == "role_granted");
    let record = day.bodies[tr1].effects().unwrap().training[0].clone();
    type Tamper = Box<dyn Fn(&mut Effects)>;
    let cases: Vec<(usize, Tamper, &str)> = vec![
        // An expiry later than the course allows.
        (
            tr1,
            Box::new(|fx| fx.training[0].expires_on = date("2030-01-01")),
            "not the one the command recorded",
        ),
        // Recorded by someone else.
        (
            tr1,
            Box::new(|fx| fx.training[0].recorded_by = "root".into()),
            "not the one the command recorded",
        ),
        // A record id that is not the next one.
        (
            tr1,
            Box::new(|fx| fx.training[0].id = "TR-7".into()),
            "not the one the command recorded",
        ),
        // Signed by a role that does not record training.
        (
            tr1,
            Box::new(|fx| fx.signer_role = Some("requester".into())),
            "role",
        ),
        // A withdrawal that leaves the record standing.
        (
            withdrawal,
            Box::new(|fx| fx.training[0].withdrawn = None),
            "not the one the command recorded",
        ),
        // A record slipped into an event that records none.
        (
            granted,
            Box::new(move |fx| fx.training.push(record.clone())),
            "without a training command",
        ),
    ];
    for (i, tamper, why) in cases {
        let mut bodies = day.bodies.clone();
        tamper(bodies[i].effects_mut().unwrap());
        assert_tamper_rejected_on_apply(&day, i, bodies, why);
    }
}

#[test]
fn checkpoint_carries_competency() {
    let day = zero_six_day();
    // Taken with ivan's record withdrawn, and at the end: both load back
    // into exactly the state they were taken from.
    let withdrawal = index_of(&day, |b| b.kind() == "training_withdrawn") + 1;
    for n in [withdrawal, day.bodies.len()] {
        let state = replay(&day.bodies[..n], &day.resolver).unwrap();
        let cp = state.checkpoint();
        assert_eq!(
            cp.competency
                .records
                .iter()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            (1..=state.runtime.competency.records().len())
                .map(|i| format!("TR-{i}"))
                .collect::<Vec<_>>()
        );
        assert!(cp.competency.records[0].withdrawn.is_some());
        let cse = cp.permits.iter().find(|p| p.id == "CSE").unwrap();
        assert_eq!(
            cse.created.as_ref().unwrap().holder_requires,
            ["confined-space-entry"]
        );
        let up = EventBody::EngineUpgraded {
            from: "0.5.0".into(),
            to: cp.engine.clone(),
            now: state.last_now.unwrap(),
            rechecks: vec![],
            checkpoint: cp.clone(),
        };
        assert!(encode(&up).unwrap().contains("\"competency\""));
        let loaded = load_checkpoint(&day, &state, cp).unwrap();
        assert!(loaded.same_state(&state), "checkpoint at {n}");
        assert_eq!(loaded.runtime.competency, state.runtime.competency);
    }
    let state = day.state.clone();
    let refused = |f: &dyn Fn(&mut Snapshot), why: &str| {
        let mut cp = state.checkpoint();
        f(&mut cp);
        match load_checkpoint(&day, &state, cp) {
            Err(ReplayError::Inconsistent { reason, .. }) => {
                assert!(reason.contains(why), "{why}: {reason}")
            }
            other => panic!("{why}: expected Inconsistent, got {:?}", other.err()),
        }
    };
    refused(&|cp| cp.competency.records.swap(0, 1), "out of sequence");
    refused(
        &|cp| cp.competency.records[0].recorded_by = "ivan".into(),
        "its own subject",
    );
    refused(
        &|cp| cp.competency.records[1].expires_on = date("2025-01-01"),
        "impossible dates",
    );
    refused(
        &|cp| {
            let cse = cp.permits.iter_mut().find(|p| p.id == "CSE").unwrap();
            cse.created.as_mut().unwrap().holder_requires.clear();
        },
        "holder_requires",
    );
}

/// Competency design §5.4 under pack 0.4.0 (no `mark_floor`): a floor-wide
/// atmosphere slipped into the level report's effects, a gas test of a
/// level, and a checkpoint carrying either, are refused.
#[test]
fn floor_records_need_a_mark_floor_pack() {
    let day = zero_five_day();
    let report = index_of(&day, |b| b.kind() == "gas_reported");
    let mut bodies = day.bodies.clone();
    let fx = bodies[report].effects_mut().unwrap();
    let mut floor = fx.atmospheres[0].clone();
    floor.space = "L2".into();
    fx.atmospheres.insert(0, floor);
    assert_tamper_rejected_on_apply(&day, report, bodies, "atmospheres contradict");
    let pass = index_of(&day, test_event("GT-1"));
    let mut bodies = day.bodies.clone();
    if let EventBody::GasTestRecorded { space, effects, .. } = &mut bodies[pass] {
        *space = "L2".into();
        let fx = effects.as_mut().unwrap();
        fx.gas_tests[0].space = "L2".into();
        fx.atmospheres[0].space = "L2".into();
    }
    assert_tamper_rejected(&day, pass, bodies, "unknown space");
    // A checkpoint with a floor marking, under a pack history that never
    // marked floors.
    let state = day.state.clone();
    let mut cp = state.checkpoint();
    let mut floor = cp.gas.atmospheres[0].clone();
    floor.space = "L2".into();
    cp.gas.atmospheres.insert(0, floor);
    match load_checkpoint(&day, &state, cp) {
        Err(ReplayError::Inconsistent { reason, .. }) => {
            assert!(reason.contains("no pack marking floors"), "{reason}")
        }
        other => panic!("expected Inconsistent, got {:?}", other.err()),
    }
}

/// SR-CMP-008 (ruling C13): under the shipped pack, which requires
/// courses, a site admin with no training at all grants and revokes roles,
/// the site admin role included; recorded apply and replay accept the log.
#[test]
fn sr_cmp_008_untrained_admin_grants_and_revokes_roles() {
    let mut log = Log::new();
    assert!(log.state.runtime.competency.records().is_empty());
    for role in ["gas-tester", "issuer", "site-admin"] {
        let granted = log.grant_untrained(at(7, 0), "gus", role);
        assert_eq!(outcome_any(&granted), OutcomeDto::Ok, "grant {role}");
    }
    for role in ["gas-tester", "site-admin"] {
        let revoked = log.run(
            Some("root"),
            at(7, 5),
            Command::RevokeRole {
                actor: ActorId::new("gus"),
                role: RoleId::new(role),
            },
        );
        assert_eq!(outcome_any(&revoked), OutcomeDto::Ok, "revoke {role}");
    }
    assert!(log.state.runtime.competency.records().is_empty());
    assert!(recorded(&log.bodies, &log.resolver).is_ok());
    let replayed = replay(&log.bodies, &log.resolver).unwrap();
    assert!(replayed.same_state(&log.state));
}
