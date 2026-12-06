//! Site state rebuilt from events: command execution (every command becomes
//! exactly one event recording its inputs and outputs) and verified replay
//! (re-executing the inputs must reproduce the outputs byte-for-byte).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use chrono::Datelike;
use permo_core::{
    ATMOSPHERE_ACTIVITY_PREFIX, ActivityId, ActorId, CertificateId, ControlKindId, CourseId, GasId,
    PermitId, PointId, RoleId, SiteId, SpaceId, SystemId, TimeError, TimeWindow, Timestamp,
    TrainingRecordId, WorkTypeId,
};
use permo_mod_permits::{ActorContext, PermitError, Transition};
use permo_mod_zones::{SiteModel, ZonesError};
use permo_pack::{
    Pack, PackError, PackSet, PackSources, SignableAction, TransitionName, Vocabulary,
    load_pack_from_sources, load_vocabulary_from_str, statement_hash,
};
use permo_runtime::{RuntimeError, SiteRuntime};
use permo_spatial::Shape;

use crate::body::EventBody;
use crate::command::{
    Command, CommandEnvelope, CommandRejected, MAX_UNION_DEPTH, REAUTHENTICATION_WINDOW_SECS,
    SignatureInput,
};
use crate::dto::{
    DecisionDto, OutcomeDto, PackPin, RecheckDto, SignatureDto, SystemDto, TransitionDto,
    WindowDto, error_name, state_name,
};
use crate::effects::{self, Before, Effects, GasOutcomeRecord, Snapshot};
use crate::encode::{EncodeError, decode, encode};
use crate::hash::content_hash;
use crate::roles::RoleBook;
use crate::{
    EFFECTS_SINCE, ENGINE_VERSION, Replay, SITE_ADMIN, engine_newer_than_running, engine_order,
    engine_replay,
};

/// Supplies the source files of a pinned pack version.
pub trait SourceResolver {
    /// Implementations must return sources whose `content_hash` equals
    /// `pin.content_hash`; callers re-check it.
    fn pack_sources(&self, pin: &PackPin) -> Result<PackSources, ResolveError>;
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    #[error("pack {id}@{version} not found")]
    NotFound { id: String, version: String },
    #[error("pack store: {0}")]
    Backend(String),
}

/// Resolver over an in-memory map (tests, CLI).
#[derive(Clone, Debug, Default)]
pub struct MemoryResolver(pub BTreeMap<PackPin, PackSources>);

