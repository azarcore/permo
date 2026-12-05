//! Serializable mirrors of engine/runtime types, plus the stable short-name
//! mappings (reason codes, permit states, errors) shared with the CLI.

use std::collections::BTreeMap;

use permo_core::{
    ActorId, Control, ControlKindId, Decision, PackRef, PointId, Reason, ReasonCode, SpaceId,
    SystemId, TimeError, TimeWindow, Timestamp, Verdict,
};
use permo_engine::RecheckOutcome;
use permo_mod_competency::CompetencyError;
use permo_mod_gas_tests::GasError;
use permo_mod_isolations::{IsolationError, IsolationPoint, System};
use permo_mod_permits::{PermitError, PermitState, Transition};
use permo_runtime::RuntimeError;
use serde::{Deserialize, Serialize};

use crate::command::SignatureInput;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackPin {
    pub id: String,
    pub version: String,
    pub content_hash: String,
}

/// A recorded electronic signature: the statement the actor signed (id,
/// version and SHA-256 of its text) and when they re-authenticated.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignatureDto {
    pub statement_id: String,
    pub statement_version: u32,
    pub statement_hash: String,
    pub reauthenticated_at: Timestamp,
}

impl From<&SignatureInput> for SignatureDto {
    fn from(s: &SignatureInput) -> SignatureDto {
        SignatureDto {
            statement_id: s.statement_id.clone(),
            statement_version: s.statement_version,
            statement_hash: s.statement_hash.clone(),
            reauthenticated_at: s.reauthenticated_at,
        }
    }
}

