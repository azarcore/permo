//! Scenario files: a site, packs, actors and a list of steps run against an
//! executor, each with an expected outcome (spec §13).
//!
//! One interpretation path serves two executors: the in-memory
//! [`SiteRuntime`] ([`run_scenario`]) and a recorded [`SiteService`] whose
//! every command is appended to the event store ([`run_scenario_recorded`]).
//! Step parsing and expectation checking are shared; only execution differs.
//!
//! Errors in the scenario itself (unreadable file, broken pack, unknown
//! actor, missing field, time going backwards) are a [`ScenarioError`];
//! an engine or lifecycle outcome that differs from the expectation is a
//! failing [`StepResult`].

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use chrono::NaiveDate;
use permo_core::{
    ActivityId, ActorId, CertificateId, Clock, ControlKindId, CourseId, Decision, GasId,
    ManualClock, Need, PermitId, PointId, Reading, RoleId, SiteId, SpaceId, SystemId, SystemNeed,
    TimeWindow, Timestamp, TrainingRecordId, Verdict, WorkTypeId,
};
use permo_events::dto::{error_name, reason_code_short, state_name};
use permo_events::{
    Command, CommandEnvelope, DecisionDto, EventBody, OutcomeDto, ReplayError, SignatureInput,
    SystemDto, text_hash,
};
use permo_mod_isolations::{IsolationPoint, System};
use permo_mod_permits::{ActorContext, PermitError, PermitState, Transition};
use permo_mod_zones::load_site_model;
use permo_pack::{
    Pack, PackSet, Vocabulary, load_pack, load_pack_from_sources, load_vocabulary,
    read_pack_sources,
};
use permo_runtime::{RuntimeError, SiteRuntime};
use permo_service::{ServiceError, SiteService};
use permo_spatial::Shape;
use permo_store::{Store, StoreError};
use serde::Deserialize;

/// Display name of the admin of every recorded scenario site; grants the
/// `[[actor]]` roles.
pub const SCENARIO_ADMIN: &str = "scenario-admin";

