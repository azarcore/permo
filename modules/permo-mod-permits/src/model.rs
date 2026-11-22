//! Permit domain types (spec §9 lifecycle, §15.2 controls).

use std::collections::BTreeSet;

use permo_core::{
    ActivityId, ActorId, Control, ControlKindId, Decision, PackRef, PermitId, RoleId, TimeWindow,
    Timestamp, WorkTypeId,
};
use permo_engine::SiteError;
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
}

impl Permit {
    /// The id of the permit's activity in the site: `permit:<id>`.
    pub fn activity_id(&self) -> ActivityId {
        permit_activity_id(&self.id)
    }
}

/// The id of permit `id`'s activity in the site: `permit:<id>`.
pub fn permit_activity_id(id: &PermitId) -> ActivityId {
    ActivityId::new(format!("permit:{id}"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActorContext {
    pub id: ActorId,
    pub roles: BTreeSet<RoleId>,
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum PermitError {
    #[error("unknown permit")]
    UnknownPermit,
    #[error("unknown permit type")]
    UnknownPermitType,
    #[error("forbidden: needs one of roles {needed:?}")]
    Forbidden { needed: BTreeSet<RoleId> },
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
    #[error(transparent)]
    Site(SiteError),
}
