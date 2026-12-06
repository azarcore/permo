//! Commands: the inputs of a site. Not stored; each executed command is
//! recorded as exactly one [`crate::EventBody`].

use std::collections::BTreeMap;

use chrono::NaiveDate;
use permo_core::{
    ActivityId, ActorId, CertificateId, ControlKindId, CourseId, GasId, PermitId, PointId, Reading,
    RoleId, SpaceId, SystemId, SystemNeed, TimeWindow, Timestamp, TrainingRecordId, WorkTypeId,
};
use permo_mod_permits::Transition;
use permo_pack::{SignableAction, StatementDef, statement_hash};
use permo_spatial::Shape;

use crate::dto::{PackPin, SystemDto};

/// How long a re-authentication stays valid for signing: a signature's
/// `reauthenticated_at` must lie in `[now - 120 s, now]`.
pub const REAUTHENTICATION_WINDOW_SECS: i64 = 120;

/// An electronic signature presented with a signable command: the statement
/// signed (id and version of the site's statement for the action, and the
/// hash of the text the client says it showed the signer) and when the
/// signer re-authenticated. The server builds it from a consumed signing
/// ticket and the request's `statement_hash`; `SiteState` checks it against
/// the active packs' statement (a different hash is `StatementMismatch`) and
/// records it in the event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureInput {
    pub statement_id: String,
    pub statement_version: u32,
    pub statement_hash: String,
    pub reauthenticated_at: Timestamp,
}

impl SignatureInput {
    /// A signature of `statement` by someone who re-authenticated at
    /// `reauthenticated_at`.
    pub fn of(statement: &StatementDef, reauthenticated_at: Timestamp) -> SignatureInput {
        SignatureInput {
            statement_id: statement.id.clone(),
            statement_version: statement.version,
            statement_hash: statement_hash(&statement.text),
            reauthenticated_at,
        }
    }
}

/// Signable commands (`Transition`, `ConfirmControl`, `ActivatePacks`,
/// `Override`, every isolation command, both gas commands and both training
/// commands) carry `signature`; without a valid one they are recorded as
/// errors.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    ActivatePacks {
        packs: Vec<PackPin>,
        signature: Option<SignatureInput>,
    },
    GrantRole {
        actor: ActorId,
        role: RoleId,
    },
    RevokeRole {
        actor: ActorId,
        role: RoleId,
    },
    CloseArea {
        area: ActivityId,
        label: String,
        volume: Shape,
        window: TimeWindow,
    },
    ReopenArea {
        area: ActivityId,
    },
    CreatePermit {
        permit: PermitId,
        permit_type: String,
        holder: ActorId,
        volume: Shape,
        window: TimeWindow,
        /// The systems the work needs isolated or live (isolations design
        /// §5.3); empty for none.
        systems: Vec<SystemNeed>,
    },
    Transition {
        permit: PermitId,
        transition: Transition,
        signature: Option<SignatureInput>,
    },
    ConfirmControl {
        permit: PermitId,
        control: ControlKindId,
        signature: Option<SignatureInput>,
    },
    /// Emergency override of a Red verdict (spec §15.9). `reason` is free
    /// text and must not contain personal data.
    Override {
        permit: PermitId,
        reason: String,
        category: String,
        duration_minutes: u32,
        signature: Option<SignatureInput>,
    },
    Tick,
    Check {
        work_type: WorkTypeId,
        volume: Shape,
        window: TimeWindow,
    },
    /// Creates or replaces a system (isolations design §5.1).
    DefineSystem {
        system: SystemDto,
        signature: Option<SignatureInput>,
    },
    RetireSystem {
        system: SystemId,
        signature: Option<SignatureInput>,
    },
    /// Plans a Draft isolation certificate over `systems` (design §5.2).
    PlanIsolation {
        certificate: CertificateId,
        systems: Vec<SystemId>,
        signature: Option<SignatureInput>,
    },
    LockPoint {
        certificate: CertificateId,
        system: SystemId,
        point: PointId,
        signature: Option<SignatureInput>,
    },
    VerifyIsolation {
        certificate: CertificateId,
        signature: Option<SignatureInput>,
    },
    JoinIsolation {
        certificate: CertificateId,
        permit: PermitId,
        signature: Option<SignatureInput>,
    },
    LeaveIsolation {
        certificate: CertificateId,
        permit: PermitId,
        signature: Option<SignatureInput>,
    },
    RemoveIsolation {
        certificate: CertificateId,
        signature: Option<SignatureInput>,
    },
    /// Reports a certificate lost; never refused except for malformed input
    /// or an unknown certificate. `reason` is free text and must not contain
    /// personal data.
    ReportIsolationLost {
        certificate: CertificateId,
        reason: String,
        signature: Option<SignatureInput>,
    },
    /// Records a test of a leaf space's air (gas tests design §5.2), by a
    /// gas tester or site admin; the runtime assigns its id `GT-<n>` and
    /// judges it against the active gas pack. The test time is the command
    /// time. `instrument` is free text.
    RecordGasTest {
        space: SpaceId,
        readings: BTreeMap<GasId, Reading>,
        instrument: String,
        signature: Option<SignatureInput>,
    },
    /// Reports gas in any space (a level or the site marks every leaf
    /// beneath it), by anyone holding a role at the site; never refused
    /// except for malformed input or an unknown space or gas. The runtime
    /// assigns its id `GR-<n>`. `note` is free text and must not contain
    /// personal data.
    ReportGas {
        space: SpaceId,
        gases: Vec<GasId>,
        note: String,
        signature: Option<SignatureInput>,
    },
    /// Records `actor` passing `course` (competency design §5.2), by a
    /// competency assessor or site admin, never the trainee; the runtime
    /// assigns its id `TR-<n>`. `expires_on` defaults from the course's
    /// validity. The certificate text itself is erasable and kept outside
    /// the log: the event carries `certificate_sha256` (64 lowercase hex).
    RecordTraining {
        actor: ActorId,
        course: CourseId,
        passed_on: NaiveDate,
        expires_on: Option<NaiveDate>,
        certificate_sha256: String,
        signature: Option<SignatureInput>,
    },
    /// Withdraws training record `record`, by a competency assessor or site
    /// admin holding the role (training current or not), never its subject.
    /// The reason text is erasable: the event carries `reason_sha256`.
    WithdrawTraining {
        record: TrainingRecordId,
        reason_sha256: String,
        signature: Option<SignatureInput>,
    },
}