#[derive(Debug, thiserror::Error)]
pub enum ScenarioError {
    #[error("{}: cannot read: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{}: {message}", path.display())]
    Parse { path: PathBuf, message: String },
    #[error("{0}")]
    Pack(String),
    #[error("{}: {message}", path.display())]
    Site { path: PathBuf, message: String },
    #[error("cannot build site runtime: {0}")]
    Runtime(RuntimeError),
    #[error("step {index}: {message}")]
    InvalidStep { index: usize, message: String },
    /// The recorded executor failed (store, service or rejected command).
    #[error("execution failed: {0}")]
    Execution(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepResult {
    pub index: usize,
    pub ok: bool,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScenarioReport {
    pub name: String,
    pub steps: Vec<StepResult>,
}

impl ScenarioReport {
    /// True when every step met its expectation.
    pub fn passed(&self) -> bool {
        self.steps.iter().all(|s| s.ok)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenarioFile {
    scenario: Header,
    #[serde(default)]
    actor: Vec<ActorDef>,
    #[serde(default)]
    step: Vec<Step>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    name: String,
    site: PathBuf,
    packs: Vec<PathBuf>,
    vocabulary: PathBuf,
    start: Timestamp,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ActorDef {
    id: String,
    #[serde(default)]
    roles: Vec<String>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    CreatePermit,
    Transition,
    ConfirmControl,
    Check,
    CloseArea,
    ReopenArea,
    ExpectState,
    DefineSystem,
    RetireSystem,
    PlanIsolation,
    LockPoint,
    VerifyIsolation,
    JoinIsolation,
    LeaveIsolation,
    RemoveIsolation,
    ReportIsolationLost,
    /// Emergency override of a permit (spec §15.9): `reason`, `category`,
    /// `minutes`.
    Override,
    /// A gas test of a leaf space: `space`, `readings` (gas id to decimal
    /// string), `instrument`.
    RecordGasTest,
    /// A report of gas in any space: `space`, `gases`, `note`.
    ReportGas,
    /// Training of `trainee` signed by `actor`: `course`, `passed_on`,
    /// optional `expires_on`, `certificate` (hashed by the runner).
    RecordTraining,
    /// Withdrawal of training `record` signed by `actor`: `reason`
    /// (hashed by the runner).
    WithdrawTraining,
}

/// One isolation point of a `define_system` step.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PointStep {
    id: String,
    space: String,
    /// Defaults to the id.
    name: Option<String>,
    #[serde(default = "default_method")]
    method: String,
}

fn default_method() -> String {
    "Lock and tag".into()
}

/// One system a `create_permit` step's work needs isolated or live.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NeedStep {
    system: String,
    need: Need,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    at: Option<Timestamp>,
    action: Action,
    permit: Option<String>,
    permit_type: Option<String>,
    holder: Option<String>,
    space: Option<String>,
    shape: Option<Shape>,
    from: Option<Timestamp>,
    to: Option<Timestamp>,
    transition: Option<String>,
    actor: Option<String>,
    control: Option<String>,
    work_type: Option<String>,
    area: Option<String>,
    state: Option<String>,
    /// Reason recorded by a `suspend` transition.
    reason: Option<String>,
    /// Offered holder for a `handover` transition (accepted by `accept_handover`).
    handover_to: Option<String>,
    /// System of `define_system`, `retire_system` and `lock_point`.
    system: Option<String>,
    /// Systems of `plan_isolation`.
    systems: Option<Vec<String>>,
    /// Point of `lock_point`.
    point: Option<String>,
    /// Certificate of the isolation actions; the certificate text of a
    /// `record_training` (its SHA-256 is recorded).
    certificate: Option<String>,
    /// Spaces a `define_system` system serves.
    serves: Option<Vec<String>>,
    /// Points of a `define_system` system.
    points: Option<Vec<PointStep>>,
    /// Systems a `create_permit` permit needs isolated or live.
    needs: Option<Vec<NeedStep>>,
    /// Category of an `override`.
    category: Option<String>,
    /// Duration of an `override`, in minutes.
    minutes: Option<u32>,
    /// Readings of a `record_gas_test`: gas id to decimal string.
    readings: Option<BTreeMap<String, String>>,
    /// Instrument of a `record_gas_test`.
    instrument: Option<String>,
    /// Gases of a `report_gas`.
    gases: Option<Vec<String>>,
    /// Note of a `report_gas`.
    note: Option<String>,
    /// Person whose training a `record_training` records.
    trainee: Option<String>,
    /// Course of a `record_training`.
    course: Option<String>,
    /// Pass date of a `record_training`.
    passed_on: Option<NaiveDate>,
    /// Last valid day of a `record_training` (defaults from the course).
    expires_on: Option<NaiveDate>,
    /// Training record of a `withdraw_training`.
    record: Option<String>,
    expect: Option<String>,
    expect_reason: Option<String>,
}

const STATE_NAMES: [&str; 13] = [
    "draft",
    "requested",
    "approved",
    "approved_blocked",
    "active",
    "active_overridden",
    "suspended",
    "suspended_system",
    "awaiting_close",
    "expired",
    "closed",
    "rejected",
    "cancelled",
];

fn verdict_name(v: &Verdict) -> &'static str {
    match v {
        Verdict::Green => "green",
        Verdict::Conditional(_) => "conditional",
        Verdict::Red => "red",
    }
}

/// Short reason codes of a decision.
fn decision_codes(d: &Decision) -> Vec<String> {
    d.reasons
        .iter()
        .map(|r| reason_code_short(&r.code))
        .collect()
}

/// Short reason codes of a recorded decision (already short).
fn dto_codes(d: &DecisionDto) -> Vec<String> {
    d.reasons.iter().map(|r| r.code.clone()).collect()
}

fn reasons_text(codes: &[String]) -> String {
    format!("[{}]", codes.join(", "))
}

/// Checks `expect_reason` against a decision's reason codes (if given).
fn reason_check(expect: Option<&str>, codes: Option<&[String]>) -> Result<String, String> {
    let Some(want) = expect else {
        return Ok(String::new());
    };
    match codes {
        Some(c) if c.iter().any(|r| r == want) => Ok(format!(" reasons {}", reasons_text(c))),
        Some(c) => Err(format!(
            "expected reason {want}, got reasons {}",
            reasons_text(c)
        )),
        None => Err(format!("expected reason {want}, but no decision")),
    }
}

fn read_text(path: &Path) -> Result<String, ScenarioError> {
    std::fs::read_to_string(path).map_err(|source| ScenarioError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// A validated, executor-independent operation derived from a step.
enum Op {
    Tick,
    Check {
        work_type: WorkTypeId,
        volume: Shape,
        window: TimeWindow,
    },
    CreatePermit {
        permit: PermitId,
        permit_type: String,
        holder: ActorId,
        volume: Shape,
        window: TimeWindow,
        systems: Vec<SystemNeed>,
    },
    /// An isolation command by `actor` (signed by the recorded executor).
    Isolation {
        actor: ActorContext,
        command: IsolationOp,
    },
    Transition {
        actor: ActorContext,
        permit: PermitId,
        transition: Transition,
    },
    ConfirmControl {
        actor: ActorContext,
        permit: PermitId,
        control: ControlKindId,
    },
    Override {
        actor: ActorContext,
        permit: PermitId,
        reason: String,
        category: String,
        minutes: u32,
    },
    CloseArea {
        area: ActivityId,
        volume: Shape,
        window: TimeWindow,
    },
    ReopenArea {
        area: ActivityId,
    },
    RecordGasTest {
        actor: ActorContext,
        space: SpaceId,
        readings: BTreeMap<GasId, Reading>,
        instrument: String,
    },
    ReportGas {
        actor: ActorContext,
        space: SpaceId,
        gases: Vec<GasId>,
        note: String,
    },
    RecordTraining {
        actor: ActorContext,
        trainee: ActorId,
        course: CourseId,
        passed_on: NaiveDate,
        expires_on: Option<NaiveDate>,
        certificate_sha256: String,
    },
    WithdrawTraining {
        actor: ActorContext,
        record: TrainingRecordId,
        reason_sha256: String,
    },
}

impl Op {
    /// The acting context of the operation, if it has one.
    fn actor_mut(&mut self) -> Option<&mut ActorContext> {
        match self {
            Op::Isolation { actor, .. }
            | Op::Transition { actor, .. }
            | Op::ConfirmControl { actor, .. }
            | Op::Override { actor, .. }
            | Op::RecordGasTest { actor, .. }
            | Op::ReportGas { actor, .. }
            | Op::RecordTraining { actor, .. }
            | Op::WithdrawTraining { actor, .. } => Some(actor),
            Op::Tick
            | Op::Check { .. }
            | Op::CreatePermit { .. }
            | Op::CloseArea { .. }
            | Op::ReopenArea { .. } => None,
        }
    }
}

/// The isolation commands a scenario can run.
enum IsolationOp {
    DefineSystem(System),
    RetireSystem(SystemId),
    Plan(CertificateId, Vec<SystemId>),
    Lock(CertificateId, SystemId, PointId),
    Verify(CertificateId),
    Join(CertificateId, PermitId),
    Leave(CertificateId, PermitId),
    Remove(CertificateId),
    ReportLost(CertificateId, String),
}

impl IsolationOp {
    /// The command recording it (unsigned; the executor signs it).
    fn command(self) -> Command {
        match self {
            IsolationOp::DefineSystem(system) => Command::DefineSystem {
                system: SystemDto::from(&system),
                signature: None,
            },
            IsolationOp::RetireSystem(system) => Command::RetireSystem {
                system,
                signature: None,
            },
            IsolationOp::Plan(certificate, systems) => Command::PlanIsolation {
                certificate,
                systems,
                signature: None,
            },
            IsolationOp::Lock(certificate, system, point) => Command::LockPoint {
                certificate,
                system,
                point,
                signature: None,
            },
            IsolationOp::Verify(certificate) => Command::VerifyIsolation {
                certificate,
                signature: None,
            },
            IsolationOp::Join(certificate, permit) => Command::JoinIsolation {
                certificate,
                permit,
                signature: None,
            },
            IsolationOp::Leave(certificate, permit) => Command::LeaveIsolation {
                certificate,
                permit,
                signature: None,
            },
            IsolationOp::Remove(certificate) => Command::RemoveIsolation {
                certificate,
                signature: None,
            },
            IsolationOp::ReportLost(certificate, reason) => Command::ReportIsolationLost {
                certificate,
                reason,
                signature: None,
            },
        }
    }

    /// Runs it on the in-memory runtime.
    fn run(self, rt: &mut SiteRuntime, actor: &ActorContext, now: Timestamp) -> Observed {
        let unit = |_| None;
        match self {
            IsolationOp::DefineSystem(system) => done(rt.define_system(actor, system), unit),
            IsolationOp::RetireSystem(system) => done(rt.retire_system(actor, &system), unit),
            IsolationOp::Plan(c, systems) => done(rt.plan_isolation(actor, c, systems), unit),
            IsolationOp::Lock(c, system, point) => {
                done(rt.lock_point(actor, &c, &system, &point, now), |_| None)
            }
            IsolationOp::Verify(c) => done(rt.verify_isolation(actor, &c, now), unit),
            IsolationOp::Join(c, permit) => done(rt.join_isolation(actor, &c, &permit), unit),
            IsolationOp::Leave(c, permit) => done(rt.leave_isolation(actor, &c, &permit), unit),
            IsolationOp::Remove(c) => done(rt.remove_isolation(actor, &c, now), |_| None),
            IsolationOp::ReportLost(c, reason) => {
                done(rt.report_isolation_lost(actor, &c, reason, now), |_| None)
            }
        }
    }
}

/// A failed mutating operation: `name` is the `error:<Variant>` name.
struct Failure {
    name: String,
    /// Human-readable error (in-memory executor only).
    message: Option<String>,
    /// Reason codes of the decision that blocked a gated transition.
    blocked: Option<Vec<String>>,
}

impl Failure {
    fn from_runtime(e: &RuntimeError) -> Failure {
        let blocked = match e {
            RuntimeError::Permit(PermitError::Blocked(d)) => Some(decision_codes(d)),
            _ => None,
        };
        Failure {
            name: error_name(e).to_string(),
            message: Some(e.to_string()),
            blocked,
        }
    }

    fn named(name: &str, blocked: Option<Vec<String>>) -> Failure {
        Failure {
            name: name.to_string(),
            message: None,
            blocked,
        }
    }

    /// `Name` or `Name (message)`.
    fn text(&self) -> String {
        match &self.message {
            Some(m) => format!("{} ({m})", self.name),
            None => self.name.clone(),
        }
    }
}

/// What an executor observed for one operation.
enum Observed {
    Check {
        verdict: String,
        codes: Vec<String>,
    },
    /// `Ok(None)`: succeeded; `Ok(Some(state))`: transition result state.
    Done(Result<Option<String>, Failure>),
}

fn done<T>(r: Result<T, RuntimeError>, state: impl FnOnce(T) -> Option<String>) -> Observed {
    Observed::Done(r.map(state).map_err(|e| Failure::from_runtime(&e)))
}

/// Executes operations; the only part that differs between the in-memory
/// and the recorded run.
trait Executor {
    /// The current site runtime (space lookup, `expect_state`).
    fn runtime(&self) -> &SiteRuntime;

    async fn execute(&mut self, now: Timestamp, op: Op) -> Result<Observed, ScenarioError>;
}

/// In-memory executor: calls the runtime directly.
struct Memory {
    rt: SiteRuntime,
}

impl Executor for Memory {
    fn runtime(&self) -> &SiteRuntime {
        &self.rt
    }

    async fn execute(&mut self, now: Timestamp, mut op: Op) -> Result<Observed, ScenarioError> {
        let rt = &mut self.rt;
        // The actor's granted roles are made usable or only held by its
        // training at `now`, as the recorded executor's site state does.
        if let Some(actor) = op.actor_mut() {
            *actor = rt.actor_context(&actor.id, actor.held.clone(), now);
        }
        Ok(match op {
            Op::Tick => done(rt.tick(now), |_| None),
            Op::Check {
                work_type,
                volume,
                window,
            } => {
                let d = rt.check(&work_type, volume, window, now);
                Observed::Check {
                    verdict: verdict_name(&d.verdict).to_string(),
                    codes: decision_codes(&d),
                }
            }
            Op::CreatePermit {
                permit,
                permit_type,
                holder,
                volume,
                window,
                systems,
            } => done(
                rt.permit_create(permit, &permit_type, holder, volume, window, systems),
                |()| None,
            ),
            Op::Isolation { actor, command } => command.run(rt, &actor, now),
            Op::Override {
                actor,
                permit,
                reason,
                category,
                minutes,
            } => done(
                rt.override_permit(&actor, &permit, reason, category, minutes, now),
                |s: PermitState| Some(state_name(&s).to_string()),
            ),
            Op::Transition {
                actor,
                permit,
                transition,
            } => done(
                rt.permit_transition(&actor, &permit, transition, now),
                |s: PermitState| Some(state_name(&s).to_string()),
            ),
            Op::ConfirmControl {
                actor,
                permit,
                control,
            } => done(rt.confirm_control(&actor, &permit, &control, now), |()| {
                None
            }),
            Op::CloseArea {
                area,
                volume,
                window,
            } => {
                let label = area.as_str().to_string();
                done(rt.close_area(area, label, volume, window, now), |_| None)
            }
            Op::ReopenArea { area } => done(rt.reopen_area(&area, now), |_| None),
            Op::RecordGasTest {
                actor,
                space,
                readings,
                instrument,
            } => done(
                rt.record_gas_test(&actor, &space, readings, instrument, now),
                |_| None,
            ),
            Op::ReportGas {
                actor,
                space,
                gases,
                note,
            } => done(rt.report_gas(&actor, &space, gases, note, now), |_| None),
            Op::RecordTraining {
                actor,
                trainee,
                course,
                passed_on,
                expires_on,
                certificate_sha256,
            } => done(
                rt.record_training(
                    &actor,
                    &trainee,
                    &course,
                    passed_on,
                    expires_on,
                    certificate_sha256,
                    now,
                ),
                |_| None,
            ),
            Op::WithdrawTraining {
                actor,
                record,
                reason_sha256,
            } => done(
                rt.withdraw_training(&actor, &record, reason_sha256, now),
                |()| None,
            ),
        })
    }
}

/// Recorded executor: every operation is a command executed (and appended
/// to the event log) by a [`SiteService`]. The clock follows command time.
/// Scenario actor names are mapped to registered actor ids, so events carry
/// only opaque ids.
struct Recorded {
    svc: SiteService,
    clock: Arc<ManualClock>,
    /// Registered id of each scenario actor name.
    ids: BTreeMap<String, ActorId>,
    /// Registered id of [`SCENARIO_ADMIN`].
    admin: ActorId,
}

fn execution(e: impl std::fmt::Display) -> ScenarioError {
    ScenarioError::Execution(e.to_string())
}

/// Maps a recorded outcome to the shared result shape.
fn recorded_outcome(outcome: &OutcomeDto, decision: Option<&DecisionDto>) -> Observed {
    Observed::Done(match outcome {
        OutcomeDto::Ok => Ok(None),
        OutcomeDto::State { state } => Ok(Some(state.clone())),
        OutcomeDto::Error { error } => {
            let blocked = decision.filter(|_| error == "Blocked").map(dto_codes);
            Err(Failure::named(error, blocked))
        }
    })
}

impl Recorded {
    /// The registered id of scenario actor `name`.
    fn id(&self, name: &ActorId) -> Result<ActorId, ScenarioError> {
        self.ids.get(name.as_str()).cloned().ok_or_else(|| {
            ScenarioError::Execution(format!("actor {:?} is not registered", name.as_str()))
        })
    }

    /// Signs a signable command with the active packs' statement for its
    /// action, re-authenticated at command time.
    ///
    /// Test-only path: scenarios have no passwords or signing tickets, so the
    /// runner signs on every actor's behalf. In the server, signatures come
    /// only from a consumed signing ticket. A pack without a statement for
    /// the action leaves the command unsigned (recorded `SignatureRequired`).
    fn signed(&self, mut command: Command, now: Timestamp) -> Command {
        let sig = command
            .signable_action()
            .and_then(|a| self.svc.state().runtime.site.packs().statement(a))
            .map(|(_, s)| SignatureInput::of(s, now));
        if let Some(slot) = command.signature_mut() {
            *slot = sig;
        }
        command
    }

    async fn command(
        &mut self,
        actor: Option<ActorId>,
        now: Timestamp,
        command: Command,
    ) -> Result<EventBody, ScenarioError> {
        self.clock.set(now);
        let command = self.signed(command, now);
        self.svc
            .execute(CommandEnvelope {
                actor,
                now,
                command,
            })
            .await
            .map(|executed| executed.body)
            .map_err(execution)
    }
}

impl Executor for Recorded {
    fn runtime(&self) -> &SiteRuntime {
        &self.svc.state().runtime
    }

    async fn execute(&mut self, now: Timestamp, op: Op) -> Result<Observed, ScenarioError> {
        let admin = Some(self.admin.clone());
        let (actor, command) = match op {
            Op::Tick => (None, Command::Tick),
            Op::Check {
                work_type,
                volume,
                window,
            } => (
                admin,
                Command::Check {
                    work_type,
                    volume,
                    window,
                },
            ),
            Op::CreatePermit {
                permit,
                permit_type,
                holder,
                volume,
                window,
                systems,
            } => (
                admin,
                Command::CreatePermit {
                    permit,
                    permit_type,
                    holder: self.id(&holder)?,
                    volume,
                    window,
                    systems,
                },
            ),
            Op::Isolation { actor, command } => (Some(self.id(&actor.id)?), command.command()),
            Op::Override {
                actor,
                permit,
                reason,
                category,
                minutes,
            } => (
                Some(self.id(&actor.id)?),
                Command::Override {
                    permit,
                    reason,
                    category,
                    duration_minutes: minutes,
                    signature: None,
                },
            ),
            Op::Transition {
                actor,
                permit,
                transition,
            } => {
                let transition = match transition {
                    Transition::Handover { to } => Transition::Handover { to: self.id(&to)? },
                    t => t,
                };
                (
                    Some(self.id(&actor.id)?),
                    Command::Transition {
                        permit,
                        transition,
                        signature: None,
                    },
                )
            }
            Op::ConfirmControl {
                actor,
                permit,
                control,
            } => (
                Some(self.id(&actor.id)?),
                Command::ConfirmControl {
                    permit,
                    control,
                    signature: None,
                },
            ),
            Op::CloseArea {
                area,
                volume,
                window,
            } => (
                admin,
                Command::CloseArea {
                    label: area.as_str().to_string(),
                    area,
                    volume,
                    window,
                },
            ),
            Op::ReopenArea { area } => (admin, Command::ReopenArea { area }),
            Op::RecordGasTest {
                actor,
                space,
                readings,
                instrument,
            } => (
                Some(self.id(&actor.id)?),
                Command::RecordGasTest {
                    space,
                    readings,
                    instrument,
                    signature: None,
                },
            ),
            Op::ReportGas {
                actor,
                space,
                gases,
                note,
            } => (
                Some(self.id(&actor.id)?),
                Command::ReportGas {
                    space,
                    gases,
                    note,
                    signature: None,
                },
            ),
            Op::RecordTraining {
                actor,
                trainee,
                course,
                passed_on,
                expires_on,
                certificate_sha256,
            } => (
                Some(self.id(&actor.id)?),
                Command::RecordTraining {
                    actor: self.id(&trainee)?,
                    course,
                    passed_on,
                    expires_on,
                    certificate_sha256,
                    signature: None,
                },
            ),
            Op::WithdrawTraining {
                actor,
                record,
                reason_sha256,
            } => (
                Some(self.id(&actor.id)?),
                Command::WithdrawTraining {
                    record,
                    reason_sha256,
                    signature: None,
                },
            ),
        };
        let body = self.command(actor, now, command).await?;
        Ok(match &body {
            EventBody::CheckRecorded { decision, .. } => Observed::Check {
                verdict: decision.verdict.clone(),
                codes: dto_codes(decision),
            },
            EventBody::PermitTransitioned {
                outcome, decision, ..
            } => recorded_outcome(outcome, decision.as_ref()),
            EventBody::Ticked { outcome, .. }
            | EventBody::PermitCreated { outcome, .. }
            | EventBody::ControlConfirmed { outcome, .. }
            | EventBody::AreaClosed { outcome, .. }
            | EventBody::AreaReopened { outcome, .. }
            | EventBody::SystemDefined { outcome, .. }
            | EventBody::SystemRetired { outcome, .. }
            | EventBody::IsolationPlanned { outcome, .. }
            | EventBody::PointLocked { outcome, .. }
            | EventBody::IsolationVerified { outcome, .. }
            | EventBody::IsolationJoined { outcome, .. }
            | EventBody::IsolationLeft { outcome, .. }
            | EventBody::IsolationRemoved { outcome, .. }
            | EventBody::IsolationLost { outcome, .. }
            | EventBody::GasTestRecorded { outcome, .. }
            | EventBody::GasReported { outcome, .. }
            | EventBody::TrainingRecorded { outcome, .. }
            | EventBody::TrainingWithdrawn { outcome, .. }
            | EventBody::PermitOverridden { outcome, .. } => recorded_outcome(outcome, None),
            other => {
                return Err(ScenarioError::Execution(format!(
                    "unexpected event {}",
                    other.kind()
                )));
            }
        })
    }
}

/// Shared step interpretation: validation, execution through `E`, and
/// expectation checking.
struct Runner<'a, E> {
    exec: E,
    actors: &'a BTreeMap<String, ActorContext>,
    now: Timestamp,
}

impl<E: Executor> Runner<'_, E> {
    fn actor(&self, index: usize, step: &Step) -> Result<ActorContext, ScenarioError> {
        let id = need(index, "actor", step.actor.as_ref())?;
        self.actors
            .get(id)
            .cloned()
            .ok_or_else(|| invalid(index, format!("unknown actor {id:?}")))
    }

    fn volume(&self, index: usize, step: &Step) -> Result<Shape, ScenarioError> {
        match (&step.space, &step.shape) {
            (Some(space), None) => self
                .exec
                .runtime()
                .model
                .space_shape(&SpaceId::new(space.as_str()))
                .cloned()
                .ok_or_else(|| invalid(index, format!("unknown space {space:?}"))),
            (None, Some(shape)) => Ok(shape.clone()),
            _ => Err(invalid(
                index,
                "exactly one of `space` or `shape` is required",
            )),
        }
    }

    fn window(
        &self,
        index: usize,
        step: &Step,
        need_end: bool,
    ) -> Result<TimeWindow, ScenarioError> {
        let from = *need(index, "from", step.from.as_ref())?;
        let to = if need_end {
            Some(*need(index, "to", step.to.as_ref())?)
        } else {
            step.to
        };
        TimeWindow::new(from, to).map_err(|e| invalid(index, e.to_string()))
    }

    fn transition(&self, index: usize, step: &Step) -> Result<Transition, ScenarioError> {
        let name = need(index, "transition", step.transition.as_ref())?;
        Ok(match name.as_str() {
            "request" => Transition::Request,
            "approve" => Transition::Approve,
            "reject" => Transition::Reject,
            "issue" => Transition::Issue,
            "suspend" => Transition::Suspend {
                reason: step.reason.clone().unwrap_or_else(|| "suspended".into()),
            },
            "resume" => Transition::Resume,
            "complete" => Transition::Complete,
            "close" => Transition::Close,
            "cancel" => Transition::Cancel,
            "handover" => Transition::Handover {
                to: ActorId::new(need(index, "handover_to", step.handover_to.as_ref())?.as_str()),
            },
            "accept_handover" => Transition::AcceptHandover,
            "withdraw_handover" => Transition::WithdrawHandover,
            other => return Err(invalid(index, format!("unknown transition {other:?}"))),
        })
    }

    /// Validates a step (other than `expect_state`) into an operation,
    /// including its `expect` value, before anything is executed.
    fn op(&self, index: usize, step: &Step) -> Result<Op, ScenarioError> {
        let expect = step.expect.as_deref();
        Ok(match step.action {
            Action::ExpectState => return Err(invalid(index, "expect_state is not an operation")),
            Action::Check => {
                let want = expect.unwrap_or("green");
                if !["green", "conditional", "red"].contains(&want) {
                    return Err(invalid(
                        index,
                        format!("check expects green|conditional|red, not {want:?}"),
                    ));
                }
                Op::Check {
                    work_type: WorkTypeId::new(
                        need(index, "work_type", step.work_type.as_ref())?.as_str(),
                    ),
                    volume: self.volume(index, step)?,
                    window: self.window(index, step, false)?,
                }
            }
            action => {
                let want = expect.unwrap_or("ok");
                if !want.starts_with("error:") && want != "ok" {
                    check_state_name(index, want)?;
                }
                match action {
                    Action::CreatePermit => {
                        let permit = need(index, "permit", step.permit.as_ref())?;
                        let permit_type = need(index, "permit_type", step.permit_type.as_ref())?;
                        let holder = need(index, "holder", step.holder.as_ref())?;
                        let systems = step
                            .needs
                            .iter()
                            .flatten()
                            .map(|n| SystemNeed {
                                system: SystemId::new(n.system.as_str()),
                                need: n.need,
                            })
                            .collect();
                        Op::CreatePermit {
                            permit: PermitId::new(permit.as_str()),
                            permit_type: permit_type.clone(),
                            holder: ActorId::new(holder.as_str()),
                            volume: self.volume(index, step)?,
                            window: self.window(index, step, false)?,
                            systems,
                        }
                    }
                    Action::Transition => {
                        let permit = need(index, "permit", step.permit.as_ref())?;
                        Op::Transition {
                            actor: self.actor(index, step)?,
                            permit: PermitId::new(permit.as_str()),
                            transition: self.transition(index, step)?,
                        }
                    }
                    Action::ConfirmControl => {
                        let permit = need(index, "permit", step.permit.as_ref())?;
                        let actor = self.actor(index, step)?;
                        let control = need(index, "control", step.control.as_ref())?;
                        Op::ConfirmControl {
                            actor,
                            permit: PermitId::new(permit.as_str()),
                            control: ControlKindId::new(control.as_str()),
                        }
                    }
                    Action::CloseArea => {
                        let area = need(index, "area", step.area.as_ref())?;
                        Op::CloseArea {
                            area: ActivityId::new(area.as_str()),
                            volume: self.volume(index, step)?,
                            window: self.window(index, step, false)?,
                        }
                    }
                    Action::ReopenArea => {
                        let area = need(index, "area", step.area.as_ref())?;
                        Op::ReopenArea {
                            area: ActivityId::new(area.as_str()),
                        }
                    }
                    Action::DefineSystem
                    | Action::RetireSystem
                    | Action::PlanIsolation
                    | Action::LockPoint
                    | Action::VerifyIsolation
                    | Action::JoinIsolation
                    | Action::LeaveIsolation
                    | Action::RemoveIsolation
                    | Action::ReportIsolationLost => Op::Isolation {
                        actor: self.actor(index, step)?,
                        command: isolation_op(index, step)?,
                    },
                    Action::Override => Op::Override {
                        actor: self.actor(index, step)?,
                        permit: PermitId::new(
                            need(index, "permit", step.permit.as_ref())?.as_str(),
                        ),
                        reason: need(index, "reason", step.reason.as_ref())?.clone(),
                        category: need(index, "category", step.category.as_ref())?.clone(),
                        minutes: *need(index, "minutes", step.minutes.as_ref())?,
                    },
                    Action::RecordGasTest => {
                        let readings = need(index, "readings", step.readings.as_ref())?
                            .iter()
                            .map(|(gas, value)| {
                                let reading = value.parse::<Reading>().map_err(|e| {
                                    invalid(index, format!("reading {gas} = {value:?}: {e}"))
                                })?;
                                Ok((GasId::new(gas.as_str()), reading))
                            })
                            .collect::<Result<_, ScenarioError>>()?;
                        Op::RecordGasTest {
                            actor: self.actor(index, step)?,
                            space: SpaceId::new(
                                need(index, "space", step.space.as_ref())?.as_str(),
                            ),
                            readings,
                            instrument: need(index, "instrument", step.instrument.as_ref())?
                                .clone(),
                        }
                    }
                    Action::ReportGas => Op::ReportGas {
                        actor: self.actor(index, step)?,
                        space: SpaceId::new(need(index, "space", step.space.as_ref())?.as_str()),
                        gases: need(index, "gases", step.gases.as_ref())?
                            .iter()
                            .map(|g| GasId::new(g.as_str()))
                            .collect(),
                        note: step.note.clone().unwrap_or_default(),
                    },
                    Action::RecordTraining => Op::RecordTraining {
                        actor: self.actor(index, step)?,
                        trainee: ActorId::new(
                            need(index, "trainee", step.trainee.as_ref())?.as_str(),
                        ),
                        course: CourseId::new(
                            need(index, "course", step.course.as_ref())?.as_str(),
                        ),
                        passed_on: *need(index, "passed_on", step.passed_on.as_ref())?,
                        expires_on: step.expires_on,
                        certificate_sha256: text_hash(need(
                            index,
                            "certificate",
                            step.certificate.as_ref(),
                        )?),
                    },
                    Action::WithdrawTraining => Op::WithdrawTraining {
                        actor: self.actor(index, step)?,
                        record: TrainingRecordId::new(
                            need(index, "record", step.record.as_ref())?.as_str(),
                        ),
                        reason_sha256: text_hash(need(index, "reason", step.reason.as_ref())?),
                    },
                    Action::Check | Action::ExpectState => {
                        return Err(invalid(index, "unreachable action"));
                    }
                }
            }
        })
    }

    /// `expect_state`: a query, executed by neither executor.
    fn expect_state(
        &self,
        index: usize,
        step: &Step,
    ) -> Result<Result<String, String>, ScenarioError> {
        let pid = need(index, "permit", step.permit.as_ref())?;
        let want = step
            .state
            .as_deref()
            .or(step.expect.as_deref())
            .ok_or_else(|| invalid(index, "missing field `state`"))?;
        check_state_name(index, want)?;
        Ok(
            match self
                .exec
                .runtime()
                .permits
                .get(&PermitId::new(pid.as_str()))
            {
                None => Err(format!("unknown permit {pid}")),
                Some(p) => {
                    let got = state_name(&p.state);
                    if got == want {
                        let codes = p.last_decision.as_ref().map(decision_codes);
                        reason_check(step.expect_reason.as_deref(), codes.as_deref())
                            .map(|r| format!("{pid} is {got}{r}"))
                    } else {
                        Err(format!("expected {want}, got {got}"))
                    }
                }
            },
        )
    }

    /// Runs one step; `Ok` carries the step result, `Err` a scenario bug.
    async fn step(&mut self, index: usize, step: &Step) -> Result<StepResult, ScenarioError> {
        if let Some(at) = step.at {
            if at < self.now {
                return Err(invalid(
                    index,
                    format!("`at` {at} goes backwards (current time {})", self.now),
                ));
            }
            self.now = at;
            if let Observed::Done(Err(f)) = self.exec.execute(at, Op::Tick).await? {
                return Ok(StepResult {
                    index,
                    ok: false,
                    detail: format!("tick({at}) failed: {}", f.text()),
                });
            }
        }
        let label = format!("{:?}", step.action);
        let outcome = match step.action {
            Action::ExpectState => self.expect_state(index, step)?,
            _ => {
                let op = self.op(index, step)?;
                let observed = self.exec.execute(self.now, op).await?;
                evaluate(index, step, observed)?
            }
        };
        Ok(match outcome {
            Ok(d) => StepResult {
                index,
                ok: true,
                detail: format!("{label}: {d}"),
            },
            Err(d) => StepResult {
                index,
                ok: false,
                detail: format!("{label}: {d}"),
            },
        })
    }

    async fn run(&mut self, steps: &[Step]) -> Result<Vec<StepResult>, ScenarioError> {
        let mut results = Vec::new();
        for (i, step) in steps.iter().enumerate() {
            results.push(self.step(i + 1, step).await?);
        }
        Ok(results)
    }
}

/// Compares an observed result with the step's expectation.
fn evaluate(
    index: usize,
    step: &Step,
    observed: Observed,
) -> Result<Result<String, String>, ScenarioError> {
    let expect = step.expect.as_deref();
    let expect_reason = step.expect_reason.as_deref();
    match (step.action, observed) {
        (Action::Check, Observed::Check { verdict, codes }) => {
            let want = expect.unwrap_or("green");
            Ok(if verdict == want {
                reason_check(expect_reason, Some(&codes)).map(|r| format!("{verdict}{r}"))
            } else {
                Err(format!(
                    "expected {want}, got {verdict} {}",
                    reasons_text(&codes)
                ))
            })
        }
        (Action::Check, Observed::Done(_)) | (_, Observed::Check { .. }) => {
            Err(invalid(index, "executor returned a mismatched result"))
        }
        (_, Observed::Done(r)) => Ok(result_outcome(expect, expect_reason, r)),
    }
}

/// The isolation operation of an isolation step (its fields checked).
fn isolation_op(index: usize, step: &Step) -> Result<IsolationOp, ScenarioError> {
    let certificate = || -> Result<CertificateId, ScenarioError> {
        Ok(CertificateId::new(
            need(index, "certificate", step.certificate.as_ref())?.as_str(),
        ))
    };
    let system = || -> Result<SystemId, ScenarioError> {
        Ok(SystemId::new(
            need(index, "system", step.system.as_ref())?.as_str(),
        ))
    };
    let permit = || -> Result<PermitId, ScenarioError> {
        Ok(PermitId::new(
            need(index, "permit", step.permit.as_ref())?.as_str(),
        ))
    };
    Ok(match step.action {
        Action::DefineSystem => {
            let id = system()?;
            IsolationOp::DefineSystem(System {
                name: id.as_str().to_string(),
                kind: "plant".into(),
                serves: need(index, "serves", step.serves.as_ref())?
                    .iter()
                    .map(|s| SpaceId::new(s.as_str()))
                    .collect(),
                points: need(index, "points", step.points.as_ref())?
                    .iter()
                    .map(|p| IsolationPoint {
                        id: PointId::new(p.id.as_str()),
                        name: p.name.clone().unwrap_or_else(|| p.id.clone()),
                        space: SpaceId::new(p.space.as_str()),
                        method: p.method.clone(),
                    })
                    .collect(),
                id,
                retired: false,
            })
        }
        Action::RetireSystem => IsolationOp::RetireSystem(system()?),
        Action::PlanIsolation => IsolationOp::Plan(
            certificate()?,
            need(index, "systems", step.systems.as_ref())?
                .iter()
                .map(|s| SystemId::new(s.as_str()))
                .collect(),
        ),
        Action::LockPoint => IsolationOp::Lock(
            certificate()?,
            system()?,
            PointId::new(need(index, "point", step.point.as_ref())?.as_str()),
        ),
        Action::VerifyIsolation => IsolationOp::Verify(certificate()?),
        Action::JoinIsolation => IsolationOp::Join(certificate()?, permit()?),
        Action::LeaveIsolation => IsolationOp::Leave(certificate()?, permit()?),
        Action::RemoveIsolation => IsolationOp::Remove(certificate()?),
        Action::ReportIsolationLost => IsolationOp::ReportLost(
            certificate()?,
            step.reason
                .clone()
                .unwrap_or_else(|| "reported lost".into()),
        ),
        _ => return Err(invalid(index, "not an isolation action")),
    })
}

fn invalid(index: usize, message: impl Into<String>) -> ScenarioError {
    ScenarioError::InvalidStep {
        index,
        message: message.into(),
    }
}

fn need<'a, T>(index: usize, field: &str, v: Option<&'a T>) -> Result<&'a T, ScenarioError> {
    v.ok_or_else(|| invalid(index, format!("missing field `{field}`")))
}

fn check_state_name(index: usize, s: &str) -> Result<(), ScenarioError> {
    if STATE_NAMES.contains(&s) {
        Ok(())
    } else {
        Err(invalid(index, format!("unknown state name {s:?}")))
    }
}

/// Compares a mutating operation's result with `expect` (`ok`,
/// `error:<Variant>` or, for transitions, the resulting state name; default
/// `ok`). `expect` was validated before execution.
fn result_outcome(
    expect: Option<&str>,
    expect_reason: Option<&str>,
    r: Result<Option<String>, Failure>,
) -> Result<String, String> {
    let want = expect.unwrap_or("ok");
    let want_error = want.strip_prefix("error:");
    match (r, want_error) {
        (Ok(state), None) => {
            let got = state.as_deref();
            if want != "ok" && got != Some(want) {
                Err(format!("expected {want}, got {}", got.unwrap_or("ok")))
            } else if let Some(r) = expect_reason {
                Err(format!("expected reason {r}, but the action succeeded"))
            } else {
                Ok(got.map_or_else(|| "ok".to_string(), |s| format!("ok -> {s}")))
            }
        }
        (Ok(state), Some(variant)) => Err(format!(
            "expected error:{variant}, got ok{}",
            state.map(|s| format!(" -> {s}")).unwrap_or_default()
        )),
        (Err(f), None) => Err(format!("expected {want}, got error:{}", f.text())),
        (Err(f), Some(variant)) => {
            if f.name != variant {
                Err(format!("expected error:{variant}, got error:{}", f.text()))
            } else {
                reason_check(expect_reason, f.blocked.as_deref())
                    .map(|r| format!("error:{}{r}", f.name))
            }
        }
    }
}

/// Polls a future that never waits (the in-memory executor) to completion.
fn complete<F: Future>(f: F) -> Option<F::Output> {
    let mut f = std::pin::pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => Some(v),
        Poll::Pending => None,
    }
}