impl From<&SignatureDto> for SignatureInput {
    fn from(s: &SignatureDto) -> SignatureInput {
        SignatureInput {
            statement_id: s.statement_id.clone(),
            statement_version: s.statement_version,
            statement_hash: s.statement_hash.clone(),
            reauthenticated_at: s.reauthenticated_at,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowDto {
    pub start: Timestamp,
    pub end: Option<Timestamp>,
}

impl TryFrom<WindowDto> for TimeWindow {
    type Error = TimeError;

    fn try_from(w: WindowDto) -> Result<TimeWindow, TimeError> {
        TimeWindow::new(w.start, w.end)
    }
}

impl From<&TimeWindow> for WindowDto {
    fn from(w: &TimeWindow) -> WindowDto {
        WindowDto {
            start: w.start,
            end: w.end,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "snake_case", deny_unknown_fields)]
pub enum TransitionDto {
    Request,
    Approve,
    Reject,
    Issue,
    Suspend { reason: String },
    Resume,
    Complete,
    Close,
    Cancel,
    Handover { to: String },
    AcceptHandover,
    WithdrawHandover,
}

impl From<&Transition> for TransitionDto {
    fn from(t: &Transition) -> TransitionDto {
        match t {
            Transition::Request => TransitionDto::Request,
            Transition::Approve => TransitionDto::Approve,
            Transition::Reject => TransitionDto::Reject,
            Transition::Issue => TransitionDto::Issue,
            Transition::Suspend { reason } => TransitionDto::Suspend {
                reason: reason.clone(),
            },
            Transition::Resume => TransitionDto::Resume,
            Transition::Complete => TransitionDto::Complete,
            Transition::Close => TransitionDto::Close,
            Transition::Cancel => TransitionDto::Cancel,
            Transition::Handover { to } => TransitionDto::Handover {
                to: to.as_str().to_string(),
            },
            Transition::AcceptHandover => TransitionDto::AcceptHandover,
            Transition::WithdrawHandover => TransitionDto::WithdrawHandover,
        }
    }
}

impl From<&TransitionDto> for Transition {
    fn from(t: &TransitionDto) -> Transition {
        match t {
            TransitionDto::Request => Transition::Request,
            TransitionDto::Approve => Transition::Approve,
            TransitionDto::Reject => Transition::Reject,
            TransitionDto::Issue => Transition::Issue,
            TransitionDto::Suspend { reason } => Transition::Suspend {
                reason: reason.clone(),
            },
            TransitionDto::Resume => Transition::Resume,
            TransitionDto::Complete => Transition::Complete,
            TransitionDto::Close => Transition::Close,
            TransitionDto::Cancel => Transition::Cancel,
            TransitionDto::Handover { to } => Transition::Handover {
                to: ActorId::new(to.clone()),
            },
            TransitionDto::AcceptHandover => Transition::AcceptHandover,
            TransitionDto::WithdrawHandover => Transition::WithdrawHandover,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlDto {
    pub kind: String,
    pub params: BTreeMap<String, String>,
}

impl From<&Control> for ControlDto {
    fn from(c: &Control) -> ControlDto {
        ControlDto {
            kind: c.kind.as_str().to_string(),
            params: c.params.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReasonDto {
    pub code: String,
    pub source: String,
    pub message: String,
    pub related: Vec<String>,
}

impl From<&Reason> for ReasonDto {
    fn from(r: &Reason) -> ReasonDto {
        ReasonDto {
            code: reason_code_short(&r.code),
            source: r.source.clone(),
            message: r.message.clone(),
            related: r.related.iter().map(|a| a.as_str().to_string()).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinRef {
    pub id: String,
    pub version: String,
}

impl From<&PackRef> for PinRef {
    fn from(p: &PackRef) -> PinRef {
        PinRef {
            id: p.id.clone(),
            version: p.version.to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionDto {
    /// `green`, `conditional` or `red`.
    pub verdict: String,
    pub controls: Vec<ControlDto>,
    pub reasons: Vec<ReasonDto>,
    pub evaluated_at: Timestamp,
    pub packs: Vec<PinRef>,
}

impl From<&Decision> for DecisionDto {
    fn from(d: &Decision) -> DecisionDto {
        let controls = match &d.verdict {
            Verdict::Conditional(cs) => cs.iter().map(ControlDto::from).collect(),
            Verdict::Green | Verdict::Red => Vec::new(),
        };
        DecisionDto {
            verdict: verdict_name(&d.verdict).to_string(),
            controls,
            reasons: d.reasons.iter().map(ReasonDto::from).collect(),
            evaluated_at: d.evaluated_at,
            packs: d.packs.iter().map(PinRef::from).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecheckDto {
    pub activity: String,
    pub decision: DecisionDto,
}

impl From<&RecheckOutcome> for RecheckDto {
    fn from(r: &RecheckOutcome) -> RecheckDto {
        RecheckDto {
            activity: r.activity.as_str().to_string(),
            decision: DecisionDto::from(&r.decision),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case", deny_unknown_fields)]
pub enum OutcomeDto {
    Ok,
    State { state: String },
    Error { error: String },
}

fn verdict_name(v: &Verdict) -> &'static str {
    match v {
        Verdict::Green => "green",
        Verdict::Conditional(_) => "conditional",
        Verdict::Red => "red",
    }
}

/// Short form of a reason code (also used by scenario `expect_reason`).
pub fn reason_code_short(code: &ReasonCode) -> String {
    match code {
        ReasonCode::InvalidInput => "invalid-input".into(),
        ReasonCode::UnknownWorkType => "unknown-work-type".into(),
        ReasonCode::UnknownHazard => "unknown-hazard".into(),
        ReasonCode::NoLevelData => "no-level-data".into(),
        ReasonCode::HazardConflict { tag } => format!("hazard:{}", tag.as_str()),
        ReasonCode::MatrixForbidden => "matrix:forbidden".into(),
        ReasonCode::MatrixConditional => "matrix:conditional".into(),
        ReasonCode::AreaClosed => "area-closed".into(),
        ReasonCode::ConstraintFailure { constraint } => {
            format!("constraint-failure:{constraint}")
        }
        ReasonCode::ControlMissing { kind } => control_short("control-missing", kind),
        ReasonCode::ControlExpired { kind } => control_short("control-expired", kind),
        ReasonCode::SystemLockedOut {
            system,
            certificates,
        } => {
            let ids: Vec<&str> = certificates.iter().map(|c| c.as_str()).collect();
            format!("system-locked-out:{}:{}", system.as_str(), ids.join(","))
        }
        ReasonCode::AtmosphereUnsafe { tag, spaces } => {
            let ids: Vec<&str> = spaces.iter().map(|s| s.as_str()).collect();
            format!("atmosphere-unsafe:{}:{}", tag.as_str(), ids.join(","))
        }
    }
}

fn control_short(prefix: &str, kind: &ControlKindId) -> String {
    format!("{prefix}:{}", kind.as_str())
}

/// Scenario/event name of a permit state.
pub fn state_name(state: &PermitState) -> &'static str {
    match state {
        PermitState::Draft => "draft",
        PermitState::Requested => "requested",
        PermitState::Approved { blocked: false } => "approved",
        PermitState::Approved { blocked: true } => "approved_blocked",
        PermitState::Active => "active",
        PermitState::ActiveOverridden { .. } => "active_overridden",
        PermitState::Suspended {
            by_system: false, ..
        } => "suspended",
        PermitState::Suspended {
            by_system: true, ..
        } => "suspended_system",
        PermitState::AwaitingClose => "awaiting_close",
        PermitState::Expired => "expired",
        PermitState::Closed => "closed",
        PermitState::Rejected => "rejected",
        PermitState::Cancelled => "cancelled",
    }
}

/// `error:<Variant>` name: the `PermitError` variant for permit errors,
/// otherwise the `RuntimeError` variant.
pub fn error_name(e: &RuntimeError) -> &'static str {
    match e {
        RuntimeError::Permit(p) => match p {
            PermitError::UnknownPermit => "UnknownPermit",
            PermitError::UnknownPermitType => "UnknownPermitType",
            PermitError::Forbidden { .. } => "Forbidden",
            PermitError::TrainingNotCurrent { .. } => "TrainingNotCurrent",
            PermitError::HolderTrainingNotCurrent { .. } => "HolderTrainingNotCurrent",
            PermitError::InvalidTransition { .. } => "InvalidTransition",
            PermitError::Blocked(_) => "Blocked",
            PermitError::ControlsNotConfirmed(_) => "ControlsNotConfirmed",
            PermitError::WindowTooLong => "WindowTooLong",
            PermitError::InvalidWindow => "InvalidWindow",
            PermitError::InvalidOverride(_) => "InvalidOverride",
            PermitError::IsolationNotVerified { .. } => "IsolationNotVerified",
            PermitError::JoinedToLostIsolation { .. } => "JoinedToLostIsolation",
            PermitError::IsolationRequired => "IsolationRequired",
            PermitError::SystemLockedOut { .. } => "SystemLockedOut",
            PermitError::LeaveNotAllowed => "LeaveNotAllowed",
            PermitError::EvidenceLinked => "EvidenceLinked",
            PermitError::GasEvidenceMissing { .. } => "GasEvidenceMissing",
            PermitError::AtmosphereUnsafe { .. } => "AtmosphereUnsafe",
            PermitError::Site(_) => "Site",
        },
        RuntimeError::Site(_) => "Site",
        RuntimeError::Registry(_) => "Registry",
        RuntimeError::Engine(_) => "Engine",
        RuntimeError::Geometry(_) => "Geometry",
        RuntimeError::UnknownArea(_) => "UnknownArea",
        RuntimeError::JoinNotAllowed { .. } => "JoinNotAllowed",
        RuntimeError::NotHolder { .. } => "NotHolder",
        RuntimeError::NoSiteRole => "NoSiteRole",
        RuntimeError::IsolationStatementsMissing => "IsolationStatementsMissing",
        RuntimeError::GasStatementsRequired => "GasStatementsRequired",
        RuntimeError::GasPacksConflict => "GasPacksConflict",
        RuntimeError::Gas(g) => match g {
            GasError::UnknownSpace(_) => "UnknownSpace",
            GasError::UnknownGas(_) => "UnknownGas",
            GasError::NoGases => "NoGases",
            GasError::NoGasNamed => "NoGasNamed",
        },
        RuntimeError::Competency(c) => match c {
            CompetencyError::UnknownCourse => "UnknownCourse",
            CompetencyError::BadTrainingDates => "BadTrainingDates",
            CompetencyError::SelfRecording => "SelfRecording",
            CompetencyError::UnknownTrainingRecord => "UnknownTrainingRecord",
            CompetencyError::AlreadyWithdrawn => "AlreadyWithdrawn",
        },
        RuntimeError::Isolation(i) => match i {
            IsolationError::InvalidId(_) => "InvalidId",
            IsolationError::InvalidSystem { .. } => "InvalidSystem",
            IsolationError::UnknownSpace { .. } => "UnknownSpace",
            IsolationError::UnknownSystem(_) => "UnknownSystem",
            IsolationError::SystemRetired(_) => "SystemRetired",
            IsolationError::SystemHeld(_) => "SystemHeld",
            IsolationError::DuplicateSystem(_) => "DuplicateSystem",
            IsolationError::UnknownCertificate(_) => "UnknownCertificate",
            IsolationError::DuplicateCertificate(_) => "DuplicateCertificate",
            IsolationError::NoSystems(_) => "NoSystems",
            IsolationError::UnknownPoint { .. } => "UnknownPoint",
            IsolationError::CertificateState { .. } => "CertificateState",
            IsolationError::PermitsJoined { .. } => "PermitsJoined",
            IsolationError::NotCovered { .. } => "NotCovered",
            IsolationError::NotJoined { .. } => "NotJoined",
        },
    }
}

/// One isolation point of a system, as given to `DefineSystem` and
/// recorded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointDto {
    pub id: String,
    pub name: String,
    pub space: String,
    /// Free text, e.g. "Open breaker 2.4, lock and tag".
    pub method: String,
}

/// A system as given to `DefineSystem` (isolations design §5.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemDto {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub serves: Vec<String>,
    pub points: Vec<PointDto>,
}

impl From<&IsolationPoint> for PointDto {
    fn from(p: &IsolationPoint) -> PointDto {
        PointDto {
            id: p.id.as_str().to_string(),
            name: p.name.clone(),
            space: p.space.as_str().to_string(),
            method: p.method.clone(),
        }
    }
}

impl From<&PointDto> for IsolationPoint {
    fn from(p: &PointDto) -> IsolationPoint {
        IsolationPoint {
            id: PointId::new(p.id.clone()),
            name: p.name.clone(),
            space: SpaceId::new(p.space.clone()),
            method: p.method.clone(),
        }
    }
}

impl From<&System> for SystemDto {
    fn from(s: &System) -> SystemDto {
        SystemDto {
            id: s.id.as_str().to_string(),
            name: s.name.clone(),
            kind: s.kind.clone(),
            serves: s.serves.iter().map(|x| x.as_str().to_string()).collect(),
            points: s.points.iter().map(PointDto::from).collect(),
        }
    }
}

impl SystemDto {
    /// The (active, not retired) system this describes.
    pub fn to_system(&self) -> System {
        System {
            id: SystemId::new(self.id.clone()),
            name: self.name.clone(),
            kind: self.kind.clone(),
            serves: self.serves.iter().map(SpaceId::new).collect(),
            points: self.points.iter().map(IsolationPoint::from).collect(),
            retired: false,
        }
    }
}
