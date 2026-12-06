//! The effects guard of `SiteState::execute_guarded` never refuses a
//! risk-reducing command (suspend, reject, cancel, complete, close, close
//! area, revoke role, ticks), and still refuses one that increases risk.
//! Needs the test seam `test-guard-fault` (run by `scripts/check.sh`), which
//! makes the guard object.
#![cfg(all(feature = "test-guard-fault", not(feature = "test-engine-variant")))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod support;

use std::collections::BTreeMap;
use std::path::Path;

use chrono::{TimeZone, Utc};
use permo_core::{
    ActivityId, ActorId, CertificateId, PermitId, RoleId, SpaceId, SystemId, TimeWindow, Timestamp,
};
use permo_events::state::force_guard_objection;
use permo_events::*;
use permo_mod_permits::Transition;
use permo_mod_zones::SiteModel;
use permo_pack::{PackSources, load_pack_from_sources, read_pack_sources};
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

fn pin() -> PackPin {
    let s = sources();
    let pack = load_pack_from_sources(&s).unwrap();
    PackPin {
        id: pack.manifest.id.clone(),
        version: pack.manifest.version.to_string(),
        content_hash: content_hash(&s),
    }
}

fn resolver() -> MemoryResolver {
    MemoryResolver(BTreeMap::from([(pin(), sources())]))
}

fn model() -> SiteModel {
    SiteModel::from_toml_str(
        "site_model.toml",
        &std::fs::read_to_string(BUILDING).unwrap(),
    )
    .unwrap()
}

fn at(h: u32, m: u32) -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 23, h, m, 0).unwrap()
}

fn win(h0: u32, h1: u32) -> TimeWindow {
    TimeWindow::new(at(h0, 0), Some(at(h1, 0))).unwrap()
}