/// A parsed scenario file with its directory (paths inside are relative).
struct Loaded {
    file: ScenarioFile,
    base: PathBuf,
    actors: BTreeMap<String, ActorContext>,
}

fn load(path: &Path) -> Result<Loaded, ScenarioError> {
    let text = read_text(path)?;
    let file: ScenarioFile = toml::from_str(&text).map_err(|e| ScenarioError::Parse {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    let base = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let actors = file
        .actor
        .iter()
        .map(|a| {
            (
                a.id.clone(),
                // Granted roles; each step makes them usable or only held.
                ActorContext::new(
                    ActorId::new(a.id.as_str()),
                    a.roles
                        .iter()
                        .map(|r| RoleId::new(r.as_str()))
                        .collect::<BTreeSet<_>>(),
                ),
            )
        })
        .collect();
    Ok(Loaded { file, base, actors })
}

/// Validates `packs` as one pack set (every matrix pair covered, …).
fn pack_set(packs: Vec<Pack>, vocab: &Vocabulary) -> Result<PackSet, ScenarioError> {
    PackSet::new(packs, vocab, vec![]).map_err(|issues| {
        ScenarioError::Pack(
            issues
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; "),
        )
    })
}

/// Loads and runs one scenario file in memory. Paths inside it are relative
/// to it.
pub fn run_scenario(path: &Path) -> Result<ScenarioReport, ScenarioError> {
    let Loaded { file, base, actors } = load(path)?;
    let h = &file.scenario;

    let vocab_path = base.join(&h.vocabulary);
    let vocab = load_vocabulary(&vocab_path).map_err(|e| ScenarioError::Pack(e.to_string()))?;
    let mut packs = Vec::new();
    for p in &h.packs {
        packs.push(load_pack(&base.join(p)).map_err(|e| ScenarioError::Pack(e.to_string()))?);
    }
    let packs = pack_set(packs, &vocab)?;
    let site_path = base.join(&h.site);
    let model = load_site_model(&site_path).map_err(|e| ScenarioError::Site {
        path: site_path.clone(),
        message: e.to_string(),
    })?;
    let rt = SiteRuntime::new(model, packs).map_err(ScenarioError::Runtime)?;

    let mut runner = Runner {
        exec: Memory { rt },
        actors: &actors,
        now: h.start,
    };
    let steps = complete(runner.run(&file.step))
        .ok_or_else(|| ScenarioError::Execution("in-memory execution did not complete".into()))??;
    Ok(ScenarioReport {
        name: h.name.clone(),
        steps,
    })
}

/// The site model text with its site id replaced by `site`.
fn with_site_id(path: &Path, text: &str, site: &str) -> Result<String, ScenarioError> {
    let site_err = |message: String| ScenarioError::Site {
        path: path.to_path_buf(),
        message,
    };
    let mut table: toml::Table = text.parse().map_err(|e| site_err(format!("{e}")))?;
    let header = table
        .get_mut("site")
        .and_then(toml::Value::as_table_mut)
        .ok_or_else(|| site_err("missing [site] table".into()))?;
    header.insert("id".into(), toml::Value::String(site.into()));
    toml::to_string(&table).map_err(|e| site_err(format!("{e}")))
}

/// The scenario file stem, suffixed `-2`, `-3`, … if already taken.
async fn unique_site(store: &Store, path: &Path) -> Result<SiteId, ScenarioError> {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("scenario")
        .to_string();
    let taken: BTreeSet<String> = store
        .list_sites()
        .await
        .map_err(execution)?
        .iter()
        .map(|s| s.as_str().to_string())
        .collect();
    let mut candidate = stem.clone();
    let mut n = 1;
    while taken.contains(&candidate) {
        n += 1;
        candidate = format!("{stem}-{n}");
    }
    Ok(SiteId::new(candidate))
}

/// Publishes the scenario's packs. They are first loaded and validated as
/// one pack set: a pack that does not load is a [`ScenarioError::Pack`] and
/// nothing is published.
async fn publish_packs(
    store: &Store,
    base: &Path,
    h: &Header,
) -> Result<Vec<permo_events::PackPin>, ScenarioError> {
    let pack_err = |e: permo_pack::PackError| ScenarioError::Pack(e.to_string());
    let vocab = load_vocabulary(&base.join(&h.vocabulary)).map_err(pack_err)?;
    let mut all = Vec::new();
    let mut packs = Vec::new();
    for p in &h.packs {
        let sources = read_pack_sources(&base.join(p)).map_err(pack_err)?;
        packs.push(load_pack_from_sources(&sources).map_err(pack_err)?);
        all.push(sources);
    }
    pack_set(packs, &vocab)?;
    let mut pins = Vec::new();
    for sources in &all {
        let pin = store
            .publish_pack(sources, h.start)
            .await
            .map_err(|e| match e {
                StoreError::Pack(e) => pack_err(e),
                e => execution(e),
            })?;
        pins.push(pin);
    }
    Ok(pins)
}

/// The final `replay` step: re-opens the site in a fresh service (verifying
/// the chain and re-executing every event) and compares every permit's state
/// and the role book with the live service.
async fn replay_step(index: usize, store: &Store, live: &Recorded) -> StepResult {
    let fail = |detail: String| StepResult {
        index,
        ok: false,
        detail: format!("replay: {detail}"),
    };
    let live_state = live.svc.state();
    let site = live.svc.site().clone();
    let chain = match store.verify_chain(&site).await {
        Ok(c) => c,
        Err(e) => return fail(format!("chain verification failed: {e}")),
    };
    let clock: Arc<dyn Clock> = live.clock.clone();
    let replayed = match SiteService::open(store.clone(), clock, site).await {
        Ok(s) => s,
        Err(e) => return fail(format!("re-open failed: {e}")),
    };
    let replayed = replayed.state();
    let states = |rt: &SiteRuntime| -> BTreeMap<String, &'static str> {
        rt.permits
            .permits()
            .map(|p| (p.id.as_str().to_string(), state_name(&p.state)))
            .collect()
    };
    let (want, got) = (states(&live_state.runtime), states(&replayed.runtime));
    if chain.head_seq != live_state.seq || replayed.seq != live_state.seq {
        fail(format!(
            "live head {} but chain head {} and replayed head {}",
            live_state.seq, chain.head_seq, replayed.seq
        ))
    } else if want != got {
        fail(format!(
            "permit states differ: live {want:?}, replayed {got:?}"
        ))
    } else if replayed.roles != live_state.roles {
        fail("role books differ".into())
    } else {
        StepResult {
            index,
            ok: true,
            detail: format!(
                "replay: {} events verified, {} permit states match",
                chain.events,
                want.len()
            ),
        }
    }
}

/// Registers one actor per scenario actor name (every `[[actor]]`, plus any
/// permit holder or handover target named only in a step), with the name as
/// display name. Returns name → registered id.
async fn register_actors(
    store: &Store,
    file: &ScenarioFile,
    now: Timestamp,
) -> Result<BTreeMap<String, ActorId>, ScenarioError> {
    let names: BTreeSet<&str> = file
        .actor
        .iter()
        .map(|a| a.id.as_str())
        .chain(
            file.step
                .iter()
                .flat_map(|s| {
                    [
                        s.holder.as_deref(),
                        s.handover_to.as_deref(),
                        s.trainee.as_deref(),
                    ]
                })
                .flatten(),
        )
        .collect();
    let mut ids = BTreeMap::new();
    for name in names {
        let id = store
            .create_actor(Some(name), None, now)
            .await
            .map_err(execution)?;
        ids.insert(name.to_string(), id);
    }
    Ok(ids)
}

/// Runs one scenario file through a [`SiteService`] on `store`: the packs
/// are published, one actor registered per scenario actor name and for
/// [`SCENARIO_ADMIN`], the site (id: the file stem, suffixed if taken)
/// created with that admin, each `[[actor]]`'s roles granted at `start`, and
/// every step executed as a recorded command. A final `replay` step re-opens
/// the site and compares it with the live state.
///
/// Signable steps are signed with the packs' statements as if each actor
/// had just re-authenticated, without any re-authentication: the recorded
/// signatures are fabricated. For scenarios and testing only.
pub async fn run_scenario_recorded(
    path: &Path,
    store: &Store,
) -> Result<ScenarioReport, ScenarioError> {
    let Loaded { file, base, actors } = load(path)?;
    let h = &file.scenario;

    let pins = publish_packs(store, &base, h).await?;
    let vocabulary = read_text(&base.join(&h.vocabulary))?;
    let site_path = base.join(&h.site);
    let site = unique_site(store, path).await?;
    let model = with_site_id(&site_path, &read_text(&site_path)?, site.as_str())?;

    let ids = register_actors(store, &file, h.start).await?;
    let admin = store
        .create_actor(Some(SCENARIO_ADMIN), None, h.start)
        .await
        .map_err(execution)?;

    let clock = Arc::new(ManualClock::new(h.start));
    let dyn_clock: Arc<dyn Clock> = clock.clone();
    let svc = SiteService::create(
        store.clone(),
        dyn_clock,
        site,
        model,
        vocabulary,
        pins,
        vec![admin.clone()],
    )
    .await
    .map_err(|e| match e {
        ServiceError::Replay(e @ (ReplayError::Pack(_) | ReplayError::PackSet(_))) => {
            ScenarioError::Pack(e.to_string())
        }
        ServiceError::Replay(e @ ReplayError::Zones(_)) => ScenarioError::Site {
            path: site_path.clone(),
            message: e.to_string(),
        },
        e => execution(e),
    })?;

    let mut exec = Recorded {
        svc,
        clock,
        ids,
        admin,
    };
    for actor in actors.values() {
        let id = exec.id(&actor.id)?;
        for role in &actor.roles {
            let body = exec
                .command(
                    Some(exec.admin.clone()),
                    h.start,
                    Command::GrantRole {
                        actor: id.clone(),
                        role: role.clone(),
                    },
                )
                .await?;
            if !matches!(
                body,
                EventBody::RoleGranted {
                    outcome: OutcomeDto::Ok,
                    ..
                }
            ) {
                return Err(ScenarioError::Execution(format!(
                    "granting {} to {} failed",
                    role.as_str(),
                    actor.id.as_str()
                )));
            }
        }
    }

    let mut runner = Runner {
        exec,
        actors: &actors,
        now: h.start,
    };
    let mut steps = runner.run(&file.step).await?;
    steps.push(replay_step(steps.len() + 1, store, &runner.exec).await);
    Ok(ScenarioReport {
        name: h.name.clone(),
        steps,
    })
}