impl Command {
    /// The action a signature of this command signs; `None` for commands
    /// that are not signed. Every transition is signable (mapped by name, so
    /// new transitions inherit signing).
    pub fn signable_action(&self) -> Option<SignableAction> {
        match self {
            Command::Transition { transition, .. } => Some(SignableAction::from(transition.name())),
            Command::ConfirmControl { .. } => Some(SignableAction::ConfirmControl),
            Command::ActivatePacks { .. } => Some(SignableAction::ActivatePacks),
            Command::Override { .. } => Some(SignableAction::Override),
            Command::DefineSystem { .. } => Some(SignableAction::DefineSystem),
            Command::RetireSystem { .. } => Some(SignableAction::RetireSystem),
            Command::PlanIsolation { .. } => Some(SignableAction::PlanIsolation),
            Command::LockPoint { .. } => Some(SignableAction::LockPoint),
            Command::VerifyIsolation { .. } => Some(SignableAction::VerifyIsolation),
            Command::JoinIsolation { .. } => Some(SignableAction::JoinIsolation),
            Command::LeaveIsolation { .. } => Some(SignableAction::LeaveIsolation),
            Command::RemoveIsolation { .. } => Some(SignableAction::RemoveIsolation),
            Command::ReportIsolationLost { .. } => Some(SignableAction::ReportIsolationLost),
            Command::RecordGasTest { .. } => Some(SignableAction::RecordGasTest),
            Command::ReportGas { .. } => Some(SignableAction::ReportGas),
            Command::RecordTraining { .. } => Some(SignableAction::RecordTraining),
            Command::WithdrawTraining { .. } => Some(SignableAction::WithdrawTraining),
            Command::GrantRole { .. }
            | Command::RevokeRole { .. }
            | Command::CloseArea { .. }
            | Command::ReopenArea { .. }
            | Command::CreatePermit { .. }
            | Command::Tick
            | Command::Check { .. } => None,
        }
    }