impl SourceResolver for MemoryResolver {
    fn pack_sources(&self, pin: &PackPin) -> Result<PackSources, ResolveError> {
        self.0
            .get(pin)
            .cloned()
            .ok_or_else(|| ResolveError::NotFound {
                id: pin.id.clone(),
                version: pin.version.clone(),
            })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ReplayError {
    #[error("the first event of a site must be site_created")]
    NotSiteCreated,
    #[error("event {seq}: site_created may only be the first event")]
    UnexpectedSiteCreated { seq: i64 },
    #[error("pack {id}@{version}: content hash {actual} does not match pinned {expected}")]
    PackHashMismatch {
        id: String,
        version: String,
        expected: String,
        actual: String,
    },
    #[error("pin {pin_id}@{pin_version} resolves to pack {id}@{version}")]
    PackPinMismatch {
        pin_id: String,
        pin_version: String,
        id: String,
        version: String,
    },
    #[error("event {seq}: {source}")]
    Resolve { seq: i64, source: ResolveError },
    #[error(transparent)]
    Pack(#[from] PackError),
    #[error("invalid pack set: {0}")]
    PackSet(String),
    #[error(transparent)]
    Zones(#[from] ZonesError),
    #[error("site_created names site {site:?} but the site model is for {model:?}")]
    SiteMismatch { site: String, model: String },
    /// The log names an engine version this binary does not know (older than
    /// anything it replays, newer than itself, or made up).
    #[error("log names engine {recorded}, which this build does not know")]
    UnknownEngine { recorded: String },
    /// An event is not consistent with the state it applies to, or the log
    /// needs a replay mode this build does not have.
    #[error("event {seq} is inconsistent: {reason}")]
    Inconsistent { seq: i64, reason: String },
    #[error("site_created lists no admins")]
    NoAdmins,
    #[error(transparent)]
    Runtime(#[from] RuntimeError),
    #[error("event {seq}: invalid window: {source}")]
    Window { seq: i64, source: TimeError },
    #[error("event {seq} rejected on replay: {source}")]
    Rejected { seq: i64, source: CommandRejected },
    #[error(transparent)]
    Encode(#[from] EncodeError),
    #[error("replay diverged at event {seq}")]
    Divergence {
        seq: i64,
        expected: String,
        produced: String,
    },
}

impl ReplayError {
    /// Whether this error means the build is unable to check the log (a log
    /// written by a semver-newer engine than this build, pack sources
    /// absent, a breaking replay over events without effects), as opposed to
    /// the log or its packs being wrong. Allow-list: every other error is a
    /// failure; in particular a corrupt, unparseable or older-than-history
    /// engine version is a failure, as it is for the server (which refuses
    /// to open such a site rather than drain it).
    pub fn is_inability(&self) -> bool {
        match self {
            ReplayError::UnknownEngine { recorded } => engine_newer_than_running(recorded),
            ReplayError::Resolve { .. } => true,
            ReplayError::Inconsistent { reason, .. } => reason == NO_EFFECTS,
            _ => false,
        }
    }
}

/// Whether refusing `command` could leave a hazard standing: stopping work,
/// closing an area, expiring time-limited authority, withdrawing authority
/// (a role or training) and recording bad air. The effects guard never refuses these (see
/// [`SiteState::execute_guarded`]). `effects` are the command's recorded
/// effects: a gas test is risk-reducing when it recorded a Fail or an
/// Incomplete (a Pass clears a space and becomes evidence, so it goes
/// through the guard). Exhaustive on purpose: a new command or transition
/// must be classified here.
fn reduces_risk(command: &Command, effects: Option<&Effects>) -> bool {
    match command {
        Command::Tick | Command::CloseArea { .. } | Command::RevokeRole { .. } => true,
        Command::Transition { transition, .. } => match transition {
            Transition::Reject
            | Transition::Suspend { .. }
            | Transition::Complete
            | Transition::Close
            | Transition::Cancel => true,
            Transition::Request
            | Transition::Approve
            | Transition::Issue
            | Transition::Resume
            | Transition::Handover { .. }
            | Transition::AcceptHandover
            | Transition::WithdrawHandover => false,
        },
        // Recording a lost isolation suspends the work relying on it.
        Command::ReportIsolationLost { .. } => true,
        // Reporting gas, or a failed or incomplete test, makes spaces
        // Unsafe (or changes nothing) and suspends the work they endanger.
        Command::ReportGas { .. } => true,
        Command::RecordGasTest { .. } => effects
            .and_then(|fx| fx.gas_tests.first())
            .is_some_and(|t| !matches!(t.outcome, GasOutcomeRecord::Pass)),
        // Withdrawing training takes authority away; recording it grants
        // the use of roles.
        Command::WithdrawTraining { .. } => true,
        Command::RecordTraining { .. } => false,
        Command::ActivatePacks { .. }
        | Command::GrantRole { .. }
        | Command::ReopenArea { .. }
        | Command::CreatePermit { .. }
        | Command::ConfirmControl { .. }
        | Command::Override { .. }
        | Command::Check { .. }
        | Command::DefineSystem { .. }
        | Command::RetireSystem { .. }
        | Command::PlanIsolation { .. }
        | Command::LockPoint { .. }
        | Command::VerifyIsolation { .. }
        | Command::JoinIsolation { .. }
        | Command::LeaveIsolation { .. }
        | Command::RemoveIsolation { .. } => false,
    }
}

#[cfg(all(feature = "test-guard-fault", not(debug_assertions)))]
compile_error!(
    "the `test-guard-fault` feature (test-only guard fault seam) must never be in a release build"
);

#[cfg(feature = "test-guard-fault")]
thread_local! {
    static FORCE_GUARD_OBJECTION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// **Test-only** (feature `test-guard-fault`): makes the effects guard of
/// [`SiteState::execute_guarded`] object to every command that records
/// effects, on this thread only, until switched off.
#[cfg(feature = "test-guard-fault")]
pub fn force_guard_objection(on: bool) {
    FORCE_GUARD_OBJECTION.with(|f| f.set(on));
}

/// Why a command produced no event.
enum Refusal {
    Rejected(CommandRejected),
    Unavailable(Box<Unavailable>),
}

/// One site's state, rebuilt from its events.
#[derive(Clone)]
pub struct SiteState {
    pub site: SiteId,
    pub runtime: SiteRuntime,
    pub roles: RoleBook,
    /// Pins of the active pack set.
    pub packs: Vec<PackPin>,
    /// Command time of the last executed command.
    pub last_now: Option<Timestamp>,
    /// Sequence number of the last event (`site_created` is 1).
    pub seq: i64,
    /// Engine named by the latest `SiteCreated` or `EngineUpgraded`.
    pub(crate) engine: String,
    pub(crate) vocabulary: Vocabulary,
    /// Every pack pin this site has had active, in first-activation order
    /// (`SiteCreated`'s first), each once.
    pub(crate) pack_history: Vec<PackPin>,
    /// Every (permit type, transition, role) the packs of `pack_history`
    /// allow to sign: what a recorded signature may carry, which survives
    /// later activations (they may change approvals or drop permit types).
    pub(crate) signing: BTreeSet<(String, TransitionName, String)>,
    /// The site's `SiteCreated` (model and vocabulary for checkpoint loads).
    pub(crate) created: Arc<EventBody>,
}

/// Resolves, hash-checks and loads one pinned pack. `Resolve`,
/// `PackHashMismatch` and `PackPinMismatch` mean the pack is unavailable;
/// `Pack` means the pinned sources themselves are invalid.
pub(crate) fn load_pinned(
    pin: &PackPin,
    resolver: &dyn SourceResolver,
    seq: i64,
) -> Result<Pack, ReplayError> {
    let sources = resolver
        .pack_sources(pin)
        .map_err(|source| ReplayError::Resolve { seq, source })?;
    let actual = content_hash(&sources);
    if actual != pin.content_hash {
        return Err(ReplayError::PackHashMismatch {
            id: pin.id.clone(),
            version: pin.version.clone(),
            expected: pin.content_hash.clone(),
            actual,
        });
    }
    let pack = load_pack_from_sources(&sources)?;
    let version = pack.manifest.version.to_string();
    if pack.manifest.id != pin.id || version != pin.version {
        return Err(ReplayError::PackPinMismatch {
            pin_id: pin.id.clone(),
            pin_version: pin.version.clone(),
            id: pack.manifest.id.clone(),
            version,
        });
    }
    Ok(pack)
}

/// An engine that starts a segment (`SiteCreated` or `EngineUpgraded.to`)
/// must be known: segments of the running engine and of exact older engines
/// are re-executed, those of breaking ones applied from their effects.
fn check_segment_engine(engine: &str) -> Result<Replay, ReplayError> {
    engine_replay(engine).ok_or_else(|| ReplayError::UnknownEngine {
        recorded: engine.to_string(),
    })
}

/// Why a breaking segment cannot be opened: one of its events has no
/// `effects` (it was recorded before [`crate::EFFECTS_SINCE`]).
pub const NO_EFFECTS: &str = "breaking upgrade over a log without effects";

/// Whether events executed under `engine` record `effects`.
fn records_effects(engine: &str) -> bool {
    engine_order(engine, EFFECTS_SINCE).is_some_and(|o| o != std::cmp::Ordering::Less)
}

fn is_unavailable(e: &ReplayError) -> bool {
    matches!(
        e,
        ReplayError::Resolve { .. }
            | ReplayError::PackHashMismatch { .. }
            | ReplayError::PackPinMismatch { .. }
    )
}

/// Loads every pin. `Err(Unavailable)` for resolver/pin failures (never
/// recorded); `Ok(Err(_))` for failures deterministic in the sources.
///
/// Every pin is resolved before any outcome is decided: an invalid pack must
/// not hide a later unavailable one, so a recorded activation only ever
/// names pins that were all resolvable (the store's `resolver_for` loads
/// every one of them on reopen). An unavailable pin takes precedence over a
/// deterministic failure; otherwise the first deterministic failure wins.
fn load_all(
    pins: &[PackPin],
    resolver: &dyn SourceResolver,
    seq: i64,
) -> Result<Result<Vec<Pack>, ReplayError>, Box<Unavailable>> {
    let mut packs = Vec::new();
    let mut failed = None;
    let mut unavailable = None;
    for pin in pins {
        match load_pinned(pin, resolver, seq) {
            Ok(pack) => packs.push(pack),
            Err(error) if is_unavailable(&error) => {
                unavailable.get_or_insert_with(|| {
                    Box::new(Unavailable {
                        pin: pin.clone(),
                        error,
                    })
                });
            }
            Err(error) => {
                failed.get_or_insert(error);
            }
        }
    }
    if let Some(u) = unavailable {
        return Err(u);
    }
    Ok(match failed {
        Some(error) => Err(error),
        None => Ok(packs),
    })
}

/// A pinned pack that could not be obtained as pinned.
struct Unavailable {
    pin: PackPin,
    error: ReplayError,
}

pub(crate) fn pack_set(packs: Vec<Pack>, vocabulary: &Vocabulary) -> Result<PackSet, ReplayError> {
    PackSet::new(packs, vocabulary, vec![]).map_err(|issues| {
        ReplayError::PackSet(
            issues
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; "),
        )
    })
}

/// Outcome name of a failed pack activation.
fn activation_error(e: &ReplayError) -> String {
    match e {
        ReplayError::Runtime(r) => error_name(r),
        _ => "InvalidPack",
    }
    .to_string()
}

fn error(name: &str) -> OutcomeDto {
    OutcomeDto::Error {
        error: name.to_string(),
    }
}

fn outcome<T>(r: &Result<T, RuntimeError>) -> OutcomeDto {
    match r {
        Ok(_) => OutcomeDto::Ok,
        Err(e) => refused(e),
    }
}

/// The error outcome of a runtime refusal. A training refusal's details
/// (which the outcome, by its recorded format, does not carry) are noted
/// for [`SiteState::execute_explained`].
fn refused(e: &RuntimeError) -> OutcomeDto {
    if let Some(detail) = TrainingRefusal::of(e) {
        TRAINING_REFUSAL.with(|noted| *noted.borrow_mut() = Some(detail));
    }
    error(error_name(e))
}

thread_local! {
    /// The last training refusal of the command being executed on this
    /// thread. Execution is synchronous: [`SiteState::execute_explained`]
    /// clears it before the command and takes it right after, on the same
    /// thread.
    static TRAINING_REFUSAL: std::cell::RefCell<Option<TrainingRefusal>> =
        const { std::cell::RefCell::new(None) };
}

/// What a training refusal names (competency design §6: a refusal names
/// the course), for the caller of a refused command. Not recorded: the
/// event's outcome carries only the error's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrainingRefusal {
    /// The signer holds `role`, but these of its courses are not current.
    TrainingNotCurrent {
        role: RoleId,
        courses: BTreeSet<CourseId>,
    },
    /// The (new) holder lacks these courses the permit type requires.
    HolderTrainingNotCurrent { courses: BTreeSet<CourseId> },
}

impl TrainingRefusal {
    fn of(e: &RuntimeError) -> Option<TrainingRefusal> {
        match e {
            RuntimeError::Permit(PermitError::TrainingNotCurrent { role, courses }) => {
                Some(TrainingRefusal::TrainingNotCurrent {
                    role: role.clone(),
                    courses: courses.clone(),
                })
            }
            RuntimeError::Permit(PermitError::HolderTrainingNotCurrent { courses }) => {
                Some(TrainingRefusal::HolderTrainingNotCurrent {
                    courses: courses.clone(),
                })
            }
            _ => None,
        }
    }

    /// The outcome error name it explains.
    pub fn error(&self) -> &'static str {
        match self {
            TrainingRefusal::TrainingNotCurrent { .. } => "TrainingNotCurrent",
            TrainingRefusal::HolderTrainingNotCurrent { .. } => "HolderTrainingNotCurrent",
        }
    }
}

/// What [`SiteState::execute_explained`] returns.
#[derive(Clone, Debug)]
pub struct Explained {
    pub body: EventBody,
    /// The effects guard's objection to a risk-reducing command recorded
    /// despite it (see [`SiteState::execute_guarded`]).
    pub guard_objection: Option<String>,
    /// The details of a training refusal, when the body's outcome is one.
    pub refusal: Option<TrainingRefusal>,
}

fn window_of(seq: i64, w: &WindowDto) -> Result<TimeWindow, ReplayError> {
    TimeWindow::try_from(w.clone()).map_err(|source| ReplayError::Window { seq, source })
}

fn invalid(reason: impl Into<String>) -> CommandRejected {
    CommandRejected::InvalidInput {
        reason: reason.into(),
    }
}

/// Timestamps outside 1970..=9999 do not round-trip through RFC 3339.
fn check_time(what: &str, t: Timestamp) -> Result<(), CommandRejected> {
    if (1970..=9999).contains(&t.year()) {
        Ok(())
    } else {
        Err(invalid(format!(
            "{what} {t} is outside the years 1970..=9999"
        )))
    }
}

/// What the log must be able to record faithfully: union nesting bounded
/// (checked iteratively, so an absurdly deep input cannot exhaust the stack)
/// and every number finite (JSON has no NaN or infinity).
fn check_recordable_volume(volume: &Shape) -> Result<(), CommandRejected> {
    let mut stack = vec![(volume, 0_usize)];
    while let Some((shape, depth)) = stack.pop() {
        let finite = |vals: &[f64]| vals.iter().all(|v| v.is_finite());
        let ok = match shape {
            Shape::Union { parts } => {
                let inner = depth + 1;
                if inner > MAX_UNION_DEPTH {
                    return Err(invalid(format!(
                        "volume nests unions deeper than {MAX_UNION_DEPTH}"
                    )));
                }
                stack.extend(parts.iter().map(|p| (p, inner)));
                true
            }
            Shape::Box(b) => finite(&[b.min.x, b.min.y, b.min.z, b.max.x, b.max.y, b.max.z]),
            Shape::Prism {
                polygon,
                z_min,
                z_max,
            } => polygon.iter().all(|p| finite(p)) && finite(&[*z_min, *z_max]),
            Shape::Cylinder {
                center,
                radius,
                z_min,
                z_max,
            } => finite(center) && finite(&[*radius, *z_min, *z_max]),
            Shape::Sphere { center, radius } => finite(&[center.x, center.y, center.z, *radius]),
        };
        if !ok {
            return Err(invalid("invalid volume: non-finite number"));
        }
    }
    Ok(())
}

/// A recordable volume that also validates (positive radii, non-inverted
/// boxes, ...): required of volumes that become site state.
fn check_volume(volume: &Shape) -> Result<(), CommandRejected> {
    check_recordable_volume(volume)?;
    volume
        .validate()
        .map_err(|e| invalid(format!("invalid volume: {e}")))
}

fn check_window(window: &TimeWindow) -> Result<(), CommandRejected> {
    check_time("window start", window.start)?;
    if let Some(end) = window.end {
        check_time("window end", end)?;
    }
    Ok(())
}

/// Longest free-text field of an isolation or gas command, in characters.
pub const MAX_ISOLATION_TEXT_CHARS: usize = 200;

/// An id or name: non-empty (after trimming) and at most
/// [`MAX_ISOLATION_TEXT_CHARS`] characters.
fn check_name(what: &str, value: &str) -> Result<(), CommandRejected> {
    if value.trim().is_empty() {
        return Err(invalid(format!("{what} is empty")));
    }
    check_text(what, value)
}

/// Free text of at most [`MAX_ISOLATION_TEXT_CHARS`] characters.
fn check_text(what: &str, value: &str) -> Result<(), CommandRejected> {
    if value.chars().count() > MAX_ISOLATION_TEXT_CHARS {
        return Err(invalid(format!(
            "{what} is longer than {MAX_ISOLATION_TEXT_CHARS} characters"
        )));
    }
    Ok(())
}

/// A hex SHA-256: exactly 64 lowercase hexadecimal characters.
fn check_sha256(what: &str, value: &str) -> Result<(), CommandRejected> {
    let hex = value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if hex {
        Ok(())
    } else {
        Err(invalid(format!(
            "{what} is not 64 lowercase hexadecimal characters"
        )))
    }
}

/// Dates outside 1970..=9999, like timestamps, are not recordable.
fn check_date(what: &str, d: chrono::NaiveDate) -> Result<(), CommandRejected> {
    if (1970..=9999).contains(&d.year()) {
        Ok(())
    } else {
        Err(invalid(format!(
            "{what} {d} is outside the years 1970..=9999"
        )))
    }
}

fn check_system_input(system: &SystemDto) -> Result<(), CommandRejected> {
    check_name("system id", &system.id)?;
    check_name("system name", &system.name)?;
    check_text("system kind", &system.kind)?;
    for space in &system.serves {
        check_name("served space id", space)?;
    }
    for point in &system.points {
        check_name("point id", &point.id)?;
        check_name("point name", &point.name)?;
        check_name("point space id", &point.space)?;
        check_text("point method", &point.method)?;
    }
    Ok(())
}

/// Ids the system reserves, checked on new commands only (never on replay,
/// so a log recorded before the reservation replays unchanged): an area id
/// starting [`ATMOSPHERE_ACTIVITY_PREFIX`] would take the id of a leaf
/// space's atmosphere activity, and a later fail or report there would be
/// refused as a duplicate (gas tests ruling F5).
fn check_reserved_ids(command: &Command) -> Result<(), CommandRejected> {
    match command {
        Command::CloseArea { area, .. }
            if area.as_str().starts_with(ATMOSPHERE_ACTIVITY_PREFIX) =>
        {
            Err(invalid(format!(
                "area id {area} is reserved: ids starting {ATMOSPHERE_ACTIVITY_PREFIX:?} are the gas tests' atmospheres"
            )))
        }
        _ => Ok(()),
    }
}

/// Input validation: every value the event will record must be recordable.
/// A `Check` volume only needs to be recordable: any other invalid geometry
/// is answered Red `invalid-input` by the engine and recorded (spec §7.2,
/// §15.8). `CreatePermit` and `CloseArea` volumes must fully validate.
/// Isolation and gas commands need non-empty ids and names and free text of
/// at most [`MAX_ISOLATION_TEXT_CHARS`] characters (a loss report's reason
/// is required); readings are typed, so always well formed. Training
/// commands need non-empty ids, dates in 1970..=9999 and hashes of 64
/// lowercase hex characters. The domain
/// rules (unknown ids, states, a gas report naming no gas) are recorded
/// outcomes.
fn validate_input(env: &CommandEnvelope) -> Result<(), CommandRejected> {
    check_time("command time", env.now)?;
    if let Some(sig) = env.command.signature() {
        check_time("re-authentication time", sig.reauthenticated_at)?;
    }
    let certificate = |c: &CertificateId| check_name("certificate id", c.as_str());
    match &env.command {
        Command::Check { volume, window, .. } => {
            check_recordable_volume(volume)?;
            check_window(window)
        }
        Command::CreatePermit {
            volume,
            window,
            systems,
            ..
        } => {
            for n in systems {
                check_name("system id", n.system.as_str())?;
            }
            check_volume(volume)?;
            check_window(window)
        }
        Command::CloseArea { volume, window, .. } => {
            check_volume(volume)?;
            check_window(window)
        }
        Command::ActivatePacks { packs, .. } if packs.is_empty() => Err(invalid("no packs")),
        Command::DefineSystem { system, .. } => check_system_input(system),
        Command::RetireSystem { system, .. } => check_name("system id", system.as_str()),
        Command::PlanIsolation {
            certificate: c,
            systems,
            ..
        } => {
            certificate(c)?;
            for s in systems {
                check_name("system id", s.as_str())?;
            }
            Ok(())
        }
        Command::LockPoint {
            certificate: c,
            system,
            point,
            ..
        } => {
            certificate(c)?;
            check_name("system id", system.as_str())?;
            check_name("point id", point.as_str())
        }
        Command::VerifyIsolation { certificate: c, .. }
        | Command::RemoveIsolation { certificate: c, .. } => certificate(c),
        Command::JoinIsolation {
            certificate: c,
            permit,
            ..
        }
        | Command::LeaveIsolation {
            certificate: c,
            permit,
            ..
        } => {
            certificate(c)?;
            check_name("permit id", permit.as_str())
        }
        Command::ReportIsolationLost {
            certificate: c,
            reason,
            ..
        } => {
            certificate(c)?;
            check_name("reason", reason)
        }
        Command::RecordGasTest {
            space,
            readings,
            instrument,
            ..
        } => {
            check_name("space id", space.as_str())?;
            for gas in readings.keys() {
                check_name("gas id", gas.as_str())?;
            }
            check_text("instrument", instrument)
        }
        Command::ReportGas {
            space, gases, note, ..
        } => {
            check_name("space id", space.as_str())?;
            for gas in gases {
                check_name("gas id", gas.as_str())?;
            }
            check_text("note", note)
        }
        Command::RecordTraining {
            actor,
            course,
            passed_on,
            expires_on,
            certificate_sha256,
            ..
        } => {
            check_name("trainee id", actor.as_str())?;
            check_name("course id", course.as_str())?;
            check_date("pass date", *passed_on)?;
            if let Some(d) = expires_on {
                check_date("expiry date", *d)?;
            }
            check_sha256("certificate hash", certificate_sha256)
        }
        Command::WithdrawTraining {
            record,
            reason_sha256,
            ..
        } => {
            check_name("training record id", record.as_str())?;
            check_sha256("reason hash", reason_sha256)
        }
        _ => Ok(()),
    }
}

/// The produced body must decode back to itself, or the event could be
/// appended but never replayed.
fn ensure_recordable(body: &EventBody) -> Result<(), CommandRejected> {
    let unrecordable = |reason: String| CommandRejected::Unrecordable { reason };
    let text = encode(body).map_err(|e| unrecordable(e.to_string()))?;
    let back = decode(&text).map_err(|e| unrecordable(e.to_string()))?;
    if back == *body {
        Ok(())
    } else {
        Err(unrecordable(
            "the decoded event differs from the produced one".into(),
        ))
    }
}

/// Rebuilds the command that produced `body` (event `seq`).
fn envelope_of(body: &EventBody, seq: i64) -> Result<CommandEnvelope, ReplayError> {
    let actor = |by: &str| Some(ActorId::new(by));
    let sig = |s: &Option<SignatureDto>| s.as_ref().map(SignatureInput::from);
    let (actor, now, command) = match body {
        EventBody::SiteCreated { .. } => return Err(ReplayError::UnexpectedSiteCreated { seq }),
        EventBody::EngineUpgraded { .. } => {
            return Err(ReplayError::Inconsistent {
                seq,
                reason: "engine_upgraded is not a command".into(),
            });
        }
        EventBody::PacksActivated {
            by,
            packs,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::ActivatePacks {
                packs: packs.clone(),
                signature: sig(signature),
            },
        ),
        EventBody::RoleGranted {
            by,
            actor: a,
            role,
            now,
            ..
        } => (
            actor(by),
            *now,
            Command::GrantRole {
                actor: ActorId::new(a.clone()),
                role: RoleId::new(role.clone()),
            },
        ),
        EventBody::RoleRevoked {
            by,
            actor: a,
            role,
            now,
            ..
        } => (
            actor(by),
            *now,
            Command::RevokeRole {
                actor: ActorId::new(a.clone()),
                role: RoleId::new(role.clone()),
            },
        ),
        EventBody::AreaClosed {
            by,
            area,
            label,
            volume,
            window,
            now,
            ..
        } => (
            actor(by),
            *now,
            Command::CloseArea {
                area: ActivityId::new(area.clone()),
                label: label.clone(),
                volume: volume.clone(),
                window: window_of(seq, window)?,
            },
        ),
        EventBody::AreaReopened { by, area, now, .. } => (
            actor(by),
            *now,
            Command::ReopenArea {
                area: ActivityId::new(area.clone()),
            },
        ),
        EventBody::PermitCreated {
            by,
            permit,
            permit_type,
            holder,
            volume,
            window,
            systems,
            now,
            ..
        } => (
            actor(by),
            *now,
            Command::CreatePermit {
                permit: PermitId::new(permit.clone()),
                permit_type: permit_type.clone(),
                holder: ActorId::new(holder.clone()),
                volume: volume.clone(),
                window: window_of(seq, window)?,
                systems: systems.clone(),
            },
        ),
        EventBody::PermitTransitioned {
            by,
            permit,
            transition,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::Transition {
                permit: PermitId::new(permit.clone()),
                transition: Transition::from(transition),
                signature: sig(signature),
            },
        ),
        EventBody::ControlConfirmed {
            by,
            permit,
            control,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::ConfirmControl {
                permit: PermitId::new(permit.clone()),
                control: ControlKindId::new(control.clone()),
                signature: sig(signature),
            },
        ),
        EventBody::PermitOverridden {
            by,
            permit,
            reason,
            category,
            duration_minutes,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::Override {
                permit: PermitId::new(permit.clone()),
                reason: reason.clone(),
                category: category.clone(),
                duration_minutes: *duration_minutes,
                signature: sig(signature),
            },
        ),
        EventBody::Ticked { now, .. } => (None, *now, Command::Tick),
        EventBody::SystemDefined {
            by,
            system,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::DefineSystem {
                system: system.clone(),
                signature: sig(signature),
            },
        ),
        EventBody::SystemRetired {
            by,
            system,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::RetireSystem {
                system: SystemId::new(system.clone()),
                signature: sig(signature),
            },
        ),
        EventBody::IsolationPlanned {
            by,
            certificate,
            systems,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::PlanIsolation {
                certificate: CertificateId::new(certificate.clone()),
                systems: systems.iter().map(SystemId::new).collect(),
                signature: sig(signature),
            },
        ),
        EventBody::PointLocked {
            by,
            certificate,
            system,
            point,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::LockPoint {
                certificate: CertificateId::new(certificate.clone()),
                system: SystemId::new(system.clone()),
                point: PointId::new(point.clone()),
                signature: sig(signature),
            },
        ),
        EventBody::IsolationVerified {
            by,
            certificate,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::VerifyIsolation {
                certificate: CertificateId::new(certificate.clone()),
                signature: sig(signature),
            },
        ),
        EventBody::IsolationJoined {
            by,
            certificate,
            permit,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::JoinIsolation {
                certificate: CertificateId::new(certificate.clone()),
                permit: PermitId::new(permit.clone()),
                signature: sig(signature),
            },
        ),
        EventBody::IsolationLeft {
            by,
            certificate,
            permit,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::LeaveIsolation {
                certificate: CertificateId::new(certificate.clone()),
                permit: PermitId::new(permit.clone()),
                signature: sig(signature),
            },
        ),
        EventBody::IsolationRemoved {
            by,
            certificate,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::RemoveIsolation {
                certificate: CertificateId::new(certificate.clone()),
                signature: sig(signature),
            },
        ),
        EventBody::IsolationLost {
            by,
            certificate,
            reason,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::ReportIsolationLost {
                certificate: CertificateId::new(certificate.clone()),
                reason: reason.clone(),
                signature: sig(signature),
            },
        ),
        EventBody::GasTestRecorded {
            by,
            space,
            readings,
            instrument,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::RecordGasTest {
                space: SpaceId::new(space.clone()),
                readings: readings
                    .iter()
                    .map(|(g, r)| (GasId::new(g.clone()), *r))
                    .collect(),
                instrument: instrument.clone(),
                signature: sig(signature),
            },
        ),
        EventBody::GasReported {
            by,
            space,
            gases,
            note,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::ReportGas {
                space: SpaceId::new(space.clone()),
                gases: gases.iter().map(GasId::new).collect(),
                note: note.clone(),
                signature: sig(signature),
            },
        ),
        EventBody::TrainingRecorded {
            by,
            actor: trainee,
            course,
            passed_on,
            expires_on,
            certificate_sha256,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::RecordTraining {
                actor: ActorId::new(trainee.clone()),
                course: CourseId::new(course.clone()),
                passed_on: *passed_on,
                expires_on: *expires_on,
                certificate_sha256: certificate_sha256.clone(),
                signature: sig(signature),
            },
        ),
        EventBody::TrainingWithdrawn {
            by,
            record,
            reason_sha256,
            now,
            signature,
            ..
        } => (
            actor(by),
            *now,
            Command::WithdrawTraining {
                record: TrainingRecordId::new(record.clone()),
                reason_sha256: reason_sha256.clone(),
                signature: sig(signature),
            },
        ),
        EventBody::CheckRecorded {
            by,
            work_type,
            volume,
            window,
            now,
            ..
        } => (
            actor(by),
            *now,
            Command::Check {
                work_type: WorkTypeId::new(work_type.clone()),
                volume: volume.clone(),
                window: window_of(seq, window)?,
            },
        ),
    };
    Ok(CommandEnvelope {
        actor,
        now,
        command,
    })
}

impl SiteState {
    /// Builds the initial state from a `SiteCreated` body (event 1).
    pub fn create(
        body: &EventBody,
        resolver: &dyn SourceResolver,
    ) -> Result<SiteState, ReplayError> {
        let EventBody::SiteCreated {
            engine_version,
            packs,
            admins,
            ..
        } = body
        else {
            return Err(ReplayError::NotSiteCreated);
        };
        check_segment_engine(engine_version)?;
        let mut state = SiteState::base(body, packs, resolver, 1, engine_version)?;
        for admin in admins {
            state
                .roles
                .grant(ActorId::new(admin.clone()), RoleId::new(SITE_ADMIN));
        }
        Ok(state)
    }

    /// [`SiteState::create`] for a site being created now, not replayed:
    /// its site model must also meet the rules only new sites must
    /// ([`SiteModel::check_new_site`]: no ',' or ':' in a space id, which
    /// would corrupt recorded `atmosphere-unsafe` reason codes).
    pub fn create_new(
        body: &EventBody,
        resolver: &dyn SourceResolver,
    ) -> Result<SiteState, ReplayError> {
        let state = SiteState::create(body, resolver)?;
        state.runtime.model.check_new_site()?;
        Ok(state)
    }

    /// The state described by `SiteCreated` (`body`) with pack set `pins`
    /// (resolved as event `seq`), engine `engine`, no roles and nothing on
    /// site.
    fn base(
        body: &EventBody,
        pins: &[PackPin],
        resolver: &dyn SourceResolver,
        seq: i64,
        engine: &str,
    ) -> Result<SiteState, ReplayError> {
        let EventBody::SiteCreated {
            site,
            site_model_toml,
            vocabulary_toml,
            admins,
            ..
        } = body
        else {
            return Err(ReplayError::NotSiteCreated);
        };
        let model = SiteModel::from_toml_str("site_model.toml", site_model_toml)?;
        if model.site.as_str() != site {
            return Err(ReplayError::SiteMismatch {
                site: site.clone(),
                model: model.site.as_str().to_string(),
            });
        }
        if admins.is_empty() {
            return Err(ReplayError::NoAdmins);
        }
        let vocabulary = load_vocabulary_from_str("vocabulary.toml", vocabulary_toml)?;
        let loaded = pins
            .iter()
            .map(|pin| load_pinned(pin, resolver, seq))
            .collect::<Result<Vec<_>, _>>()?;
        let signing = loaded.iter().flat_map(effects::signing_of).collect();
        let set = pack_set(loaded, &vocabulary)?;
        let mut runtime = SiteRuntime::new(model, set)?;
        runtime.take_recheck_log();
        Ok(SiteState {
            site: SiteId::new(site.clone()),
            runtime,
            roles: RoleBook::default(),
            packs: pins.to_vec(),
            last_now: None,
            seq: 1,
            engine: engine.to_string(),
            vocabulary,
            pack_history: effects::history_with(&[], pins),
            signing,
            created: Arc::new(body.clone()),
        })
    }

    /// Loads the checkpoint of the `EngineUpgraded` event `upgrade` (event
    /// `seq`) of the site created by `created`. The checkpoint must be well
    /// formed (see [`crate::effects`]), its pins must resolve and hash-check,
    /// and its `seq`, `last_now` and engine must be the event's.
    pub fn from_checkpoint(
        created: &EventBody,
        upgrade: &EventBody,
        seq: i64,
        resolver: &dyn SourceResolver,
    ) -> Result<SiteState, ReplayError> {
        let inconsistent = |reason: String| ReplayError::Inconsistent { seq, reason };
        let EventBody::EngineUpgraded {
            to,
            now,
            checkpoint,
            ..
        } = upgrade
        else {
            return Err(inconsistent("not an engine_upgraded event".into()));
        };
        if checkpoint.seq != seq || checkpoint.last_now != Some(*now) || checkpoint.engine != *to {
            return Err(inconsistent(
                "checkpoint seq, time or engine differ from its event".into(),
            ));
        }
        check_segment_engine(to)?;
        let mut state = SiteState::base(created, &checkpoint.packs, resolver, seq, to)?;
        state.seq = seq;
        state.last_now = Some(*now);
        effects::fill_checkpoint(&mut state, checkpoint, resolver, seq)?;
        Ok(state)
    }

    /// The checkpoint of the current state (what `EngineUpgraded` records).
    pub fn checkpoint(&self) -> Snapshot {
        effects::snapshot(self)
    }

    /// The engine named by the latest `SiteCreated` or `EngineUpgraded`.
    pub fn effective_engine(&self) -> &str {
        &self.engine
    }

    /// Whether the effective engine is older than the running one. False for
    /// an unknown engine, which `create` refuses, so no built state has one.
    pub fn needs_upgrade(&self) -> bool {
        engine_order(&self.engine, ENGINE_VERSION) == Some(std::cmp::Ordering::Less)
    }

    /// Moves the site to the running engine: re-checks every live permit
    /// under it (the site-wide re-check of pack activation and ticks, so a
    /// permit the engine now refuses is suspended) and returns the
    /// `EngineUpgraded` event to record. Advances `seq` and `last_now`.
    /// Rejected, changing nothing, when the site is already on the running
    /// engine, `now` is earlier than the last command time or outside the
    /// recordable years, or the event cannot be recorded faithfully.
    pub fn upgrade(
        &mut self,
        now: Timestamp,
        resolver: &dyn SourceResolver,
    ) -> Result<EventBody, CommandRejected> {
        if !self.needs_upgrade() {
            return Err(invalid(format!(
                "site is on engine {}; no upgrade to {ENGINE_VERSION} is needed",
                self.engine
            )));
        }
        self.upgrade_checked(now, ENGINE_VERSION, resolver)
    }

    /// **Test-only** (feature `test-engine-variant`): records an upgrade to
    /// the known engine `to`, newer than the effective one and not breaking
    /// (an exact hop, as a release between two others would have recorded
    /// it). Like [`SiteState::upgrade`] otherwise.
    #[cfg(feature = "test-engine-variant")]
    pub fn upgrade_to(
        &mut self,
        now: Timestamp,
        to: &str,
        resolver: &dyn SourceResolver,
    ) -> Result<EventBody, CommandRejected> {
        let newer = engine_order(&self.engine, to) == Some(std::cmp::Ordering::Less);
        if !newer || !matches!(engine_replay(to), Some(Replay::Exact | Replay::Current)) {
            return Err(invalid(format!("no upgrade from {} to {to}", self.engine)));
        }
        self.upgrade_checked(now, to, resolver)
    }

    /// Upgrades a copy to engine `to`, which replaces `self` only once the
    /// produced event is known to decode back to itself.
    fn upgrade_checked(
        &mut self,
        now: Timestamp,
        to: &str,
        resolver: &dyn SourceResolver,
    ) -> Result<EventBody, CommandRejected> {
        let mut next = self.clone();
        let body = next.upgrade_inner(now, to, resolver)?;
        ensure_recordable(&body)?;
        *self = next;
        Ok(body)
    }

    /// Re-checks every live permit and records the move to engine `to`.
    fn upgrade_inner(
        &mut self,
        now: Timestamp,
        to: &str,
        resolver: &dyn SourceResolver,
    ) -> Result<EventBody, CommandRejected> {
        check_time("upgrade time", now)?;
        if let Some(last) = self.last_now
            && now < last
        {
            return Err(CommandRejected::TimeWentBackwards { last, now });
        }
        self.runtime.take_recheck_log();
        self.runtime.recheck_all(now);
        let rechecks = self.rechecks();
        let from = std::mem::replace(&mut self.engine, to.to_string());
        self.last_now = Some(now);
        self.seq += 1;
        let body = EventBody::EngineUpgraded {
            from,
            to: to.to_string(),
            now,
            rechecks,
            checkpoint: effects::snapshot(self),
        };
        // The checkpoint must load back, through the path a breaking engine
        // opens the site by, into exactly this state: refused now, at write
        // time, rather than found at read time.
        let unrecordable = |reason: String| CommandRejected::Unrecordable { reason };
        let reloaded = SiteState::from_checkpoint(&self.created, &body, self.seq, resolver)
            .map_err(|e| unrecordable(format!("the checkpoint does not load: {e}")))?;
        if !reloaded.same_state(self) {
            return Err(unrecordable(
                "the checkpoint does not load back into the upgraded state".into(),
            ));
        }
        Ok(body)
    }

    /// Replays a recorded `EngineUpgraded`: it must follow from the
    /// effective engine to a newer one the running engine replays (itself or
    /// an exact one), and re-executing the upgrade must reproduce it.
    fn apply_upgrade(
        &mut self,
        body: &EventBody,
        resolver: &dyn SourceResolver,
    ) -> Result<(), ReplayError> {
        let seq = self.seq + 1;
        let EventBody::EngineUpgraded { from, to, now, .. } = body else {
            return Err(ReplayError::Inconsistent {
                seq,
                reason: "not an engine_upgraded event".into(),
            });
        };
        let inconsistent = |reason: String| ReplayError::Inconsistent { seq, reason };
        if *from != self.engine {
            return Err(inconsistent(format!(
                "upgrade from engine {from}, but the site is on engine {}",
                self.engine
            )));
        }
        if check_segment_engine(to)? == Replay::Breaking {
            // Its re-checks were decided by an engine this build cannot
            // re-run, and the event records no effects.
            return Err(inconsistent(format!(
                "upgrade to breaking engine {to} cannot be applied"
            )));
        }
        if engine_order(from, to) != Some(std::cmp::Ordering::Less) {
            return Err(inconsistent(format!(
                "engine {to} is not newer than engine {from}"
            )));
        }
        let produced = self
            .upgrade_inner(*now, to, resolver)
            .map_err(|source| ReplayError::Rejected { seq, source })?;
        let expected = encode(body)?;
        let produced = encode(&produced)?;
        if expected != produced {
            return Err(ReplayError::Divergence {
                seq,
                expected,
                produced,
            });
        }
        // The same predicates a loaded checkpoint must meet, so opening
        // from an earlier start never checks less than loading it would.
        effects::check_state(self).map_err(inconsistent)
    }

    /// Executes one command. Rejections produce no event and change
    /// nothing; every other command (including failed ones) produces exactly
    /// one event body, advances `seq` and sets `last_now`.
    ///
    /// The command runs on a copy of the state, which replaces `self` only
    /// once the produced body is known to decode back to itself
    /// (`Unrecordable` otherwise): every returned body can be replayed.
    ///
    /// The effects guard (see [`SiteState::execute_guarded`]) may object to a
    /// command's recorded effects; a command that increases risk is then
    /// refused (`Unrecordable`), one that reduces it is recorded anyway and
    /// the objection is logged at error level. Callers that need the
    /// objection itself (the server) use `execute_guarded`.
    pub fn execute(
        &mut self,
        env: CommandEnvelope,
        resolver: &dyn SourceResolver,
    ) -> Result<EventBody, CommandRejected> {
        self.execute_guarded(env, resolver).map(|(body, _)| body)
    }

    /// [`SiteState::execute`], also returning the effects guard's objection
    /// when a risk-reducing command was recorded despite it.
    ///
    /// The guard requires that the recorded `effects` alone rebuild exactly
    /// the state the command produced, or a later breaking upgrade could not
    /// open the log. When it objects:
    /// - a command that increases risk (approve, issue, resume, extend,
    ///   override, activate packs, grant role, ...) is refused with
    ///   `Unrecordable`, as before;
    /// - a command that reduces risk ([`reduces_risk`]: suspend, reject,
    ///   cancel, complete, close, close area, revoke role, ticks) is
    ///   **never refused**: stopping work and expiring authority must always
    ///   be possible. The event is recorded, the objection is logged at
    ///   error level and returned as `Some(reason)`. Such an event may make a
    ///   future breaking open of this site fail closed until repaired
    ///   (hazard log H21, residual 8).
    pub fn execute_guarded(
        &mut self,
        env: CommandEnvelope,
        resolver: &dyn SourceResolver,
    ) -> Result<(EventBody, Option<String>), CommandRejected> {
        self.execute_explained(env, resolver)
            .map(|e| (e.body, e.guard_objection))
    }

    /// [`SiteState::execute_guarded`], also returning the details of a
    /// training refusal (`TrainingNotCurrent` names the role and its
    /// courses, `HolderTrainingNotCurrent` the courses), which the recorded
    /// outcome names only.
    pub fn execute_explained(
        &mut self,
        env: CommandEnvelope,
        resolver: &dyn SourceResolver,
    ) -> Result<Explained, CommandRejected> {
        TRAINING_REFUSAL.with(|noted| noted.borrow_mut().take());
        let result = self.execute_checked(env, resolver);
        let noted = TRAINING_REFUSAL.with(|noted| noted.borrow_mut().take());
        let (body, guard_objection) = result?;
        // Only the refusal the outcome names (a command may meet several).
        let refusal = noted.filter(|r| {
            matches!(effects::outcome_of(&body), Some(OutcomeDto::Error { error }) if error == r.error())
        });
        Ok(Explained {
            body,
            guard_objection,
            refusal,
        })
    }

    fn execute_checked(
        &mut self,
        env: CommandEnvelope,
        resolver: &dyn SourceResolver,
    ) -> Result<(EventBody, Option<String>), CommandRejected> {
        if self.needs_upgrade() {
            // A site never takes a write from a newer engine than the one
            // its last segment names: it must be upgraded first (replay
            // goes through `apply`, which is unaffected).
            return Err(invalid(format!(
                "site is on engine {}; upgrade it to {ENGINE_VERSION} first",
                self.engine
            )));
        }
        let command = env.command.clone();
        let mut next = self.clone();
        let body = next
            .execute_inner(env, resolver, false)
            .map_err(|r| match r {
                Refusal::Rejected(c) => c,
                Refusal::Unavailable(u) => CommandRejected::PackUnavailable {
                    reason: u.error.to_string(),
                    pin: u.pin,
                },
            })?;
        ensure_recordable(&body)?;
        let reducing = reduces_risk(&command, body.effects());
        let mut objection = None;
        if body.effects().is_some() {
            // The recorded effects alone must rebuild exactly this state,
            // or a later breaking upgrade could not open the log.
            let mut probe = self.clone();
            let reason = match probe.apply_recorded(&body, self.seq + 1, resolver) {
                Err(e) => Some(format!("the recorded effects are refused: {e}")),
                Ok(()) if !probe.same_state(&next) => {
                    Some("the recorded effects do not rebuild the resulting state".into())
                }
                Ok(()) => None,
            };
            #[cfg(feature = "test-guard-fault")]
            let reason = if FORCE_GUARD_OBJECTION.with(std::cell::Cell::get) {
                Some("forced guard objection (test seam)".to_string())
            } else {
                reason
            };
            if let Some(reason) = reason {
                if !reducing {
                    return Err(CommandRejected::Unrecordable { reason });
                }
                tracing::error!(
                    site = %self.site,
                    seq = self.seq + 1,
                    kind = body.kind(),
                    %reason,
                    "the effects guard objects to a risk-reducing command; recording it anyway \
                     (a future breaking engine may fail to open this site until it is repaired)"
                );
                objection = Some(reason);
            }
        }
        *self = next;
        Ok((body, objection))
    }

    /// `replaying`: re-executing a recorded event (see `apply`).
    fn execute_inner(
        &mut self,
        env: CommandEnvelope,
        resolver: &dyn SourceResolver,
        replaying: bool,
    ) -> Result<EventBody, Refusal> {
        validate_input(&env).map_err(Refusal::Rejected)?;
        if !replaying {
            check_reserved_ids(&env.command).map_err(Refusal::Rejected)?;
        }
        let CommandEnvelope {
            actor,
            now,
            command,
        } = env;
        if let Some(last) = self.last_now
            && now < last
        {
            return Err(Refusal::Rejected(CommandRejected::TimeWentBackwards {
                last,
                now,
            }));
        }
        let before = records_effects(&self.engine).then(|| Before::of(self));
        let mut body = match command {
            Command::Tick => self.tick(now),
            command => {
                let by = actor.ok_or(Refusal::Rejected(CommandRejected::MissingActor))?;
                // Packs are obtained before anything changes, and for every
                // actor before authorisation: an unavailable pack rejects the
                // command without an event, so a recorded activation (even a
                // forbidden one) only names packs obtainable as pinned. On
                // replay a non-admin's activation is not resolved again: its
                // outcome (`Forbidden`) does not depend on the sources, and
                // the store loads no pins from forbidden activations.
                let loaded = match &command {
                    Command::ActivatePacks { packs, .. }
                        if !replaying || self.roles.has(&by, SITE_ADMIN) =>
                    {
                        Some(
                            load_all(packs, resolver, self.seq + 1)
                                .map_err(Refusal::Unavailable)?,
                        )
                    }
                    _ => None,
                };
                self.run(by, now, command, loaded)
            }
        };
        // Nothing performed by this command may leak into the next event.
        self.runtime.take_recheck_log();
        self.last_now = Some(now);
        self.seq += 1;
        if let Some(before) = before {
            let produced = effects::compute(&before, self, &body);
            if let Some(slot) = body.effects_slot() {
                *slot = Some(produced);
            }
        }
        Ok(body)
    }

    /// Re-executes the command recorded in `body` and requires the produced
    /// event to encode identically. An unavailable or altered pinned pack is
    /// a `ReplayError` (`Resolve`, `PackHashMismatch`, `PackPinMismatch`),
    /// never a divergence. On error the state may be partially advanced and
    /// must be discarded.
    pub fn apply(
        &mut self,
        body: &EventBody,
        resolver: &dyn SourceResolver,
    ) -> Result<(), ReplayError> {
        if matches!(body, EventBody::EngineUpgraded { .. }) {
            return self.apply_upgrade(body, resolver);
        }
        let seq = self.seq + 1;
        if engine_replay(&self.engine) == Some(Replay::Breaking) {
            return self.apply_recorded(body, seq, resolver);
        }
        let env = envelope_of(body, seq)?;
        let produced = self
            .execute_inner(env, resolver, true)
            .map_err(|r| match r {
                Refusal::Rejected(source) => ReplayError::Rejected { seq, source },
                Refusal::Unavailable(u) => u.error,
            })?;
        let expected = encode(body)?;
        let produced = encode(&produced)?;
        if expected != produced {
            return Err(ReplayError::Divergence {
                seq,
                expected,
                produced,
            });
        }
        Ok(())
    }

    /// What this build would produce for the command recorded in `body`
    /// (the next event), without advancing the state. Used by `recheck`.
    fn reexecute(
        &self,
        body: &EventBody,
        resolver: &dyn SourceResolver,
    ) -> Result<EventBody, ReplayError> {
        let seq = self.seq + 1;
        let env = envelope_of(body, seq)?;
        self.clone()
            .execute_inner(env, resolver, true)
            .map_err(|r| match r {
                Refusal::Rejected(source) => ReplayError::Rejected { seq, source },
                Refusal::Unavailable(u) => u.error,
            })
    }

    /// Applies event `seq` from its recorded `effects` alone, as for a
    /// segment of a breaking older engine: no decision logic, lifecycle
    /// rule or re-check runs. Pinned packs of an activation are resolved
    /// and hash-checked as on any replay. The event must be consistent with
    /// the state (see [`crate::effects`]), otherwise
    /// `Inconsistent { seq, reason }`; an event of a kind that has effects
    /// but records none is `Inconsistent` with reason [`NO_EFFECTS`].
    /// `CheckRecorded` changes nothing but `seq` and the command time. On
    /// error `self` is unchanged.
    pub fn apply_recorded(
        &mut self,
        body: &EventBody,
        seq: i64,
        resolver: &dyn SourceResolver,
    ) -> Result<(), ReplayError> {
        let inconsistent = |reason: String| ReplayError::Inconsistent { seq, reason };
        if seq != self.seq + 1 {
            return Err(inconsistent(format!(
                "event {seq} does not follow event {}",
                self.seq
            )));
        }
        let now = match body {
            EventBody::SiteCreated { .. } => {
                return Err(ReplayError::UnexpectedSiteCreated { seq });
            }
            EventBody::EngineUpgraded { .. } => {
                return Err(inconsistent(
                    "engine_upgraded is never applied as recorded".into(),
                ));
            }
            other => other
                .now()
                .ok_or_else(|| inconsistent("event without a command time".into()))?,
        };
        if let Some(last) = self.last_now
            && now < last
        {
            return Err(inconsistent(format!(
                "command time {now} is before the previous {last}"
            )));
        }
        let mut next = self.clone();
        if !matches!(body, EventBody::CheckRecorded { .. }) {
            let recorded = body
                .effects()
                .ok_or_else(|| inconsistent(NO_EFFECTS.into()))?;
            effects::apply(&mut next, body, recorded, resolver, seq)?;
        }
        next.last_now = Some(now);
        next.seq = seq;
        *self = next;
        Ok(())
    }

    /// Whether two states are the same site state: pins, roles, permits,
    /// activities (with effects and reach), the isolation book and the
    /// systems it holds, the gas book, the training records, command time,
    /// `seq` and engine.
    /// The engine, pack set and spatial index are derived from these.
    pub fn same_state(&self, other: &SiteState) -> bool {
        self.site == other.site
            && self.packs == other.packs
            && self.roles == other.roles
            && self.last_now == other.last_now
            && self.seq == other.seq
            && self.engine == other.engine
            && self.signing == other.signing
            && self.pack_history == other.pack_history
            && self
                .runtime
                .permits
                .permits()
                .eq(other.runtime.permits.permits())
            && self
                .runtime
                .site
                .activities()
                .eq(other.runtime.site.activities())
            && self.runtime.isolations == other.runtime.isolations
            && self.runtime.site.held_systems() == other.runtime.site.held_systems()
            && self.runtime.gas == other.runtime.gas
            && self.runtime.competency == other.runtime.competency
    }

    fn rechecks(&mut self) -> Vec<RecheckDto> {
        self.runtime
            .take_recheck_log()
            .iter()
            .map(RecheckDto::from)
            .collect()
    }

    /// Why the signature of a signable command is not valid, `None` if it
    /// is: it must be present (`SignatureRequired`), name exactly the active
    /// packs' statement for `action` by id, version and text hash
    /// (`StatementMismatch`, also when the packs define none), and its
    /// re-authentication must lie in `[now - 120 s, now]`
    /// (`ReauthenticationStale`). Checked before authorisation; an invalid
    /// signature changes nothing.
    fn signature_error(
        &self,
        action: SignableAction,
        signature: Option<&SignatureInput>,
        now: Timestamp,
    ) -> Option<&'static str> {
        let Some(sig) = signature else {
            return Some("SignatureRequired");
        };
        let matches = self
            .runtime
            .site
            .packs()
            .statement(action)
            .is_some_and(|(_, s)| {
                s.id == sig.statement_id
                    && s.version == sig.statement_version
                    && statement_hash(&s.text) == sig.statement_hash
            });
        if !matches {
            return Some("StatementMismatch");
        }
        let fresh = now
            .checked_sub_signed(chrono::TimeDelta::seconds(REAUTHENTICATION_WINDOW_SECS))
            .is_some_and(|earliest| earliest <= sig.reauthenticated_at)
            && sig.reauthenticated_at <= now;
        if !fresh {
            return Some("ReauthenticationStale");
        }
        None
    }

    /// The context of `by` acting at `now` (competency design §5.3): its
    /// granted roles from the role book, usable when their courses are
    /// current in the training records (see [`SiteRuntime::actor_context`]).
    pub fn ctx(&self, by: &ActorId, now: Timestamp) -> ActorContext {
        self.runtime.actor_context(by, self.roles.roles_of(by), now)
    }

    /// The pack set activating `pins` would install, loaded and checked as
    /// an activation loads it (for previews; nothing changes).
    pub fn pack_set_of(
        &self,
        pins: &[PackPin],
        resolver: &dyn SourceResolver,
    ) -> Result<PackSet, ReplayError> {
        let packs = pins
            .iter()
            .map(|pin| load_pinned(pin, resolver, self.seq))
            .collect::<Result<Vec<_>, _>>()?;
        pack_set(packs, &self.vocabulary)
    }

    fn tick(&mut self, now: Timestamp) -> EventBody {
        let r = self.runtime.tick(now);
        let changed = match &r {
            Ok(ids) => ids.iter().map(|id| id.as_str().to_string()).collect(),
            Err(_) => Vec::new(),
        };
        EventBody::Ticked {
            now,
            changed,
            outcome: outcome(&r),
            rechecks: self.rechecks(),
            effects: None,
        }
    }

    fn activate(
        &mut self,
        pins: &[PackPin],
        loaded: Result<Vec<Pack>, ReplayError>,
        now: Timestamp,
    ) -> OutcomeDto {
        let result = loaded.and_then(|packs| {
            let signing: Vec<_> = packs.iter().flat_map(effects::signing_of).collect();
            let set = pack_set(packs, &self.vocabulary)?;
            self.runtime.activate_packs(set, now)?;
            Ok(signing)
        });
        match result {
            Ok(signing) => {
                self.packs = pins.to_vec();
                self.pack_history = effects::history_with(&self.pack_history, pins);
                self.signing.extend(signing);
                OutcomeDto::Ok
            }
            Err(e) => error(&activation_error(&e)),
        }
    }

    fn revoke(&mut self, actor: &ActorId, role: &RoleId) -> OutcomeDto {
        if role.as_str() == SITE_ADMIN
            && self.roles.has(actor, SITE_ADMIN)
            && self.roles.holders(SITE_ADMIN) <= 1
        {
            return error("LastAdmin");
        }
        self.roles.revoke(actor, role);
        OutcomeDto::Ok
    }

    fn run(
        &mut self,
        by: ActorId,
        now: Timestamp,
        command: Command,
        loaded: Option<Result<Vec<Pack>, ReplayError>>,
    ) -> EventBody {
        let forbidden = || error("Forbidden");
        let admin = self.roles.has(&by, SITE_ADMIN);
        let by_name = by.as_str().to_string();
        let unsigned = command
            .signable_action()
            .and_then(|action| self.signature_error(action, command.signature(), now));
        let recorded = command.signature().map(SignatureDto::from);
        match command {
            Command::ActivatePacks { packs, .. } => {
                let outcome = match (unsigned, loaded) {
                    (Some(e), _) => error(e),
                    (None, Some(loaded)) if admin => self.activate(&packs, loaded, now),
                    _ => forbidden(),
                };
                EventBody::PacksActivated {
                    by: by_name,
                    packs,
                    now,
                    outcome,
                    rechecks: self.rechecks(),
                    signature: recorded,
                    effects: None,
                }
            }
            Command::GrantRole { actor, role } => {
                let outcome = if admin {
                    self.roles.grant(actor.clone(), role.clone());
                    OutcomeDto::Ok
                } else {
                    forbidden()
                };
                EventBody::RoleGranted {
                    by: by_name,
                    actor: actor.as_str().to_string(),
                    role: role.as_str().to_string(),
                    now,
                    outcome,
                    effects: None,
                }
            }
            Command::RevokeRole { actor, role } => {
                let outcome = if admin {
                    self.revoke(&actor, &role)
                } else {
                    forbidden()
                };
                EventBody::RoleRevoked {
                    by: by_name,
                    actor: actor.as_str().to_string(),
                    role: role.as_str().to_string(),
                    now,
                    outcome,
                    effects: None,
                }
            }
            Command::CloseArea {
                area,
                label,
                volume,
                window,
            } => {
                let ctx = self.ctx(&by, now);
                let outcome = if let Err(e) = self.runtime.may_close_area(&ctx) {
                    refused(&e)
                } else {
                    outcome(&self.runtime.close_area(
                        area.clone(),
                        label.clone(),
                        volume.clone(),
                        window,
                        now,
                    ))
                };
                EventBody::AreaClosed {
                    by: by_name,
                    area: area.as_str().to_string(),
                    label,
                    volume,
                    window: WindowDto::from(&window),
                    now,
                    outcome,
                    rechecks: self.rechecks(),
                    effects: None,
                }
            }
            Command::ReopenArea { area } => {
                let ctx = self.ctx(&by, now);
                let outcome = match self.runtime.may_reopen_area(&ctx) {
                    Ok(()) => outcome(&self.runtime.reopen_area(&area, now)),
                    Err(e) => refused(&e),
                };
                EventBody::AreaReopened {
                    by: by_name,
                    area: area.as_str().to_string(),
                    now,
                    outcome,
                    rechecks: self.rechecks(),
                    effects: None,
                }
            }
            Command::CreatePermit {
                permit,
                permit_type,
                holder,
                volume,
                window,
                systems,
            } => {
                let r = self.runtime.permit_create(
                    permit.clone(),
                    &permit_type,
                    holder.clone(),
                    volume.clone(),
                    window,
                    systems.clone(),
                );
                EventBody::PermitCreated {
                    by: by_name,
                    permit: permit.as_str().to_string(),
                    permit_type,
                    holder: holder.as_str().to_string(),
                    volume,
                    window: WindowDto::from(&window),
                    systems,
                    now,
                    outcome: outcome(&r),
                    effects: None,
                }
            }
            Command::Transition {
                permit, transition, ..
            } => {
                let dto = TransitionDto::from(&transition);
                if let Some(e) = unsigned {
                    return EventBody::PermitTransitioned {
                        by: by_name,
                        permit: permit.as_str().to_string(),
                        transition: dto,
                        now,
                        outcome: error(e),
                        decision: None,
                        rechecks: self.rechecks(),
                        signature: recorded,
                        left: Vec::new(),
                        effects: None,
                    };
                }
                let ctx = self.ctx(&by, now);
                let gated = matches!(
                    transition,
                    Transition::Approve | Transition::Issue | Transition::Resume
                );
                let r = self
                    .runtime
                    .permit_transition_leaving(&ctx, &permit, transition, now);
                let left = match &r {
                    Ok(o) => o.left.iter().map(|c| c.as_str().to_string()).collect(),
                    Err(_) => Vec::new(),
                };
                let r = r.map(|o| o.state);
                let decision = if !gated {
                    None
                } else if let Err(RuntimeError::Permit(PermitError::Blocked(d))) = &r {
                    // A blocked gate does not update `last_decision`; record
                    // the decision that blocked it.
                    Some(DecisionDto::from(d))
                } else if r.is_err() {
                    // Any other failure produced no decision: never show a
                    // stale `last_decision` as this command's.
                    None
                } else {
                    self.runtime
                        .permits
                        .get(&permit)
                        .and_then(|p| p.last_decision.as_ref())
                        .map(DecisionDto::from)
                };
                let outcome = match &r {
                    Ok(state) => OutcomeDto::State {
                        state: state_name(state).to_string(),
                    },
                    Err(e) => refused(e),
                };
                EventBody::PermitTransitioned {
                    by: by_name,
                    permit: permit.as_str().to_string(),
                    transition: dto,
                    now,
                    outcome,
                    decision,
                    rechecks: self.rechecks(),
                    signature: recorded,
                    left,
                    effects: None,
                }
            }
            Command::ConfirmControl {
                permit, control, ..
            } => {
                let outcome = match unsigned {
                    Some(e) => error(e),
                    None => {
                        let ctx = self.ctx(&by, now);
                        outcome(&self.runtime.confirm_control(&ctx, &permit, &control, now))
                    }
                };
                EventBody::ControlConfirmed {
                    by: by_name,
                    permit: permit.as_str().to_string(),
                    control: control.as_str().to_string(),
                    now,
                    outcome,
                    signature: recorded,
                    effects: None,
                }
            }
            Command::Override {
                permit,
                reason,
                category,
                duration_minutes,
                ..
            } => {
                let outcome = match unsigned {
                    Some(e) => error(e),
                    None => {
                        let ctx = self.ctx(&by, now);
                        match self.runtime.override_permit(
                            &ctx,
                            &permit,
                            reason.clone(),
                            category.clone(),
                            duration_minutes,
                            now,
                        ) {
                            Ok(state) => OutcomeDto::State {
                                state: state_name(&state).to_string(),
                            },
                            Err(e) => refused(&e),
                        }
                    }
                };
                EventBody::PermitOverridden {
                    by: by_name,
                    permit: permit.as_str().to_string(),
                    reason,
                    category,
                    duration_minutes,
                    now,
                    outcome,
                    signature: recorded,
                    rechecks: self.rechecks(),
                    effects: None,
                }
            }
            Command::Check {
                work_type,
                volume,
                window,
            } => {
                let d = self.runtime.check(&work_type, volume.clone(), window, now);
                EventBody::CheckRecorded {
                    by: by_name,
                    work_type: work_type.as_str().to_string(),
                    volume,
                    window: WindowDto::from(&window),
                    now,
                    decision: DecisionDto::from(&d),
                }
            }
            Command::Tick => self.tick(now),
            command @ (Command::DefineSystem { .. }
            | Command::RetireSystem { .. }
            | Command::PlanIsolation { .. }
            | Command::LockPoint { .. }
            | Command::VerifyIsolation { .. }
            | Command::JoinIsolation { .. }
            | Command::LeaveIsolation { .. }
            | Command::RemoveIsolation { .. }
            | Command::ReportIsolationLost { .. }) => {
                self.run_isolation(&by, now, command, unsigned)
            }
            Command::RecordGasTest {
                space,
                readings,
                instrument,
                ..
            } => {
                let r = match unsigned {
                    Some(e) => Err(error(e)),
                    None => {
                        let ctx = self.ctx(&by, now);
                        self.runtime
                            .record_gas_test(
                                &ctx,
                                &space,
                                readings.clone(),
                                instrument.clone(),
                                now,
                            )
                            .map_err(|e| refused(&e))
                    }
                };
                let (outcome, test) = match r {
                    Ok(id) => (OutcomeDto::Ok, Some(id.as_str().to_string())),
                    Err(o) => (o, None),
                };
                EventBody::GasTestRecorded {
                    by: by_name,
                    space: space.as_str().to_string(),
                    readings: readings
                        .iter()
                        .map(|(g, r)| (g.as_str().to_string(), *r))
                        .collect(),
                    instrument,
                    test,
                    now,
                    outcome,
                    rechecks: self.rechecks(),
                    signature: recorded,
                    effects: None,
                }
            }
            Command::ReportGas {
                space, gases, note, ..
            } => {
                let r = match unsigned {
                    Some(e) => Err(error(e)),
                    None => {
                        let ctx = self.ctx(&by, now);
                        self.runtime
                            .report_gas(&ctx, &space, gases.clone(), note.clone(), now)
                            .map_err(|e| refused(&e))
                    }
                };
                let (outcome, report) = match r {
                    Ok(id) => (OutcomeDto::Ok, Some(id.as_str().to_string())),
                    Err(o) => (o, None),
                };
                EventBody::GasReported {
                    by: by_name,
                    space: space.as_str().to_string(),
                    gases: gases.iter().map(|g| g.as_str().to_string()).collect(),
                    note,
                    report,
                    now,
                    outcome,
                    rechecks: self.rechecks(),
                    signature: recorded,
                    effects: None,
                }
            }
            Command::RecordTraining {
                actor,
                course,
                passed_on,
                expires_on,
                certificate_sha256,
                ..
            } => {
                let r = match unsigned {
                    Some(e) => Err(error(e)),
                    None => {
                        let ctx = self.ctx(&by, now);
                        self.runtime
                            .record_training(
                                &ctx,
                                &actor,
                                &course,
                                passed_on,
                                expires_on,
                                certificate_sha256.clone(),
                                now,
                            )
                            .map_err(|e| refused(&e))
                    }
                };
                let (outcome, record) = match r {
                    Ok(id) => (OutcomeDto::Ok, Some(id.as_str().to_string())),
                    Err(o) => (o, None),
                };
                EventBody::TrainingRecorded {
                    by: by_name,
                    actor: actor.as_str().to_string(),
                    course: course.as_str().to_string(),
                    passed_on,
                    expires_on,
                    certificate_sha256,
                    record,
                    now,
                    outcome,
                    signature: recorded,
                    effects: None,
                }
            }
            Command::WithdrawTraining {
                record,
                reason_sha256,
                ..
            } => {
                let outcome = match unsigned {
                    Some(e) => error(e),
                    None => {
                        let ctx = self.ctx(&by, now);
                        outcome(&self.runtime.withdraw_training(
                            &ctx,
                            &record,
                            reason_sha256.clone(),
                            now,
                        ))
                    }
                };
                EventBody::TrainingWithdrawn {
                    by: by_name,
                    record: record.as_str().to_string(),
                    reason_sha256,
                    now,
                    outcome,
                    signature: recorded,
                    effects: None,
                }
            }
        }
    }

    /// Executes an isolation command (signature already checked:
    /// `unsigned` is why it is not valid, if it is not).
    fn run_isolation(
        &mut self,
        by: &ActorId,
        now: Timestamp,
        command: Command,
        unsigned: Option<&'static str>,
    ) -> EventBody {
        let ctx = self.ctx(by, now);
        let recorded = command.signature().map(SignatureDto::from);
        let by_name = by.as_str().to_string();
        let perform =
            |state: &mut SiteState, f: &dyn Fn(&mut SiteRuntime) -> Result<(), RuntimeError>| {
                match unsigned {
                    Some(e) => error(e),
                    None => outcome(&f(&mut state.runtime)),
                }
            };
        macro_rules! event {
            ($kind:ident { $($field:ident : $value:expr),* $(,)? }, $outcome:expr) => {{
                let outcome = $outcome;
                EventBody::$kind {
                    by: by_name,
                    $($field: $value,)*
                    now,
                    outcome,
                    rechecks: self.rechecks(),
                    signature: recorded,
                    effects: None,
                }
            }};
        }
        match command {
            Command::DefineSystem { system, .. } => {
                let s = system.to_system();
                let o = perform(self, &|rt| rt.define_system(&ctx, s.clone()));
                event!(SystemDefined { system: system }, o)
            }
            Command::RetireSystem { system, .. } => {
                let o = perform(self, &|rt| rt.retire_system(&ctx, &system));
                event!(
                    SystemRetired {
                        system: system.as_str().to_string()
                    },
                    o
                )
            }
            Command::PlanIsolation {
                certificate,
                systems,
                ..
            } => {
                let o = perform(self, &|rt| {
                    rt.plan_isolation(&ctx, certificate.clone(), systems.clone())
                });
                event!(
                    IsolationPlanned {
                        certificate: certificate.as_str().to_string(),
                        systems: systems.iter().map(|s| s.as_str().to_string()).collect(),
                    },
                    o
                )
            }
            Command::LockPoint {
                certificate,
                system,
                point,
                ..
            } => {
                let o = perform(self, &|rt| {
                    rt.lock_point(&ctx, &certificate, &system, &point, now)
                        .map(|_| ())
                });
                event!(
                    PointLocked {
                        certificate: certificate.as_str().to_string(),
                        system: system.as_str().to_string(),
                        point: point.as_str().to_string(),
                    },
                    o
                )
            }
            Command::VerifyIsolation { certificate, .. } => {
                let o = perform(self, &|rt| rt.verify_isolation(&ctx, &certificate, now));
                event!(
                    IsolationVerified {
                        certificate: certificate.as_str().to_string()
                    },
                    o
                )
            }
            Command::JoinIsolation {
                certificate,
                permit,
                ..
            } => {
                let o = perform(self, &|rt| rt.join_isolation(&ctx, &certificate, &permit));
                event!(
                    IsolationJoined {
                        certificate: certificate.as_str().to_string(),
                        permit: permit.as_str().to_string(),
                    },
                    o
                )
            }
            Command::LeaveIsolation {
                certificate,
                permit,
                ..
            } => {
                let o = perform(self, &|rt| rt.leave_isolation(&ctx, &certificate, &permit));
                event!(
                    IsolationLeft {
                        certificate: certificate.as_str().to_string(),
                        permit: permit.as_str().to_string(),
                    },
                    o
                )
            }
            Command::RemoveIsolation { certificate, .. } => {
                let o = perform(self, &|rt| {
                    rt.remove_isolation(&ctx, &certificate, now).map(|_| ())
                });
                event!(
                    IsolationRemoved {
                        certificate: certificate.as_str().to_string()
                    },
                    o
                )
            }
            Command::ReportIsolationLost {
                certificate,
                reason,
                ..
            } => {
                let o = perform(self, &|rt| {
                    rt.report_isolation_lost(&ctx, &certificate, reason.clone(), now)
                        .map(|_| ())
                });
                event!(
                    IsolationLost {
                        certificate: certificate.as_str().to_string(),
                        reason: reason,
                    },
                    o
                )
            }
            Command::ActivatePacks { .. }
            | Command::GrantRole { .. }
            | Command::RevokeRole { .. }
            | Command::CloseArea { .. }
            | Command::ReopenArea { .. }
            | Command::CreatePermit { .. }
            | Command::Transition { .. }
            | Command::ConfirmControl { .. }
            | Command::Override { .. }
            | Command::Tick
            | Command::Check { .. }
            | Command::RecordGasTest { .. }
            | Command::ReportGas { .. }
            | Command::RecordTraining { .. }
            | Command::WithdrawTraining { .. } => unreachable!("not an isolation command"),
        }
    }
}

/// How a segment of the log is checked when a site is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentMode {
    /// Before the starting point: checked by the hash chain only.
    ChainOnly,
    /// Applied from its recorded `effects` (a breaking older engine).
    Recorded,
    /// Re-executed and compared (the running engine or an exact older one).
    Reexecuted,
}

/// One segment: the events from a `SiteCreated` or `EngineUpgraded`
/// (`first_seq`) up to the next marker, recorded by `engine`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedSegment {
    pub engine: String,
    pub first_seq: i64,
    pub last_seq: i64,
    pub mode: SegmentMode,
}

/// How a log is opened: from `SiteCreated` (`start_seq` 1) or from the
/// checkpoint of the `EngineUpgraded` at `start_seq`, then each later
/// segment by its mode (every later `EngineUpgraded` is re-executed and its
/// checkpoint compared). Everything before `start_seq` is checked by the
/// hash chain only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayPlan {
    pub start_seq: i64,
    pub segments: Vec<PlannedSegment>,
}

/// Plans how `bodies` are opened by this build (spec §9). The version
/// markers must form a chain of known engines, each newer than the last
/// (`UnknownEngine`, `Inconsistent`). The start is the earliest point from
/// which the rest can be replayed: `SiteCreated` when no segment is
/// breaking (everything re-executed); otherwise the last breaking segment
/// (applied from its effects), or, when that segment lacks effects, the
/// checkpoint of the upgrade that ends it. A breaking last segment without
/// effects is `Inconsistent` with reason [`NO_EFFECTS`].
pub fn replay_plan(bodies: &[EventBody]) -> Result<ReplayPlan, ReplayError> {
    let Some(EventBody::SiteCreated { engine_version, .. }) = bodies.first() else {
        return Err(ReplayError::NotSiteCreated);
    };
    check_segment_engine(engine_version)?;
    // (first index, engine) of each segment.
    let mut markers: Vec<(usize, String)> = vec![(0, engine_version.clone())];
    let mut current = engine_version.clone();
    for (i, body) in bodies.iter().enumerate().skip(1) {
        let seq = i as i64 + 1;
        match body {
            EventBody::SiteCreated { .. } => {
                return Err(ReplayError::UnexpectedSiteCreated { seq });
            }
            EventBody::EngineUpgraded { from, to, .. } => {
                let inconsistent = |reason: String| ReplayError::Inconsistent { seq, reason };
                if *from != current {
                    return Err(inconsistent(format!(
                        "upgrade from engine {from}, but the site is on engine {current}"
                    )));
                }
                check_segment_engine(to)?;
                if engine_order(from, to) != Some(std::cmp::Ordering::Less) {
                    return Err(inconsistent(format!(
                        "engine {to} is not newer than engine {from}"
                    )));
                }
                current = to.clone();
                markers.push((i, to.clone()));
            }
            _ => {}
        }
    }
    let segments: Vec<(usize, usize, String, bool)> = markers
        .iter()
        .enumerate()
        .map(|(k, (first, engine))| {
            let last = markers
                .get(k + 1)
                .map_or(bodies.len().saturating_sub(1), |(next, _)| next - 1);
            let breaking = engine_replay(engine) == Some(Replay::Breaking);
            (*first, last, engine.clone(), breaking)
        })
        .collect();
    let start = match segments.iter().rposition(|(_, _, _, breaking)| *breaking) {
        None => 0,
        Some(l) => {
            let missing = segments.get(l).and_then(|(first, last, _, _)| {
                (first + 1..=*last).find(|i| {
                    bodies.get(*i).is_some_and(|b| {
                        !matches!(b, EventBody::CheckRecorded { .. }) && b.effects().is_none()
                    })
                })
            });
            match missing {
                None => l,
                Some(_) if l + 1 < segments.len() => l + 1,
                Some(i) => {
                    return Err(ReplayError::Inconsistent {
                        seq: i as i64 + 1,
                        reason: NO_EFFECTS.into(),
                    });
                }
            }
        }
    };
    let start_seq = segments
        .get(start)
        .map_or(1, |(first, _, _, _)| *first as i64 + 1);
    Ok(ReplayPlan {
        start_seq,
        segments: segments
            .into_iter()
            .enumerate()
            .map(|(k, (first, last, engine, breaking))| PlannedSegment {
                engine,
                first_seq: first as i64 + 1,
                last_seq: last as i64 + 1,
                mode: if k < start {
                    SegmentMode::ChainOnly
                } else if breaking {
                    SegmentMode::Recorded
                } else {
                    SegmentMode::Reexecuted
                },
            })
            .collect(),
    })
}

/// Rebuilds a site from its events, as [`replay_plan`] plans: from
/// `SiteCreated` or a loaded checkpoint, each later segment re-executed
/// (running or exact engine; outputs must reproduce byte for byte) or
/// applied from its `effects` (breaking engine, [`SiteState::apply_recorded`]),
/// every later `EngineUpgraded` re-executed with its checkpoint compared.
pub fn replay(
    bodies: &[EventBody],
    resolver: &dyn SourceResolver,
) -> Result<SiteState, ReplayError> {
    let plan = replay_plan(bodies)?;
    let (first, _) = bodies.split_first().ok_or(ReplayError::NotSiteCreated)?;
    let start = usize::try_from(plan.start_seq - 1).unwrap_or(0);
    let mut state = match bodies.get(start) {
        Some(upgrade) if start > 0 => {
            SiteState::from_checkpoint(first, upgrade, plan.start_seq, resolver)?
        }
        _ => SiteState::create(first, resolver)?,
    };
    for body in bodies.iter().skip(start + 1) {
        state.apply(body, resolver)?;
    }
    Ok(state)
}

/// One recorded event the running engine would produce differently.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedEvent {
    pub seq: i64,
    pub kind: String,
    /// `path: recorded -> now`, one line per differing field (at most
    /// [`MAX_DIFFS`]; the last line counts the rest).
    pub diffs: Vec<String>,
}

