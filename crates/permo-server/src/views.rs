//! Request bodies of the command endpoints and the recorded-command
//! response.
//!
//! Every body is `deny_unknown_fields`: a client can name neither the actor
//! (taken from its token), nor roles, nor the time (the site actor's
//! clock). Such a field is an unknown field → `422 invalid_input`.

use permo_core::WorkTypeId;
use permo_core::{
    ActivityId, ActorId, ControlKindId, PackRef, PermitId, RoleId, SiteId, SpaceId, TimeWindow,
    Timestamp,
};
use permo_events::dto::state_name;
use permo_events::{
    Command, DecisionDto, EventBody, PackPin, ReplayError, ReplayPlan, SegmentMode, TransitionDto,
    WindowDto,
};
use permo_mod_permits::{
    Override, OverrideOrigin, PendingHandover, Permit, PermitState, Transition,
};
use permo_pack::{
    ControlDef, OverrideRules, PackSet, PermitTypeDef, StatementDef, TransitionName, WorkTypeDef,
    statement_hash,
};
use permo_spatial::Shape;
use permo_store::VerifyReport;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use utoipa::ToSchema;

use crate::actor::Recorded;
use crate::error::ApiError;

/// `POST /api/auth/signing-ticket`: the caller's own password again. Never
/// serialised (it carries a password).
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SigningTicketRequest {
    pub password: String,
}

/// `POST /api/sites`. The caller must be one of `admins`.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateSiteRequest {
    #[schema(value_type = String)]
    pub site: SiteId,
    pub site_model_toml: String,
    pub vocabulary_toml: String,
    #[schema(value_type = Vec<crate::openapi::PackPin>)]
    pub packs: Vec<PackPin>,
    #[schema(value_type = Vec<String>)]
    pub admins: Vec<ActorId>,
}

/// What a signed request carries besides its command: the signing ticket
/// it consumes and the hash of the statement the signer was shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signing {
    pub ticket: String,
    pub statement_hash: String,
}

/// `POST /api/sites/{site}/permits`.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreatePermitRequest {
    #[schema(value_type = String)]
    pub permit: PermitId,
    pub permit_type: String,
    #[schema(value_type = String)]
    pub holder: ActorId,
    /// A shape; JSON object discriminated by its `type` field.
    #[schema(value_type = Object)]
    pub volume: Shape,
    #[schema(value_type = crate::openapi::Window)]
    pub window: WindowDto,
}

impl CreatePermitRequest {
    pub fn into_command(self) -> Result<Command, ApiError> {
        Ok(Command::CreatePermit {
            permit: self.permit,
            permit_type: self.permit_type,
            holder: self.holder,
            volume: self.volume,
            window: window(self.window)?,
            // Naming systems over HTTP comes with the isolation routes.
            systems: Vec::new(),
        })
    }
}

/// `POST /api/sites/{site}/permits/{permit}/transitions`.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TransitionRequest {
    /// A permit transition; JSON object discriminated by its `name` field.
    #[schema(value_type = Object)]
    pub transition: TransitionDto,
    /// From `POST /api/auth/signing-ticket`; consumed by this request.
    pub signing_ticket: String,
    /// The `hash` (from `GET /statements`) of the statement the signer was
    /// shown for this action: 64 lowercase hex characters. If it is not the
    /// hash of the site's current statement, the request is recorded as
    /// `StatementMismatch` (the ticket is consumed).
    pub statement_hash: String,
}

impl TransitionRequest {
    /// The command (unsigned) and the request's signing ticket and statement
    /// hash.
    pub fn into_command(self, permit: PermitId) -> (Command, Signing) {
        let command = Command::Transition {
            permit,
            transition: Transition::from(&self.transition),
            signature: None,
        };
        let signing = Signing {
            ticket: self.signing_ticket,
            statement_hash: self.statement_hash,
        };
        (command, signing)
    }
}