    /// The signature carried by a signable command.
    pub fn signature(&self) -> Option<&SignatureInput> {
        match self {
            Command::Transition { signature, .. }
            | Command::ConfirmControl { signature, .. }
            | Command::ActivatePacks { signature, .. }
            | Command::Override { signature, .. }
            | Command::DefineSystem { signature, .. }
            | Command::RetireSystem { signature, .. }
            | Command::PlanIsolation { signature, .. }
            | Command::LockPoint { signature, .. }
            | Command::VerifyIsolation { signature, .. }
            | Command::JoinIsolation { signature, .. }
            | Command::LeaveIsolation { signature, .. }
            | Command::RemoveIsolation { signature, .. }
            | Command::ReportIsolationLost { signature, .. }
            | Command::RecordGasTest { signature, .. }
            | Command::ReportGas { signature, .. }
            | Command::RecordTraining { signature, .. }
            | Command::WithdrawTraining { signature, .. } => signature.as_ref(),
            _ => None,
        }
    }

    /// The signature slot of a signable command (`None` for the others).
    pub fn signature_mut(&mut self) -> Option<&mut Option<SignatureInput>> {
        match self {
            Command::Transition { signature, .. }
            | Command::ConfirmControl { signature, .. }
            | Command::ActivatePacks { signature, .. }
            | Command::Override { signature, .. }
            | Command::DefineSystem { signature, .. }
            | Command::RetireSystem { signature, .. }
            | Command::PlanIsolation { signature, .. }
            | Command::LockPoint { signature, .. }
            | Command::VerifyIsolation { signature, .. }
            | Command::JoinIsolation { signature, .. }
            | Command::LeaveIsolation { signature, .. }
            | Command::RemoveIsolation { signature, .. }
            | Command::ReportIsolationLost { signature, .. }
            | Command::RecordGasTest { signature, .. }
            | Command::ReportGas { signature, .. }
            | Command::RecordTraining { signature, .. }
            | Command::WithdrawTraining { signature, .. } => Some(signature),
            _ => None,
        }
    }
}

/// A command with its actor and command time. `actor` is `None` only for
/// `Tick` (any actor given with a `Tick` is ignored: ticks are not
/// attributed).
#[derive(Clone, Debug, PartialEq)]
pub struct CommandEnvelope {
    pub actor: Option<ActorId>,
    pub now: Timestamp,
    pub command: Command,
}

/// A command refused before execution: no event is produced and the site
/// state is unchanged.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CommandRejected {
    #[error("command time {now} is earlier than the site's last command time {last}")]
    TimeWentBackwards { last: Timestamp, now: Timestamp },
    #[error("command has no actor")]
    MissingActor,
    /// A pinned pack could not be resolved, or the resolved sources do not
    /// match the pin (hash, id or version). Resolver availability is not an
    /// input of the site, so it is never recorded as an outcome.
    #[error("pack {}@{} unavailable: {reason}", pin.id, pin.version)]
    PackUnavailable { pin: PackPin, reason: String },
    /// An input the log cannot record faithfully or the site cannot hold: a
    /// volume with a non-finite number or unions nested deeper than
    /// [`MAX_UNION_DEPTH`]; a `CreatePermit`/`CloseArea` volume that fails
    /// `Shape::validate` (other invalid `Check` volumes are recorded with a
    /// Red `invalid-input` decision); a timestamp (`now`, window bound)
    /// outside the years 1970..=9999; or an `ActivatePacks` with no packs.
    #[error("invalid input: {reason}")]
    InvalidInput { reason: String },
    /// The produced event would not decode back to itself, so it could not
    /// be replayed; nothing is recorded and the state is unchanged.
    #[error("event cannot be recorded: {reason}")]
    Unrecordable { reason: String },
    /// The command time is too far ahead of the server clock (checked by the
    /// service, not by `SiteState`): accepting it would make every later
    /// command `TimeWentBackwards`.
    #[error("command time {now} is ahead of the server clock {server}")]
    FutureTime { now: Timestamp, server: Timestamp },
    /// Revoking `SITE_ADMIN` would leave no holder whose personal data is
    /// not erased (checked by the service, which sees the actors table;
    /// `SiteState` only knows the "only holder" rule, `LastAdmin`).
    #[error("revoking would leave the site without a live admin")]
    LastLiveAdmin,
}

/// Deepest `Shape::Union` nesting a command volume may have.
pub const MAX_UNION_DEPTH: usize = 16;
