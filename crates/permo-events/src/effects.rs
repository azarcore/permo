//! The `effects` record (engine 0.3.0 on): the state each event produced,
//! and the "recorded apply" path that rebuilds a site from it without
//! running any decision logic (spec §8.2).
//!
//! **Recorded:** every permit the event created or changed (its whole
//! mutable record: state, approval, holder, pending handover, controls,
//! signatures, overrides, last decision; and on creation its fixed origin),
//! every activity added or replaced (the activity and its reach bounds),
//! every activity removed, the role grants and revocations, the areas closed
//! and reopened, the active packs and the signer's resolved role.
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
//! is held by the acting actor before the event, and role, pack and area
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
//! or override's permit are among the recorded permits.

use std::collections::{BTreeMap, BTreeSet};

use permo_core::{
    ActivityId, ActorId, CertificateId, Control, ControlKindId, Decision, HazardTag, ModuleId,
    PackRef, PermitId, Reason, ReasonCode, RoleId, SystemId, TimeWindow, Timestamp, Verdict,
    WorkTypeId,
};
use permo_engine::{Activity, IndexedActivity};
use permo_mod_permits::{
    AttachedControl, Override, OverrideOrigin, PendingHandover, Permit, PermitState, Signature,
    Transition, transition_allowed,
};
use permo_pack::{Pack, TransitionName};
use permo_spatial::{Aabb, Shape};
use serde::{Deserialize, Serialize};

use crate::body::EventBody;
use crate::dto::{
    ControlDto, DecisionDto, OutcomeDto, PackPin, PinRef, RecheckDto, TransitionDto, WindowDto,
    state_name,
};
use crate::roles::RoleBook;
use crate::state::{ReplayError, SiteState, SourceResolver, load_pinned, pack_set};
use crate::{AREA_AUTHORITY, SITE_ADMIN};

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
        let (permit_type, work_type, volume, window, pack) = match (prior, &self.created) {
            (None, Some(o)) => (
                o.permit_type.clone(),
                WorkTypeId::new(o.work_type.clone()),
                o.volume.clone(),
                TimeWindow::try_from(o.window.clone())
                    .map_err(|e| format!("permit {}: {e}", self.id))?,
                pin_ref(&o.pack)?,
            ),
            (Some(p), None) => (
                p.permit_type.clone(),
                p.work_type.clone(),
                p.volume.clone(),
                p.window,
                p.pack.clone(),
            ),
            (None, None) => return Err(format!("permit {} does not exist", self.id)),
            (Some(_), Some(_)) => return Err(format!("permit {} already exists", self.id)),
        };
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
            // Persisted from engine 0.4.0 (isolations Task 4).
            systems: Vec::new(),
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
            live_systems: Vec::new(),
        })
    }
}

// ---- computing effects ----

/// The parts of a site's state an event can change, captured before it.
pub(crate) struct Before {
    permits: BTreeMap<PermitId, Permit>,
    activities: BTreeMap<ActivityId, IndexedActivity>,
    roles: RoleBook,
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
        }
    }
}

fn outcome_of(body: &EventBody) -> Option<&OutcomeDto> {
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
        | EventBody::Ticked { outcome, .. } => Some(outcome),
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
        | EventBody::EngineUpgraded { rechecks, .. } => rechecks,
        _ => &[],
    }
}

/// Events that re-check (and may so change permits other than their own).
fn rechecking(body: &EventBody) -> bool {
    matches!(
        body,
        EventBody::PacksActivated { .. }
            | EventBody::AreaClosed { .. }
            | EventBody::AreaReopened { .. }
            | EventBody::PermitTransitioned { .. }
            | EventBody::PermitOverridden { .. }
            | EventBody::Ticked { .. }
    )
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
        EventBody::AreaClosed { by, .. } | EventBody::AreaReopened { by, .. } => {
            if before.roles.has(&ActorId::new(by.clone()), SITE_ADMIN) {
                Some(SITE_ADMIN.to_string())
            } else {
                Some(AREA_AUTHORITY.to_string())
            }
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
    Effects {
        permits,
        activities_added,
        activities_removed,
        roles_granted: role_records(new.difference(&old).cloned()),
        roles_revoked: role_records(old.difference(&new).cloned()),
        areas_closed,
        areas_reopened,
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
    check_permit_activities(state)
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
    for pin in &cp.pack_history {
        signing.extend(signing_of(&load_pinned(pin, resolver, seq)?));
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
        || !roles_ordered
    {
        return Err("checkpoint lists an id twice or out of order".into());
    }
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

/// Checks a recorded permit change against the lifecycle.
fn check_permit(
    prior: Option<&Permit>,
    after: &Permit,
    body: &EventBody,
    signer: Option<&str>,
) -> Result<(), String> {
    let id = after.id.as_str();
    let Some(prior) = prior else {
        let EventBody::PermitCreated {
            permit,
            permit_type,
            holder,
            volume,
            window,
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
    if mid != to && !(rechecking(body) && system_change(mid, to, tick)) {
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
        if !state.roles.has(by, role) {
            return Err(fail(format!("actor {by} does not hold role {role}")));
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

    // Permits.
    for record in &effects.permits {
        let prior = state
            .runtime
            .permits
            .get(&PermitId::new(record.id.clone()))
            .cloned();
        let permit = record.to_permit(prior.as_ref()).map_err(fail)?;
        check_permit(prior.as_ref(), &permit, body, signer).map_err(fail)?;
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
}