/// `POST /api/sites/{site}/permits/{permit}/controls`.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfirmControlRequest {
    #[schema(value_type = String)]
    pub control: ControlKindId,
    /// From `POST /api/auth/signing-ticket`; consumed by this request.
    pub signing_ticket: String,
    /// The `hash` (from `GET /statements`) of the statement the signer was
    /// shown for this action: 64 lowercase hex characters. If it is not the
    /// hash of the site's current statement, the request is recorded as
    /// `StatementMismatch` (the ticket is consumed).
    pub statement_hash: String,
}

impl ConfirmControlRequest {
    /// The command (unsigned) and the request's signing ticket and statement
    /// hash.
    pub fn into_command(self, permit: PermitId) -> (Command, Signing) {
        let command = Command::ConfirmControl {
            permit,
            control: self.control,
            signature: None,
        };
        let signing = Signing {
            ticket: self.signing_ticket,
            statement_hash: self.statement_hash,
        };
        (command, signing)
    }
}

/// `POST /api/sites/{site}/permits/{permit}/override`: an emergency
/// override of a Red verdict (spec §15.9). The rules (role
/// `override-authority`, a reason of 1–500 characters, a category from the
/// packs' list, at most the packs' `max_override_minutes`) are the site's;
/// a request outside them is recorded as an error.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct OverrideRequest {
    /// Free text; must not contain personal data.
    pub reason: String,
    /// One of the packs' override categories.
    pub category: String,
    pub duration_minutes: u32,
    /// From `POST /api/auth/signing-ticket`; consumed by this request.
    pub signing_ticket: String,
    /// The `hash` (from `GET /statements`) of the statement the signer was
    /// shown for this action: 64 lowercase hex characters. If it is not the
    /// hash of the site's current statement, the request is recorded as
    /// `StatementMismatch` (the ticket is consumed).
    pub statement_hash: String,
}

impl OverrideRequest {
    /// The command (unsigned) and the request's signing ticket and statement
    /// hash.
    pub fn into_command(self, permit: PermitId) -> (Command, Signing) {
        let command = Command::Override {
            permit,
            reason: self.reason,
            category: self.category,
            duration_minutes: self.duration_minutes,
            signature: None,
        };
        let signing = Signing {
            ticket: self.signing_ticket,
            statement_hash: self.statement_hash,
        };
        (command, signing)
    }
}

/// `POST /api/sites/{site}/areas`.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CloseAreaRequest {
    #[schema(value_type = String)]
    pub area: ActivityId,
    pub label: String,
    /// A shape; JSON object discriminated by its `type` field.
    #[schema(value_type = Object)]
    pub volume: Shape,
    #[schema(value_type = crate::openapi::Window)]
    pub window: WindowDto,
}

impl CloseAreaRequest {
    pub fn into_command(self) -> Result<Command, ApiError> {
        Ok(Command::CloseArea {
            area: self.area,
            label: self.label,
            volume: self.volume,
            window: window(self.window)?,
        })
    }
}

/// `POST /api/sites/{site}/roles`. `actor` is the grantee, never the caller.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GrantRoleRequest {
    #[schema(value_type = String)]
    pub actor: ActorId,
    #[schema(value_type = String)]
    pub role: RoleId,
}

impl GrantRoleRequest {
    pub fn into_command(self) -> Command {
        Command::GrantRole {
            actor: self.actor,
            role: self.role,
        }
    }
}

/// `POST /api/sites/{site}/packs/activate`.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ActivatePacksRequest {
    #[schema(value_type = Vec<crate::openapi::PackPin>)]
    pub packs: Vec<PackPin>,
    /// From `POST /api/auth/signing-ticket`; consumed by this request.
    pub signing_ticket: String,
    /// The `hash` (from `GET /statements`) of the statement the signer was
    /// shown for this action: 64 lowercase hex characters. If it is not the
    /// hash of the site's current statement, the request is recorded as
    /// `StatementMismatch` (the ticket is consumed).
    pub statement_hash: String,
}

impl ActivatePacksRequest {
    /// The command (unsigned) and the request's signing ticket and statement
    /// hash.
    pub fn into_command(self) -> (Command, Signing) {
        let command = Command::ActivatePacks {
            packs: self.packs,
            signature: None,
        };
        let signing = Signing {
            ticket: self.signing_ticket,
            statement_hash: self.statement_hash,
        };
        (command, signing)
    }
}

