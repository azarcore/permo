//! Permit domain types (spec §9 lifecycle, §15.2 controls).

use std::collections::{BTreeMap, BTreeSet};

use permo_core::{
    ActivityId, ActorId, CertificateId, Control, ControlKindId, CourseId, Decision, Need, PackRef,
    PermitId, RoleId, SpaceId, SystemId, SystemNeed, TimeWindow, Timestamp, WorkTypeId,
};
use permo_engine::SiteError;
use permo_mod_isolations::IsolationGateError;
use permo_pack::TransitionName;
use permo_spatial::Shape;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PermitState {
    Draft,
    Requested,
    /// `blocked`: a re-check turned Red after approval; `Issue` fails until it clears.
    Approved {
        blocked: bool,
    },
    Active,
    /// Active under an emergency override (spec §15.9): the engine's verdict
    /// stays Red; Red re-checks do not suspend it until `expires_at`.
    ActiveOverridden {
        override_: Override,
    },
    Suspended {
        by_system: bool,
        reason: String,
    },
    AwaitingClose,
    Expired,
    Closed,
    Rejected,
    Cancelled,
}

impl PermitState {
    /// Variant name, as reported in [`PermitError::InvalidTransition`].
    pub fn name(&self) -> &'static str {
        match self {
            PermitState::Draft => "Draft",
            PermitState::Requested => "Requested",
            PermitState::Approved { .. } => "Approved",
            PermitState::Active => "Active",
            PermitState::ActiveOverridden { .. } => "ActiveOverridden",
            PermitState::Suspended { .. } => "Suspended",
            PermitState::AwaitingClose => "AwaitingClose",
            PermitState::Expired => "Expired",
            PermitState::Closed => "Closed",
            PermitState::Rejected => "Rejected",
            PermitState::Cancelled => "Cancelled",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Transition {
    Request,
    Approve,
    Reject,
    Issue,
    Suspend {
        reason: String,
    },
    Resume,
    Complete,
    Close,
    Cancel,
    /// Offers the permit to `to`; nothing moves until `AcceptHandover`.
    Handover {
        to: ActorId,
    },
    /// By the offered actor: becomes the holder.
    AcceptHandover,
    /// By the holder: cancels the pending offer.
    WithdrawHandover,
}

impl Transition {
    pub fn name(&self) -> TransitionName {
        match self {
            Transition::Request => TransitionName::Request,
            Transition::Approve => TransitionName::Approve,
            Transition::Reject => TransitionName::Reject,
            Transition::Issue => TransitionName::Issue,
            Transition::Suspend { .. } => TransitionName::Suspend,
            Transition::Resume => TransitionName::Resume,
            Transition::Complete => TransitionName::Complete,
            Transition::Close => TransitionName::Close,
            Transition::Cancel => TransitionName::Cancel,
            Transition::Handover { .. } => TransitionName::Handover,
            Transition::AcceptHandover => TransitionName::AcceptHandover,
            Transition::WithdrawHandover => TransitionName::WithdrawHandover,
        }
    }
}

/// A control attached to a permit, with its confirmation evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachedControl {
    pub control: Control,
    pub confirmed_by: Option<ActorId>,
    pub confirmed_at: Option<Timestamp>,
    pub valid_until: Option<Timestamp>,
}

impl AttachedControl {
    pub fn unconfirmed(control: Control) -> AttachedControl {
        AttachedControl {
            control,
            confirmed_by: None,
            confirmed_at: None,
            valid_until: None,
        }
    }

    /// Confirmed and not expired: `valid_until == now` counts as expired.
    pub fn is_confirmed_at(&self, now: Timestamp) -> bool {
        self.confirmed_by.is_some() && self.valid_until.is_none_or(|v| v > now)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    pub actor: ActorId,
    pub role: RoleId,
    pub transition: TransitionName,
    pub at: Timestamp,
}

/// An emergency override of a Red verdict (spec §15.9), by a holder of the
/// pack role `override-authority`, valid in `[signed_at, expires_at)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Override {
    pub by: ActorId,
    /// Free text; must not contain personal data.
    pub reason: String,
    /// One of the pack's override categories.
    pub category: String,
    pub signed_at: Timestamp,
    pub expires_at: Timestamp,
    /// The gate the permit returns to when the override expires.
    pub from: OverrideOrigin,
}

/// The state an override was made from (ruling S11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverrideOrigin {
    Requested,
    Approved,
    Suspended,
}