/// What [`recheck`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecheckReport {
    /// Events of older segments whose re-executed output differs.
    pub changed: Vec<ChangedEvent>,
    /// Stretches of the chain-only prefix that could not be re-executed.
    pub notes: Vec<String>,
}

/// Longest list of differing fields kept per event.
pub const MAX_DIFFS: usize = 6;

fn short(v: &serde_json::Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 60 {
        let cut: String = s.chars().take(57).collect();
        format!("{cut}...")
    } else {
        s
    }
}

fn diff_json(path: &str, a: &serde_json::Value, b: &serde_json::Value, out: &mut Vec<String>) {
    use serde_json::Value;
    if a == b {
        return;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let mut keys: Vec<&String> = x.keys().chain(y.keys()).collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                let p = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                diff_json(
                    &p,
                    x.get(k).unwrap_or(&Value::Null),
                    y.get(k).unwrap_or(&Value::Null),
                    out,
                );
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (xa, ya)) in x.iter().zip(y).enumerate() {
                diff_json(&format!("{path}[{i}]"), xa, ya, out);
            }
        }
        _ => out.push(format!("{path}: {} -> {}", short(a), short(b))),
    }
}

/// Field-level differences between a recorded and a re-produced body.
fn body_diffs(recorded: &EventBody, produced: &EventBody) -> Vec<String> {
    match (
        serde_json::to_value(recorded),
        serde_json::to_value(produced),
    ) {
        (Ok(a), Ok(b)) => value_diffs(a, b),
        _ => vec!["event does not serialize".into()],
    }
}

