//! The event body: one variant per command kind, field order is part of the
//! canonical encoding.

use permo_core::Timestamp;
use permo_spatial::Shape;
use serde::{Deserialize, Serialize};

use crate::dto::{
    DecisionDto, OutcomeDto, PackPin, RecheckDto, SignatureDto, TransitionDto, WindowDto,
};
use crate::effects::{Effects, Snapshot};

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
        /// The state this event produced (from engine 0.3.0 on; `None` in
        /// older segments). See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    RoleGranted {
        by: String,
        actor: String,
        role: String,
        now: Timestamp,
        outcome: OutcomeDto,
        /// The state this event produced (from engine 0.3.0 on; `None` in
        /// older segments). See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    RoleRevoked {
        by: String,
        actor: String,
        role: String,
        now: Timestamp,
        outcome: OutcomeDto,
        /// The state this event produced (from engine 0.3.0 on; `None` in
        /// older segments). See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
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
        /// The state this event produced (from engine 0.3.0 on; `None` in
        /// older segments). See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    AreaReopened {
        by: String,
        area: String,
        now: Timestamp,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
        /// The state this event produced (from engine 0.3.0 on; `None` in
        /// older segments). See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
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
        /// The state this event produced (from engine 0.3.0 on; `None` in
        /// older segments). See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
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
        /// The state this event produced (from engine 0.3.0 on; `None` in
        /// older segments). See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    ControlConfirmed {
        by: String,
        permit: String,
        control: String,
        now: Timestamp,
        outcome: OutcomeDto,
        signature: Option<SignatureDto>,
        /// The state this event produced (from engine 0.3.0 on; `None` in
        /// older segments). See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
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
        /// The state this event produced (from engine 0.3.0 on; `None` in
        /// older segments). See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    Ticked {
        now: Timestamp,
        changed: Vec<String>,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
        /// The state this event produced (from engine 0.3.0 on; `None` in
        /// older segments). See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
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
        /// The whole site state after the upgrade (spec §9); recomputed and
        /// compared whenever the upgrade is re-executed.
        checkpoint: Snapshot,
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

    /// The recorded effects; `None` for kinds without them (`SiteCreated`,
    /// `CheckRecorded`, `EngineUpgraded`) and for events of engines before
    /// [`crate::EFFECTS_SINCE`].
    pub fn effects(&self) -> Option<&Effects> {
        match self {
            EventBody::PacksActivated { effects, .. }
            | EventBody::RoleGranted { effects, .. }
            | EventBody::RoleRevoked { effects, .. }
            | EventBody::AreaClosed { effects, .. }
            | EventBody::AreaReopened { effects, .. }
            | EventBody::PermitCreated { effects, .. }
            | EventBody::PermitTransitioned { effects, .. }
            | EventBody::ControlConfirmed { effects, .. }
            | EventBody::PermitOverridden { effects, .. }
            | EventBody::Ticked { effects, .. } => effects.as_ref(),
            EventBody::SiteCreated { .. }
            | EventBody::CheckRecorded { .. }
            | EventBody::EngineUpgraded { .. } => None,
        }
    }

    /// The `effects` slot of kinds that have one.
    pub fn effects_slot(&mut self) -> Option<&mut Option<Effects>> {
        match self {
            EventBody::PacksActivated { effects, .. }
            | EventBody::RoleGranted { effects, .. }
            | EventBody::RoleRevoked { effects, .. }
            | EventBody::AreaClosed { effects, .. }
            | EventBody::AreaReopened { effects, .. }
            | EventBody::PermitCreated { effects, .. }
            | EventBody::PermitTransitioned { effects, .. }
            | EventBody::ControlConfirmed { effects, .. }
            | EventBody::PermitOverridden { effects, .. }
            | EventBody::Ticked { effects, .. } => Some(effects),
            EventBody::SiteCreated { .. }
            | EventBody::CheckRecorded { .. }
            | EventBody::EngineUpgraded { .. } => None,
        }
    }

    /// The recorded effects, mutably (`None` when there are none).
    pub fn effects_mut(&mut self) -> Option<&mut Effects> {
        self.effects_slot().and_then(Option::as_mut)
    }

    /// The acting actor; `None` for system events.
    pub fn actor(&self) -> Option<&str> {
        match self {
            EventBody::PacksActivated { by, .. }
            | EventBody::RoleGranted { by, .. }
            | EventBody::RoleRevoked { by, .. }
            | EventBody::AreaClosed { by, .. }
            | EventBody::AreaReopened { by, .. }
            | EventBody::PermitCreated { by, .. }
            | EventBody::PermitTransitioned { by, .. }
            | EventBody::ControlConfirmed { by, .. }
            | EventBody::PermitOverridden { by, .. }
            | EventBody::CheckRecorded { by, .. } => Some(by),
            EventBody::SiteCreated { .. }
            | EventBody::Ticked { .. }
            | EventBody::EngineUpgraded { .. } => None,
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