/// `POST /api/sites/{site}/checks`: an explicit, recorded check.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckRequest {
    #[schema(value_type = String)]
    pub work_type: WorkTypeId,
    /// A shape; JSON object discriminated by its `type` field.
    #[schema(value_type = Object)]
    pub volume: Shape,
    #[schema(value_type = crate::openapi::Window)]
    pub window: WindowDto,
}

impl CheckRequest {
    pub fn into_command(self) -> Result<Command, ApiError> {
        Ok(Command::Check {
            work_type: self.work_type,
            volume: self.volume,
            window: window(self.window)?,
        })
    }
}

/// An inverted (or otherwise invalid) window writes nothing: `422`.
fn window(w: WindowDto) -> Result<TimeWindow, ApiError> {
    TimeWindow::try_from(w).map_err(|e| ApiError::InvalidInput(format!("window: {e}")))
}

/// An event body as JSON for clients (events list, recorded commands, live
/// streams): the body's own serialisation, except that `engine_upgraded`
/// goes out as a summary — `from`, `to`, `now` and its `rechecks`, never the
/// raw `checkpoint` (a snapshot of the whole site state, kept in the log
/// only).
pub fn event_json(body: &EventBody) -> Result<Value, serde_json::Error> {
    let mut value = serde_json::to_value(body)?;
    if matches!(body, EventBody::EngineUpgraded { .. })
        && let Some(object) = value.as_object_mut()
    {
        object.remove("checkpoint");
    }
    Ok(value)
}

/// The `201` body of a recorded command: `{"seq": <i64>, "event": <EventBody>}`.
/// A recorded error outcome is still a recorded command; the client reads
/// `event.outcome`.
pub fn recorded_view(recorded: &Recorded) -> Result<Value, ApiError> {
    let event = event_json(&recorded.body)
        .map_err(|e| ApiError::Internal(format!("event serialization: {e}")))?;
    Ok(json!({"seq": recorded.seq, "event": event}))
}

/// One control of a permit with its confirmation evidence.
#[derive(Debug, Serialize, ToSchema)]
pub struct ControlView {
    pub kind: String,
    #[schema(value_type = Option<String>)]
    pub confirmed_by: Option<ActorId>,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub valid_until: Option<Timestamp>,
}

/// `GET /permits` and `GET /permits/{permit}`.
#[derive(Debug, Serialize, ToSchema)]
pub struct PermitView {
    #[schema(value_type = String)]
    pub id: PermitId,
    pub permit_type: String,
    #[schema(value_type = String)]
    pub work_type: WorkTypeId,
    #[schema(value_type = String)]
    pub holder: ActorId,
    /// `permo_events::state_name`.
    pub state: &'static str,
    /// Whether the permit went through `approve`. A permit overridden from
    /// `requested` and then suspended is not: it must be approved before it
    /// can be resumed.
    pub approved: bool,
    #[schema(value_type = crate::openapi::Window)]
    pub window: WindowDto,
    /// A shape; JSON object discriminated by its `type` field.
    #[schema(value_type = Object)]
    pub volume: Shape,
    pub controls: Vec<ControlView>,
    /// A decision; JSON object discriminated by its `kind` field.
    #[schema(value_type = Option<Object>)]
    pub last_decision: Option<DecisionDto>,
    /// The override in effect (state `active_overridden`), else null. The
    /// engine's verdict (`last_decision`) stays red meanwhile.
    #[serde(rename = "override")]
    pub override_: Option<OverrideView>,
    /// The holder's open handover offer, else null.
    pub pending_handover: Option<PendingHandoverView>,
    /// The transitions the caller may apply now (names as in a transition
    /// request's `name`), in lifecycle order: role, state, window and
    /// handover rules pass. The engine's verdict is decided on execution.
    #[schema(value_type = Vec<String>)]
    pub allowed_transitions: Vec<TransitionName>,
    /// Whether the caller may override the permit now: it holds
    /// `override-authority` and the permit is `requested`, `approved` (also
    /// blocked) or `suspended` (also by the system) with its window not
    /// ended. Reason, category, duration and the verdict are checked on
    /// execution.
    pub can_override: bool,
    /// The control kinds the last decision requires that the caller may
    /// confirm and that are not confirmed and valid now, in kind order.
    pub can_confirm: Vec<String>,
}

