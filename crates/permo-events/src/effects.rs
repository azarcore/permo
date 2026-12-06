//! The `effects` record (engine 0.3.0 on): the state each event produced,
//! and the "recorded apply" path that rebuilds a site from it without
//! running any decision logic (spec §8.2).
//!
//! **Recorded:** every permit the event created or changed (its whole
//! mutable record: state, approval, holder, pending handover, controls,
//! signatures, overrides, last decision; and on creation its fixed origin),
//! every activity added or replaced (the activity and its reach bounds),
//! every activity removed, the role grants and revocations, the areas closed
//! and reopened, every system and isolation certificate defined or changed
//! (engine 0.4.0 on; whole values), every gas test and gas report recorded
//! and every space (a leaf, or a level or the site marked floor-wide) whose
//! atmosphere state changed (engine 0.5.0 on; whole values), every training
//! record recorded or withdrawn (engine 0.6.0 on; whole values), the active
//! packs and the signer's resolved role.
//!
//! **Rebuilt, not recorded:** an activity's hazard effect volumes, its reach
//! bounds and the site's spatial index are derived deterministically from
//! the recorded activity, the active packs and the site's levels by
//! `Site::add_activity`; the rebuilt reach must equal the recorded one. The
//! engine and pack set are rebuilt from the recorded pack pins (resolved and
//! hash-checked as on any replay).
//!
//! **Consistency checks** (all in [`apply`], each refusal an
//! `Inconsistent { seq, reason }`): time never goes backwards; a signer role
//! is held by the acting actor before the event and, unless the action makes
//! the site safer, usable at the event's time (its courses current in the
//! recorded training records; competency design §5.3), and role, pack and area
//! changes come with the role that authorises them; packs change only by a
//! successful activation of exactly those pins; removed activities exist and
//! rebuilt reaches match; areas closed and reopened match the zone
//! activities added and removed and the command's own area; a permit exists
//! unless this event created it (as `Draft`, from the command's inputs); a
//! permit's state changes only by a transition the lifecycle allows from its
//! recorded state (to the state that transition gives), by a successful
//! override, or by the system changes a re-check or tick makes; approval and
//! holder change only by `Approve` and `AcceptHandover`; role grants and
//! revocations match the command and the roles held; every re-checked
//! activity exists; a tick's changed permits and a successful transition's
//! or override's permit are among the recorded permits; a system or
//! certificate changes only as its own command does (define, retire, plan,
//! lock one point, verify from Applied, join a covering Verified certificate
//! by the holder, leave, remove with nobody joined, lost from a holding
//! state) or, for a permit reaching Closed, Cancelled or Rejected, by
//! leaving exactly the certificates its event lists; the isolation-authority
//! changes come with that role (or site admin); a permit joined to a
//! certificate reported lost may be suspended by the system; a gas test or
//! report is recorded only by a successful gas command, with the next id,
//! the command's inputs, actor and time, in a known space, a test judged
//! under the active gas pack with the outcome, tags and expiry its readings
//! give, and exactly the atmospheres the state rule changes; an
//! ActiveOverridden permit may be suspended by the system when a re-check
//! reports unsafe air or its gas-test evidence is lost; after every event
//! the gas book is well formed and agrees with the site's atmosphere
//! activities, no ActiveOverridden permit's decision carries
//! `AtmosphereUnsafe`, and after an evidence-syncing event no running
//! permit lacks valid gas-test evidence; a successful Request, Issue,
//! Resume, AcceptHandover or override passes the holder gate at the event's
//! time; a training record is recorded or withdrawn only by a successful
//! training command, as the competency book makes it; a confirmation is
//! signed by its control's confirming role and an override by the override
//! authority.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use permo_core::{
    ActivityId, ActorId, CertificateId, Control, ControlKindId, CourseId, Decision, GasId,
    GasReportId, GasTestId, HazardTag, ModuleId, Need, PackRef, PermitId, PointId, Reading, Reason,
    ReasonCode, RoleId, SpaceId, SystemId, SystemNeed, TimeWindow, Timestamp, TrainingRecordId,
    Verdict, WorkTypeId,
};
use permo_engine::{Activity, IndexedActivity};
use permo_mod_competency::{CompetencyBook, TrainingRecord, Withdrawal};
use permo_mod_gas_tests::{Atmosphere, GasBook, GasReport, GasTest, Outcome, leaf_spaces};
use permo_mod_isolations::{
    Certificate, CertificateState, IsolationBook, IsolationPoint, PointLock, System,
};
use permo_mod_permits::{
    AttachedControl, Override, OverrideOrigin, PendingHandover, Permit, PermitState, Signature,
    Transition, transition_allowed, unconfirmed_evidence,
};
use permo_pack::{COMPETENCY_ASSESSOR, GasTestRule, IsolationRule, Pack, TransitionName};
use permo_runtime::GAS_TESTER;
use permo_spatial::{Aabb, Shape};
use serde::{Deserialize, Serialize};

use crate::body::EventBody;
use crate::dto::{
    ControlDto, DecisionDto, OutcomeDto, PackPin, PinRef, PointDto, RecheckDto, SystemDto,
    TransitionDto, WindowDto, state_name,
};
use crate::roles::RoleBook;
use crate::state::{ReplayError, SiteState, SourceResolver, load_pinned, pack_set};
use crate::{AREA_AUTHORITY, ISOLATION_AUTHORITY, SITE_ADMIN};

/// Pack role that may override a Red verdict.
const OVERRIDE_AUTHORITY: &str = "override-authority";

/// The resulting state an event produced. Field order is part of the
/// canonical encoding; empty lists and an absent signer role are omitted.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effects {
    /// Every permit created or changed, in id order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permits: Vec<PermitRecord>,
    /// Every activity added or replaced, in id order, with its reach.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub activities_added: Vec<ActivityRecord>,
    /// Every activity removed, in id order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub activities_removed: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles_granted: Vec<RoleRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles_revoked: Vec<RoleRecord>,
    /// Area closures added (zone activities that did not exist before).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub areas_closed: Vec<String>,
    /// Area closures removed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub areas_reopened: Vec<String>,
    /// Every system defined, replaced or retired, in id order, with its
    /// whole value (engine 0.4.0 on).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub systems: Vec<SystemRecord>,
    /// Every isolation certificate planned or changed, in id order, with
    /// its whole value (engine 0.4.0 on).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub certificates: Vec<CertificateRecord>,
    /// The gas tests the event recorded, whole (engine 0.5.0 on).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gas_tests: Vec<GasTestRecord>,
    /// The gas reports the event recorded, whole (engine 0.5.0 on).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gas_reports: Vec<GasReportRecord>,
    /// Every space whose atmosphere state the event changed, in space id
    /// order, with its new state (engine 0.5.0 on): a leaf, or a level or
    /// the site marked floor-wide under a `mark_floor` gas pack.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub atmospheres: Vec<AtmosphereRecord>,
    /// Every training record the event recorded or withdrew, whole, in
    /// record order (engine 0.6.0 on).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub training: Vec<TrainingRecordRecord>,
    /// The active pack pins after the event.
    pub packs: Vec<PackPin>,
    /// The role the acting actor was authorised by, when the command
    /// succeeded and needed one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signer_role: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SigningRecord {
    pub permit_type: String,
    pub transition: TransitionName,
    pub role: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleRecord {
    pub actor: String,
    pub role: String,
}

/// A permit's record after the event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PermitRecord {
    pub id: String,
    /// The fixed fields, only on the event that created the permit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<PermitOrigin>,
    pub state: PermitStateRecord,
    pub approved: bool,
    pub holder: String,
    pub pending_handover: Option<HandoverRecord>,
    pub controls: Vec<ControlRecord>,
    pub signatures: Vec<SignatureRecord>,
    pub overrides: Vec<OverrideRecord>,
    /// The permit's last decision.
    pub decision: Option<DecisionDto>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PermitOrigin {
    pub permit_type: String,
    pub work_type: String,
    pub pack: PinRef,
    pub volume: Shape,
    pub window: WindowDto,
    /// The systems the permit needs isolated or live (fixed at creation;
    /// engine 0.4.0 on, omitted when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub systems: Vec<SystemNeed>,
    /// Whether the creating pack version required isolation for the permit
    /// type (ruling R15; engine 0.4.0 on, omitted when false).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub isolation_required: bool,
    /// Whether the creating pack version required a gas test for the
    /// permit type (gas tests design §5.3; engine 0.5.0 on, omitted when
    /// false).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gas_test_required: bool,
    /// The courses the creating pack version requires of the permit's
    /// holder, in id order (competency design §5.3; engine 0.6.0 on,
    /// omitted when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holder_requires: Vec<String>,
}

/// A system after the event (isolations design §5.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemRecord {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub serves: Vec<String>,
    pub points: Vec<PointDto>,
    pub retired: bool,
}

/// One point of a certificate and who locked it, when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointLockRecord {
    pub system: String,
    pub point: String,
    pub locked_by: Option<String>,
    pub locked_at: Option<Timestamp>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "snake_case", deny_unknown_fields)]
pub enum CertificateStateRecord {
    Draft,
    Applied,
    Verified,
    Removed,
    Lost {
        reason: String,
        by: String,
        at: Timestamp,
    },
}

/// An isolation certificate after the event (isolations design §5.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CertificateRecord {
    pub id: String,
    pub systems: Vec<String>,
    pub points: Vec<PointLockRecord>,
    pub state: CertificateStateRecord,
    /// Permits joined, in id order.
    pub joined: Vec<String>,
    pub verified_by: Option<String>,
    pub verified_at: Option<Timestamp>,
}

/// Every system and certificate of a site (a checkpoint's isolation book),
/// in id order; omitted from a checkpoint when both are empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IsolationsRecord {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub systems: Vec<SystemRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub certificates: Vec<CertificateRecord>,
}

impl IsolationsRecord {
    pub fn is_empty(&self) -> bool {
        self.systems.is_empty() && self.certificates.is_empty()
    }
}

/// A gas test's outcome (gas tests design §5.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "snake_case", deny_unknown_fields)]
pub enum GasOutcomeRecord {
    Pass,
    /// Gases outside a limit, in pack order.
    Fail {
        failed: Vec<String>,
    },
    /// Gases with no reading, in pack order.
    Incomplete {
        missing: Vec<String>,
    },
}

/// A recorded gas test, whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GasTestRecord {
    pub id: String,
    pub space: String,
    pub readings: BTreeMap<String, Reading>,
    pub instrument: String,
    pub tested_by: String,
    pub tested_at: Timestamp,
    /// The pack whose limits judged the readings.
    pub pack: PinRef,
    pub outcome: GasOutcomeRecord,
    /// Tags of the failed limits, in tag order.
    pub raised: Vec<String>,
    /// Until when a pass is evidence; `None` unless the outcome is Pass.
    pub valid_until: Option<Timestamp>,
}

/// A recorded gas report, whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GasReportRecord {
    pub id: String,
    pub space: String,
    pub gases: Vec<String>,
    pub note: String,
    pub reported_by: String,
    pub reported_at: Timestamp,
    /// The leaf spaces it marks Unsafe, in id order.
    pub leaves: Vec<String>,
    /// Every tag either limit of a reported gas raises, in tag order.
    pub raised: Vec<String>,
}

/// A space's atmosphere state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "snake_case", deny_unknown_fields)]
pub enum AtmosphereStateRecord {
    NeverTested,
    Clear {
        test: String,
        until: Timestamp,
    },
    Unsafe {
        tags: Vec<String>,
        since: Timestamp,
        sources: Vec<String>,
        label: String,
    },
}

/// A space (a leaf, or a level or the site marked floor-wide) and its
/// atmosphere state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AtmosphereRecord {
    pub space: String,
    pub state: AtmosphereStateRecord,
}

/// Every gas test and report (in log order) and every space with an
/// atmosphere state (in space id order): a checkpoint's gas book; omitted
/// from a checkpoint when all are empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GasRecord {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tests: Vec<GasTestRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reports: Vec<GasReportRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub atmospheres: Vec<AtmosphereRecord>,
}

impl GasRecord {
    pub fn is_empty(&self) -> bool {
        self.tests.is_empty() && self.reports.is_empty() && self.atmospheres.is_empty()
    }
}

/// A training record's withdrawal (competency design §5.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WithdrawalRecord {
    pub by: String,
    pub at: Timestamp,
    /// Hex SHA-256 of the reason text.
    pub reason_sha256: String,
}

/// A training record, whole (competency design §5.2). Dates are
/// `YYYY-MM-DD`; `expires_on` is the last valid day.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrainingRecordRecord {
    pub id: String,
    pub actor: String,
    pub course: String,
    pub passed_on: NaiveDate,
    pub expires_on: NaiveDate,
    /// Hex SHA-256 of the certificate text.
    pub certificate_sha256: String,
    pub recorded_by: String,
    pub recorded_at: Timestamp,
    pub withdrawn: Option<WithdrawalRecord>,
}

/// Every training record of a site, in record order: a checkpoint's
/// training records; omitted from a checkpoint when there are none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompetencyRecord {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<TrainingRecordRecord>,
}