/// An offer to hand the permit to `to`, awaiting their acceptance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingHandover {
    pub to: ActorId,
    pub offered_by: ActorId,
    pub offered_at: Timestamp,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Permit {
    pub id: PermitId,
    /// Namespaced: `"<pack-id>/<permit-type-id>"`.
    pub permit_type: String,
    pub work_type: WorkTypeId,
    pub volume: Shape,
    pub window: TimeWindow,
    pub holder: ActorId,
    pub pending_handover: Option<PendingHandover>,
    pub state: PermitState,
    /// Whether the permit went through `Approve` (ruling S18). An override
    /// from `Requested` stands in for the approval only while it lasts: a
    /// permit suspended under such an override must still be approved before
    /// it can be resumed.
    pub approved: bool,
    pub pack: PackRef,
    pub controls: Vec<AttachedControl>,
    pub signatures: Vec<Signature>,
    /// Every override of this permit, current and expired, in order.
    pub overrides: Vec<Override>,
    pub last_decision: Option<Decision>,
    /// The systems the work needs isolated or live (isolations design §5.3),
    /// as named at creation; empty for permits naming none.
    pub systems: Vec<SystemNeed>,
    /// Whether the pack version the permit was created under marks its type
    /// `isolation = "required"` (isolations design §5.3, ruling R15): fixed
    /// at creation, so a later pack activation neither adds nor drops the
    /// `Request` check.
    pub isolation_required: bool,
    /// Whether the pack version the permit was created under marks its type
    /// `gas_test = "required"` (gas tests design §5.3, mirroring R15): fixed
    /// at creation. When true, the pack's evidence-linked control was
    /// attached, unconfirmed, at creation.
    pub gas_test_required: bool,
    /// The courses the holder must have current (competency design §5.3),
    /// from the permit type in the pack version the permit was created
    /// under: fixed at creation, so a later activation neither adds nor
    /// drops the holder gates.
    pub holder_requires: BTreeSet<CourseId>,
}

impl Permit {
    /// The id of the permit's activity in the site: `permit:<id>`.
    pub fn activity_id(&self) -> ActivityId {
        permit_activity_id(&self.id)
    }

    /// The systems the work needs with `need`, in the order named.
    pub fn systems_needing(&self, need: Need) -> Vec<SystemId> {
        self.systems
            .iter()
            .filter(|s| s.need == need)
            .map(|s| s.system.clone())
            .collect()
    }
}

/// The id of permit `id`'s activity in the site: `permit:<id>`.
pub fn permit_activity_id(id: &PermitId) -> ActivityId {
    ActivityId::new(format!("permit:{id}"))
}

/// Who is acting and with which roles, at the time of the command
/// (competency design §5.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActorContext {
    pub id: ActorId,
    /// The usable roles: granted roles whose courses are all current, and
    /// the site admin. Risk-increasing actions check these.
    pub roles: BTreeSet<RoleId>,
    /// Every granted role, training current or not. Actions that make the
    /// site safer check these.
    pub held: BTreeSet<RoleId>,
    /// For each role held that is not usable: the courses not current.
    pub lapsed: BTreeMap<RoleId, BTreeSet<CourseId>>,
    /// For the site admin: each pack role it stands in for that has
    /// requirements and is not granted (gas tester, isolation authority,
    /// area authority), with its courses not current (empty when usable).
    /// Only the checks of those roles' named jobs consult these, through
    /// [`ActorContext::in_named_job`]; every other check ignores them, so a
    /// stand-in role never satisfies a step that needs a grant.
    pub stand_in: BTreeMap<RoleId, BTreeSet<CourseId>>,
}

impl ActorContext {
    /// An actor whose granted `roles` are all usable (no course required).
    pub fn new(id: ActorId, roles: BTreeSet<RoleId>) -> ActorContext {
        ActorContext {
            id,
            held: roles.clone(),
            roles,
            lapsed: BTreeMap::new(),
            stand_in: BTreeMap::new(),
        }
    }

    /// The context in one of the named jobs the site admin stands in for
    /// (recording a gas test, the isolation-authority commands, closing and
    /// reopening an area; competency design §5.3): each stand-in role is
    /// held, and usable when its courses are current. Only the checks of
    /// those jobs use it.
    pub fn in_named_job(&self) -> ActorContext {
        let mut ctx = self.clone();
        for (role, missing) in &self.stand_in {
            ctx.held.insert(role.clone());
            if missing.is_empty() {
                ctx.roles.insert(role.clone());
            } else {
                ctx.lapsed.insert(role.clone(), missing.clone());
            }
        }
        ctx.stand_in.clear();
        ctx
    }