/// An emergency override of a permit.
#[derive(Debug, Serialize, ToSchema)]
pub struct OverrideView {
    #[schema(value_type = String)]
    pub by: ActorId,
    pub reason: String,
    pub category: String,
    #[schema(value_type = String, format = DateTime)]
    pub signed_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub expires_at: Timestamp,
    /// The gate the permit returns to when the override expires:
    /// `requested`, `approved` or `suspended`.
    pub from: &'static str,
}

impl From<&Override> for OverrideView {
    fn from(o: &Override) -> OverrideView {
        OverrideView {
            by: o.by.clone(),
            reason: o.reason.clone(),
            category: o.category.clone(),
            signed_at: o.signed_at,
            expires_at: o.expires_at,
            from: match o.from {
                OverrideOrigin::Requested => "requested",
                OverrideOrigin::Approved => "approved",
                OverrideOrigin::Suspended => "suspended",
            },
        }
    }
}

/// An offer to hand a permit to `to`, awaiting their acceptance.
#[derive(Debug, Serialize, ToSchema)]
pub struct PendingHandoverView {
    #[schema(value_type = String)]
    pub to: ActorId,
    #[schema(value_type = String)]
    pub offered_by: ActorId,
    #[schema(value_type = String, format = DateTime)]
    pub offered_at: Timestamp,
}

impl From<&PendingHandover> for PendingHandoverView {
    fn from(h: &PendingHandover) -> PendingHandoverView {
        PendingHandoverView {
            to: h.to.clone(),
            offered_by: h.offered_by.clone(),
            offered_at: h.offered_at,
        }
    }
}

/// The override currently in effect on `p`, if any.
fn current_override(p: &Permit) -> Option<&Override> {
    match &p.state {
        PermitState::ActiveOverridden { override_ } => Some(override_),
        _ => None,
    }
}

/// One row of `GET /overrides`: every override, current and past.
#[derive(Debug, Serialize, ToSchema)]
pub struct OverrideReportRow {
    #[schema(value_type = String)]
    pub permit: PermitId,
    #[schema(value_type = String)]
    pub by: ActorId,
    pub reason: String,
    pub category: String,
    #[schema(value_type = String, format = DateTime)]
    pub signed_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub expires_at: Timestamp,
    /// Whether this override is the one in effect on the permit now (its
    /// end is applied by the site's tick, so it may still be in effect for
    /// up to one tick interval after `expires_at`).
    pub active: bool,
}

/// The overrides report: every override of every permit, by permit id then
/// in order.
pub fn override_report<'a>(permits: impl Iterator<Item = &'a Permit>) -> Vec<OverrideReportRow> {
    permits
        .flat_map(|p| {
            let current = current_override(p);
            p.overrides.iter().map(move |o| OverrideReportRow {
                permit: p.id.clone(),
                by: o.by.clone(),
                reason: o.reason.clone(),
                category: o.category.clone(),
                signed_at: o.signed_at,
                expires_at: o.expires_at,
                active: current == Some(o),
            })
        })
        .collect()
}

/// One statement of `GET /statements`: the text a person signs for
/// `action`, and its hash as recorded in the signature.
#[derive(Debug, Serialize, ToSchema)]
pub struct StatementView {
    pub id: String,
    /// A transition name, `confirm_control`, `override` or `activate_packs`.
    #[schema(value_type = String)]
    pub action: permo_pack::SignableAction,
    pub version: u32,
    pub text: String,
    /// Lowercase hex SHA-256 of `text`.
    pub hash: String,
    /// The pack that defines it.
    pub pack: String,
}