/// Differences between two serialized bodies. What the engine decided
/// (outcome, decision, changed, rechecks, ...) is compared with `effects`
/// stripped and listed field by field; `effects` are only counted, on one
/// final line. An event whose decided fields agree is reported for its
/// effects alone only when the recorded effects are present (an
/// older record without effects has nothing to compare).
fn value_diffs(mut recorded: serde_json::Value, mut produced: serde_json::Value) -> Vec<String> {
    let take = |v: &mut serde_json::Value| {
        v.as_object_mut()
            .and_then(|o| o.remove("effects"))
            .unwrap_or(serde_json::Value::Null)
    };
    let (rec_fx, new_fx) = (take(&mut recorded), take(&mut produced));
    let mut out = Vec::new();
    diff_json("", &recorded, &produced, &mut out);
    if out.len() > MAX_DIFFS {
        let more = out.len() - MAX_DIFFS;
        out.truncate(MAX_DIFFS);
        out.push(format!("... and {more} more fields"));
    }
    if rec_fx != new_fx && (!out.is_empty() || !rec_fx.is_null()) {
        let mut fx = Vec::new();
        diff_json("effects", &rec_fx, &new_fx, &mut fx);
        let n = fx.len().max(1);
        out.push(format!(
            "effects differ ({n} field{})",
            if n == 1 { "" } else { "s" }
        ));
    }
    out
}