fn plant_room() -> Shape {
    model()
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

struct Log {
    state: SiteState,
    bodies: Vec<EventBody>,
    resolver: MemoryResolver,
}

impl Log {
    fn run(&mut self, actor: Option<&str>, now: Timestamp, command: Command) -> EventBody {
        let (body, objection) = self.try_run(actor, now, command).unwrap();
        assert_eq!(objection, None, "no objection expected without the seam");
        body
    }

    fn try_run(
        &mut self,
        actor: Option<&str>,
        now: Timestamp,
        mut command: Command,
    ) -> Result<(EventBody, Option<String>), CommandRejected> {
        command = support::signed(&self.state, command, now);
        let env = CommandEnvelope {
            actor: actor.map(ActorId::new),
            now,
            command,
        };
        let result = self.state.execute_guarded(env, &self.resolver);
        if let Ok((body, _)) = &result {
            self.bodies.push(body.clone());
        }
        result
    }

    fn transition(&mut self, now: Timestamp, actor: &str, id: &str, t: Transition) {
        self.run(
            Some(actor),
            now,
            Command::Transition {
                permit: PermitId::new(id),
                transition: t,
                signature: None,
            },
        );
    }

    /// Runs each command with its actor.
    fn run_all(&mut self, now: Timestamp, commands: Vec<(ActorId, Command)>) {
        for (actor, command) in commands {
            self.run(Some(actor.as_str()), now, command);
        }
    }

    /// Creates a permit held by alice, trained as its type's holder needs;
    /// one whose type requires isolation names `supply` and joins
    /// `c-supply` (see `support`).
    fn create(&mut self, now: Timestamp, id: &str, ty: &str, volume: Shape) {
        let permit_type = format!("facility-maintenance/{ty}");
        let training = support::holder_training(&self.state, "alice", &permit_type, now);
        self.run_all(now, training);
        let systems = support::needs_for(&self.state, &permit_type);
        let isolated = !systems.is_empty();
        if isolated {
            let setup = support::supply_setup(&self.state, now);
            self.run_all(now, setup);
        }
        self.run(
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

/// A staffed site with permit `gas` active and permit `hot` requested.
fn base() -> Log {
    let resolver = resolver();
    let created = EventBody::SiteCreated {
        site: model().site.as_str().to_string(),
        engine_version: ENGINE_VERSION.into(),
        site_model_toml: std::fs::read_to_string(BUILDING).unwrap(),
        vocabulary_toml: std::fs::read_to_string(VOCAB).unwrap(),
        packs: vec![pin()],
        admins: vec!["root".into()],
    };
    let state = SiteState::create(&created, &resolver).unwrap();
    let mut log = Log {
        state,
        bodies: vec![created],
        resolver,
    };
    for (actor, role) in [
        ("alice", "requester"),
        ("bob", "area-authority"),
        ("ivan", "issuer"),
    ] {
        log.run(
            Some("root"),
            at(7, 0),
            Command::GrantRole {
                actor: ActorId::new(actor),
                role: RoleId::new(role),
            },
        );
        let training = support::role_training(&log.state, actor, role, at(7, 0));
        log.run_all(at(7, 0), training);
    }
    log.create(at(7, 5), "gas", "gas-line-work", plant_room());
    log.transition(at(7, 10), "alice", "gas", Transition::Request);
    log.transition(at(7, 20), "bob", "gas", Transition::Approve);
    log.transition(at(8, 0), "ivan", "gas", Transition::Issue);
    assert_eq!(log.state_of("gas"), "active");
    log.create(at(8, 5), "hot", "hot-work", near_plant_room());
    log.transition(at(8, 10), "alice", "hot", Transition::Request);
    assert_eq!(log.state_of("hot"), "requested");
    log
}

/// Runs `command` on a fresh base with the guard forced to object: it must
/// be recorded (advancing `seq`), report the objection, and replay.
fn recorded_despite_objection(actor: Option<&str>, now: Timestamp, command: Command) -> Log {
    recorded_after(|_| {}, actor, now, command)
}

/// [`recorded_despite_objection`] after `setup` on the base site.
fn recorded_after(
    setup: impl FnOnce(&mut Log),
    actor: Option<&str>,
    now: Timestamp,
    command: Command,
) -> Log {
    let mut log = base();
    setup(&mut log);
    let seq = log.state.seq;
    force_guard_objection(true);
    let result = log.try_run(actor, now, command);
    force_guard_objection(false);
    let (body, objection) = result.expect("a risk-reducing command is never refused");
    assert!(body.effects().is_some());
    let reason = objection.expect("the objection is reported");
    assert!(reason.contains("forced guard objection"), "{reason}");
    assert_eq!(log.state.seq, seq + 1);
    // The event is a normal event: the log still replays under this engine.
    let replayed = replay(&log.bodies, &log.resolver).unwrap();
    assert!(replayed.same_state(&log.state));
    log
}

#[test]
fn objection_is_reported_only_when_forced() {
    let mut log = base();
    let (_, objection) = log
        .try_run(
            Some("bob"),
            at(8, 20),
            Command::Transition {
                permit: PermitId::new("hot"),
                transition: Transition::Reject,
                signature: None,
            },
        )
        .unwrap();
    assert_eq!(objection, None);
}

#[test]
fn suspend_recorded_despite_guard() {
    let log = recorded_despite_objection(
        Some("bob"),
        at(9, 0),
        Command::Transition {
            permit: PermitId::new("gas"),
            transition: Transition::Suspend {
                reason: "gas smell".into(),
            },
            signature: None,
        },
    );
    assert_eq!(log.state_of("gas"), "suspended");
}

/// Spec §3/§5.2: reporting a lost isolation is risk-reducing. With the
/// guard objecting it is still recorded (the objection logged, not a
/// refusal), and the permit joined to the certificate is suspended.
#[test]
fn sr_iso_005_report_lost_is_risk_reducing() {
    let log = recorded_despite_objection(
        Some("alice"),
        at(9, 0),
        Command::ReportIsolationLost {
            certificate: CertificateId::new(support::CERT),
            reason: "valve found open".into(),
            signature: None,
        },
    );
    assert_eq!(log.state_of("gas"), "suspended_system");
    let lost = log.bodies.last().unwrap();
    assert_eq!(lost.kind(), "isolation_lost");
}

/// Every other isolation command increases risk (or holds it): refused
/// when the guard objects, changing nothing.
#[test]
fn isolation_commands_refused_when_guard_objects() {
    let cert = || CertificateId::new(support::CERT);
    let cases: Vec<(&str, Command)> = vec![
        (
            "root",
            Command::PlanIsolation {
                certificate: CertificateId::new("c2"),
                systems: vec![SystemId::new(support::SUPPLY)],
                signature: None,
            },
        ),
        (
            "root",
            Command::RemoveIsolation {
                certificate: CertificateId::new("c-none"),
                signature: None,
            },
        ),
        (
            "alice",
            Command::JoinIsolation {
                certificate: cert(),
                permit: PermitId::new("hot"),
                signature: None,
            },
        ),
        (
            "root",
            Command::RetireSystem {
                system: SystemId::new(support::SUPPLY),
                signature: None,
            },
        ),
    ];
    for (actor, command) in cases {
        let mut log = base();
        let seq = log.state.seq;
        force_guard_objection(true);
        let result = log.try_run(Some(actor), at(9, 0), command.clone());
        force_guard_objection(false);
        assert!(
            matches!(result, Err(CommandRejected::Unrecordable { .. })),
            "{command:?}: {result:?}"
        );
        assert_eq!(log.state.seq, seq, "{command:?}");
    }
}

#[test]
fn reject_recorded_despite_guard() {
    let log = recorded_despite_objection(
        Some("bob"),
        at(9, 0),
        Command::Transition {
            permit: PermitId::new("hot"),
            transition: Transition::Reject,
            signature: None,
        },
    );
    assert_eq!(log.state_of("hot"), "rejected");
}

#[test]
fn cancel_recorded_despite_guard() {
    // Only a draft or approved permit can be cancelled.
    let log = recorded_after(
        |log| log.create(at(8, 30), "draft", "general-maintenance", near_plant_room()),
        Some("alice"),
        at(9, 0),
        Command::Transition {
            permit: PermitId::new("draft"),
            transition: Transition::Cancel,
            signature: None,
        },
    );
    assert_eq!(log.state_of("draft"), "cancelled");
}

#[test]
fn complete_recorded_despite_guard() {
    let log = recorded_despite_objection(
        Some("alice"),
        at(9, 0),
        Command::Transition {
            permit: PermitId::new("gas"),
            transition: Transition::Complete,
            signature: None,
        },
    );
    assert_eq!(log.state_of("gas"), "awaiting_close");
}

#[test]
fn close_recorded_despite_guard() {
    let mut log = base();
    log.transition(at(9, 0), "alice", "gas", Transition::Complete);
    let seq = log.state.seq;
    force_guard_objection(true);
    let result = log.try_run(
        Some("bob"),
        at(9, 5),
        Command::Transition {
            permit: PermitId::new("gas"),
            transition: Transition::Close,
            signature: None,
        },
    );
    force_guard_objection(false);
    let (_, objection) = result.expect("close is never refused");
    assert!(objection.is_some());
    assert_eq!(log.state.seq, seq + 1);
    assert_eq!(log.state_of("gas"), "closed");
}

#[test]
fn close_area_recorded_despite_guard() {
    let log = recorded_despite_objection(
        Some("bob"),
        at(9, 0),
        Command::CloseArea {
            area: ActivityId::new("closure"),
            label: "Gas leak".into(),
            volume: plant_room(),
            window: win(9, 11),
        },
    );
    assert_eq!(log.state.runtime.closed_areas().len(), 1);
}

#[test]
fn revoke_role_recorded_despite_guard() {
    let log = recorded_despite_objection(
        Some("root"),
        at(9, 0),
        Command::RevokeRole {
            actor: ActorId::new("ivan"),
            role: RoleId::new("issuer"),
        },
    );
    assert!(!log.state.roles.has(&ActorId::new("ivan"), "issuer"));
}

#[test]
fn tick_expiry_recorded_despite_guard() {
    // The window of `gas` ends at 12:00: the tick expires it.
    let log = recorded_despite_objection(None, at(12, 30), Command::Tick);
    assert_eq!(log.state_of("gas"), "expired");
}

/// With the guard objecting, a command that increases risk is refused and
/// changes nothing.
#[test]
fn risk_increasing_commands_refused_when_guard_objects() {
    let transition = |permit: &str, t: Transition| Command::Transition {
        permit: PermitId::new(permit),
        transition: t,
        signature: None,
    };
    let cases: Vec<(&str, Timestamp, Command)> = vec![
        ("bob", at(8, 20), transition("hot", Transition::Approve)),
        (
            "root",
            at(8, 20),
            Command::GrantRole {
                actor: ActorId::new("zed"),
                role: RoleId::new("requester"),
            },
        ),
        (
            "root",
            at(8, 20),
            Command::ActivatePacks {
                packs: vec![pin()],
                signature: None,
            },
        ),
        (
            "alice",
            at(8, 20),
            Command::CreatePermit {
                permit: PermitId::new("another"),
                permit_type: "facility-maintenance/hot-work".into(),
                holder: ActorId::new("alice"),
                volume: near_plant_room(),
                window: win(9, 10),
                systems: Vec::new(),
            },
        ),
    ];
    for (actor, now, command) in cases {
        let mut log = base();
        let seq = log.state.seq;
        force_guard_objection(true);
        let result = log.try_run(Some(actor), now, command.clone());
        force_guard_objection(false);
        assert!(
            matches!(result, Err(CommandRejected::Unrecordable { .. })),
            "{command:?}: {result:?}"
        );
        assert_eq!(log.state.seq, seq, "{command:?}");
    }
    // Issue and Resume: need an approved and a suspended permit.
    let mut log = base();
    log.transition(at(8, 20), "bob", "hot", Transition::Approve);
    log.transition(
        at(9, 0),
        "bob",
        "gas",
        Transition::Suspend { reason: "x".into() },
    );
    for (actor, id, t) in [
        ("alice", "gas", Transition::Resume),
        ("ivan", "hot", Transition::Issue),
    ] {
        let seq = log.state.seq;
        force_guard_objection(true);
        let result = log.try_run(Some(actor), at(9, 30), transition(id, t));
        force_guard_objection(false);
        assert!(
            matches!(result, Err(CommandRejected::Unrecordable { .. })),
            "{id}: {result:?}"
        );
        assert_eq!(log.state.seq, seq);
    }
}

/// Grants `gus` the gas-tester role.
fn with_gas_tester(log: &mut Log) {
    log.run(
        Some("root"),
        at(8, 30),
        Command::GrantRole {
            actor: ActorId::new("gus"),
            role: RoleId::new("gas-tester"),
        },
    );
}

fn gas_test(values: &[(&str, &str)]) -> Command {
    Command::RecordGasTest {
        space: SpaceId::new("L2-plant-room"),
        readings: values
            .iter()
            .map(|(g, v)| (permo_core::GasId::new(*g), v.parse().unwrap()))
            .collect(),
        instrument: "PID-7".into(),
        signature: None,
    }
}

/// Gas tests design §5.4 (SR-GAS-004): reporting gas, and a failing or an
/// incomplete gas test, are risk-reducing: with the guard objecting they
/// are still recorded (the objection logged, not a refusal). A pass, which
/// clears a space and becomes evidence, is refused like any command that
/// increases risk.
#[test]
fn sr_gas_004_report_and_fail_are_risk_reducing() {
    let log = recorded_after(
        with_gas_tester,
        Some("alice"),
        at(9, 0),
        Command::ReportGas {
            space: SpaceId::new("L2"),
            gases: vec![permo_core::GasId::new("h2s")],
            note: "Smell of gas".into(),
            signature: None,
        },
    );
    assert_eq!(log.bodies.last().unwrap().kind(), "gas_reported");
    assert_eq!(log.state.runtime.gas.reports().len(), 1);
    let fail = [("o2", "20.9"), ("lel", "14"), ("h2s", "0"), ("co", "0")];
    let log = recorded_after(with_gas_tester, Some("gus"), at(9, 0), gas_test(&fail));
    assert_eq!(log.bodies.last().unwrap().kind(), "gas_test_recorded");
    assert!(
        log.state
            .runtime
            .site
            .activity(&ActivityId::new("atmosphere:L2-plant-room"))
            .is_some()
    );
    let incomplete = [("o2", "20.9")];
    let log = recorded_after(
        with_gas_tester,
        Some("gus"),
        at(9, 0),
        gas_test(&incomplete),
    );
    assert_eq!(log.state.runtime.gas.tests().len(), 1);
    // A pass is refused when the guard objects, changing nothing.
    let mut log = base();
    with_gas_tester(&mut log);
    let seq = log.state.seq;
    let pass = [("o2", "20.9"), ("lel", "0"), ("h2s", "0"), ("co", "0")];
    force_guard_objection(true);
    let result = log.try_run(Some("gus"), at(9, 0), gas_test(&pass));
    force_guard_objection(false);
    assert!(
        matches!(result, Err(CommandRejected::Unrecordable { .. })),
        "{result:?}"
    );
    assert_eq!(log.state.seq, seq);
    assert!(log.state.runtime.gas.tests().is_empty());
}

fn record_training(trainee: &str) -> Command {
    Command::RecordTraining {
        actor: ActorId::new(trainee),
        course: permo_core::CourseId::new("permit-issuer"),
        passed_on: chrono::NaiveDate::from_ymd_opt(2026, 1, 15).unwrap(),
        expires_on: None,
        certificate_sha256: text_hash("PI-0042"),
        signature: None,
    }
}

/// Grants `cara` the competency-assessor role and records ivan's issuer
/// training as TR-1.
fn with_training(log: &mut Log) {
    log.run(
        Some("root"),
        at(8, 30),
        Command::GrantRole {
            actor: ActorId::new("cara"),
            role: RoleId::new("competency-assessor"),
        },
    );
    log.run(Some("cara"), at(8, 31), record_training("ivan"));
}

/// Competency design §3, §5.3: withdrawing training takes authority away,
/// so it is risk-reducing: with the guard objecting it is still recorded.
/// Recording training grants the use of roles and is refused like any
/// command that increases risk, changing nothing.
#[test]
fn withdraw_is_risk_reducing() {
    let log = recorded_after(
        with_training,
        Some("cara"),
        at(9, 0),
        Command::WithdrawTraining {
            record: permo_core::TrainingRecordId::new("TR-1"),
            reason_sha256: text_hash("Certificate revoked"),
            signature: None,
        },
    );
    assert_eq!(log.bodies.last().unwrap().kind(), "training_withdrawn");
    assert!(
        log.state.runtime.competency.records()[0]
            .withdrawn
            .is_some()
    );
    let mut log = base();
    with_training(&mut log);
    let seq = log.state.seq;
    let before = log.state.runtime.competency.clone();
    force_guard_objection(true);
    let result = log.try_run(Some("cara"), at(9, 0), record_training("bob"));
    force_guard_objection(false);
    assert!(
        matches!(result, Err(CommandRejected::Unrecordable { .. })),
        "{result:?}"
    );
    assert_eq!(log.state.seq, seq);
    assert_eq!(log.state.runtime.competency, before);
}