    /// The shared role check of a risk-increasing action: the first of
    /// `needed` the actor may use. Otherwise `TrainingNotCurrent` naming
    /// the first of `needed` the actor holds with training missing, or
    /// `Forbidden`.
    pub fn authorised(&self, needed: &BTreeSet<RoleId>) -> Result<RoleId, PermitError> {
        if let Some(role) = needed.iter().find(|r| self.roles.contains(*r)) {
            return Ok(role.clone());
        }
        if let Some((role, courses)) = needed
            .iter()
            .find_map(|r| self.lapsed.get(r).map(|c| (r, c)))
        {
            return Err(PermitError::TrainingNotCurrent {
                role: role.clone(),
                courses: courses.clone(),
            });
        }
        Err(PermitError::Forbidden {
            needed: needed.clone(),
        })
    }

    /// The role check of an action that makes the site safer: the first of
    /// `needed` the actor holds, training current or not; otherwise
    /// `Forbidden`.
    pub fn holding(&self, needed: &BTreeSet<RoleId>) -> Result<RoleId, PermitError> {
        needed
            .iter()
            .find(|r| self.held.contains(*r))
            .cloned()
            .ok_or_else(|| PermitError::Forbidden {
                needed: needed.clone(),
            })
    }
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum PermitError {
    #[error("unknown permit")]
    UnknownPermit,
    #[error("unknown permit type")]
    UnknownPermitType,
    #[error("forbidden: needs one of roles {needed:?}")]
    Forbidden { needed: BTreeSet<RoleId> },
    /// The actor holds `role` but these of its courses are not current.
    #[error("training not current for role {role}: {courses:?}")]
    TrainingNotCurrent {
        role: RoleId,
        courses: BTreeSet<CourseId>,
    },
    /// The (new) holder lacks these courses the permit type requires.
    #[error("the holder's training is not current: {courses:?}")]
    HolderTrainingNotCurrent { courses: BTreeSet<CourseId> },
    #[error("transition {transition:?} is not valid from state {from}")]
    InvalidTransition {
        from: String,
        transition: TransitionName,
    },
    #[error("blocked by the engine")]
    Blocked(Decision),
    #[error("controls not confirmed: {0:?}")]
    ControlsNotConfirmed(Vec<ControlKindId>),
    #[error("window is open-ended or longer than the permit type allows")]
    WindowTooLong,
    #[error("window end must be after its start")]
    InvalidWindow,
    #[error("invalid override: {0}")]
    InvalidOverride(String),
    /// `Issue`, `Resume` or override: an Isolated system is not covered by a
    /// Verified certificate the permit joined (isolations design §5.3).
    #[error("isolation not verified for systems {systems:?}")]
    IsolationNotVerified { systems: Vec<SystemId> },
    /// `Issue`, `Resume` or override while joined to a Lost certificate.
    #[error("joined to lost isolation certificates {certificates:?}")]
    JoinedToLostIsolation { certificates: Vec<CertificateId> },
    /// Emergency override of a permit whose verdict is Red because a system
    /// it needs live is locked out (ruling R14): an override never covers
    /// live work on a locked-out system.
    #[error(
        "systems {systems:?} the work needs live are locked out; an override cannot cover that"
    )]
    SystemLockedOut { systems: Vec<SystemId> },
    /// `Request` of a permit whose type requires isolation and that names no
    /// system with need Isolated.
    #[error("the permit type requires at least one system to be isolated")]
    IsolationRequired,
    /// Confirming a control whose kind is confirmed by gas-test evidence in
    /// the active packs, not by a signature (gas tests design §5.3).
    #[error("this control is confirmed by a recorded gas test, not by a signature")]
    EvidenceLinked,
    /// Emergency override of a permit with an evidence-linked control that
    /// is not confirmed and valid: an override never covers a missing gas
    /// test. `spaces`: the leaf spaces of the work without a valid pass.
    #[error("no valid passing gas test covers spaces {spaces:?}; an override cannot cover that")]
    GasEvidenceMissing { spaces: Vec<SpaceId> },
    /// Emergency override of a permit whose verdict is Red because of unsafe
    /// air: an override never covers it.
    #[error("the air in spaces {spaces:?} is unsafe; an override cannot cover that")]
    AtmosphereUnsafe { spaces: Vec<SpaceId> },
    /// Leaving an isolation certificate in a state that does not allow it.
    #[error("the permit cannot leave the isolation certificate in its current state")]
    LeaveNotAllowed,
    #[error(transparent)]
    Site(SiteError),
}

impl From<IsolationGateError> for PermitError {
    fn from(e: IsolationGateError) -> PermitError {
        match e {
            IsolationGateError::IsolationNotVerified { systems } => {
                PermitError::IsolationNotVerified { systems }
            }
            IsolationGateError::JoinedToLostIsolation { certificates } => {
                PermitError::JoinedToLostIsolation { certificates }
            }
        }
    }
}
