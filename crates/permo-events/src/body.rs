//! The event body: one variant per command kind, field order is part of the
//! canonical encoding.

use permo_core::Timestamp;
use permo_spatial::Shape;
use serde::{Deserialize, Serialize};

use crate::dto::{
    DecisionDto, OutcomeDto, PackPin, RecheckDto, SignatureDto, TransitionDto, WindowDto,
};

/// `signature` (on `PacksActivated`, `PermitTransitioned`,
/// `ControlConfirmed` and `PermitOverridden`) is the signature presented with the command, recorded
/// as given (also when the command failed because of it); `None` when none
/// was presented (outcome `SignatureRequired`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EventBody {
    SiteCreated {
        site: String,
        /// The engine version that produced the events after this one, up
        /// to the next `EngineUpgraded`; a version outside
        /// [`crate::ENGINE_HISTORY`] is refused on replay.
        engine_version: String,
        site_model_toml: String,
        vocabulary_toml: String,
        packs: Vec<PackPin>,
        admins: Vec<String>,
    },
    PacksActivated {
        by: String,
        packs: Vec<PackPin>,
        now: Timestamp,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
        signature: Option<SignatureDto>,
    },
    RoleGranted {
        by: String,
        actor: String,
        role: String,
        now: Timestamp,
        outcome: OutcomeDto,
    },
    RoleRevoked {
        by: String,
        actor: String,
        role: String,
        now: Timestamp,
        outcome: OutcomeDto,
    },
    AreaClosed {
        by: String,
        area: String,
        label: String,
        volume: Shape,
        window: WindowDto,
        now: Timestamp,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
    },
    AreaReopened {
        by: String,
        area: String,
        now: Timestamp,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
    },
    PermitCreated {
        by: String,
        permit: String,
        permit_type: String,
        holder: String,
        volume: Shape,
        window: WindowDto,
        now: Timestamp,
        outcome: OutcomeDto,
    },
    /// `decision` is the permit's `last_decision` after the command when the
    /// transition is `Approve`, `Issue` or `Resume` (including when they fail
    /// with `Blocked`); `None` for every other transition.
    PermitTransitioned {
        by: String,
        permit: String,
        transition: TransitionDto,
        now: Timestamp,
        outcome: OutcomeDto,
        decision: Option<DecisionDto>,
        rechecks: Vec<RecheckDto>,
        signature: Option<SignatureDto>,
    },
    ControlConfirmed {
        by: String,
        permit: String,
        control: String,
        now: Timestamp,
        outcome: OutcomeDto,
        signature: Option<SignatureDto>,
    },
    /// An emergency override (spec §15.9); `outcome` is
    /// `active_overridden` on success. `reason` is free text.
    PermitOverridden {
        by: String,
        permit: String,
        reason: String,
        category: String,
        duration_minutes: u32,
        now: Timestamp,
        outcome: OutcomeDto,
        signature: Option<SignatureDto>,
        rechecks: Vec<RecheckDto>,
    },
    Ticked {
        now: Timestamp,
        changed: Vec<String>,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
    },
    CheckRecorded {
        by: String,
        work_type: String,
        volume: Shape,
        window: WindowDto,
        now: Timestamp,
        decision: DecisionDto,
    },
    /// The site moved from engine `from` to the newer engine `to`. System
    /// event (no actor, no signature) like `Ticked`: `rechecks` are the
    /// re-check results of every live permit under the new engine.
    EngineUpgraded {
        from: String,
        to: String,
        now: Timestamp,
        rechecks: Vec<RecheckDto>,
    },
}

impl EventBody {
    /// The snake_case tag of this variant.
    pub fn kind(&self) -> &'static str {
        match self {
            EventBody::SiteCreated { .. } => "site_created",
            EventBody::PacksActivated { .. } => "packs_activated",
            EventBody::RoleGranted { .. } => "role_granted",
            EventBody::RoleRevoked { .. } => "role_revoked",
            EventBody::AreaClosed { .. } => "area_closed",
            EventBody::AreaReopened { .. } => "area_reopened",
            EventBody::PermitCreated { .. } => "permit_created",
            EventBody::PermitTransitioned { .. } => "permit_transitioned",
            EventBody::ControlConfirmed { .. } => "control_confirmed",
            EventBody::PermitOverridden { .. } => "permit_overridden",
            EventBody::Ticked { .. } => "ticked",
            EventBody::CheckRecorded { .. } => "check_recorded",
            EventBody::EngineUpgraded { .. } => "engine_upgraded",
        }
    }

    /// Command time; `None` only for `SiteCreated`.
    pub fn now(&self) -> Option<Timestamp> {
        match self {
            EventBody::SiteCreated { .. } => None,
            EventBody::PacksActivated { now, .. }
            | EventBody::RoleGranted { now, .. }
            | EventBody::RoleRevoked { now, .. }
            | EventBody::AreaClosed { now, .. }
            | EventBody::AreaReopened { now, .. }
            | EventBody::PermitCreated { now, .. }
            | EventBody::PermitTransitioned { now, .. }
            | EventBody::ControlConfirmed { now, .. }
            | EventBody::PermitOverridden { now, .. }
            | EventBody::Ticked { now, .. }
            | EventBody::CheckRecorded { now, .. }
            | EventBody::EngineUpgraded { now, .. } => Some(*now),
        }
    }
}