/// Re-executes the events of every segment recorded by an engine other than
/// the running one and reports each whose output differs (`verify
/// --recheck`, spec §4.5). Informational: a difference is never an error.
///
/// The walk follows the recorded log (a breaking segment is advanced from
/// its `effects`, an upgrade into one from its checkpoint) and re-executes
/// each event of a breaking segment on a copy of the state at that point, so
/// one changed decision does not cascade into the next. Exact segments
/// already re-execute on every open and cannot differ. An error is returned
/// only for what `replay` would also refuse (the plan's own range). Before
/// the plan's start, an event that cannot be advanced (no `effects`) is a
/// note, and the walk resumes from the plan's starting checkpoint.
pub fn recheck(
    bodies: &[EventBody],
    resolver: &dyn SourceResolver,
) -> Result<RecheckReport, ReplayError> {
    let plan = replay_plan(bodies)?;
    let (first, _) = bodies.split_first().ok_or(ReplayError::NotSiteCreated)?;
    let start_seq = plan.start_seq;
    let mut report = RecheckReport::default();
    let mut state = SiteState::create(first, resolver)?;
    // Set while the walk is skipping to the plan's start after a note.
    let mut skipping = false;
    for (i, body) in bodies.iter().enumerate().skip(1) {
        let seq = i64::try_from(i).unwrap_or(i64::MAX).saturating_add(1);
        if skipping {
            if seq < start_seq {
                continue;
            }
            skipping = false;
            state = SiteState::from_checkpoint(first, body, seq, resolver)?;
            continue;
        }
        let in_plan = seq >= start_seq;
        let step = recheck_step(&mut state, body, seq, first, resolver, &mut report);
        if let Err(e) = step {
            if in_plan {
                return Err(e);
            }
            report.notes.push(format!(
                "seq {seq}: the chain-only prefix cannot be re-executed from here ({e}); \
                 it stays chain-only and unchecked by recheck"
            ));
            skipping = true;
        }
    }
    Ok(report)
}