impl StatementView {
    pub fn new(pack: &PackRef, s: &StatementDef) -> StatementView {
        StatementView {
            id: s.id.clone(),
            action: s.action,
            version: s.version,
            text: s.text.clone(),
            hash: statement_hash(&s.text),
            pack: pack.id.clone(),
        }
    }
}

impl PermitView {
    /// The view of `p` for a caller, with what the server says that caller
    /// may do with it.
    pub fn new(
        p: &Permit,
        allowed_transitions: Vec<TransitionName>,
        can_override: bool,
        can_confirm: Vec<ControlKindId>,
    ) -> PermitView {
        PermitView {
            id: p.id.clone(),
            permit_type: p.permit_type.clone(),
            work_type: p.work_type.clone(),
            holder: p.holder.clone(),
            state: state_name(&p.state),
            approved: p.approved,
            window: WindowDto::from(&p.window),
            volume: p.volume.clone(),
            controls: p
                .controls
                .iter()
                .map(|c| ControlView {
                    kind: c.control.kind.as_str().to_string(),
                    confirmed_by: c.confirmed_by.clone(),
                    valid_until: c.valid_until,
                })
                .collect(),
            last_decision: p.last_decision.as_ref().map(DecisionDto::from),
            override_: current_override(p).map(OverrideView::from),
            pending_handover: p.pending_handover.as_ref().map(PendingHandoverView::from),
            allowed_transitions,
            can_override,
            can_confirm: can_confirm.iter().map(|k| k.as_str().to_string()).collect(),
        }
    }
}

/// `GET /catalog`: what the site's active packs define, for building forms.
#[derive(Debug, Serialize, ToSchema)]
pub struct CatalogView {
    pub seq: i64,
    pub work_types: Vec<WorkTypeView>,
    pub permit_types: Vec<PermitTypeView>,
    pub controls: Vec<ControlDefView>,
    /// The strictest override rules across the packs; null when none
    /// defines any (no override is possible).
    #[serde(rename = "override")]
    pub override_: Option<OverrideRulesView>,
}

/// A work type of the catalog.
#[derive(Debug, Serialize, ToSchema)]
pub struct WorkTypeView {
    /// Namespaced: `<pack-id>/<work-type-id>`.
    #[schema(value_type = String)]
    pub id: WorkTypeId,
    pub name: String,
}

/// A permit type of the catalog.
#[derive(Debug, Serialize, ToSchema)]
pub struct PermitTypeView {
    /// Namespaced: `<pack-id>/<permit-type-id>`, as a create request names it.
    pub id: String,
    #[schema(value_type = String)]
    pub work_type: WorkTypeId,
    pub max_duration_hours: u32,
    /// The roles that may apply each transition (by transition name); a
    /// transition not listed can be applied by nobody.
    #[schema(value_type = BTreeMap<String, Vec<String>>)]
    pub approvals: BTreeMap<TransitionName, Vec<String>>,
}

/// A control kind of the catalog.
#[derive(Debug, Serialize, ToSchema)]
pub struct ControlDefView {
    pub kind: String,
    /// The role that may confirm it.
    pub confirm_role: String,
    /// How long a confirmation stays valid; null: until the permit ends.
    pub valid_for_minutes: Option<u32>,
}

/// The override rules of the catalog.
#[derive(Debug, Serialize, ToSchema)]
pub struct OverrideRulesView {
    pub max_minutes: u32,
    pub categories: Vec<String>,
}

impl CatalogView {
    pub fn new(seq: i64, packs: &PackSet) -> CatalogView {
        CatalogView {
            seq,
            work_types: packs
                .work_types()
                .into_iter()
                .map(WorkTypeView::from)
                .collect(),
            permit_types: packs
                .permit_types()
                .into_iter()
                .map(|(pack, pt)| PermitTypeView::new(pack, pt))
                .collect(),
            controls: packs
                .controls()
                .into_iter()
                .map(ControlDefView::from)
                .collect(),
            override_: packs.override_rules().as_ref().map(OverrideRulesView::from),
        }
    }
}

