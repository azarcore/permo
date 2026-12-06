//! The event body: one variant per command kind, field order is part of the
//! canonical encoding.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use permo_core::{Reading, SystemNeed, Timestamp};
use permo_spatial::Shape;
use serde::{Deserialize, Serialize};

use crate::dto::{
    DecisionDto, OutcomeDto, PackPin, RecheckDto, SignatureDto, SystemDto, TransitionDto, WindowDto,
};
use crate::effects::{Effects, Snapshot};

/// `signature` (on `PacksActivated`, `PermitTransitioned`,
/// `ControlConfirmed`, `PermitOverridden`, the isolation, gas and training
/// events) is the signature presented with the command, recorded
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
        /// The systems the work needs isolated or live (engine 0.4.0 on;
        /// omitted when none).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        systems: Vec<SystemNeed>,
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
        /// The isolation certificates the permit left in this command (it
        /// reached Closed, Cancelled or Rejected), in id order; omitted when
        /// none (engine 0.4.0 on).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        left: Vec<String>,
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
    /// A system defined or replaced (isolations design §5.1).
    SystemDefined {
        by: String,
        system: SystemDto,
        now: Timestamp,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
        signature: Option<SignatureDto>,
        /// The state this event produced. See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    SystemRetired {
        by: String,
        system: String,
        now: Timestamp,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
        signature: Option<SignatureDto>,
        /// The state this event produced. See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    /// A Draft isolation certificate planned over `systems` (design §5.2).
    IsolationPlanned {
        by: String,
        certificate: String,
        systems: Vec<String>,
        now: Timestamp,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
        signature: Option<SignatureDto>,
        /// The state this event produced. See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    /// One signed lock of a point of a certificate.
    PointLocked {
        by: String,
        certificate: String,
        system: String,
        point: String,
        now: Timestamp,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
        signature: Option<SignatureDto>,
        /// The state this event produced. See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    IsolationVerified {
        by: String,
        certificate: String,
        now: Timestamp,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
        signature: Option<SignatureDto>,
        /// The state this event produced. See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    IsolationJoined {
        by: String,
        certificate: String,
        permit: String,
        now: Timestamp,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
        signature: Option<SignatureDto>,
        /// The state this event produced. See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    IsolationLeft {
        by: String,
        certificate: String,
        permit: String,
        now: Timestamp,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
        signature: Option<SignatureDto>,
        /// The state this event produced. See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    IsolationRemoved {
        by: String,
        certificate: String,
        now: Timestamp,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
        signature: Option<SignatureDto>,
        /// The state this event produced. See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    /// A certificate reported lost (never refused for a known certificate);
    /// `reason` is free text.
    IsolationLost {
        by: String,
        certificate: String,
        reason: String,
        now: Timestamp,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
        signature: Option<SignatureDto>,
        /// The state this event produced. See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    /// A test of a leaf space's air (gas tests design §5.2): its inputs, and
    /// `test`, the id the runtime assigned (`GT-<n>`; `None` when the
    /// command failed). Engine 0.5.0 on.
    GasTestRecorded {
        by: String,
        space: String,
        /// Gas id to reading, as decimal strings.
        readings: BTreeMap<String, Reading>,
        instrument: String,
        test: Option<String>,
        now: Timestamp,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
        signature: Option<SignatureDto>,
        /// The state this event produced. See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    /// Gas reported in a space: its inputs, and `report`, the id the
    /// runtime assigned (`GR-<n>`; `None` when the command failed). `note`
    /// is free text. Engine 0.5.0 on.
    GasReported {
        by: String,
        space: String,
        gases: Vec<String>,
        note: String,
        report: Option<String>,
        now: Timestamp,
        outcome: OutcomeDto,
        rechecks: Vec<RecheckDto>,
        signature: Option<SignatureDto>,
        /// The state this event produced. See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    /// Training recorded (competency design §5.2): its inputs (dates as
    /// `YYYY-MM-DD`; `expires_on` as given, `None` for the course's
    /// default), and `record`, the id the runtime assigned (`TR-<n>`;
    /// `None` when the command failed). Nothing is re-checked: training
    /// gates actions, not running work. Engine 0.6.0 on.
    TrainingRecorded {
        by: String,
        actor: String,
        course: String,
        passed_on: NaiveDate,
        expires_on: Option<NaiveDate>,
        certificate_sha256: String,
        record: Option<String>,
        now: Timestamp,
        outcome: OutcomeDto,
        signature: Option<SignatureDto>,
        /// The state this event produced. See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
    },
    /// Training record `record` withdrawn. Engine 0.6.0 on.
    TrainingWithdrawn {
        by: String,
        record: String,
        reason_sha256: String,
        now: Timestamp,
        outcome: OutcomeDto,
        signature: Option<SignatureDto>,
        /// The state this event produced. See [`Effects`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Effects>,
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

/// Matches every event kind that carries `effects`, binding the slot (a
/// reference, as `self` is) to `$slot` for `$some`; the other kinds give
/// `None`. The one list of such kinds, shared by [`EventBody::effects`] and
/// [`EventBody::effects_slot`].
macro_rules! with_effects_slot {
    ($body:expr, $slot:ident => $some:expr) => {
        match $body {
            EventBody::PacksActivated { effects: $slot, .. }
            | EventBody::RoleGranted { effects: $slot, .. }
            | EventBody::RoleRevoked { effects: $slot, .. }
            | EventBody::AreaClosed { effects: $slot, .. }
            | EventBody::AreaReopened { effects: $slot, .. }
            | EventBody::PermitCreated { effects: $slot, .. }
            | EventBody::PermitTransitioned { effects: $slot, .. }
            | EventBody::ControlConfirmed { effects: $slot, .. }
            | EventBody::PermitOverridden { effects: $slot, .. }
            | EventBody::Ticked { effects: $slot, .. }
            | EventBody::SystemDefined { effects: $slot, .. }
            | EventBody::SystemRetired { effects: $slot, .. }
            | EventBody::IsolationPlanned { effects: $slot, .. }
            | EventBody::PointLocked { effects: $slot, .. }
            | EventBody::IsolationVerified { effects: $slot, .. }
            | EventBody::IsolationJoined { effects: $slot, .. }
            | EventBody::IsolationLeft { effects: $slot, .. }
            | EventBody::IsolationRemoved { effects: $slot, .. }
            | EventBody::IsolationLost { effects: $slot, .. }
            | EventBody::GasTestRecorded { effects: $slot, .. }
            | EventBody::GasReported { effects: $slot, .. }
            | EventBody::TrainingRecorded { effects: $slot, .. }
            | EventBody::TrainingWithdrawn { effects: $slot, .. } => $some,
            EventBody::SiteCreated { .. }
            | EventBody::CheckRecorded { .. }
            | EventBody::EngineUpgraded { .. } => None,
        }
    };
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
            EventBody::SystemDefined { .. } => "system_defined",
            EventBody::SystemRetired { .. } => "system_retired",
            EventBody::IsolationPlanned { .. } => "isolation_planned",
            EventBody::PointLocked { .. } => "point_locked",
            EventBody::IsolationVerified { .. } => "isolation_verified",
            EventBody::IsolationJoined { .. } => "isolation_joined",
            EventBody::IsolationLeft { .. } => "isolation_left",
            EventBody::IsolationRemoved { .. } => "isolation_removed",
            EventBody::IsolationLost { .. } => "isolation_lost",
            EventBody::GasTestRecorded { .. } => "gas_test_recorded",
            EventBody::GasReported { .. } => "gas_reported",
            EventBody::TrainingRecorded { .. } => "training_recorded",
            EventBody::TrainingWithdrawn { .. } => "training_withdrawn",
        }
    }

    /// The recorded effects; `None` for kinds without them (`SiteCreated`,
    /// `CheckRecorded`, `EngineUpgraded`) and for events of engines before
    /// [`crate::EFFECTS_SINCE`].
    pub fn effects(&self) -> Option<&Effects> {
        with_effects_slot!(self, slot => slot.as_ref())
    }

    /// The `effects` slot of kinds that have one.
    pub fn effects_slot(&mut self) -> Option<&mut Option<Effects>> {
        with_effects_slot!(self, slot => Some(slot))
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
            | EventBody::CheckRecorded { by, .. }
            | EventBody::SystemDefined { by, .. }
            | EventBody::SystemRetired { by, .. }
            | EventBody::IsolationPlanned { by, .. }
            | EventBody::PointLocked { by, .. }
            | EventBody::IsolationVerified { by, .. }
            | EventBody::IsolationJoined { by, .. }
            | EventBody::IsolationLeft { by, .. }
            | EventBody::IsolationRemoved { by, .. }
            | EventBody::IsolationLost { by, .. }
            | EventBody::GasTestRecorded { by, .. }
            | EventBody::GasReported { by, .. }
            | EventBody::TrainingRecorded { by, .. }
            | EventBody::TrainingWithdrawn { by, .. } => Some(by),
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
            | EventBody::EngineUpgraded { now, .. }
            | EventBody::SystemDefined { now, .. }
            | EventBody::SystemRetired { now, .. }
            | EventBody::IsolationPlanned { now, .. }
            | EventBody::PointLocked { now, .. }
            | EventBody::IsolationVerified { now, .. }
            | EventBody::IsolationJoined { now, .. }
            | EventBody::IsolationLeft { now, .. }
            | EventBody::IsolationRemoved { now, .. }
            | EventBody::IsolationLost { now, .. }
            | EventBody::GasTestRecorded { now, .. }
            | EventBody::GasReported { now, .. }
            | EventBody::TrainingRecorded { now, .. }
            | EventBody::TrainingWithdrawn { now, .. } => Some(*now),
        }
    }
}