fn recheck_step(
    state: &mut SiteState,
    body: &EventBody,
    seq: i64,
    created: &EventBody,
    resolver: &dyn SourceResolver,
    report: &mut RecheckReport,
) -> Result<(), ReplayError> {
    if let EventBody::EngineUpgraded { to, .. } = body {
        if check_segment_engine(to)? == Replay::Breaking {
            *state = SiteState::from_checkpoint(created, body, seq, resolver)?;
            return Ok(());
        }
        return state.apply(body, resolver);
    }
    if engine_replay(&state.engine) == Some(Replay::Breaking) {
        let diffs = match state.reexecute(body, resolver) {
            Ok(produced) => body_diffs(body, &produced),
            Err(e) => vec![format!("re-execution refused: {e}")],
        };
        if !diffs.is_empty() {
            report.changed.push(ChangedEvent {
                seq,
                kind: body.kind().to_string(),
                diffs,
            });
        }
    }
    state.apply(body, resolver)
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use permo_spatial::{Aabb, Vec3};

    use super::*;
    use crate::dto::DecisionDto;

    fn check_with(x: f64) -> EventBody {
        let t = Utc.with_ymd_and_hms(2026, 11, 23, 9, 0, 0).unwrap();
        EventBody::CheckRecorded {
            by: "a".into(),
            work_type: "w".into(),
            volume: Shape::Box(Aabb {
                min: Vec3 { x, y: 0.0, z: 0.0 },
                max: Vec3 {
                    x: 1.0,
                    y: 1.0,
                    z: 1.0,
                },
            }),
            window: WindowDto {
                start: t,
                end: None,
            },
            now: t,
            decision: DecisionDto {
                verdict: "red".into(),
                controls: vec![],
                reasons: vec![],
                evaluated_at: t,
                packs: vec![],
            },
        }
    }

    #[test]
    fn value_diffs_separates_decisions_from_effects() {
        use serde_json::json;
        let rec = |fx: serde_json::Value, v: &str| json!({"kind": "ticked", "decision": {"verdict": v}, "effects": fx});
        // Same decision, recorded effects null, produced effects present: nothing.
        assert!(value_diffs(rec(json!(null), "red"), rec(json!({"a": 1}), "red")).is_empty());
        // Same decision, recorded effects differ: one effects line only.
        assert_eq!(
            value_diffs(
                rec(json!({"a": 1, "b": 2}), "red"),
                rec(json!({"a": 2, "b": 3}), "red")
            ),
            vec!["effects differ (2 fields)".to_string()]
        );
        // Decision differs: the field, then the effects line; never effects paths.
        let both = value_diffs(rec(json!({"a": 1}), "green"), rec(json!({"a": 2}), "red"));
        assert_eq!(
            both,
            vec![
                "decision.verdict: \"green\" -> \"red\"".to_string(),
                "effects differ (1 field)".to_string()
            ]
        );
        // Decision differs, recorded effects null: the event is reported for
        // its decision, with the effects line.
        assert_eq!(
            value_diffs(rec(json!(null), "green"), rec(json!({"a": 2}), "red")).len(),
            2
        );
    }

    /// Each isolation event kind encodes and decodes to itself, so
    /// `ensure_recordable` accepts it.
    #[test]
    fn isolation_events_round_trip() {
        use crate::dto::{PointDto, SystemDto};
        let t = Utc.with_ymd_and_hms(2026, 11, 23, 9, 0, 0).unwrap();
        let by = || "ian".to_string();
        let c = || "C1".to_string();
        let sig = || {
            Some(SignatureDto {
                statement_id: "lock-point".into(),
                statement_version: 1,
                statement_hash: "ab".into(),
                reauthenticated_at: t,
            })
        };
        let system = SystemDto {
            id: "lv".into(),
            name: "LV board".into(),
            kind: "electrical".into(),
            serves: vec!["L2".into()],
            points: vec![PointDto {
                id: "b1".into(),
                name: "Breaker".into(),
                space: "L2".into(),
                method: "Open, lock and tag".into(),
            }],
        };
        macro_rules! body {
            ($kind:ident { $($f:ident : $v:expr),* }) => {
                EventBody::$kind {
                    by: by(),
                    $($f: $v,)*
                    now: t,
                    outcome: OutcomeDto::Ok,
                    rechecks: vec![],
                    signature: sig(),
                    effects: Some(crate::effects::Effects::default()),
                }
            };
        }
        let bodies = vec![
            body!(SystemDefined {
                system: system.clone()
            }),
            body!(SystemRetired {
                system: "lv".into()
            }),
            body!(IsolationPlanned {
                certificate: c(),
                systems: vec!["lv".into()]
            }),
            body!(PointLocked {
                certificate: c(),
                system: "lv".into(),
                point: "b1".into()
            }),
            body!(IsolationVerified { certificate: c() }),
            body!(IsolationJoined {
                certificate: c(),
                permit: "p1".into()
            }),
            body!(IsolationLeft {
                certificate: c(),
                permit: "p1".into()
            }),
            body!(IsolationRemoved { certificate: c() }),
            body!(IsolationLost {
                certificate: c(),
                reason: "pulled".into()
            }),
        ];
        let kinds: Vec<&str> = bodies.iter().map(EventBody::kind).collect();
        assert_eq!(
            kinds,
            [
                "system_defined",
                "system_retired",
                "isolation_planned",
                "point_locked",
                "isolation_verified",
                "isolation_joined",
                "isolation_left",
                "isolation_removed",
                "isolation_lost"
            ]
        );
        for body in &bodies {
            assert_eq!(ensure_recordable(body), Ok(()), "{body:?}");
            let text = encode(body).unwrap();
            assert!(text.contains(&format!("\"kind\":\"{}\"", body.kind())));
            assert_eq!(decode(&text).unwrap(), *body);
            assert_eq!(body.actor(), Some("ian"));
            assert_eq!(body.now(), Some(t));
            assert!(body.effects().is_some());
        }
    }

    /// Isolation commands are refused without an event when an id or name
    /// is empty or a text field is longer than 200 characters.
    #[test]
    fn gas_events_round_trip() {
        use crate::dto::PinRef;
        use crate::effects::{
            AtmosphereRecord, AtmosphereStateRecord, Effects, GasOutcomeRecord, GasReportRecord,
            GasTestRecord,
        };
        let t = Utc.with_ymd_and_hms(2026, 11, 23, 9, 0, 0).unwrap();
        let sig = |id: &str| {
            Some(SignatureDto {
                statement_id: id.into(),
                statement_version: 1,
                statement_hash: "ab".into(),
                reauthenticated_at: t,
            })
        };
        let r = |v: &str| v.parse::<permo_core::Reading>().unwrap();
        let readings: BTreeMap<String, permo_core::Reading> = [
            ("co".to_string(), r("0")),
            ("lel".to_string(), r("14.25")),
            ("o2".to_string(), r("20.9")),
        ]
        .into();
        let test = GasTestRecord {
            id: "GT-1".into(),
            space: "L2-plant-room".into(),
            readings: readings.clone(),
            instrument: "PID-7".into(),
            tested_by: "gus".into(),
            tested_at: t,
            pack: PinRef {
                id: "facility-maintenance".into(),
                version: "0.4.0".into(),
            },
            outcome: GasOutcomeRecord::Fail {
                failed: vec!["lel".into()],
            },
            raised: vec!["flammable-atmosphere".into()],
            valid_until: None,
        };
        let effects = Effects {
            gas_tests: vec![test],
            gas_reports: vec![GasReportRecord {
                id: "GR-1".into(),
                space: "L2".into(),
                gases: vec!["h2s".into()],
                note: "Smell".into(),
                reported_by: "alice".into(),
                reported_at: t,
                leaves: vec!["L2-office".into(), "L2-plant-room".into()],
                raised: vec!["toxic-atmosphere".into()],
            }],
            atmospheres: vec![
                AtmosphereRecord {
                    space: "L2-office".into(),
                    state: AtmosphereStateRecord::Clear {
                        test: "GT-2".into(),
                        until: t,
                    },
                },
                AtmosphereRecord {
                    space: "L2-plant-room".into(),
                    state: AtmosphereStateRecord::Unsafe {
                        tags: vec!["flammable-atmosphere".into()],
                        since: t,
                        sources: vec!["GT-1".into()],
                        label: "Flammable gas 14.25 % LEL in Level 2 plant room (test GT-1)".into(),
                    },
                },
            ],
            ..Effects::default()
        };
        let recorded = EventBody::GasTestRecorded {
            by: "gus".into(),
            space: "L2-plant-room".into(),
            readings,
            instrument: "PID-7".into(),
            test: Some("GT-1".into()),
            now: t,
            outcome: OutcomeDto::Ok,
            rechecks: vec![],
            signature: sig("record-gas-test"),
            effects: Some(effects.clone()),
        };
        let reported = EventBody::GasReported {
            by: "alice".into(),
            space: "L2".into(),
            gases: vec!["h2s".into()],
            note: "Smell".into(),
            report: None,
            now: t,
            outcome: OutcomeDto::Error {
                error: "UnknownSpace".into(),
            },
            rechecks: vec![],
            signature: sig("report-gas"),
            effects: Some(effects),
        };
        for (body, kind, by) in [
            (&recorded, "gas_test_recorded", "gus"),
            (&reported, "gas_reported", "alice"),
        ] {
            assert_eq!(body.kind(), kind);
            assert_eq!(ensure_recordable(body), Ok(()), "{body:?}");
            let text = encode(body).unwrap();
            assert!(text.contains(&format!("\"kind\":\"{kind}\"")));
            assert_eq!(decode(&text).unwrap(), *body);
            assert_eq!(body.actor(), Some(by));
            assert_eq!(body.now(), Some(t));
            assert!(body.effects().is_some());
        }
        // Readings are decimal strings, never floats; a non-canonical one
        // is refused.
        let text = encode(&recorded).unwrap();
        assert!(text.contains(r#""readings":{"co":"0","lel":"14.25","o2":"20.9"}"#));
        assert!(decode(&text.replace(r#""lel":"14.25""#, r#""lel":"014.25""#)).is_err());
        assert!(decode(&text.replace(r#""lel":"14.25""#, r#""lel":14.25"#)).is_err());
        // The commands they record.
        let env = envelope_of(&recorded, 2).unwrap();
        assert_eq!(env.actor, Some(ActorId::new("gus")));
        let Command::RecordGasTest {
            space,
            readings,
            instrument,
            signature,
        } = env.command
        else {
            panic!("{:?}", env.command);
        };
        assert_eq!(space, SpaceId::new("L2-plant-room"));
        assert_eq!(readings[&GasId::new("lel")], r("14.25"));
        assert_eq!(instrument, "PID-7");
        assert_eq!(signature.unwrap().statement_id, "record-gas-test");
        let env = envelope_of(&reported, 2).unwrap();
        assert_eq!(
            env.command,
            Command::ReportGas {
                space: SpaceId::new("L2"),
                gases: vec![GasId::new("h2s")],
                note: "Smell".into(),
                signature: Some(SignatureInput::from(&sig("report-gas").unwrap())),
            }
        );
    }

    #[test]
    fn training_events_round_trip() {
        use crate::effects::{Effects, TrainingRecordRecord, WithdrawalRecord};
        let t = Utc.with_ymd_and_hms(2026, 11, 23, 9, 0, 0).unwrap();
        let day = |y, m, d| chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap();
        let sig = |id: &str| {
            Some(SignatureDto {
                statement_id: id.into(),
                statement_version: 1,
                statement_hash: "ab".into(),
                reauthenticated_at: t,
            })
        };
        let cert = "c".repeat(64);
        let reason = "d".repeat(64);
        let record = TrainingRecordRecord {
            id: "TR-1".into(),
            actor: "gus".into(),
            course: "gas-testing".into(),
            passed_on: day(2026, 1, 15),
            expires_on: day(2029, 1, 14),
            certificate_sha256: cert.clone(),
            recorded_by: "cara".into(),
            recorded_at: t,
            withdrawn: None,
        };
        let recorded = EventBody::TrainingRecorded {
            by: "cara".into(),
            actor: "gus".into(),
            course: "gas-testing".into(),
            passed_on: day(2026, 1, 15),
            expires_on: None,
            certificate_sha256: cert.clone(),
            record: Some("TR-1".into()),
            now: t,
            outcome: OutcomeDto::Ok,
            signature: sig("record-training"),
            effects: Some(Effects {
                training: vec![record.clone()],
                signer_role: Some("competency-assessor".into()),
                ..Effects::default()
            }),
        };
        let withdrawn = EventBody::TrainingWithdrawn {
            by: "cara".into(),
            record: "TR-1".into(),
            reason_sha256: reason.clone(),
            now: t,
            outcome: OutcomeDto::Ok,
            signature: sig("withdraw-training"),
            effects: Some(Effects {
                training: vec![TrainingRecordRecord {
                    withdrawn: Some(WithdrawalRecord {
                        by: "cara".into(),
                        at: t,
                        reason_sha256: reason.clone(),
                    }),
                    ..record
                }],
                ..Effects::default()
            }),
        };
        for (body, kind) in [
            (&recorded, "training_recorded"),
            (&withdrawn, "training_withdrawn"),
        ] {
            assert_eq!(body.kind(), kind);
            assert_eq!(ensure_recordable(body), Ok(()), "{body:?}");
            let text = encode(body).unwrap();
            assert!(text.contains(&format!("\"kind\":\"{kind}\"")));
            assert_eq!(decode(&text).unwrap(), *body);
            assert_eq!(body.actor(), Some("cara"));
            assert_eq!(body.now(), Some(t));
            assert!(body.effects().is_some());
        }
        // Dates are `YYYY-MM-DD`; a default expiry is recorded as null on
        // the event and resolved in the record.
        let text = encode(&recorded).unwrap();
        assert!(text.contains(r#""passed_on":"2026-01-15","expires_on":null"#));
        assert!(text.contains(r#""expires_on":"2029-01-14""#));
        assert!(decode(&text.replace("2026-01-15", "2026-1-15")).is_err());
        // The commands they record.
        let env = envelope_of(&recorded, 2).unwrap();
        assert_eq!(env.actor, Some(ActorId::new("cara")));
        assert_eq!(
            env.command,
            Command::RecordTraining {
                actor: ActorId::new("gus"),
                course: CourseId::new("gas-testing"),
                passed_on: day(2026, 1, 15),
                expires_on: None,
                certificate_sha256: cert,
                signature: Some(SignatureInput::from(&sig("record-training").unwrap())),
            }
        );
        let env = envelope_of(&withdrawn, 2).unwrap();
        assert_eq!(
            env.command,
            Command::WithdrawTraining {
                record: TrainingRecordId::new("TR-1"),
                reason_sha256: reason,
                signature: Some(SignatureInput::from(&sig("withdraw-training").unwrap())),
            }
        );
    }

    #[test]
    fn training_input_validated() {
        let t = Utc.with_ymd_and_hms(2026, 11, 23, 9, 0, 0).unwrap();
        let day = |y, m, d| chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap();
        let env = |command| CommandEnvelope {
            actor: Some(ActorId::new("cara")),
            now: t,
            command,
        };
        let record = |actor: &str, course: &str, passed_on, expires_on, sha: String| {
            env(Command::RecordTraining {
                actor: ActorId::new(actor),
                course: CourseId::new(course),
                passed_on,
                expires_on,
                certificate_sha256: sha,
                signature: None,
            })
        };
        let withdraw = |id: &str, sha: String| {
            env(Command::WithdrawTraining {
                record: TrainingRecordId::new(id),
                reason_sha256: sha,
                signature: None,
            })
        };
        let good = "0123456789abcdef".repeat(4);
        let passed = day(2026, 1, 15);
        for bad in [
            record(" ", "gas-testing", passed, None, good.clone()),
            record("gus", "", passed, None, good.clone()),
            record("gus", "gas-testing", passed, None, good.to_uppercase()),
            record("gus", "gas-testing", passed, None, good[..63].to_string()),
            record("gus", "gas-testing", passed, None, format!("{good}0")),
            record("gus", "gas-testing", passed, None, "g".repeat(64)),
            record("gus", "gas-testing", day(1969, 12, 31), None, good.clone()),
            record(
                "gus",
                "gas-testing",
                passed,
                Some(day(1969, 1, 1)),
                good.clone(),
            ),
            withdraw("", good.clone()),
            withdraw("TR-1", String::new()),
        ] {
            assert!(
                matches!(
                    validate_input(&bad),
                    Err(CommandRejected::InvalidInput { .. })
                ),
                "{bad:?}"
            );
        }
        assert_eq!(
            validate_input(&record(
                "gus",
                "gas-testing",
                passed,
                Some(day(2027, 1, 1)),
                good.clone()
            )),
            Ok(())
        );
        assert_eq!(validate_input(&withdraw("TR-1", good)), Ok(()));
    }

    #[test]
    fn gas_input_validated() {
        let t = Utc.with_ymd_and_hms(2026, 11, 23, 9, 0, 0).unwrap();
        let env = |command| CommandEnvelope {
            actor: Some(ActorId::new("gus")),
            now: t,
            command,
        };
        let test = |space: &str, gas: &str, instrument: String| {
            env(Command::RecordGasTest {
                space: SpaceId::new(space),
                readings: [(GasId::new(gas), "1".parse().unwrap())].into(),
                instrument,
                signature: None,
            })
        };
        let report = |space: &str, gases: Vec<&str>, note: String| {
            env(Command::ReportGas {
                space: SpaceId::new(space),
                gases: gases.into_iter().map(GasId::new).collect(),
                note,
                signature: None,
            })
        };
        let long = "x".repeat(MAX_ISOLATION_TEXT_CHARS + 1);
        for bad in [
            test(" ", "o2", "PID".into()),
            test("tank", "", "PID".into()),
            test("tank", "o2", long.clone()),
            report("", vec!["o2"], String::new()),
            report("L2", vec!["o2", " "], String::new()),
            report("L2", vec!["o2"], long),
        ] {
            assert!(
                matches!(
                    validate_input(&bad),
                    Err(CommandRejected::InvalidInput { .. })
                ),
                "{bad:?}"
            );
        }
        // An empty instrument or note is fine, and so is a report naming no
        // gas (recorded as `NoGasNamed`).
        assert_eq!(validate_input(&test("tank", "o2", String::new())), Ok(()));
        assert_eq!(validate_input(&report("L2", vec![], String::new())), Ok(()));
    }

    #[test]
    fn isolation_input_validated() {
        let t = Utc.with_ymd_and_hms(2026, 11, 23, 9, 0, 0).unwrap();
        let env = |command: Command| CommandEnvelope {
            actor: Some(ActorId::new("a")),
            now: t,
            command,
        };
        let lost = |certificate: &str, reason: String| Command::ReportIsolationLost {
            certificate: CertificateId::new(certificate),
            reason,
            signature: None,
        };
        assert_eq!(validate_input(&env(lost("C1", "x".repeat(200)))), Ok(()));
        for bad in [
            lost("C1", "x".repeat(201)),
            lost("C1", "  ".into()),
            lost("", "pulled".into()),
            Command::PlanIsolation {
                certificate: CertificateId::new("C1"),
                systems: vec![SystemId::new("")],
                signature: None,
            },
            Command::JoinIsolation {
                certificate: CertificateId::new("C1"),
                permit: PermitId::new(""),
                signature: None,
            },
            Command::DefineSystem {
                system: crate::dto::SystemDto {
                    id: "lv".into(),
                    name: String::new(),
                    kind: "electrical".into(),
                    serves: vec!["L2".into()],
                    points: vec![],
                },
                signature: None,
            },
        ] {
            assert!(
                matches!(
                    validate_input(&env(bad.clone())),
                    Err(CommandRejected::InvalidInput { .. })
                ),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn sr_aud_007_unrecordable_body_detected() {
        assert_eq!(ensure_recordable(&check_with(0.5)), Ok(()));
        for bad in [f64::NAN, f64::INFINITY] {
            assert!(matches!(
                ensure_recordable(&check_with(bad)),
                Err(CommandRejected::Unrecordable { .. })
            ));
        }
    }
}