impl From<&WorkTypeDef> for WorkTypeView {
    fn from(w: &WorkTypeDef) -> WorkTypeView {
        WorkTypeView {
            id: w.id.clone(),
            name: w.name.clone(),
        }
    }
}

impl PermitTypeView {
    fn new(pack: &PackRef, pt: &PermitTypeDef) -> PermitTypeView {
        PermitTypeView {
            id: format!("{}/{}", pack.id, pt.id),
            work_type: pt.work_type.clone(),
            max_duration_hours: pt.max_duration_hours,
            approvals: pt
                .approvals
                .iter()
                .map(|(t, roles)| (*t, roles.iter().map(|r| r.as_str().to_string()).collect()))
                .collect(),
        }
    }
}

impl From<&ControlDef> for ControlDefView {
    fn from(c: &ControlDef) -> ControlDefView {
        ControlDefView {
            kind: c.kind.as_str().to_string(),
            confirm_role: c.confirm_role.as_str().to_string(),
            valid_for_minutes: c.valid_for_minutes,
        }
    }
}

impl From<&OverrideRules> for OverrideRulesView {
    fn from(o: &OverrideRules) -> OverrideRulesView {
        OverrideRulesView {
            max_minutes: o.max_override_minutes,
            categories: o.categories.iter().cloned().collect(),
        }
    }
}

/// `GET /api/sites/{site}`.
#[derive(Debug, Serialize, ToSchema)]
pub struct SiteView {
    #[schema(value_type = String)]
    pub site: SiteId,
    pub seq: i64,
    #[schema(value_type = Vec<crate::openapi::PackPin>)]
    pub packs: Vec<PackPin>,
    pub roles_of_caller: Vec<String>,
}

/// One row of `GET /api/sites`.
#[derive(Debug, Serialize, ToSchema)]
pub struct SiteListItem {
    #[schema(value_type = String)]
    pub site: SiteId,
    pub roles_of_caller: Vec<String>,
}

/// One row of `GET /events`.
#[derive(Debug, Serialize, ToSchema)]
pub struct EventView {
    pub seq: i64,
    pub kind: String,
    #[schema(value_type = String, format = DateTime)]
    pub recorded_at: Timestamp,
    pub hash: String,
    /// An event body; JSON object discriminated by its `kind` field.
    #[schema(value_type = Object)]
    pub event: Value,
}

/// One space of `GET /verdict-map`.
#[derive(Debug, Serialize, ToSchema)]
pub struct SpaceVerdict {
    #[schema(value_type = String)]
    pub space: SpaceId,
    pub name: String,
    /// A decision; JSON object discriminated by its `kind` field.
    #[schema(value_type = Object)]
    pub decision: DecisionDto,
}

/// `GET /events` query: `seq >= from`, at most `limit` rows.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventsQuery {
    #[serde(default)]
    pub from: i64,
    #[serde(default = "default_limit")]
    pub limit: i64,
}

/// Largest accepted `limit` of `GET /events`.
pub const MAX_EVENTS_LIMIT: i64 = 500;

fn default_limit() -> i64 {
    100
}

impl EventsQuery {
    /// `(from, limit)` once validated: `from >= 0`, `1 <= limit <= 500`.
    pub fn validated(&self) -> Result<(i64, usize), ApiError> {
        if self.from < 0 {
            return Err(ApiError::InvalidInput("from must be >= 0".into()));
        }
        if !(1..=MAX_EVENTS_LIMIT).contains(&self.limit) {
            return Err(ApiError::InvalidInput(format!(
                "limit must be between 1 and {MAX_EVENTS_LIMIT}"
            )));
        }
        let limit = usize::try_from(self.limit)
            .map_err(|_| ApiError::InvalidInput("limit out of range".into()))?;
        Ok((self.from, limit))
    }
}

/// `GET /verdict-map` query. Timestamps are RFC 3339 with `Z` (a `+` offset
/// must be percent-encoded).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerdictMapQuery {
    pub work_type: WorkTypeId,
    pub start: Timestamp,
    pub end: Option<Timestamp>,
}