impl CompetencyRecord {
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "snake_case", deny_unknown_fields)]
pub enum PermitStateRecord {
    Draft,
    Requested,
    Approved {
        blocked: bool,
    },
    Active,
    ActiveOverridden {
        #[serde(rename = "override")]
        override_: OverrideRecord,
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandoverRecord {
    pub to: String,
    pub offered_by: String,
    pub offered_at: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlRecord {
    pub kind: String,
    pub params: BTreeMap<String, String>,
    pub confirmed_by: Option<String>,
    pub confirmed_at: Option<Timestamp>,
    pub valid_until: Option<Timestamp>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignatureRecord {
    pub actor: String,
    pub role: String,
    pub transition: TransitionName,
    pub at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverrideOriginRecord {
    Requested,
    Approved,
    Suspended,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverrideRecord {
    pub by: String,
    pub reason: String,
    pub category: String,
    pub signed_at: Timestamp,
    pub expires_at: Timestamp,
    pub from: OverrideOriginRecord,
}

/// An activity added or replaced, with the reach bounds it was indexed by.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivityRecord {
    pub id: String,
    pub label: String,
    pub work_type: Option<String>,
    pub volume: Shape,
    pub window: WindowDto,
    pub creates: Vec<String>,
    pub sensitive_to: Vec<String>,
    pub source: String,
    pub gated: bool,
    pub reach: Aabb,
    /// The systems the activity needs live (a permit's `Live` systems;
    /// engine 0.4.0 on, omitted when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub live_systems: Vec<String>,
}

/// The whole site state after an `EngineUpgraded` (spec §9), in id order:
/// what [`SiteState::same_state`] compares, with each activity's derived
/// effect volumes left to be rebuilt. Every permit carries its `created`
/// origin. A breaking engine opens a site from the latest checkpoint it can
/// replay from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub engine: String,
    pub seq: i64,
    pub last_now: Option<Timestamp>,
    pub packs: Vec<PackPin>,
    /// Every (actor, role) held, in actor then role order.
    pub roles: Vec<RoleRecord>,
    /// Every pack pin the site has had active, in first-activation order,
    /// each once. Resolved and hash-checked on load.
    pub pack_history: Vec<PackPin>,
    /// Every (permit type, transition, role) the packs of `pack_history`
    /// allow to sign, in that order; on load it must equal the set derived
    /// from the resolved history.
    pub signing: Vec<SigningRecord>,
    /// Every permit, terminal ones included, in id order.
    pub permits: Vec<PermitRecord>,
    /// Every activity with its reach, in id order.
    pub activities: Vec<ActivityRecord>,
    /// Every system and isolation certificate (engine 0.4.0 on; omitted
    /// when there are none).
    #[serde(default, skip_serializing_if = "IsolationsRecord::is_empty")]
    pub isolations: IsolationsRecord,
    /// Every gas test, gas report and atmosphere state (engine 0.5.0 on;
    /// omitted when there are none).
    #[serde(default, skip_serializing_if = "GasRecord::is_empty")]
    pub gas: GasRecord,
    /// Every training record (engine 0.6.0 on; omitted when there are
    /// none).
    #[serde(default, skip_serializing_if = "CompetencyRecord::is_empty")]
    pub competency: CompetencyRecord,
}

// ---- conversions ----

impl From<&Override> for OverrideRecord {
    fn from(o: &Override) -> OverrideRecord {
        OverrideRecord {
            by: o.by.as_str().to_string(),
            reason: o.reason.clone(),
            category: o.category.clone(),
            signed_at: o.signed_at,
            expires_at: o.expires_at,
            from: match o.from {
                OverrideOrigin::Requested => OverrideOriginRecord::Requested,
                OverrideOrigin::Approved => OverrideOriginRecord::Approved,
                OverrideOrigin::Suspended => OverrideOriginRecord::Suspended,
            },
        }
    }
}

impl From<&OverrideRecord> for Override {
    fn from(o: &OverrideRecord) -> Override {
        Override {
            by: ActorId::new(o.by.clone()),
            reason: o.reason.clone(),
            category: o.category.clone(),
            signed_at: o.signed_at,
            expires_at: o.expires_at,
            from: match o.from {
                OverrideOriginRecord::Requested => OverrideOrigin::Requested,
                OverrideOriginRecord::Approved => OverrideOrigin::Approved,
                OverrideOriginRecord::Suspended => OverrideOrigin::Suspended,
            },
        }
    }
}

impl From<&PermitState> for PermitStateRecord {
    fn from(s: &PermitState) -> PermitStateRecord {
        match s {
            PermitState::Draft => PermitStateRecord::Draft,
            PermitState::Requested => PermitStateRecord::Requested,
            PermitState::Approved { blocked } => PermitStateRecord::Approved { blocked: *blocked },
            PermitState::Active => PermitStateRecord::Active,
            PermitState::ActiveOverridden { override_ } => PermitStateRecord::ActiveOverridden {
                override_: OverrideRecord::from(override_),
            },
            PermitState::Suspended { by_system, reason } => PermitStateRecord::Suspended {
                by_system: *by_system,
                reason: reason.clone(),
            },
            PermitState::AwaitingClose => PermitStateRecord::AwaitingClose,
            PermitState::Expired => PermitStateRecord::Expired,
            PermitState::Closed => PermitStateRecord::Closed,
            PermitState::Rejected => PermitStateRecord::Rejected,
            PermitState::Cancelled => PermitStateRecord::Cancelled,
        }
    }
}

impl From<&PermitStateRecord> for PermitState {
    fn from(s: &PermitStateRecord) -> PermitState {
        match s {
            PermitStateRecord::Draft => PermitState::Draft,
            PermitStateRecord::Requested => PermitState::Requested,
            PermitStateRecord::Approved { blocked } => PermitState::Approved { blocked: *blocked },
            PermitStateRecord::Active => PermitState::Active,
            PermitStateRecord::ActiveOverridden { override_ } => PermitState::ActiveOverridden {
                override_: Override::from(override_),
            },
            PermitStateRecord::Suspended { by_system, reason } => PermitState::Suspended {
                by_system: *by_system,
                reason: reason.clone(),
            },
            PermitStateRecord::AwaitingClose => PermitState::AwaitingClose,
            PermitStateRecord::Expired => PermitState::Expired,
            PermitStateRecord::Closed => PermitState::Closed,
            PermitStateRecord::Rejected => PermitState::Rejected,
            PermitStateRecord::Cancelled => PermitState::Cancelled,
        }
    }
}

impl From<&AttachedControl> for ControlRecord {
    fn from(c: &AttachedControl) -> ControlRecord {
        ControlRecord {
            kind: c.control.kind.as_str().to_string(),
            params: c.control.params.clone(),
            confirmed_by: c.confirmed_by.as_ref().map(|a| a.as_str().to_string()),
            confirmed_at: c.confirmed_at,
            valid_until: c.valid_until,
        }
    }
}

impl From<&ControlRecord> for AttachedControl {
    fn from(c: &ControlRecord) -> AttachedControl {
        AttachedControl {
            control: Control {
                kind: ControlKindId::new(c.kind.clone()),
                params: c.params.clone(),
            },
            confirmed_by: c.confirmed_by.clone().map(ActorId::new),
            confirmed_at: c.confirmed_at,
            valid_until: c.valid_until,
        }
    }
}

impl From<&System> for SystemRecord {
    fn from(s: &System) -> SystemRecord {
        let dto = SystemDto::from(s);
        SystemRecord {
            id: dto.id,
            name: dto.name,
            kind: dto.kind,
            serves: dto.serves,
            points: dto.points,
            retired: s.retired,
        }
    }
}

impl SystemRecord {
    fn to_system(&self) -> System {
        System {
            id: SystemId::new(self.id.clone()),
            name: self.name.clone(),
            kind: self.kind.clone(),
            serves: self.serves.iter().map(SpaceId::new).collect(),
            points: self.points.iter().map(IsolationPoint::from).collect(),
            retired: self.retired,
        }
    }
}

impl From<&Certificate> for CertificateRecord {
    fn from(c: &Certificate) -> CertificateRecord {
        CertificateRecord {
            id: c.id.as_str().to_string(),
            systems: c.systems.iter().map(|s| s.as_str().to_string()).collect(),
            points: c
                .points
                .iter()
                .map(|l| PointLockRecord {
                    system: l.system.as_str().to_string(),
                    point: l.point.as_str().to_string(),
                    locked_by: l.locked_by.as_ref().map(|a| a.as_str().to_string()),
                    locked_at: l.locked_at,
                })
                .collect(),
            state: match &c.state {
                CertificateState::Draft => CertificateStateRecord::Draft,
                CertificateState::Applied => CertificateStateRecord::Applied,
                CertificateState::Verified => CertificateStateRecord::Verified,
                CertificateState::Removed => CertificateStateRecord::Removed,
                CertificateState::Lost { reason, by, at } => CertificateStateRecord::Lost {
                    reason: reason.clone(),
                    by: by.as_str().to_string(),
                    at: *at,
                },
            },
            joined: c.joined.iter().map(|p| p.as_str().to_string()).collect(),
            verified_by: c.verified_by.as_ref().map(|a| a.as_str().to_string()),
            verified_at: c.verified_at,
        }
    }
}

impl CertificateRecord {
    fn to_certificate(&self) -> Result<Certificate, String> {
        if !ordered(self.joined.iter().map(String::as_str)) {
            return Err(format!(
                "certificate {}: joined permits repeat or are out of order",
                self.id
            ));
        }
        Ok(Certificate {
            id: CertificateId::new(self.id.clone()),
            systems: self.systems.iter().map(SystemId::new).collect(),
            points: self
                .points
                .iter()
                .map(|l| PointLock {
                    system: SystemId::new(l.system.clone()),
                    point: PointId::new(l.point.clone()),
                    locked_by: l.locked_by.clone().map(ActorId::new),
                    locked_at: l.locked_at,
                })
                .collect(),
            state: match &self.state {
                CertificateStateRecord::Draft => CertificateState::Draft,
                CertificateStateRecord::Applied => CertificateState::Applied,
                CertificateStateRecord::Verified => CertificateState::Verified,
                CertificateStateRecord::Removed => CertificateState::Removed,
                CertificateStateRecord::Lost { reason, by, at } => CertificateState::Lost {
                    reason: reason.clone(),
                    by: ActorId::new(by.clone()),
                    at: *at,
                },
            },
            joined: self.joined.iter().map(PermitId::new).collect(),
            verified_by: self.verified_by.clone().map(ActorId::new),
            verified_at: self.verified_at,
        })
    }
}

/// The courses `names` lists, which must be unique and in id order.
fn course_set(names: &[String]) -> Result<BTreeSet<CourseId>, String> {
    if ordered(names.iter().map(String::as_str)) {
        Ok(names.iter().map(CourseId::new).collect())
    } else {
        Err("holder courses repeat or are out of order".into())
    }
}

fn tag_names(tags: &BTreeSet<HazardTag>) -> Vec<String> {
    tags.iter().map(|t| t.as_str().to_string()).collect()
}

fn tag_set(names: &[String]) -> Result<BTreeSet<HazardTag>, String> {
    let tags: BTreeSet<HazardTag> = names.iter().map(HazardTag::new).collect();
    if tags.len() == names.len() && ordered(names.iter().map(String::as_str)) {
        Ok(tags)
    } else {
        Err("hazard tags repeat or are out of order".into())
    }
}

fn gas_names(gases: &[GasId]) -> Vec<String> {
    gases.iter().map(|g| g.as_str().to_string()).collect()
}

impl From<&GasTest> for GasTestRecord {
    fn from(t: &GasTest) -> GasTestRecord {
        GasTestRecord {
            id: t.id.as_str().to_string(),
            space: t.space.as_str().to_string(),
            readings: t
                .readings
                .iter()
                .map(|(g, r)| (g.as_str().to_string(), *r))
                .collect(),
            instrument: t.instrument.clone(),
            tested_by: t.tested_by.as_str().to_string(),
            tested_at: t.tested_at,
            pack: PinRef::from(&t.pack),
            outcome: match &t.outcome {
                Outcome::Pass => GasOutcomeRecord::Pass,
                Outcome::Fail { failed } => GasOutcomeRecord::Fail {
                    failed: gas_names(failed),
                },
                Outcome::Incomplete { missing } => GasOutcomeRecord::Incomplete {
                    missing: gas_names(missing),
                },
            },
            raised: tag_names(&t.raised),
            valid_until: t.valid_until,
        }
    }
}

impl GasTestRecord {
    fn to_test(&self) -> Result<GasTest, String> {
        let gases = |names: &[String]| names.iter().map(GasId::new).collect::<Vec<_>>();
        Ok(GasTest {
            id: GasTestId::new(self.id.clone()),
            space: SpaceId::new(self.space.clone()),
            readings: self
                .readings
                .iter()
                .map(|(g, r)| (GasId::new(g.clone()), *r))
                .collect(),
            instrument: self.instrument.clone(),
            tested_by: ActorId::new(self.tested_by.clone()),
            tested_at: self.tested_at,
            pack: pin_ref(&self.pack)?,
            outcome: match &self.outcome {
                GasOutcomeRecord::Pass => Outcome::Pass,
                GasOutcomeRecord::Fail { failed } => Outcome::Fail {
                    failed: gases(failed),
                },
                GasOutcomeRecord::Incomplete { missing } => Outcome::Incomplete {
                    missing: gases(missing),
                },
            },
            raised: tag_set(&self.raised).map_err(|e| format!("gas test {}: {e}", self.id))?,
            valid_until: self.valid_until,
        })
    }
}

impl From<&GasReport> for GasReportRecord {
    fn from(r: &GasReport) -> GasReportRecord {
        GasReportRecord {
            id: r.id.as_str().to_string(),
            space: r.space.as_str().to_string(),
            gases: gas_names(&r.gases),
            note: r.note.clone(),
            reported_by: r.reported_by.as_str().to_string(),
            reported_at: r.reported_at,
            leaves: r.leaves.iter().map(|l| l.as_str().to_string()).collect(),
            raised: tag_names(&r.raised),
        }
    }
}

impl GasReportRecord {
    fn to_report(&self) -> Result<GasReport, String> {
        Ok(GasReport {
            id: GasReportId::new(self.id.clone()),
            space: SpaceId::new(self.space.clone()),
            gases: self.gases.iter().map(GasId::new).collect(),
            note: self.note.clone(),
            reported_by: ActorId::new(self.reported_by.clone()),
            reported_at: self.reported_at,
            leaves: self.leaves.iter().map(SpaceId::new).collect(),
            raised: tag_set(&self.raised).map_err(|e| format!("gas report {}: {e}", self.id))?,
        })
    }
}

impl AtmosphereRecord {
    fn of(space: &SpaceId, a: &Atmosphere) -> AtmosphereRecord {
        AtmosphereRecord {
            space: space.as_str().to_string(),
            state: match a {
                Atmosphere::NeverTested => AtmosphereStateRecord::NeverTested,
                Atmosphere::Clear { test, until } => AtmosphereStateRecord::Clear {
                    test: test.as_str().to_string(),
                    until: *until,
                },
                Atmosphere::Unsafe {
                    tags,
                    since,
                    sources,
                    label,
                } => AtmosphereStateRecord::Unsafe {
                    tags: tag_names(tags),
                    since: *since,
                    sources: sources.clone(),
                    label: label.clone(),
                },
            },
        }
    }

    fn to_atmosphere(&self) -> Result<(SpaceId, Atmosphere), String> {
        let state = match &self.state {
            AtmosphereStateRecord::NeverTested => Atmosphere::NeverTested,
            AtmosphereStateRecord::Clear { test, until } => Atmosphere::Clear {
                test: GasTestId::new(test.clone()),
                until: *until,
            },
            AtmosphereStateRecord::Unsafe {
                tags,
                since,
                sources,
                label,
            } => Atmosphere::Unsafe {
                tags: tag_set(tags).map_err(|e| format!("atmosphere of {}: {e}", self.space))?,
                since: *since,
                sources: sources.clone(),
                label: label.clone(),
            },
        };
        Ok((SpaceId::new(self.space.clone()), state))
    }
}

impl GasRecord {
    /// The record of a whole gas book.
    fn of(book: &GasBook) -> GasRecord {
        GasRecord {
            tests: book.tests().iter().map(GasTestRecord::from).collect(),
            reports: book.reports().iter().map(GasReportRecord::from).collect(),
            atmospheres: book
                .atmospheres()
                .iter()
                .map(|(space, a)| AtmosphereRecord::of(space, a))
                .collect(),
        }
    }

    /// The gas book it describes, restored as recorded (atmospheres are
    /// never re-derived from the tests and reports).
    fn to_book(&self) -> Result<GasBook, String> {
        if !ordered(self.atmospheres.iter().map(|a| a.space.as_str())) {
            return Err("atmospheres list a space twice or out of order".into());
        }
        Ok(GasBook::from_parts(
            self.tests
                .iter()
                .map(GasTestRecord::to_test)
                .collect::<Result<_, _>>()?,
            self.reports
                .iter()
                .map(GasReportRecord::to_report)
                .collect::<Result<_, _>>()?,
            self.atmospheres
                .iter()
                .map(AtmosphereRecord::to_atmosphere)
                .collect::<Result<_, _>>()?,
        ))
    }
}

impl From<&TrainingRecord> for TrainingRecordRecord {
    fn from(r: &TrainingRecord) -> TrainingRecordRecord {
        TrainingRecordRecord {
            id: r.id.as_str().to_string(),
            actor: r.actor.as_str().to_string(),
            course: r.course.as_str().to_string(),
            passed_on: r.passed_on,
            expires_on: r.expires_on,
            certificate_sha256: r.certificate_sha256.clone(),
            recorded_by: r.recorded_by.as_str().to_string(),
            recorded_at: r.recorded_at,
            withdrawn: r.withdrawn.as_ref().map(|w| WithdrawalRecord {
                by: w.by.as_str().to_string(),
                at: w.at,
                reason_sha256: w.reason_sha256.clone(),
            }),
        }
    }
}

impl TrainingRecordRecord {
    fn to_record(&self) -> TrainingRecord {
        TrainingRecord {
            id: TrainingRecordId::new(self.id.clone()),
            actor: ActorId::new(self.actor.clone()),
            course: CourseId::new(self.course.clone()),
            passed_on: self.passed_on,
            expires_on: self.expires_on,
            certificate_sha256: self.certificate_sha256.clone(),
            recorded_by: ActorId::new(self.recorded_by.clone()),
            recorded_at: self.recorded_at,
            withdrawn: self.withdrawn.as_ref().map(|w| Withdrawal {
                by: ActorId::new(w.by.clone()),
                at: w.at,
                reason_sha256: w.reason_sha256.clone(),
            }),
        }
    }
}

impl CompetencyRecord {
    fn of(book: &CompetencyBook) -> CompetencyRecord {
        CompetencyRecord {
            records: book
                .records()
                .iter()
                .map(TrainingRecordRecord::from)
                .collect(),
        }
    }

    fn to_book(&self) -> CompetencyBook {
        CompetencyBook::from_parts(
            self.records
                .iter()
                .map(TrainingRecordRecord::to_record)
                .collect(),
        )
    }
}

fn pin_ref(p: &PinRef) -> Result<PackRef, String> {
    let version = semver::Version::parse(&p.version)
        .map_err(|e| format!("pack {}@{}: {e}", p.id, p.version))?;
    Ok(PackRef {
        id: p.id.clone(),
        version,
    })
}

/// Inverse of [`crate::dto::reason_code_short`].
fn reason_code(short: &str) -> Result<ReasonCode, String> {
    Ok(match short {
        "invalid-input" => ReasonCode::InvalidInput,
        "unknown-work-type" => ReasonCode::UnknownWorkType,
        "unknown-hazard" => ReasonCode::UnknownHazard,
        "no-level-data" => ReasonCode::NoLevelData,
        "matrix:forbidden" => ReasonCode::MatrixForbidden,
        "matrix:conditional" => ReasonCode::MatrixConditional,
        "area-closed" => ReasonCode::AreaClosed,
        _ => {
            if let Some(tag) = short.strip_prefix("hazard:") {
                ReasonCode::HazardConflict {
                    tag: HazardTag::new(tag),
                }
            } else if let Some(c) = short.strip_prefix("constraint-failure:") {
                ReasonCode::ConstraintFailure {
                    constraint: c.to_string(),
                }
            } else if let Some(k) = short.strip_prefix("control-missing:") {
                ReasonCode::ControlMissing {
                    kind: ControlKindId::new(k),
                }
            } else if let Some(k) = short.strip_prefix("control-expired:") {
                ReasonCode::ControlExpired {
                    kind: ControlKindId::new(k),
                }
            } else if let Some(rest) = short.strip_prefix("system-locked-out:") {
                let (system, certs) = rest.split_once(':').unwrap_or((rest, ""));
                ReasonCode::SystemLockedOut {
                    system: SystemId::new(system),
                    certificates: certs
                        .split(',')
                        .filter(|c| !c.is_empty())
                        .map(CertificateId::new)
                        .collect(),
                }
            } else if let Some(rest) = short.strip_prefix("atmosphere-unsafe:") {
                let (tag, spaces) = rest.split_once(':').unwrap_or((rest, ""));
                ReasonCode::AtmosphereUnsafe {
                    tag: HazardTag::new(tag),
                    spaces: spaces
                        .split(',')
                        .filter(|c| !c.is_empty())
                        .map(SpaceId::new)
                        .collect(),
                }
            } else {
                return Err(format!("unknown reason code {short:?}"));
            }
        }
    })
}

fn control_of(c: &ControlDto) -> Control {
    Control {
        kind: ControlKindId::new(c.kind.clone()),
        params: c.params.clone(),
    }
}

/// Inverse of `DecisionDto::from(&Decision)`.
fn decision_of(d: &DecisionDto) -> Result<Decision, String> {
    let verdict = match d.verdict.as_str() {
        "green" if d.controls.is_empty() => Verdict::Green,
        "red" if d.controls.is_empty() => Verdict::Red,
        "conditional" => Verdict::Conditional(d.controls.iter().map(control_of).collect()),
        other => return Err(format!("invalid decision verdict {other:?}")),
    };
    let reasons = d
        .reasons
        .iter()
        .map(|r| {
            Ok(Reason {
                code: reason_code(&r.code)?,
                source: r.source.clone(),
                message: r.message.clone(),
                related: r
                    .related
                    .iter()
                    .map(|a| ActivityId::new(a.clone()))
                    .collect(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Decision {
        verdict,
        reasons,
        evaluated_at: d.evaluated_at,
        packs: d.packs.iter().map(pin_ref).collect::<Result<_, _>>()?,
    })
}

impl PermitRecord {
    /// The record of `p`; `created` adds its fixed origin.
    fn of(p: &Permit, created: bool) -> PermitRecord {
        PermitRecord {
            id: p.id.as_str().to_string(),
            created: created.then(|| PermitOrigin {
                permit_type: p.permit_type.clone(),
                work_type: p.work_type.as_str().to_string(),
                pack: PinRef::from(&p.pack),
                volume: p.volume.clone(),
                window: WindowDto::from(&p.window),
                systems: p.systems.clone(),
                isolation_required: p.isolation_required,
                gas_test_required: p.gas_test_required,
                holder_requires: p
                    .holder_requires
                    .iter()
                    .map(|c| c.as_str().to_string())
                    .collect(),
            }),
            state: PermitStateRecord::from(&p.state),
            approved: p.approved,
            holder: p.holder.as_str().to_string(),
            pending_handover: p.pending_handover.as_ref().map(|h| HandoverRecord {
                to: h.to.as_str().to_string(),
                offered_by: h.offered_by.as_str().to_string(),
                offered_at: h.offered_at,
            }),
            controls: p.controls.iter().map(ControlRecord::from).collect(),
            signatures: p
                .signatures
                .iter()
                .map(|s| SignatureRecord {
                    actor: s.actor.as_str().to_string(),
                    role: s.role.as_str().to_string(),
                    transition: s.transition,
                    at: s.at,
                })
                .collect(),
            overrides: p.overrides.iter().map(OverrideRecord::from).collect(),
            decision: p.last_decision.as_ref().map(DecisionDto::from),
        }
    }

    /// The permit this record describes; fixed fields come from `prior`, or
    /// from `created` for a new permit.
    fn to_permit(&self, prior: Option<&Permit>) -> Result<Permit, String> {
        let (permit_type, work_type, volume, window, pack, systems, required) =
            match (prior, &self.created) {
                (None, Some(o)) => (
                    o.permit_type.clone(),
                    WorkTypeId::new(o.work_type.clone()),
                    o.volume.clone(),
                    TimeWindow::try_from(o.window.clone())
                        .map_err(|e| format!("permit {}: {e}", self.id))?,
                    pin_ref(&o.pack)?,
                    o.systems.clone(),
                    (
                        o.isolation_required,
                        o.gas_test_required,
                        course_set(&o.holder_requires)
                            .map_err(|e| format!("permit {}: {e}", self.id))?,
                    ),
                ),
                (Some(p), None) => (
                    p.permit_type.clone(),
                    p.work_type.clone(),
                    p.volume.clone(),
                    p.window,
                    p.pack.clone(),
                    p.systems.clone(),
                    (
                        p.isolation_required,
                        p.gas_test_required,
                        p.holder_requires.clone(),
                    ),
                ),
                (None, None) => return Err(format!("permit {} does not exist", self.id)),
                (Some(_), Some(_)) => return Err(format!("permit {} already exists", self.id)),
            };
        let (isolation_required, gas_test_required, holder_requires) = required;
        Ok(Permit {
            id: PermitId::new(self.id.clone()),
            permit_type,
            work_type,
            volume,
            window,
            holder: ActorId::new(self.holder.clone()),
            pending_handover: self.pending_handover.as_ref().map(|h| PendingHandover {
                to: ActorId::new(h.to.clone()),
                offered_by: ActorId::new(h.offered_by.clone()),
                offered_at: h.offered_at,
            }),
            state: PermitState::from(&self.state),
            approved: self.approved,
            pack,
            controls: self.controls.iter().map(AttachedControl::from).collect(),
            signatures: self
                .signatures
                .iter()
                .map(|s| Signature {
                    actor: ActorId::new(s.actor.clone()),
                    role: RoleId::new(s.role.clone()),
                    transition: s.transition,
                    at: s.at,
                })
                .collect(),
            overrides: self.overrides.iter().map(Override::from).collect(),
            last_decision: self.decision.as_ref().map(decision_of).transpose()?,
            systems,
            isolation_required,
            gas_test_required,
            holder_requires,
        })
    }
}

impl ActivityRecord {
    fn of(ia: &IndexedActivity) -> ActivityRecord {
        let a = &ia.activity;
        ActivityRecord {
            id: a.id.as_str().to_string(),
            label: a.label.clone(),
            work_type: a.work_type.as_ref().map(|w| w.as_str().to_string()),
            volume: a.volume.clone(),
            window: WindowDto::from(&a.window),
            creates: a.creates.iter().map(|t| t.as_str().to_string()).collect(),
            sensitive_to: a
                .sensitive_to
                .iter()
                .map(|t| t.as_str().to_string())
                .collect(),
            source: a.source.as_str().to_string(),
            gated: a.gated,
            reach: ia.reach_bounds,
            live_systems: a
                .live_systems
                .iter()
                .map(|s| s.as_str().to_string())
                .collect(),
        }
    }

    fn to_activity(&self) -> Result<Activity, String> {
        Ok(Activity {
            id: ActivityId::new(self.id.clone()),
            label: self.label.clone(),
            work_type: self.work_type.clone().map(WorkTypeId::new),
            volume: self.volume.clone(),
            window: TimeWindow::try_from(self.window.clone())
                .map_err(|e| format!("activity {}: {e}", self.id))?,
            creates: self.creates.iter().map(HazardTag::new).collect(),
            sensitive_to: self.sensitive_to.iter().map(HazardTag::new).collect(),
            source: ModuleId::new(self.source.clone()),
            gated: self.gated,
            live_systems: self.live_systems.iter().map(SystemId::new).collect(),
        })
    }
}

// ---- computing effects ----

/// The parts of a site's state an event can change, captured before it.
pub(crate) struct Before {
    permits: BTreeMap<PermitId, Permit>,
    activities: BTreeMap<ActivityId, IndexedActivity>,
    roles: RoleBook,
    isolations: IsolationBook,
    gas: GasBook,
    competency: CompetencyBook,
}

impl Before {
    pub(crate) fn of(state: &SiteState) -> Before {
        Before {
            permits: state
                .runtime
                .permits
                .permits()
                .map(|p| (p.id.clone(), p.clone()))
                .collect(),
            activities: state
                .runtime
                .site
                .activities()
                .map(|ia| (ia.activity.id.clone(), ia.clone()))
                .collect(),
            roles: state.roles.clone(),
            isolations: state.runtime.isolations.clone(),
            gas: state.runtime.gas.clone(),
            competency: state.runtime.competency.clone(),
        }
    }
}

pub(crate) fn outcome_of(body: &EventBody) -> Option<&OutcomeDto> {
    match body {
        EventBody::PacksActivated { outcome, .. }
        | EventBody::RoleGranted { outcome, .. }
        | EventBody::RoleRevoked { outcome, .. }
        | EventBody::AreaClosed { outcome, .. }
        | EventBody::AreaReopened { outcome, .. }
        | EventBody::PermitCreated { outcome, .. }
        | EventBody::PermitTransitioned { outcome, .. }
        | EventBody::ControlConfirmed { outcome, .. }
        | EventBody::PermitOverridden { outcome, .. }
        | EventBody::Ticked { outcome, .. }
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
        | EventBody::TrainingWithdrawn { outcome, .. } => Some(outcome),
        EventBody::SiteCreated { .. }
        | EventBody::CheckRecorded { .. }
        | EventBody::EngineUpgraded { .. } => None,
    }
}

/// Whether the command succeeded (outcome `ok` or a state).
fn succeeded(body: &EventBody) -> bool {
    matches!(
        outcome_of(body),
        Some(OutcomeDto::Ok | OutcomeDto::State { .. })
    )
}

fn rechecks_of(body: &EventBody) -> &[RecheckDto] {
    match body {
        EventBody::PacksActivated { rechecks, .. }
        | EventBody::AreaClosed { rechecks, .. }
        | EventBody::AreaReopened { rechecks, .. }
        | EventBody::PermitTransitioned { rechecks, .. }
        | EventBody::PermitOverridden { rechecks, .. }
        | EventBody::Ticked { rechecks, .. }
        | EventBody::EngineUpgraded { rechecks, .. }
        | EventBody::SystemDefined { rechecks, .. }
        | EventBody::SystemRetired { rechecks, .. }
        | EventBody::IsolationPlanned { rechecks, .. }
        | EventBody::PointLocked { rechecks, .. }
        | EventBody::IsolationVerified { rechecks, .. }
        | EventBody::IsolationJoined { rechecks, .. }
        | EventBody::IsolationLeft { rechecks, .. }
        | EventBody::IsolationRemoved { rechecks, .. }
        | EventBody::IsolationLost { rechecks, .. }
        | EventBody::GasTestRecorded { rechecks, .. }
        | EventBody::GasReported { rechecks, .. } => rechecks,
        _ => &[],
    }
}

/// Events that re-check (and may so change permits other than their own):
/// the isolation events that can change which systems are held (a first
/// lock, a removal, a loss) re-check every gated activity, and the gas
/// events re-check it when an atmosphere changes and sync every permit's
/// gas-test evidence.
fn rechecking(body: &EventBody) -> bool {
    matches!(
        body,
        EventBody::PacksActivated { .. }
            | EventBody::AreaClosed { .. }
            | EventBody::AreaReopened { .. }
            | EventBody::PermitTransitioned { .. }
            | EventBody::PermitOverridden { .. }
            | EventBody::Ticked { .. }
            | EventBody::PointLocked { .. }
            | EventBody::IsolationRemoved { .. }
            | EventBody::IsolationLost { .. }
            | EventBody::GasTestRecorded { .. }
            | EventBody::GasReported { .. }
    )
}

/// Events after which the runtime has synced every permit's gas-test
/// evidence at the command time (successful activations, area changes,
/// transitions, overrides, ticks and gas commands), so the gas invariants
/// hold at that time (see [`check_gas_invariants`]).
fn syncs_evidence(body: &EventBody) -> bool {
    succeeded(body)
        && matches!(
            body,
            EventBody::PacksActivated { .. }
                | EventBody::AreaClosed { .. }
                | EventBody::AreaReopened { .. }
                | EventBody::PermitTransitioned { .. }
                | EventBody::PermitOverridden { .. }
                | EventBody::Ticked { .. }
                | EventBody::GasTestRecorded { .. }
                | EventBody::GasReported { .. }
        )
}

/// The role `by` did the job of `role`, one of the pack roles the admin
/// stands in for (`permo_runtime::ADMIN_STANDS_IN_FOR`), with, in an action
/// that needs the role usable: the site admin while `role` requires no
/// course (as before competency, so logs of packs without courses record
/// the same signer), otherwise `role` itself, which the admin then stands
/// in for, in this job only, with its training (competency design §5.3).
/// Every other pack role is recorded as itself and needs a grant, the
/// admin's included.
fn job_signer(roles: &RoleBook, after: &SiteState, by: &str, role: &'static str) -> String {
    let admin = roles.has(&ActorId::new(by), SITE_ADMIN);
    if admin && after.runtime.pack_role_job(role).contains(&SITE_ADMIN) {
        SITE_ADMIN.to_string()
    } else {
        role.to_string()
    }
}

/// The role `by` was authorised by in an action that needs only `role` or
/// the site admin held (it makes the site safer): the site admin, or
/// `role`.
fn held_signer(roles: &RoleBook, by: &str, role: &str) -> String {
    if roles.has(&ActorId::new(by), SITE_ADMIN) {
        SITE_ADMIN.to_string()
    } else {
        role.to_string()
    }
}

/// Whether the event is one of the named jobs the site admin stands in for
/// (`permo_runtime::ADMIN_STANDS_IN_FOR`; their checks accepted the site
/// admin before competency): reopening an area, an isolation-authority
/// command and recording a gas test. Only in these may a recorded signer
/// role be the admin's stand-in role (closing an area and a failed or
/// incomplete gas test record the admin as `site-admin`).
fn named_job(body: &EventBody) -> bool {
    matches!(
        body,
        EventBody::AreaReopened { .. }
            | EventBody::SystemDefined { .. }
            | EventBody::SystemRetired { .. }
            | EventBody::IsolationPlanned { .. }
            | EventBody::PointLocked { .. }
            | EventBody::IsolationVerified { .. }
            | EventBody::IsolationRemoved { .. }
            | EventBody::GasTestRecorded { .. }
    )
}

/// Whether the event's signer acted to make the site safer, so needed its
/// role only held, training current or not (competency design §5.3): the
/// stopping transitions, closing an area, leaving an isolation, a failed or
/// incomplete gas test and withdrawing training. Every other signer needed
/// its role usable at the event's time.
fn signer_reduces_risk(body: &EventBody, effects: &Effects) -> bool {
    match body {
        EventBody::PermitTransitioned { transition, .. } => {
            permo_mod_permits::reduces_risk(Transition::from(transition).name())
        }
        EventBody::AreaClosed { .. }
        | EventBody::IsolationLeft { .. }
        | EventBody::TrainingWithdrawn { .. } => true,
        EventBody::GasTestRecorded { .. } => effects
            .gas_tests
            .first()
            .is_some_and(|t| t.outcome != GasOutcomeRecord::Pass),
        _ => false,
    }
}

fn zone(source: &ModuleId) -> bool {
    source.as_str() == permo_mod_zones::MODULE_ID
}

/// The role the acting actor was authorised by, for a successful command
/// that needs one.
fn signer_role(before: &Before, after: &SiteState, body: &EventBody) -> Option<String> {
    if !succeeded(body) {
        return None;
    }
    match body {
        EventBody::PacksActivated { .. }
        | EventBody::RoleGranted { .. }
        | EventBody::RoleRevoked { .. } => Some(SITE_ADMIN.to_string()),
        EventBody::AreaClosed { by, .. } => Some(held_signer(&before.roles, by, AREA_AUTHORITY)),
        EventBody::AreaReopened { by, .. } => {
            Some(job_signer(&before.roles, after, by, AREA_AUTHORITY))
        }
        EventBody::PermitTransitioned { permit, .. } => {
            let id = PermitId::new(permit.clone());
            let signed_before = before.permits.get(&id).map_or(0, |p| p.signatures.len());
            after
                .runtime
                .permits
                .get(&id)
                .filter(|p| p.signatures.len() > signed_before)
                .and_then(|p| p.signatures.last())
                .map(|s| s.role.as_str().to_string())
        }
        EventBody::ControlConfirmed { control, .. } => after
            .runtime
            .site
            .packs()
            .control(&ControlKindId::new(control.clone()))
            .map(|def| def.confirm_role.as_str().to_string()),
        EventBody::PermitOverridden { .. } => Some(OVERRIDE_AUTHORITY.to_string()),
        EventBody::SystemDefined { by, .. }
        | EventBody::SystemRetired { by, .. }
        | EventBody::IsolationPlanned { by, .. }
        | EventBody::PointLocked { by, .. }
        | EventBody::IsolationVerified { by, .. }
        | EventBody::IsolationRemoved { by, .. } => {
            Some(job_signer(&before.roles, after, by, ISOLATION_AUTHORITY))
        }
        EventBody::GasTestRecorded { by, .. } => {
            let pass = after
                .runtime
                .gas
                .tests()
                .last()
                .is_some_and(|t| t.outcome == Outcome::Pass);
            Some(if pass {
                job_signer(&before.roles, after, by, GAS_TESTER)
            } else {
                held_signer(&before.roles, by, GAS_TESTER)
            })
        }
        EventBody::TrainingRecorded { by, .. } | EventBody::TrainingWithdrawn { by, .. } => {
            Some(held_signer(&before.roles, by, COMPETENCY_ASSESSOR))
        }
        // The holder leaves without a role; anyone else needs one.
        EventBody::IsolationLeft { by, permit, .. } => {
            let holder = before
                .permits
                .get(&PermitId::new(permit.clone()))
                .is_some_and(|p| p.holder.as_str() == by);
            (!holder).then(|| AREA_AUTHORITY.to_string())
        }
        _ => None,
    }
}

fn role_pairs(roles: &RoleBook) -> BTreeSet<(String, String)> {
    roles
        .members()
        .flat_map(|(a, rs)| {
            rs.iter()
                .map(move |r| (a.as_str().to_string(), r.as_str().to_string()))
        })
        .collect()
}

fn role_records(pairs: impl Iterator<Item = (String, String)>) -> Vec<RoleRecord> {
    pairs
        .map(|(actor, role)| RoleRecord { actor, role })
        .collect()
}

/// The effects of `body`: the difference between `before` and `after`.
pub(crate) fn compute(before: &Before, after: &SiteState, body: &EventBody) -> Effects {
    let permits = after
        .runtime
        .permits
        .permits()
        .filter_map(|p| match before.permits.get(&p.id) {
            None => Some(PermitRecord::of(p, true)),
            Some(b) if b != p => Some(PermitRecord::of(p, false)),
            Some(_) => None,
        })
        .collect();
    let mut activities_added = Vec::new();
    let mut areas_closed = Vec::new();
    for ia in after.runtime.site.activities() {
        let id = &ia.activity.id;
        let prior = before.activities.get(id);
        if prior != Some(ia) {
            activities_added.push(ActivityRecord::of(ia));
            if prior.is_none() && zone(&ia.activity.source) {
                areas_closed.push(id.as_str().to_string());
            }
        }
    }
    let mut activities_removed = Vec::new();
    let mut areas_reopened = Vec::new();
    for (id, ia) in &before.activities {
        if after.runtime.site.activity(id).is_none() {
            activities_removed.push(id.as_str().to_string());
            if zone(&ia.activity.source) {
                areas_reopened.push(id.as_str().to_string());
            }
        }
    }
    let (old, new) = (role_pairs(&before.roles), role_pairs(&after.roles));
    let book = &after.runtime.isolations;
    let systems = book
        .systems()
        .filter(|s| before.isolations.system(&s.id) != Some(*s))
        .map(SystemRecord::from)
        .collect();
    let certificates = book
        .certificates()
        .filter(|c| before.isolations.certificate(&c.id) != Some(*c))
        .map(CertificateRecord::from)
        .collect();
    let gas = &after.runtime.gas;
    let gas_tests = gas
        .tests()
        .iter()
        .skip(before.gas.tests().len())
        .map(GasTestRecord::from)
        .collect();
    let gas_reports = gas
        .reports()
        .iter()
        .skip(before.gas.reports().len())
        .map(GasReportRecord::from)
        .collect();
    let atmospheres = gas
        .atmospheres()
        .iter()
        .filter(|(space, a)| before.gas.atmospheres().get(*space) != Some(*a))
        .map(|(space, a)| AtmosphereRecord::of(space, a))
        .collect();
    let training = after
        .runtime
        .competency
        .records()
        .iter()
        .enumerate()
        .filter(|(i, r)| before.competency.records().get(*i) != Some(*r))
        .map(|(_, r)| TrainingRecordRecord::from(r))
        .collect();
    Effects {
        permits,
        activities_added,
        activities_removed,
        roles_granted: role_records(new.difference(&old).cloned()),
        roles_revoked: role_records(old.difference(&new).cloned()),
        areas_closed,
        areas_reopened,
        systems,
        certificates,
        gas_tests,
        gas_reports,
        atmospheres,
        training,
        packs: after.packs.clone(),
        signer_role: signer_role(before, after, body),
    }
}

// ---- checkpoints ----

/// The checkpoint of `state`.
pub(crate) fn snapshot(state: &SiteState) -> Snapshot {
    Snapshot {
        engine: state.engine.clone(),
        seq: state.seq,
        last_now: state.last_now,
        packs: state.packs.clone(),
        roles: role_records(role_pairs(&state.roles).into_iter()),
        pack_history: state.pack_history.clone(),
        signing: state
            .signing
            .iter()
            .map(|(permit_type, transition, role)| SigningRecord {
                permit_type: permit_type.clone(),
                transition: *transition,
                role: role.clone(),
            })
            .collect(),
        permits: state
            .runtime
            .permits
            .permits()
            .map(|p| PermitRecord::of(p, true))
            .collect(),
        activities: state
            .runtime
            .site
            .activities()
            .map(ActivityRecord::of)
            .collect(),
        isolations: IsolationsRecord {
            systems: state
                .runtime
                .isolations
                .systems()
                .map(SystemRecord::from)
                .collect(),
            certificates: state
                .runtime
                .isolations
                .certificates()
                .map(CertificateRecord::from)
                .collect(),
        },
        gas: GasRecord::of(&state.runtime.gas),
        competency: CompetencyRecord::of(&state.runtime.competency),
    }
}

/// Every (namespaced permit type, transition, role) `pack` allows to sign.
/// For a permit type the pack defines twice, the first definition, as
/// `PackSet::permit_type` resolves it.
pub(crate) fn signing_of(pack: &Pack) -> BTreeSet<(String, TransitionName, String)> {
    let mut seen = BTreeSet::new();
    let mut out = BTreeSet::new();
    for pt in &pack.permit_types {
        if !seen.insert(pt.id.clone()) {
            continue;
        }
        let id = format!("{}/{}", pack.manifest.id, pt.id);
        for (t, roles) in &pt.approvals {
            for r in roles {
                out.insert((id.clone(), *t, r.as_str().to_string()));
            }
        }
    }
    out
}

/// `history` followed by the `pins` not already in it.
pub(crate) fn history_with(history: &[PackPin], pins: &[PackPin]) -> Vec<PackPin> {
    let mut out = history.to_vec();
    for pin in pins {
        if !out.contains(pin) {
            out.push(pin.clone());
        }
    }
    out
}

/// The predicates every site state meets, checked on a loaded checkpoint
/// and after every re-executed upgrade: the permit-activity rule, every
/// signature's (permit type, transition, role) one the site's packs have allowed (the
/// accumulated `signing` set, which survives pack activations that change
/// approvals or drop permit types), and at least one site admin.
pub(crate) fn check_state(state: &SiteState) -> Result<(), String> {
    for p in state.runtime.permits.permits() {
        for sig in &p.signatures {
            let key = (
                p.permit_type.clone(),
                sig.transition,
                sig.role.as_str().to_string(),
            );
            if !state.signing.contains(&key) {
                return Err(format!(
                    "permit {}: role {} never signed {:?} on this site",
                    p.id, sig.role, sig.transition
                ));
            }
        }
    }
    if state.roles.holders_of(SITE_ADMIN).is_empty() {
        return Err("no site admin remains".into());
    }
    check_isolations(state)?;
    check_gas(state)?;
    check_competency(&state.runtime.competency)?;
    // A checkpoint is taken right after the upgrade's re-check synced every
    // permit's evidence.
    check_gas_invariants(state, state.last_now, true)?;
    check_permit_activities(state)
}

/// The gas book is well formed (gas tests design §5.2): tests and reports
/// numbered `GT-1…` and `GR-1…` in log order, of known spaces (a test of a
/// level or the site, and its floor-wide atmosphere state, is possible
/// under a `mark_floor` gas pack, competency design §5.4); a Clear state
/// names a pass of that space valid until the same time, an Unsafe one
/// names only recorded tests and reports; and the site's atmosphere
/// activities are exactly the book's.
fn check_gas(state: &SiteState) -> Result<(), String> {
    let book = &state.runtime.gas;
    let model = &state.runtime.model;
    for (i, t) in book.tests().iter().enumerate() {
        if t.id.as_str() != format!("GT-{}", i + 1) {
            return Err(format!("gas test {} is out of sequence", t.id));
        }
        if !model.spaces.contains_key(&t.space) {
            return Err(format!("gas test {}: unknown space {}", t.id, t.space));
        }
    }
    for (i, r) in book.reports().iter().enumerate() {
        if r.id.as_str() != format!("GR-{}", i + 1) {
            return Err(format!("gas report {} is out of sequence", r.id));
        }
        if !model.spaces.contains_key(&r.space) {
            return Err(format!("gas report {}: unknown space {}", r.id, r.space));
        }
    }
    let recorded = |id: &str| {
        book.tests().iter().any(|t| t.id.as_str() == id)
            || book.reports().iter().any(|r| r.id.as_str() == id)
    };
    for (space, a) in book.atmospheres() {
        if !model.spaces.contains_key(space) {
            return Err(format!("atmosphere of unknown space {space}"));
        }
        let fine = match a {
            Atmosphere::NeverTested => true,
            Atmosphere::Clear { test, until } => book.tests().iter().any(|t| {
                &t.id == test
                    && &t.space == space
                    && t.outcome == Outcome::Pass
                    && t.valid_until == Some(*until)
            }),
            Atmosphere::Unsafe { tags, sources, .. } => {
                !tags.is_empty() && !sources.is_empty() && sources.iter().all(|s| recorded(s))
            }
        };
        if !fine {
            return Err(format!(
                "the atmosphere of {space} names no matching test or report"
            ));
        }
    }
    let on_site: Vec<&Activity> = state
        .runtime
        .site
        .activities()
        .map(|ia| &ia.activity)
        .filter(|a| a.source.as_str() == permo_mod_gas_tests::MODULE_ID)
        .collect();
    if !on_site.into_iter().eq(book.activities(model).iter()) {
        return Err("the site's atmosphere activities differ from the gas book's".into());
    }
    Ok(())
}

/// The training records are well formed (competency design §5.2): numbered
/// `TR-1…` in record order; none recorded or withdrawn by its own subject;
/// each passed no later than the day it was recorded and expiring after
/// that pass; a withdrawal no earlier than its recording. The course is
/// not required to be in the active packs: an activation may drop it.
fn check_competency(book: &CompetencyBook) -> Result<(), String> {
    for (i, r) in book.records().iter().enumerate() {
        let id = &r.id;
        if id.as_str() != format!("TR-{}", i + 1) {
            return Err(format!("training record {id} is out of sequence"));
        }
        let self_made =
            r.recorded_by == r.actor || r.withdrawn.as_ref().is_some_and(|w| w.by == r.actor);
        if self_made {
            return Err(format!(
                "training record {id} is recorded or withdrawn by its own subject"
            ));
        }
        if r.passed_on > r.recorded_at.date_naive() || r.expires_on <= r.passed_on {
            return Err(format!("training record {id} has impossible dates"));
        }
        if r.withdrawn.as_ref().is_some_and(|w| w.at < r.recorded_at) {
            return Err(format!(
                "training record {id} is withdrawn before it was recorded"
            ));
        }
    }
    Ok(())
}

/// The gas invariants of running work (gas tests design §5.3): no
/// ActiveOverridden permit whose decision carries `AtmosphereUnsafe` (an
/// override never covers unsafe air); and, when `synced` (the runtime has
/// just synced every permit's evidence at `now`), no Active or
/// ActiveOverridden permit with an evidence-linked control that is not
/// confirmed and valid at `now`. Between syncs, time alone may expire a
/// control: the next tick or syncing command suspends that work.
fn check_gas_invariants(
    state: &SiteState,
    now: Option<Timestamp>,
    synced: bool,
) -> Result<(), String> {
    let packs = state.runtime.site.packs();
    for p in state.runtime.permits.permits() {
        let id = &p.id;
        if let PermitState::ActiveOverridden { .. } = p.state {
            let unsafe_air = p.last_decision.as_ref().is_some_and(|d| {
                d.reasons
                    .iter()
                    .any(|r| matches!(r.code, ReasonCode::AtmosphereUnsafe { .. }))
            });
            if unsafe_air {
                return Err(format!(
                    "permit {id} is active_overridden in unsafe air (atmosphere-unsafe)"
                ));
            }
        }
        let running = matches!(
            p.state,
            PermitState::Active | PermitState::ActiveOverridden { .. }
        );
        if let (true, true, Some(now)) = (synced, running, now) {
            let missing = unconfirmed_evidence(packs, p, now);
            if !missing.is_empty() {
                return Err(format!(
                    "permit {id} is {} without valid gas-test evidence",
                    state_name(&p.state)
                ));
            }
        }
    }
    Ok(())
}

/// The isolation book is well formed: every certificate names defined
/// systems and only their points; Applied and Verified certificates have
/// every point locked and a Draft not all; only Verified or Lost
/// certificates have permits joined, and every joined permit exists; the
/// site holds exactly the systems the book says are held.
fn check_isolations(state: &SiteState) -> Result<(), String> {
    let book = &state.runtime.isolations;
    for c in book.certificates() {
        let id = &c.id;
        if c.systems.is_empty() {
            return Err(format!("certificate {id} names no systems"));
        }
        if let Some(s) = c.systems.iter().find(|s| book.system(s).is_none()) {
            return Err(format!("certificate {id} names unknown system {s}"));
        }
        if c.points.is_empty() || c.points.iter().any(|l| !c.covers(&l.system)) {
            return Err(format!(
                "certificate {id}: its points do not match its systems"
            ));
        }
        // A certificate that is not Removed still covers its systems, which
        // cannot be redefined meanwhile: each of its points must exist.
        let points_exist = c.points.iter().all(|l| {
            book.system(&l.system)
                .is_some_and(|s| s.points.iter().any(|p| p.id == l.point))
        });
        if c.state != CertificateState::Removed && !points_exist {
            return Err(format!(
                "certificate {id} names a point its system does not have"
            ));
        }
        let all_locked = c.points.iter().all(PointLock::is_locked);
        let state_ok = match c.state {
            CertificateState::Draft => !all_locked,
            CertificateState::Applied | CertificateState::Verified => all_locked,
            CertificateState::Removed | CertificateState::Lost { .. } => true,
        };
        if !state_ok {
            return Err(format!(
                "certificate {id} is {} with the wrong points locked",
                c.state.name()
            ));
        }
        let may_join = matches!(
            c.state,
            CertificateState::Verified | CertificateState::Lost { .. }
        );
        if !c.joined.is_empty() && !may_join {
            return Err(format!(
                "certificate {id} is {} but has permits joined",
                c.state.name()
            ));
        }
        if let Some(p) = c
            .joined
            .iter()
            .find(|p| state.runtime.permits.get(p).is_none())
        {
            return Err(format!(
                "certificate {id}: joined permit {p} does not exist"
            ));
        }
    }
    if *state.runtime.site.held_systems() != book.held() {
        return Err("the site's held systems differ from the isolation book's".into());
    }
    let held = state.runtime.site.held_systems();
    for p in state.runtime.permits.permits() {
        let id = &p.id;
        // Work under way passes the isolation gate and needs no locked-out
        // system live (isolations design §5.3, §5.4; ruling R14).
        if matches!(
            p.state,
            PermitState::Active | PermitState::ActiveOverridden { .. }
        ) {
            if let Err(e) = book.gate(id, &p.systems) {
                return Err(format!(
                    "permit {id} is {} but fails the isolation gate: {e}",
                    state_name(&p.state)
                ));
            }
            if let Some(s) = p
                .systems_needing(Need::Live)
                .iter()
                .find(|s| held.get(*s).is_some_and(|c| !c.is_empty()))
            {
                return Err(format!(
                    "permit {id} is {} but system {s} it needs live is locked out",
                    state_name(&p.state)
                ));
            }
        }
        // A permit reaching Closed, Cancelled or Rejected leaves every
        // certificate in the same event (design §5.2).
        let ended = matches!(
            p.state,
            PermitState::Closed | PermitState::Cancelled | PermitState::Rejected
        );
        if ended && let Some(c) = book.certificates().find(|c| c.joined.contains(id)) {
            return Err(format!(
                "permit {id} is {} but still joined to certificate {}",
                state_name(&p.state),
                c.id
            ));
        }
    }
    // While any certificate is not Removed, its loss report, leave and
    // removal stay signable (ruling R16).
    if !permo_runtime::isolation_statements_kept(book, state.runtime.site.packs()) {
        return Err("certificates are in use but the packs lack an isolation statement".into());
    }
    Ok(())
}

/// Fills `state` (the site's model and the checkpoint's pack set, no
/// permits, activities or roles) from checkpoint `cp`, checking it is well
/// formed (event `seq`): the pack history unique and containing the
/// active pins, every history pin resolved and hash-checked, the signing set
/// equal to the one derived from those packs, ids unique and in order,
/// every permit with its origin, activities rebuilding to their recorded
/// reach, and [`check_state`]. A permit's type is not
/// required to exist in the active packs: an activation may drop a permit
/// type (only the work types of activities are re-validated, and are here
/// too, by `add_activity`).
pub(crate) fn fill_checkpoint(
    state: &mut SiteState,
    cp: &Snapshot,
    resolver: &dyn SourceResolver,
    seq: i64,
) -> Result<(), ReplayError> {
    let fail = |reason: String| ReplayError::Inconsistent { seq, reason };
    // The signing set is derived from the pinned pack history, never taken
    // on the checkpoint's word.
    let mut unique = BTreeSet::new();
    if !cp.pack_history.iter().all(|p| unique.insert(p))
        || !cp.packs.iter().all(|p| cp.pack_history.contains(p))
    {
        return Err(fail(
            "checkpoint pack history repeats a pin or omits an active one".into(),
        ));
    }
    let mut signing = BTreeSet::new();
    let mut history = Vec::new();
    for pin in &cp.pack_history {
        let pack = load_pinned(pin, resolver, seq)?;
        signing.extend(signing_of(&pack));
        history.push(pack);
    }
    // A permit's `isolation_required` and `gas_test_required` are its
    // creating pack's rules (ruling R15, gas tests design §5.3), checked
    // against that pack where the history has it.
    for record in &cp.permits {
        let Some(o) = &record.created else { continue };
        let Some((pack_id, local)) = o.permit_type.split_once('/') else {
            continue;
        };
        let creating = history.iter().find(|p| {
            p.manifest.id == pack_id
                && pack_id == o.pack.id
                && p.manifest.version.to_string() == o.pack.version
        });
        let Some(pt) = creating.and_then(|p| p.permit_types.iter().find(|t| t.id == local)) else {
            continue;
        };
        if o.isolation_required != (pt.isolation == IsolationRule::Required) {
            return Err(fail(format!(
                "permit {}: isolation_required differs from its pack's rule",
                record.id
            )));
        }
        if o.gas_test_required != (pt.gas_test == GasTestRule::Required) {
            return Err(fail(format!(
                "permit {}: gas_test_required differs from its pack's rule",
                record.id
            )));
        }
        let courses: BTreeSet<&str> = pt.holder_requires.iter().map(|c| c.as_str()).collect();
        if !o.holder_requires.iter().map(String::as_str).eq(courses) {
            return Err(fail(format!(
                "permit {}: holder_requires differs from its pack's",
                record.id
            )));
        }
    }
    // A test or an atmosphere state of a level or the site exists only once
    // a pack marking floors was active (competency design §5.4; a marking
    // then stays testable under a later pack without it, ruling C8).
    let leaves = leaf_spaces(&state.runtime.model);
    let floor = |space: &str| !leaves.contains(&SpaceId::new(space));
    let floor_records = cp.gas.tests.iter().any(|t| floor(&t.space))
        || cp.gas.atmospheres.iter().any(|a| floor(&a.space));
    let marked_floors = history
        .iter()
        .any(|p| p.gas_test.as_ref().is_some_and(|g| g.mark_floor));
    if floor_records && !marked_floors {
        return Err(fail(
            "floor-wide gas records, but no pack marking floors was ever active".into(),
        ));
    }
    let recorded: Vec<(String, TransitionName, String)> = cp
        .signing
        .iter()
        .map(|s| (s.permit_type.clone(), s.transition, s.role.clone()))
        .collect();
    if !recorded.iter().eq(signing.iter()) {
        return Err(fail(
            "checkpoint signing roles differ from its pack history's".into(),
        ));
    }
    state.signing = signing;
    state.pack_history = cp.pack_history.clone();
    fill_state(state, cp).map_err(fail)
}

fn fill_state(state: &mut SiteState, cp: &Snapshot) -> Result<(), String> {
    let roles_ordered = cp
        .roles
        .windows(2)
        .all(|w| matches!(w, [a, b] if (&a.actor, &a.role) < (&b.actor, &b.role)));
    if !ordered(cp.permits.iter().map(|p| p.id.as_str()))
        || !ordered(cp.activities.iter().map(|a| a.id.as_str()))
        || !ordered(cp.isolations.systems.iter().map(|s| s.id.as_str()))
        || !ordered(cp.isolations.certificates.iter().map(|c| c.id.as_str()))
        || !roles_ordered
    {
        return Err("checkpoint lists an id twice or out of order".into());
    }
    for record in &cp.isolations.systems {
        state
            .runtime
            .isolations
            .put_recorded_system(record.to_system());
    }
    for record in &cp.isolations.certificates {
        state
            .runtime
            .isolations
            .put_recorded_certificate(record.to_certificate()?);
    }
    let held = state.runtime.isolations.held();
    state.runtime.site.set_held_systems(held);
    state.runtime.gas = cp.gas.to_book()?;
    state.runtime.competency = cp.competency.to_book();
    for record in &cp.activities {
        let activity = record.to_activity()?;
        let id = activity.id.clone();
        state
            .runtime
            .site
            .add_activity(activity)
            .map_err(|e| format!("activity {}: {e}", record.id))?;
        let rebuilt = state.runtime.site.activity(&id).map(|ia| ia.reach_bounds);
        if rebuilt != Some(record.reach) {
            return Err(format!(
                "activity {}: recorded reach differs from the rebuilt one",
                record.id
            ));
        }
    }
    for record in &cp.permits {
        if record.created.is_none() {
            return Err(format!("permit {} has no origin", record.id));
        }
        state.runtime.permits.put_recorded(record.to_permit(None)?);
    }
    for r in &cp.roles {
        state
            .roles
            .grant(ActorId::new(r.actor.clone()), RoleId::new(r.role.clone()));
    }
    check_state(state)
}

// ---- recorded apply ----

/// The state transition `t` gives from `from` (its `outcome` name).
fn transition_result(from: &PermitState, t: TransitionName) -> &'static str {
    use TransitionName as T;
    match t {
        T::Request => "requested",
        T::Approve => match from {
            PermitState::Suspended { .. } => state_name(from),
            _ => "approved",
        },
        T::Reject => "rejected",
        T::Issue | T::Resume => "active",
        T::Suspend => "suspended",
        T::Complete => "awaiting_close",
        T::Close => "closed",
        T::Cancel => "cancelled",
        T::Handover | T::AcceptHandover | T::WithdrawHandover => state_name(from),
    }
}

/// A change the system makes (re-check, or on a tick expiry and override
/// expiry), by state name.
fn system_change(from: &str, to: &str, tick: bool) -> bool {
    let recheck = matches!(
        (from, to),
        ("active", "suspended_system")
            | ("approved", "approved_blocked")
            | ("approved_blocked", "approved")
    );
    let ticked = tick
        && (matches!(
            (from, to),
            (
                "approved"
                    | "approved_blocked"
                    | "active"
                    | "active_overridden"
                    | "suspended"
                    | "suspended_system",
                "expired"
            )
        ) || matches!(
            (from, to),
            (
                "active_overridden",
                "requested" | "approved" | "approved_blocked" | "suspended_system"
            )
        ));
    recheck || ticked
}

/// What the event's command did to permit `id`.
enum Target<'a> {
    Transition(&'a TransitionDto, &'a OutcomeDto),
    Override(&'a OutcomeDto),
    Other,
    None,
}

fn target<'a>(body: &'a EventBody, id: &str) -> Target<'a> {
    match body {
        EventBody::PermitTransitioned {
            permit,
            transition,
            outcome,
            ..
        } if permit == id => Target::Transition(transition, outcome),
        EventBody::PermitOverridden {
            permit, outcome, ..
        } if permit == id => Target::Override(outcome),
        EventBody::ControlConfirmed { permit, .. } | EventBody::PermitCreated { permit, .. }
            if permit == id =>
        {
            Target::Other
        }
        _ => Target::None,
    }
}

/// Whether the event's re-check of permit `id`'s activity reports a system
/// it needs live locked out (a `system-locked-out:` reason).
fn rechecked_locked_out(body: &EventBody, id: &str) -> bool {
    let activity = permo_mod_permits::permit_activity_id(&PermitId::new(id));
    rechecks_of(body).iter().any(|r| {
        r.activity == activity.as_str()
            && r.decision
                .reasons
                .iter()
                .any(|x| x.code.starts_with("system-locked-out:"))
    })
}

/// Whether the event's re-check of permit `id`'s activity reports unsafe
/// air (an `atmosphere-unsafe:` reason).
fn rechecked_unsafe_air(body: &EventBody, id: &str) -> bool {
    let activity = permo_mod_permits::permit_activity_id(&PermitId::new(id));
    rechecks_of(body).iter().any(|r| {
        r.activity == activity.as_str()
            && r.decision
                .reasons
                .iter()
                .any(|x| x.code.starts_with("atmosphere-unsafe:"))
    })
}

/// Checks a recorded permit change against the lifecycle. `lost_joined`:
/// the event reports lost an isolation certificate this permit is joined
/// to, which suspends it by the system from Active or ActiveOverridden.
/// `required`: whether the active packs require isolation for the type of
/// a permit this event creates (its recorded `isolation_required`).
/// `gas_required`: whether they require a gas test for it (its recorded
/// `gas_test_required`). `holder_courses`: the courses they require of
/// its holder (its recorded `holder_requires`). `gas_lost`: the permit has, after the event, an
/// evidence-linked control not confirmed and valid at the event's time,
/// which the event's evidence sync suspends it by the system for from
/// Active or ActiveOverridden.
#[allow(clippy::too_many_arguments)]
fn check_permit(
    prior: Option<&Permit>,
    after: &Permit,
    body: &EventBody,
    signer: Option<&str>,
    lost_joined: bool,
    required: bool,
    gas_required: bool,
    holder_courses: &BTreeSet<CourseId>,
    gas_lost: bool,
) -> Result<(), String> {
    let id = after.id.as_str();
    let Some(prior) = prior else {
        let EventBody::PermitCreated {
            permit,
            permit_type,
            holder,
            volume,
            window,
            systems,
            outcome: OutcomeDto::Ok,
            ..
        } = body
        else {
            return Err(format!("permit {id} does not exist"));
        };
        let origin_ok = permit == id
            && after.state == PermitState::Draft
            && after.permit_type == *permit_type
            && after.holder.as_str() == holder
            && after.volume == *volume
            && WindowDto::from(&after.window) == *window
            && after.systems == *systems
            && after.isolation_required == required
            && after.gas_test_required == gas_required
            && after.holder_requires == *holder_courses
            && after.signatures.is_empty()
            && after.overrides.is_empty();
        return if origin_ok {
            Ok(())
        } else {
            Err(format!("permit {id} is not the one the command created"))
        };
    };
    let from = state_name(&prior.state);
    let to = state_name(&after.state);
    let target = target(body, id);
    let mid = match &target {
        Target::Transition(t, OutcomeDto::State { state }) => {
            let name = Transition::from(*t).name();
            if !transition_allowed(&prior.state, prior.approved, name) {
                return Err(format!(
                    "permit {id}: transition {name:?} is not allowed from {from}"
                ));
            }
            let expected = transition_result(&prior.state, name);
            if state != expected {
                return Err(format!(
                    "permit {id}: transition {name:?} from {from} gives {expected}, not {state}"
                ));
            }
            expected
        }
        Target::Override(OutcomeDto::State { state }) => {
            let from_ok = matches!(
                prior.state,
                PermitState::Requested
                    | PermitState::Approved { .. }
                    | PermitState::Suspended { .. }
            );
            if !from_ok || state != "active_overridden" {
                return Err(format!("permit {id}: no override from {from} to {state}"));
            }
            "active_overridden"
        }
        Target::Transition(..) | Target::Override(_) | Target::Other => from,
        Target::None if !rechecking(body) => {
            return Err(format!(
                "permit {id} changed by an event that does not concern it"
            ));
        }
        Target::None => from,
    };
    let tick = matches!(body, EventBody::Ticked { .. });
    let lost = lost_joined
        && matches!(
            (mid, to),
            ("active" | "active_overridden", "suspended_system")
        );
    // An override never covers live work on a locked-out system (ruling
    // R14): a re-check reporting the lockout suspends it by the system.
    let locked_out = rechecking(body)
        && (mid, to) == ("active_overridden", "suspended_system")
        && rechecked_locked_out(body, id);
    // Nor does it cover unsafe air or missing gas evidence (gas tests
    // design §5.3): a re-check reporting unsafe air, or the evidence sync
    // finding no valid gas test, suspends it by the system.
    let unsafe_air = rechecking(body)
        && (mid, to) == ("active_overridden", "suspended_system")
        && (rechecked_unsafe_air(body, id) || gas_lost);
    if mid != to
        && !lost
        && !locked_out
        && !unsafe_air
        && !(rechecking(body) && system_change(mid, to, tick))
    {
        return Err(format!(
            "permit {id}: {mid} -> {to} is not a lifecycle change"
        ));
    }
    let approving = matches!(
        &target,
        Target::Transition(TransitionDto::Approve, OutcomeDto::State { .. })
    );
    if after.approved != prior.approved && !(approving && after.approved) {
        return Err(format!("permit {id}: approval changed without an approval"));
    }
    let accepting = matches!(
        &target,
        Target::Transition(TransitionDto::AcceptHandover, OutcomeDto::State { .. })
    );
    if after.holder != prior.holder && !accepting {
        return Err(format!("permit {id}: holder changed without a handover"));
    }
    // Signatures and overrides only ever grow, by the command's own act.
    let (old, new) = (&prior.signatures, &after.signatures);
    let kept = new.get(..old.len()) == Some(old.as_slice());
    let signed = match (&target, new.get(old.len()..)) {
        (_, Some([])) => true,
        (Target::Transition(t, OutcomeDto::State { .. }), Some([sig])) => {
            Some(sig.actor.as_str()) == body.actor()
                && Some(sig.role.as_str()) == signer
                && sig.transition == Transition::from(*t).name()
                && Some(sig.at) == body.now()
        }
        _ => false,
    };
    if !kept || !signed {
        return Err(format!(
            "permit {id}: signatures are not the earlier ones plus the command's own"
        ));
    }
    let (old, new) = (&prior.overrides, &after.overrides);
    let kept = new.get(..old.len()) == Some(old.as_slice());
    let overridden = match (&target, new.get(old.len()..)) {
        (_, Some([])) => true,
        (Target::Override(OutcomeDto::State { .. }), Some([o])) => {
            Some(o.by.as_str()) == body.actor() && Some(o.signed_at) == body.now()
        }
        _ => false,
    };
    if !kept || !overridden {
        return Err(format!(
            "permit {id}: overrides are not the earlier ones plus the command's own"
        ));
    }
    Ok(())
}

/// Whether the permit's state comes with its gated site activity
/// (`permit:<id>`): from approval (or an override) until it is closed;
/// an expired or completed permit keeps blocking until `Close`.
fn has_activity(state: &PermitState) -> bool {
    matches!(
        state,
        PermitState::Approved { .. }
            | PermitState::Active
            | PermitState::ActiveOverridden { .. }
            | PermitState::Suspended { .. }
            | PermitState::AwaitingClose
            | PermitState::Expired
    )
}

/// Every permit in a state with an activity has its gated permit activity,
/// no other permit has one, and every permit activity belongs to a permit.
pub(crate) fn check_permit_activities(state: &SiteState) -> Result<(), String> {
    let site = &state.runtime.site;
    for p in state.runtime.permits.permits() {
        let aid = permo_mod_permits::permit_activity_id(&p.id);
        let name = state_name(&p.state);
        match (has_activity(&p.state), site.activity(&aid)) {
            (true, None) => {
                return Err(format!("permit {} is {name} but has no activity", p.id));
            }
            (true, Some(ia))
                if !ia.activity.gated
                    || ia.activity.source.as_str() != permo_mod_permits::MODULE_ID =>
            {
                return Err(format!(
                    "permit {}: its activity is not a gated permit activity",
                    p.id
                ));
            }
            (false, Some(_)) => {
                return Err(format!("permit {} is {name} but has an activity", p.id));
            }
            _ => {}
        }
    }
    for ia in site.activities() {
        let a = &ia.activity;
        if a.source.as_str() != permo_mod_permits::MODULE_ID {
            continue;
        }
        let owned = state
            .runtime
            .permits
            .permits()
            .any(|p| permo_mod_permits::permit_activity_id(&p.id) == a.id);
        if !owned {
            return Err(format!("activity {} belongs to no permit", a.id));
        }
    }
    Ok(())
}

/// Whether `ids` are strictly increasing (so unique and in id order).
fn ordered<'a>(ids: impl IntoIterator<Item = &'a str>) -> bool {
    let ids: Vec<&str> = ids.into_iter().collect();
    ids.windows(2).all(|w| matches!(w, [a, b] if a < b))
}

/// The certificate `id`'s points as planned over `systems` of `book`: every
/// point of every system, in order, unlocked.
fn planned_points(book: &IsolationBook, systems: &[SystemId]) -> Option<Vec<PointLock>> {
    let mut points = Vec::new();
    for s in systems {
        let system = book.system(s)?;
        points.extend(system.points.iter().map(|p| PointLock {
            system: s.clone(),
            point: p.id.clone(),
            locked_by: None,
            locked_at: None,
        }));
    }
    Some(points)
}

/// Checks a recorded system change against the command that made it.
fn check_system(
    book: &IsolationBook,
    prior: Option<&System>,
    after: &System,
    body: &EventBody,
    ok: bool,
) -> Result<(), String> {
    let id = after.id.as_str();
    // As the runtime refuses (`SystemHeld`): no define or retire while any
    // certificate covering the system is not Removed.
    if book
        .certificates()
        .any(|c| c.state != CertificateState::Removed && c.covers(&after.id))
    {
        return Err(format!("system {id} changed while a certificate covers it"));
    }
    let fine = match body {
        EventBody::SystemDefined { system, .. } if ok && system.id == id => {
            *after == system.to_system()
        }
        EventBody::SystemRetired { system, .. } if ok && system == id => prior.is_some_and(|p| {
            !p.retired
                && *after
                    == System {
                        retired: true,
                        ..p.clone()
                    }
        }),
        _ => false,
    };
    if fine {
        Ok(())
    } else {
        Err(format!("system {id} changed, but not as its command does"))
    }
}

/// Checks a recorded certificate change against the command that made it
/// (or the auto-leave of a permit reaching Closed, Cancelled or Rejected).
fn check_certificate(
    state: &SiteState,
    prior: Option<&Certificate>,
    after: &Certificate,
    body: &EventBody,
    ok: bool,
) -> Result<(), String> {
    let id = after.id.as_str();
    let book = &state.runtime.isolations;
    let this = |c: &String| ok && c == id;
    let actor = |by: &String| Some(ActorId::new(by.clone()));
    let fine = match (body, prior) {
        (
            EventBody::IsolationPlanned {
                certificate,
                systems,
                ..
            },
            None,
        ) if this(certificate) => {
            let systems: Vec<SystemId> = systems.iter().map(SystemId::new).collect();
            let fresh = Certificate {
                id: after.id.clone(),
                points: planned_points(book, &systems).unwrap_or_default(),
                systems,
                state: CertificateState::Draft,
                joined: BTreeSet::new(),
                verified_by: None,
                verified_at: None,
            };
            !fresh.points.is_empty() && *after == fresh
        }
        (
            EventBody::PointLocked {
                by,
                certificate,
                system,
                point,
                now,
                ..
            },
            Some(p),
        ) if this(certificate) && p.state == CertificateState::Draft => {
            let mut expected = p.clone();
            let lock = expected
                .points
                .iter_mut()
                .find(|l| l.system.as_str() == system && l.point.as_str() == point);
            match lock {
                Some(l) if !l.is_locked() => {
                    l.locked_by = actor(by);
                    l.locked_at = Some(*now);
                    if expected.points.iter().all(PointLock::is_locked) {
                        expected.state = CertificateState::Applied;
                    }
                    *after == expected
                }
                _ => false,
            }
        }
        (
            EventBody::IsolationVerified {
                by,
                certificate,
                now,
                ..
            },
            Some(p),
        ) if this(certificate) && p.state == CertificateState::Applied => {
            *after
                == Certificate {
                    state: CertificateState::Verified,
                    verified_by: actor(by),
                    verified_at: Some(*now),
                    ..p.clone()
                }
        }
        (
            EventBody::IsolationJoined {
                by,
                certificate,
                permit,
                ..
            },
            Some(p),
        ) if this(certificate) && p.state == CertificateState::Verified => {
            let pid = PermitId::new(permit.clone());
            let joinable = state.runtime.permits.get(&pid).is_some_and(|permit| {
                permit.holder.as_str() == by
                    && !matches!(
                        permit.state,
                        PermitState::Closed
                            | PermitState::Cancelled
                            | PermitState::Rejected
                            | PermitState::Expired
                    )
                    && permit
                        .systems_needing(Need::Isolated)
                        .iter()
                        .any(|s| p.covers(s))
            });
            let mut expected = p.clone();
            joinable && expected.joined.insert(pid) && *after == expected
        }
        (
            EventBody::IsolationLeft {
                certificate,
                permit,
                ..
            },
            Some(p),
        ) if this(certificate) => {
            // The runtime's rule: a permit leaves only while Draft,
            // Requested, Approved or AwaitingClose, or from a Lost
            // certificate in any state (`LeaveNotAllowed`).
            let pid = PermitId::new(permit.clone());
            let lost = matches!(p.state, CertificateState::Lost { .. });
            let state_allows = state.runtime.permits.get(&pid).is_some_and(|permit| {
                matches!(
                    permit.state,
                    PermitState::Draft
                        | PermitState::Requested
                        | PermitState::Approved { .. }
                        | PermitState::AwaitingClose
                )
            });
            let mut expected = p.clone();
            (lost || state_allows) && expected.joined.remove(&pid) && *after == expected
        }
        (EventBody::IsolationRemoved { certificate, .. }, Some(p))
            if this(certificate) && p.state != CertificateState::Removed && p.joined.is_empty() =>
        {
            let mut expected = p.clone();
            if expected.state == CertificateState::Draft {
                for l in &mut expected.points {
                    l.locked_by = None;
                    l.locked_at = None;
                }
            }
            expected.state = CertificateState::Removed;
            *after == expected
        }
        (
            EventBody::IsolationLost {
                by,
                certificate,
                reason,
                now,
                ..
            },
            Some(p),
        ) if this(certificate)
            && p.holds()
            && !matches!(p.state, CertificateState::Lost { .. }) =>
        {
            *after
                == Certificate {
                    state: CertificateState::Lost {
                        reason: reason.clone(),
                        by: ActorId::new(by.clone()),
                        at: *now,
                    },
                    ..p.clone()
                }
        }
        (
            EventBody::PermitTransitioned {
                permit,
                outcome: OutcomeDto::State { state: to },
                left,
                ..
            },
            Some(p),
        ) if matches!(to.as_str(), "closed" | "cancelled" | "rejected")
            && left.iter().any(|c| c == id) =>
        {
            let mut expected = p.clone();
            expected.joined.remove(&PermitId::new(permit.clone())) && *after == expected
        }
        _ => false,
    };
    if fine {
        Ok(())
    } else {
        Err(format!(
            "certificate {id} changed, but not as its command does"
        ))
    }
}

/// Applies the recorded system and certificate changes of `body`, checking
/// each against its command: an isolation-authority change comes with that
/// role (or site admin); a leave by anyone but the holder with the area
/// authority role; a loss report from an actor holding a site role; the
/// certificates a permit left are exactly those recorded. The site's held
/// systems follow the book (nothing is re-checked).
fn apply_isolations(
    state: &mut SiteState,
    body: &EventBody,
    effects: &Effects,
    ok: bool,
    signer: Option<&str>,
) -> Result<(), String> {
    // The isolation authority's job: the site admin only while that role
    // requires no course (competency design §5.3).
    let job = state.runtime.pack_role_job(ISOLATION_AUTHORITY);
    let authority = signer.is_some_and(|r| job.contains(&r));
    let needs_authority = matches!(
        body,
        EventBody::SystemDefined { .. }
            | EventBody::SystemRetired { .. }
            | EventBody::IsolationPlanned { .. }
            | EventBody::PointLocked { .. }
            | EventBody::IsolationVerified { .. }
            | EventBody::IsolationRemoved { .. }
    );
    let changed = !effects.systems.is_empty() || !effects.certificates.is_empty();
    if changed && needs_authority && !authority {
        return Err("an isolation change without the isolation authority role".into());
    }
    match body {
        EventBody::IsolationLeft { by, permit, .. } if ok => {
            let holder = state
                .runtime
                .permits
                .get(&PermitId::new(permit.clone()))
                .is_some_and(|p| p.holder.as_str() == by);
            if !holder && signer != Some(AREA_AUTHORITY) {
                return Err(format!(
                    "permit {permit} left by neither its holder nor an area authority"
                ));
            }
        }
        EventBody::IsolationLost { by, .. } if ok => {
            if state.roles.roles_of(&ActorId::new(by.clone())).is_empty() {
                return Err(format!("actor {by} holds no role at the site"));
            }
        }
        EventBody::PermitTransitioned { left, .. } => {
            let recorded: Vec<&str> = effects.certificates.iter().map(|c| c.id.as_str()).collect();
            if !ordered(left.iter().map(String::as_str))
                || left.iter().any(|c| !recorded.contains(&c.as_str()))
            {
                return Err("certificates left are not the ones recorded".into());
            }
        }
        _ => {}
    }
    for record in &effects.systems {
        let after = record.to_system();
        let prior = state.runtime.isolations.system(&after.id);
        check_system(&state.runtime.isolations, prior, &after, body, ok)?;
        state.runtime.isolations.put_recorded_system(after);
    }
    for record in &effects.certificates {
        let after = record.to_certificate()?;
        let prior = state.runtime.isolations.certificate(&after.id);
        check_certificate(state, prior, &after, body, ok)?;
        state.runtime.isolations.put_recorded_certificate(after);
    }
    let held = state.runtime.isolations.held();
    state.runtime.site.set_held_systems(held);
    Ok(())
}

/// Applies the recorded gas test, gas report and atmosphere changes of
/// `body`, checking them against the command (gas tests design §5.2): only
/// a successful gas command records any, exactly one test or report with
/// the next id (`GT-<n>` or `GR-<n>`, as the event names it), in a known
/// space (for a test, one the active gas pack lets be tested: a leaf, or
/// under `mark_floor` a level or the site too), carrying the command's
/// inputs, actor and time; a test by the gas-tester role (or site admin), judged under the
/// active gas pack, its outcome, raised tags and expiry those the recorded
/// readings give under that pack; a report by an actor holding a site
/// role. The atmospheres recorded must be exactly the spaces the state
/// rule changes, to the states it gives.
fn apply_gas(
    state: &mut SiteState,
    body: &EventBody,
    effects: &Effects,
    ok: bool,
    signer: Option<&str>,
) -> Result<(), String> {
    let changed = !effects.gas_tests.is_empty()
        || !effects.gas_reports.is_empty()
        || !effects.atmospheres.is_empty();
    let gas_event = matches!(
        body,
        EventBody::GasTestRecorded { .. } | EventBody::GasReported { .. }
    );
    if !(ok && gas_event) {
        return if changed {
            Err("gas tests or atmospheres changed without a gas command".into())
        } else {
            Ok(())
        };
    }
    let rt = &state.runtime;
    let mut probe = rt.gas.clone();
    match body {
        EventBody::GasTestRecorded {
            by,
            space,
            readings,
            instrument,
            test,
            now,
            ..
        } => {
            // A pass needs the gas tester's job (the site admin only while
            // that role requires no course); a fail or incomplete test the
            // role or the site admin held.
            let pass = effects
                .gas_tests
                .first()
                .is_some_and(|t| t.outcome == GasOutcomeRecord::Pass);
            let allowed = if pass {
                rt.pack_role_job(GAS_TESTER)
            } else {
                vec![GAS_TESTER, SITE_ADMIN]
            };
            if !signer.is_some_and(|r| allowed.contains(&r)) {
                return Err("a gas test without the gas tester role".into());
            }
            let ([record], []) = (effects.gas_tests.as_slice(), effects.gas_reports.as_slice())
            else {
                return Err("a gas test records exactly one test".into());
            };
            let next = format!("GT-{}", rt.gas.tests().len() + 1);
            if record.id != next || test.as_deref() != Some(next.as_str()) {
                return Err(format!(
                    "gas test {} is not the next test {next}",
                    record.id
                ));
            }
            let space_id = SpaceId::new(space.clone());
            // A leaf, or under a `mark_floor` gas pack any known space: the
            // probe below refuses what the active pack does not allow.
            if !rt.model.spaces.contains_key(&space_id) {
                return Err(format!("gas test of unknown space {space}"));
            }
            let inputs_ok = record.space == *space
                && record.readings == *readings
                && record.instrument == *instrument
                && record.tested_by == *by
                && record.tested_at == *now;
            if !inputs_ok {
                return Err(format!(
                    "gas test {} is not the one the command recorded",
                    record.id
                ));
            }
            let packs = rt.site.packs();
            let Some((pack_ref, pack)) = packs.gas_pack() else {
                return Err("a gas test while no active pack defines gases".into());
            };
            let recorded = record.to_test()?;
            if recorded.pack != *pack_ref {
                return Err(format!(
                    "gas test {} is judged under a pack that is not the active gas pack",
                    record.id
                ));
            }
            let readings: BTreeMap<GasId, Reading> = readings
                .iter()
                .map(|(g, r)| (GasId::new(g.clone()), *r))
                .collect();
            let judged = GasBook::evaluate(&pack.gases, &readings)
                .map_err(|e| format!("gas test {}: {e}", record.id))?;
            if (recorded.outcome.clone(), recorded.raised.clone()) != judged {
                return Err(format!(
                    "gas test {}: the recorded outcome contradicts its readings",
                    record.id
                ));
            }
            let by = ActorId::new(by.clone());
            let expected = probe
                .record_test(
                    &rt.model,
                    packs,
                    &space_id,
                    readings,
                    instrument.clone(),
                    &by,
                    *now,
                )
                .map_err(|e| format!("gas test {}: {e}", record.id))?;
            if *expected != recorded {
                return Err(format!(
                    "gas test {}: the recorded expiry contradicts the pack",
                    record.id
                ));
            }
        }
        EventBody::GasReported {
            by,
            space,
            gases,
            note,
            report,
            now,
            ..
        } => {
            if state.roles.roles_of(&ActorId::new(by.clone())).is_empty() {
                return Err(format!("actor {by} holds no role at the site"));
            }
            let ([], [record]) = (effects.gas_tests.as_slice(), effects.gas_reports.as_slice())
            else {
                return Err("a gas report records exactly one report".into());
            };
            let next = format!("GR-{}", rt.gas.reports().len() + 1);
            if record.id != next || report.as_deref() != Some(next.as_str()) {
                return Err(format!(
                    "gas report {} is not the next report {next}",
                    record.id
                ));
            }
            let space_id = SpaceId::new(space.clone());
            if !rt.model.spaces.contains_key(&space_id) {
                return Err(format!("gas report of unknown space {space}"));
            }
            let by = ActorId::new(by.clone());
            let expected = probe
                .report(
                    &rt.model,
                    rt.site.packs(),
                    &space_id,
                    gases.iter().map(GasId::new).collect(),
                    note.clone(),
                    &by,
                    *now,
                )
                .map_err(|e| format!("gas report {}: {e}", record.id))?;
            if *expected != record.to_report()? {
                return Err(format!(
                    "gas report {} is not the one the command recorded",
                    record.id
                ));
            }
        }
        _ => unreachable!("not a gas event"),
    }
    // The atmospheres the state rule changes, to the states it gives.
    let expected: Vec<AtmosphereRecord> = probe
        .atmospheres()
        .iter()
        .filter(|(space, a)| rt.gas.atmospheres().get(*space) != Some(*a))
        .map(|(space, a)| AtmosphereRecord::of(space, a))
        .collect();
    if expected != effects.atmospheres {
        return Err("the recorded atmospheres contradict the state rule".into());
    }
    state.runtime.gas = probe;
    Ok(())
}

/// The holder gate, re-derived from the recorded training at the event's
/// time (competency design §5.3): a successful Request, Issue or Resume,
/// or an override, needs the holder's `holder_requires` courses current,
/// and an AcceptHandover the new holder's (the acting actor `by`).
fn check_holder_gate(
    state: &SiteState,
    prior: &Permit,
    body: &EventBody,
    by: Option<&ActorId>,
    now: Timestamp,
) -> Result<(), String> {
    use TransitionName as T;
    if prior.holder_requires.is_empty() {
        return Ok(());
    }
    let holder = match target(body, prior.id.as_str()) {
        Target::Transition(t, OutcomeDto::State { .. }) => match Transition::from(t).name() {
            T::Request | T::Issue | T::Resume => Some(&prior.holder),
            T::AcceptHandover => by,
            _ => None,
        },
        Target::Override(OutcomeDto::State { .. }) => Some(&prior.holder),
        _ => None,
    };
    let Some(holder) = holder else {
        return Ok(());
    };
    let missing = state
        .runtime
        .competency
        .missing(holder, &prior.holder_requires, now);
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "permit {}: holder {holder} lacks current training ({})",
            prior.id,
            missing
                .iter()
                .map(|c| c.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }
}

/// Applies the recorded training records of `body`, checking them against
/// the command (competency design §5.2): only a successful training command
/// records any, exactly one record, signed by a competency assessor or the
/// site admin; a recording is the record the command makes (the next id
/// `TR-<n>`, as the event names it, its inputs, actor and time, the expiry
/// the course gives, never by its subject), a withdrawal the named record
/// withdrawn by the actor at the event's time (never by its subject).
fn apply_training(
    state: &mut SiteState,
    body: &EventBody,
    effects: &Effects,
    ok: bool,
    signer: Option<&str>,
) -> Result<(), String> {
    let training_event = matches!(
        body,
        EventBody::TrainingRecorded { .. } | EventBody::TrainingWithdrawn { .. }
    );
    if !(ok && training_event) {
        return if effects.training.is_empty() {
            Ok(())
        } else {
            Err("training changed without a training command".into())
        };
    }
    if !matches!(signer, Some(SITE_ADMIN | COMPETENCY_ASSESSOR)) {
        return Err("training recorded without the competency assessor role".into());
    }
    let [record] = effects.training.as_slice() else {
        return Err("a training command records exactly one training record".into());
    };
    let recorded = record.to_record();
    let mut probe = state.runtime.competency.clone();
    let expected = match body {
        EventBody::TrainingRecorded {
            by,
            actor,
            course,
            passed_on,
            expires_on,
            certificate_sha256,
            record: id,
            now,
            ..
        } => {
            let expected = probe
                .record(
                    state.runtime.site.packs(),
                    &ActorId::new(actor.clone()),
                    &CourseId::new(course.clone()),
                    *passed_on,
                    *expires_on,
                    certificate_sha256.clone(),
                    &ActorId::new(by.clone()),
                    *now,
                )
                .map_err(|e| format!("training record {}: {e}", record.id))?
                .clone();
            if id.as_deref() != Some(expected.id.as_str()) {
                return Err(format!(
                    "training record {} is not the next record {}",
                    record.id, expected.id
                ));
            }
            expected
        }
        EventBody::TrainingWithdrawn {
            by,
            record: id,
            reason_sha256,
            now,
            ..
        } => probe
            .withdraw(
                &TrainingRecordId::new(id.clone()),
                reason_sha256.clone(),
                &ActorId::new(by.clone()),
                *now,
            )
            .map_err(|e| format!("training record {id}: {e}"))?
            .clone(),
        _ => unreachable!("not a training event"),
    };
    if recorded != expected {
        return Err(format!(
            "training record {} is not the one the command recorded",
            record.id
        ));
    }
    state.runtime.competency = probe;
    Ok(())
}

/// Applies `effects` of `body` (event `seq`) to `state`, checking that the
/// event is consistent with the state it applies to. Never runs the
/// engine's decision logic, the permit lifecycle or the re-checks. On error
/// `state` may be partly changed and must be discarded.
pub(crate) fn apply(
    state: &mut SiteState,
    body: &EventBody,
    effects: &Effects,
    resolver: &dyn SourceResolver,
    seq: i64,
) -> Result<(), ReplayError> {
    let fail = |reason: String| ReplayError::Inconsistent { seq, reason };
    let ok = succeeded(body);
    let by = body.actor().map(|a| ActorId::new(a.to_string()));
    let roles_ordered = |rs: &[RoleRecord]| {
        rs.windows(2)
            .all(|w| matches!(w, [a, b] if (&a.actor, &a.role) < (&b.actor, &b.role)))
    };
    let unique = ordered(effects.permits.iter().map(|p| p.id.as_str()))
        && ordered(effects.systems.iter().map(|s| s.id.as_str()))
        && ordered(effects.certificates.iter().map(|c| c.id.as_str()))
        && ordered(effects.activities_added.iter().map(|a| a.id.as_str()))
        && ordered(effects.activities_removed.iter().map(String::as_str))
        && ordered(effects.areas_closed.iter().map(String::as_str))
        && ordered(effects.areas_reopened.iter().map(String::as_str))
        && roles_ordered(&effects.roles_granted)
        && roles_ordered(&effects.roles_revoked);
    if !unique {
        return Err(fail("effects list an id twice or out of order".into()));
    }

    // Who acted, with which role.
    if let Some(role) = &effects.signer_role {
        let Some(by) = &by else {
            return Err(fail(format!("signer role {role} on a system event")));
        };
        if !ok {
            return Err(fail(format!("signer role {role} on a failed command")));
        }
        // Re-derived from the recorded state at the event's time
        // (competency design §5.3): the role held (for the admin, in a
        // named job only, also the stand-in pack role; never in any other
        // step), and usable, its courses current, unless the action makes
        // the site safer.
        let Some(at) = body.now() else {
            return Err(fail(format!("signer role {role} without a command time")));
        };
        let ctx = state.ctx(by, at);
        let ctx = if named_job(body) {
            ctx.in_named_job()
        } else {
            ctx
        };
        let role_id = RoleId::new(role.clone());
        if !ctx.held.contains(&role_id) {
            return Err(fail(format!("actor {by} does not hold role {role}")));
        }
        if !signer_reduces_risk(body, effects) && !ctx.roles.contains(&role_id) {
            return Err(fail(format!(
                "actor {by} holds role {role} without its training current"
            )));
        }
    }
    let signer = effects.signer_role.as_deref();
    let roles_changed = !effects.roles_granted.is_empty() || !effects.roles_revoked.is_empty();
    let areas_changed = !effects.areas_closed.is_empty() || !effects.areas_reopened.is_empty();

    // Packs.
    let activation = match body {
        EventBody::PacksActivated { packs, .. } if ok => Some(packs),
        _ => None,
    };
    if (activation.is_some() || roles_changed) && signer != Some(SITE_ADMIN) {
        return Err(fail("an admin change without the site-admin role".into()));
    }
    if areas_changed && !matches!(signer, Some(SITE_ADMIN | AREA_AUTHORITY)) {
        return Err(fail("an area change without an area role".into()));
    }
    // Reopening needs the area authority's job: the site admin only while
    // that role requires no course.
    let reopen_job = state.runtime.pack_role_job(AREA_AUTHORITY);
    if !effects.areas_reopened.is_empty() && !signer.is_some_and(|r| reopen_job.contains(&r)) {
        return Err(fail("an area change without an area role".into()));
    }
    // The fixed signers of a confirmation and an override.
    match body {
        EventBody::ControlConfirmed { control, .. } if ok => {
            let confirm = state
                .runtime
                .site
                .packs()
                .control(&ControlKindId::new(control.clone()))
                .map(|def| def.confirm_role.as_str());
            if signer.is_none() || signer != confirm {
                return Err(fail(format!(
                    "control {control} confirmed without its confirming role"
                )));
            }
        }
        EventBody::PermitOverridden { .. } if ok && signer != Some(OVERRIDE_AUTHORITY) => {
            return Err(fail(
                "an override without the override authority role".into(),
            ));
        }
        _ => {}
    }
    match activation {
        Some(pins) => {
            if effects.packs != *pins {
                return Err(fail("active packs differ from the activated ones".into()));
            }
            let loaded = pins
                .iter()
                .map(|pin| load_pinned(pin, resolver, seq))
                .collect::<Result<Vec<_>, _>>()?;
            let signing: Vec<_> = loaded.iter().flat_map(signing_of).collect();
            let set = pack_set(loaded, &state.vocabulary)?;
            state.signing.extend(signing);
            state.pack_history = history_with(&state.pack_history, pins);
            state
                .runtime
                .install_packs(set)
                .map_err(|e| fail(format!("activated packs: {e}")))?;
            state.packs = pins.clone();
        }
        None if effects.packs != state.packs => {
            return Err(fail("packs changed without an activation".into()));
        }
        None => {}
    }

    // Activities and areas.
    let site = &mut state.runtime.site;
    let mut reopened = Vec::new();
    for id in &effects.activities_removed {
        let aid = ActivityId::new(id.clone());
        let Some(ia) = site.activity(&aid) else {
            return Err(fail(format!("activity {id} does not exist")));
        };
        if zone(&ia.activity.source) {
            reopened.push(id.clone());
        }
        site.remove_activity(&aid);
    }
    let mut closed = Vec::new();
    for record in &effects.activities_added {
        let activity = record.to_activity().map_err(fail)?;
        // A permit's activity carries exactly the permit's Live systems
        // (fixed at creation); any other activity carries none.
        let expected_live = if activity.source.as_str() == permo_mod_permits::MODULE_ID {
            let prior = state
                .runtime
                .permits
                .permits()
                .find(|p| permo_mod_permits::permit_activity_id(&p.id) == activity.id)
                .map(|p| p.systems_needing(Need::Live));
            let created = || {
                effects
                    .permits
                    .iter()
                    .filter(|r| {
                        permo_mod_permits::permit_activity_id(&PermitId::new(r.id.clone()))
                            == activity.id
                    })
                    .find_map(|r| r.created.as_ref())
                    .map(|o| {
                        o.systems
                            .iter()
                            .filter(|n| n.need == Need::Live)
                            .map(|n| n.system.clone())
                            .collect::<Vec<_>>()
                    })
            };
            prior.or_else(created).unwrap_or_default()
        } else {
            Vec::new()
        };
        if activity.live_systems != expected_live {
            return Err(fail(format!(
                "activity {}: live systems differ from its permit's",
                record.id
            )));
        }
        let existed = site.remove_activity(&activity.id).is_some();
        if !existed && zone(&activity.source) {
            closed.push(record.id.clone());
        }
        let aid = activity.id.clone();
        site.add_activity(activity)
            .map_err(|e| fail(format!("activity {}: {e}", record.id)))?;
        let rebuilt = site.activity(&aid).map(|ia| ia.reach_bounds);
        if rebuilt != Some(record.reach) {
            return Err(fail(format!(
                "activity {}: recorded reach differs from the rebuilt one",
                record.id
            )));
        }
    }
    if closed != effects.areas_closed || reopened != effects.areas_reopened {
        return Err(fail(
            "areas closed or reopened do not match the activities".into(),
        ));
    }
    let area_ok = |area: &str, list: &[String]| list.len() == 1 && list.iter().all(|a| a == area);
    match body {
        EventBody::AreaClosed { area, .. } if ok => {
            if !area_ok(area, &effects.areas_closed) || !effects.areas_reopened.is_empty() {
                return Err(fail(format!("area {area} closed, but not as recorded")));
            }
        }
        EventBody::AreaReopened { area, .. } if ok => {
            if !area_ok(area, &effects.areas_reopened) || !effects.areas_closed.is_empty() {
                return Err(fail(format!("area {area} reopened, but not as recorded")));
            }
        }
        _ if areas_changed => {
            return Err(fail("areas changed without an area command".into()));
        }
        _ => {}
    }

    // Systems and isolation certificates.
    let lost_joined: BTreeSet<PermitId> = match body {
        EventBody::IsolationLost { certificate, .. } if ok => state
            .runtime
            .isolations
            .certificate(&CertificateId::new(certificate.clone()))
            .map(|c| c.joined.clone())
            .unwrap_or_default(),
        _ => BTreeSet::new(),
    };
    apply_isolations(state, body, effects, ok, signer).map_err(fail)?;
    apply_gas(state, body, effects, ok, signer).map_err(fail)?;
    apply_training(state, body, effects, ok, signer).map_err(fail)?;
    let now = body.now();

    // Permits.
    for record in &effects.permits {
        let prior = state
            .runtime
            .permits
            .get(&PermitId::new(record.id.clone()))
            .cloned();
        let permit = record.to_permit(prior.as_ref()).map_err(fail)?;
        let lost = lost_joined.contains(&permit.id);
        let required = state
            .runtime
            .site
            .packs()
            .permit_type(&permit.permit_type)
            .is_some_and(|(_, pt)| pt.isolation == IsolationRule::Required);
        let gas_required = state
            .runtime
            .site
            .packs()
            .permit_type(&permit.permit_type)
            .is_some_and(|(_, pt)| pt.gas_test == GasTestRule::Required);
        let holder_courses: BTreeSet<CourseId> = state
            .runtime
            .site
            .packs()
            .permit_type(&permit.permit_type)
            .map(|(_, pt)| pt.holder_requires.iter().cloned().collect())
            .unwrap_or_default();
        let gas_lost = now.is_some_and(|now| {
            !unconfirmed_evidence(state.runtime.site.packs(), &permit, now).is_empty()
        });
        check_permit(
            prior.as_ref(),
            &permit,
            body,
            signer,
            lost,
            required,
            gas_required,
            &holder_courses,
            gas_lost,
        )
        .map_err(fail)?;
        if let (Some(prior), Some(now)) = (&prior, now) {
            check_holder_gate(state, prior, body, by.as_ref(), now).map_err(fail)?;
        }
        let signed_before = prior.as_ref().map_or(0, |p| p.signatures.len());
        if let Some(sig) = permit.signatures.get(signed_before) {
            // Signed under the packs active now: their approvals decide.
            let allowed = state
                .runtime
                .site
                .packs()
                .permit_type(&permit.permit_type)
                .and_then(|(_, pt)| pt.approvals.get(&sig.transition))
                .is_some_and(|roles| roles.contains(&sig.role));
            if !allowed {
                return Err(fail(format!(
                    "permit {}: role {} does not sign {:?}",
                    record.id, sig.role, sig.transition
                )));
            }
        }
        if let Target::Transition(_, OutcomeDto::State { .. }) = target(body, &record.id) {
            let added = prior
                .as_ref()
                .is_some_and(|p| permit.signatures.len() == p.signatures.len() + 1);
            let last = permit.signatures.last();
            let signed = added
                && last.is_some_and(|s| {
                    Some(&s.actor) == by.as_ref() && Some(s.role.as_str()) == signer
                });
            if !signed {
                return Err(fail(format!(
                    "permit {}: the transition is not signed by the actor's role",
                    record.id
                )));
            }
        }
        state.runtime.permits.put_recorded(permit);
    }
    let recorded = |id: &str| effects.permits.iter().any(|p| p.id == id);
    match body {
        EventBody::PermitTransitioned {
            permit,
            outcome: OutcomeDto::State { .. },
            ..
        }
        | EventBody::PermitOverridden {
            permit,
            outcome: OutcomeDto::State { .. },
            ..
        } if !recorded(permit) => {
            return Err(fail(format!(
                "permit {permit} changed, but is not recorded"
            )));
        }
        EventBody::Ticked { changed, .. } => {
            if let Some(id) = changed.iter().find(|id| !recorded(id)) {
                return Err(fail(format!("permit {id} changed, but is not recorded")));
            }
        }
        _ => {}
    }

    // Roles.
    let matches_command = |r: &RoleRecord, granted: bool| match body {
        EventBody::RoleGranted { actor, role, .. } if granted && ok => {
            *actor == r.actor && *role == r.role
        }
        EventBody::RoleRevoked { actor, role, .. } if !granted && ok => {
            *actor == r.actor && *role == r.role
        }
        _ => false,
    };
    for r in &effects.roles_granted {
        let actor = ActorId::new(r.actor.clone());
        if !matches_command(r, true) || state.roles.has(&actor, &r.role) {
            return Err(fail(format!(
                "role {} granted to {} not as recorded",
                r.role, r.actor
            )));
        }
        state.roles.grant(actor, RoleId::new(r.role.clone()));
    }
    for r in &effects.roles_revoked {
        let actor = ActorId::new(r.actor.clone());
        if !matches_command(r, false) || !state.roles.has(&actor, &r.role) {
            return Err(fail(format!(
                "role {} revoked from {} not as recorded",
                r.role, r.actor
            )));
        }
        state.roles.revoke(&actor, &RoleId::new(r.role.clone()));
    }
    if state.roles.holders_of(SITE_ADMIN).is_empty() {
        return Err(fail("the last site admin was revoked".into()));
    }

    // Permits and their activities agree; every re-checked activity exists.
    check_permit_activities(state).map_err(fail)?;
    check_isolations(state).map_err(fail)?;
    check_gas(state).map_err(fail)?;
    check_gas_invariants(state, now, syncs_evidence(body)).map_err(fail)?;
    for r in rechecks_of(body) {
        if state
            .runtime
            .site
            .activity(&ActivityId::new(r.activity.clone()))
            .is_none()
        {
            return Err(fail(format!("re-check of unknown activity {}", r.activity)));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::reason_code_short;

    #[test]
    fn system_locked_out_short_code_round_trips() {
        for n in 0..=2 {
            let code = ReasonCode::SystemLockedOut {
                system: SystemId::new("boiler-1"),
                certificates: (1..=n)
                    .map(|i| CertificateId::new(format!("cert-{i}")))
                    .collect(),
            };
            assert_eq!(reason_code(&reason_code_short(&code)), Ok(code));
        }
    }

    #[test]
    fn atmosphere_unsafe_short_code_round_trips() {
        for n in 0..=2 {
            let code = ReasonCode::AtmosphereUnsafe {
                tag: HazardTag::new("toxic-atmosphere"),
                spaces: (1..=n).map(|i| SpaceId::new(format!("tank-{i}"))).collect(),
            };
            assert_eq!(reason_code(&reason_code_short(&code)), Ok(code));
        }
        assert_eq!(
            reason_code_short(&ReasonCode::AtmosphereUnsafe {
                tag: HazardTag::new("oxygen-deficiency"),
                spaces: vec![SpaceId::new("a"), SpaceId::new("b")],
            }),
            "atmosphere-unsafe:oxygen-deficiency:a,b"
        );
    }
}