impl VerdictMapQuery {
    pub fn window(&self) -> Result<TimeWindow, ApiError> {
        window(WindowDto {
            start: self.start,
            end: self.end,
        })
    }
}

/// `GET /verify`: the chain result and how each engine segment of the log is
/// checked when the site is opened.
#[derive(Debug, Serialize, ToSchema)]
pub struct VerifyView {
    pub events: usize,
    pub head_seq: i64,
    pub head_hash: String,
    /// Empty when the segments could not be planned (see
    /// `segments_not_checked`); the chain verdict above stands regardless.
    pub segments: Vec<SegmentView>,
    /// Why the segments are not listed (a log this build cannot plan, such
    /// as one upgraded past this engine); absent when they are listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub segments_not_checked: Option<String>,
}

/// One engine segment of the log (from a `site_created` or `engine_upgraded`
/// event to the next).
#[derive(Debug, Serialize, ToSchema)]
pub struct SegmentView {
    /// The engine version that recorded the segment.
    pub engine: String,
    pub first_seq: i64,
    pub last_seq: i64,
    pub mode: SegmentModeView,
}

/// How a segment is checked on open: `re_executed` (run again and compared),
/// `applied_as_recorded` (a breaking older engine: rebuilt from each event's
/// recorded effects) or `chain_only` (before the starting checkpoint: the
/// hash chain alone).
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SegmentModeView {
    ReExecuted,
    AppliedAsRecorded,
    ChainOnly,
}

impl VerifyView {
    pub fn new(r: VerifyReport, plan: Result<ReplayPlan, ReplayError>) -> VerifyView {
        let (plan, segments_not_checked) = match plan {
            Ok(plan) => (Some(plan), None),
            Err(e) => (None, Some(e.to_string())),
        };
        VerifyView {
            events: r.events,
            head_seq: r.head_seq,
            head_hash: r.head_hash,
            segments_not_checked,
            segments: plan
                .into_iter()
                .flat_map(|p| p.segments)
                .map(|s| SegmentView {
                    engine: s.engine,
                    first_seq: s.first_seq,
                    last_seq: s.last_seq,
                    mode: match s.mode {
                        SegmentMode::Reexecuted => SegmentModeView::ReExecuted,
                        SegmentMode::Recorded => SegmentModeView::AppliedAsRecorded,
                        SegmentMode::ChainOnly => SegmentModeView::ChainOnly,
                    },
                })
                .collect(),
        }
    }
}

/// `GET /api/sites/{site}/model`: the site's building model.
#[derive(Debug, Serialize, ToSchema)]
pub struct SiteModelView {
    #[schema(value_type = String)]
    pub site: SiteId,
    pub name: String,
    pub seq: i64,
    /// Every space, in id order.
    pub spaces: Vec<SpaceView>,
}

/// One space of the site model.
#[derive(Debug, Serialize, ToSchema)]
pub struct SpaceView {
    #[schema(value_type = String)]
    pub id: SpaceId,
    pub name: String,
    #[schema(value_type = Option<String>)]
    pub parent: Option<SpaceId>,
    /// Whether the space is a level of the building.
    pub level: bool,
    pub tags: Vec<String>,
    /// A shape; JSON object discriminated by its `type` field.
    #[schema(value_type = Object)]
    pub shape: Shape,
}

/// One row of `GET /api/sites/{site}/areas`: an area currently closed.
#[derive(Debug, Serialize, ToSchema)]
pub struct AreaView {
    #[schema(value_type = String)]
    pub area: ActivityId,
    pub label: String,
    /// A shape; JSON object discriminated by its `type` field.
    #[schema(value_type = Object)]
    pub volume: Shape,
    #[schema(value_type = crate::openapi::Window)]
    pub window: WindowDto,
}

/// One row of `GET /api/sites/{site}/members`: an actor holding at least
/// one role at the site.
#[derive(Debug, Serialize, ToSchema)]
pub struct MemberView {
    #[schema(value_type = String)]
    pub actor: ActorId,
    /// The actor's display name; null when it has none or was erased.
    pub name: Option<String>,
    pub roles: Vec<String>,
}
