//! Request bodies of the command endpoints and the recorded-command
//! response.
//!
//! Every body is `deny_unknown_fields`: a client can name neither the actor
//! (taken from its token), nor roles, nor the time (the site actor's
//! clock). Such a field is an unknown field → `422 invalid_input`.

use chrono::NaiveDate;
use permo_core::WorkTypeId;
use permo_core::{
    ActivityId, ActorId, CertificateId, ControlKindId, CourseId, GasId, Need, OUTSIDE_ROOMS,
    PackRef, PermitId, PointId, Reading, ReasonCode, RoleId, SiteId, SpaceId, SystemId, SystemNeed,
    TimeWindow, Timestamp, TrainingRecordId,
};
use permo_events::SITE_ADMIN;
use permo_events::dto::state_name;
use permo_events::{
    Command, DecisionDto, EventBody, PackPin, ReplayError, ReplayPlan, SegmentMode, SiteState,
    SystemDto, TrainingRefusal, TransitionDto, WindowDto,
};
use permo_mod_competency::TrainingRecord;
use permo_mod_gas_tests::{Atmosphere, Evidence, GasBook, GasReport, GasTest, Outcome};
use permo_mod_isolations::{
    Certificate, CertificateState, IsolationBook, System, locked_out_message,
};
use permo_mod_permits::{
    Override, OverrideOrigin, PendingHandover, Permit, PermitState, Transition,
};
use permo_mod_zones::SiteModel;
use permo_pack::{
    COMPETENCY_ASSESSOR, ControlDef, GasDef, GasTestRule, IsolationRule, Limit, OverrideRules,
    PackSet, PermitTypeDef, StatementDef, TransitionName, WorkTypeDef, statement_hash,
};
use permo_spatial::Shape;
use permo_store::{SaltedText, TrainingText, TrainingTexts, VerifyReport};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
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
    /// The systems the work needs isolated or live (defined, not retired,
    /// each named once); absent or empty for none. A permit type the packs
    /// mark `isolation = "required"` cannot be requested without at least
    /// one system needed isolated.
    #[serde(default)]
    #[schema(value_type = Option<Vec<crate::openapi::SystemNeed>>)]
    pub systems: Option<Vec<SystemNeed>>,
}

impl CreatePermitRequest {
    pub fn into_command(self) -> Result<Command, ApiError> {
        Ok(Command::CreatePermit {
            permit: self.permit,
            permit_type: self.permit_type,
            holder: self.holder,
            volume: self.volume,
            window: window(self.window)?,
            systems: self.systems.unwrap_or_default(),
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

/// The signing fields of a request: the ticket and statement hash.
fn signing(signing_ticket: String, statement_hash: String) -> Signing {
    Signing {
        ticket: signing_ticket,
        statement_hash,
    }
}

/// `POST /api/sites/{site}/systems`: defines a system, or replaces one no
/// certificate (other than a Removed one) covers. Isolation authority or
/// site admin.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DefineSystemRequest {
    #[schema(value_type = crate::openapi::SystemDefinition)]
    pub system: SystemDto,
    /// From `POST /api/auth/signing-ticket`; consumed by this request.
    pub signing_ticket: String,
    /// The `hash` (from `GET /statements`) of the statement the signer was
    /// shown for this action: 64 lowercase hex characters.
    pub statement_hash: String,
}

impl DefineSystemRequest {
    pub fn into_command(self) -> (Command, Signing) {
        let command = Command::DefineSystem {
            system: self.system,
            signature: None,
        };
        (command, signing(self.signing_ticket, self.statement_hash))
    }
}

/// The body of a signed isolation request that needs nothing else: retire
/// a system, verify or remove a certificate, leave a certificate (`DELETE`).
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SignedRequest {
    /// From `POST /api/auth/signing-ticket`; consumed by this request.
    pub signing_ticket: String,
    /// The `hash` (from `GET /statements`) of the statement the signer was
    /// shown for this action: 64 lowercase hex characters.
    pub statement_hash: String,
}

impl SignedRequest {
    /// `command` (unsigned) with this request's signing fields.
    pub fn with(self, command: Command) -> (Command, Signing) {
        (command, signing(self.signing_ticket, self.statement_hash))
    }
}

/// `POST /api/sites/{site}/certificates`: plans a Draft isolation
/// certificate over `systems` (their points are snapshotted). Isolation
/// authority or site admin.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanIsolationRequest {
    #[schema(value_type = String)]
    pub certificate: CertificateId,
    #[schema(value_type = Vec<String>)]
    pub systems: Vec<SystemId>,
    /// From `POST /api/auth/signing-ticket`; consumed by this request.
    pub signing_ticket: String,
    /// The `hash` (from `GET /statements`) of the statement the signer was
    /// shown for this action: 64 lowercase hex characters.
    pub statement_hash: String,
}

impl PlanIsolationRequest {
    pub fn into_command(self) -> (Command, Signing) {
        let command = Command::PlanIsolation {
            certificate: self.certificate,
            systems: self.systems,
            signature: None,
        };
        (command, signing(self.signing_ticket, self.statement_hash))
    }
}

/// `POST /api/sites/{site}/certificates/{certificate}/locks`: records one
/// signed lock; locking the last point makes the certificate Applied.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LockPointRequest {
    #[schema(value_type = String)]
    pub system: SystemId,
    #[schema(value_type = String)]
    pub point: PointId,
    /// From `POST /api/auth/signing-ticket`; consumed by this request.
    pub signing_ticket: String,
    /// The `hash` (from `GET /statements`) of the statement the signer was
    /// shown for this action: 64 lowercase hex characters.
    pub statement_hash: String,
}

impl LockPointRequest {
    pub fn into_command(self, certificate: CertificateId) -> (Command, Signing) {
        let command = Command::LockPoint {
            certificate,
            system: self.system,
            point: self.point,
            signature: None,
        };
        (command, signing(self.signing_ticket, self.statement_hash))
    }
}

/// `POST /api/sites/{site}/certificates/{certificate}/lost`: reports the
/// isolation lost. Any actor holding a role at the site; never refused for
/// a known certificate.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportLostRequest {
    /// What was found; free text kept in the log: no personal data.
    pub reason: String,
    /// From `POST /api/auth/signing-ticket`; consumed by this request.
    pub signing_ticket: String,
    /// The `hash` (from `GET /statements`) of the statement the signer was
    /// shown for this action: 64 lowercase hex characters.
    pub statement_hash: String,
}

impl ReportLostRequest {
    pub fn into_command(self, certificate: CertificateId) -> (Command, Signing) {
        let command = Command::ReportIsolationLost {
            certificate,
            reason: self.reason,
            signature: None,
        };
        (command, signing(self.signing_ticket, self.statement_hash))
    }
}

/// `POST /api/sites/{site}/permits/{permit}/isolations`: the permit holder
/// joins the permit to a Verified certificate covering a system it needs
/// isolated (group lockout).
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct JoinIsolationRequest {
    #[schema(value_type = String)]
    pub certificate: CertificateId,
    /// From `POST /api/auth/signing-ticket`; consumed by this request.
    pub signing_ticket: String,
    /// The `hash` (from `GET /statements`) of the statement the signer was
    /// shown for this action: 64 lowercase hex characters.
    pub statement_hash: String,
}

impl JoinIsolationRequest {
    pub fn into_command(self, permit: PermitId) -> (Command, Signing) {
        let command = Command::JoinIsolation {
            certificate: self.certificate,
            permit,
            signature: None,
        };
        (command, signing(self.signing_ticket, self.statement_hash))
    }
}

/// `POST /api/sites/{site}/gas-tests`: records a test of a leaf space's
/// air. Gas tester or site admin. The runtime assigns the id `GT-<n>` and
/// judges the readings against the gas pack's limits.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordGasTestRequest {
    /// A leaf space of the site model.
    #[schema(value_type = String)]
    pub space: SpaceId,
    /// What the instrument read, by gas id: decimal strings with at most
    /// three decimals ("19.5", "0", "14.25"). A gas not read is left out
    /// (the test is then incomplete). A malformed reading is `400`.
    pub readings: BTreeMap<String, String>,
    /// The instrument used; free text.
    pub instrument: String,
    /// From `POST /api/auth/signing-ticket`; consumed by this request.
    pub signing_ticket: String,
    /// The `hash` (from `GET /statements`) of the statement the signer was
    /// shown for this action: 64 lowercase hex characters.
    pub statement_hash: String,
}

impl RecordGasTestRequest {
    /// A reading that is not a non-negative decimal with at most three
    /// decimals is `400 bad_request` and nothing is consumed or recorded.
    pub fn into_command(self) -> Result<(Command, Signing), ApiError> {
        let mut readings = BTreeMap::new();
        for (gas, text) in self.readings {
            let reading: Reading = text.parse().map_err(|_| {
                ApiError::BadRequest(format!(
                    "reading of {gas}: {text:?} is not a decimal number of 0 or more with at most three decimals"
                ))
            })?;
            readings.insert(GasId::new(gas), reading);
        }
        let command = Command::RecordGasTest {
            space: self.space,
            readings,
            instrument: self.instrument,
            signature: None,
        };
        Ok((command, signing(self.signing_ticket, self.statement_hash)))
    }
}

/// `POST /api/sites/{site}/gas-reports`: reports gas in any space (a
/// level or the site marks every leaf beneath it). Any actor holding a
/// role at the site.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportGasRequest {
    #[schema(value_type = String)]
    pub space: SpaceId,
    /// The gases smelled, seen or measured (at least one, each defined by
    /// the gas pack).
    #[schema(value_type = Vec<String>)]
    pub gases: Vec<GasId>,
    /// Free text kept in the log: no personal data.
    pub note: String,
    /// From `POST /api/auth/signing-ticket`; consumed by this request.
    pub signing_ticket: String,
    /// The `hash` (from `GET /statements`) of the statement the signer was
    /// shown for this action: 64 lowercase hex characters.
    pub statement_hash: String,
}

impl ReportGasRequest {
    pub fn into_command(self) -> (Command, Signing) {
        let command = Command::ReportGas {
            space: self.space,
            gases: self.gases,
            note: self.note,
            signature: None,
        };
        (command, signing(self.signing_ticket, self.statement_hash))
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
    let mut view = serde_json::Map::new();
    view.insert("seq".into(), json!(recorded.seq));
    view.insert("event".into(), event);
    if let Some(refusal) = &recorded.refusal {
        let refusal = serde_json::to_value(RefusalView::from(refusal))
            .map_err(|e| ApiError::Internal(format!("refusal serialization: {e}")))?;
        view.insert("refusal".into(), refusal);
    }
    Ok(Value::Object(view))
}

/// One control of a permit with its confirmation evidence.
#[derive(Debug, Serialize, ToSchema)]
pub struct ControlView {
    pub kind: String,
    #[schema(value_type = Option<String>)]
    pub confirmed_by: Option<ActorId>,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub valid_until: Option<Timestamp>,
    /// For a control confirmed by gas-test evidence (nobody confirms it):
    /// which leaf spaces of the work volume have a passing test valid now
    /// and which do not; null for every other control.
    pub evidence: Option<ControlEvidenceView>,
}

/// The gas-test evidence of a permit's work volume now.
#[derive(Debug, Serialize, ToSchema)]
pub struct ControlEvidenceView {
    /// Leaf spaces of the volume with a passing test valid after now.
    pub covered: Vec<CoveredSpaceView>,
    /// Leaf spaces of the volume without one, in id order.
    #[schema(value_type = Vec<String>)]
    pub missing: Vec<SpaceId>,
    /// Part of the work volume is outside the mapped rooms (the leaf spaces
    /// it overlaps): no gas test can ever cover it.
    pub outside: bool,
}

/// A leaf space covered by a passing gas test.
#[derive(Debug, Serialize, ToSchema)]
pub struct CoveredSpaceView {
    #[schema(value_type = String)]
    pub space: SpaceId,
    /// The passing test, `GT-<n>`.
    pub test: String,
    /// The test's `valid_until`: it stops being evidence at this instant.
    #[schema(value_type = String, format = DateTime)]
    pub until: Timestamp,
}

impl From<&Evidence> for ControlEvidenceView {
    fn from(e: &Evidence) -> ControlEvidenceView {
        ControlEvidenceView {
            covered: e
                .covered
                .iter()
                .map(|(space, test, until)| CoveredSpaceView {
                    space: space.clone(),
                    test: test.to_string(),
                    until: *until,
                })
                .collect(),
            missing: e
                .missing
                .iter()
                .filter(|s| s.as_str() != OUTSIDE_ROOMS)
                .cloned()
                .collect(),
            outside: e.missing.iter().any(|s| s.as_str() == OUTSIDE_ROOMS),
        }
    }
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
    /// ended, the isolation gate passes and no system the work needs live
    /// is locked out. Reason, category, duration and the verdict are checked
    /// on execution.
    pub can_override: bool,
    /// The control kinds the last decision requires that the caller may
    /// confirm and that are not confirmed and valid now, in kind order.
    pub can_confirm: Vec<String>,
    /// The systems the work needs isolated or live, as created, with their
    /// isolation status.
    pub systems: Vec<PermitSystemView>,
    /// The certificates the caller may join the permit to now (it is the
    /// holder, the permit is not finished, the certificate is Verified and
    /// covers a system the permit needs isolated), not those already
    /// joined; in id order.
    #[schema(value_type = Vec<String>)]
    pub can_join: Vec<CertificateId>,
    /// The certificates the permit joined that the caller may leave now (the
    /// holder or an area authority; the permit Draft, Requested, Approved or
    /// AwaitingClose, or the certificate Lost); in id order.
    #[schema(value_type = Vec<String>)]
    pub can_leave: Vec<CertificateId>,
    /// Why the caller, who holds the override role, still cannot override
    /// the permit now: a plain-language reason from the holder's training
    /// or the isolation, gas or lockout rules ("The holder's training is
    /// not current: Hot work", "The isolation is not verified", "No passing
    /// gas test covers Level 2 office", "The air in Level 2 plant room is
    /// unsafe", "LV board 2 is locked out"); null when the caller can
    /// override, lacks the role or is refused for another reason.
    pub override_blocked: Option<String>,
    /// The steps that start or hand on work (`issue`, `resume`,
    /// `accept_handover`) the caller holds a role for but may not take now
    /// only because of training, its own role's courses or the holder's
    /// (the new holder's for `accept_handover`), each with a plain-language
    /// reason ("Your training for the Issuer role is not current: Permit
    /// issuer authorisation", "The holder's training is not current: Hot
    /// work"), in lifecycle order. Such a step is never in
    /// `allowed_transitions`.
    pub blocked: Vec<BlockedView>,
}

/// A step the caller may not take now, and why (see `PermitView.blocked`).
#[derive(Debug, Serialize, ToSchema)]
pub struct BlockedView {
    /// A transition name, as in a transition request's `name`.
    #[schema(value_type = String)]
    pub transition: TransitionName,
    pub reason: String,
}

/// One system a permit names, with its isolation status.
#[derive(Debug, Serialize, ToSchema)]
pub struct PermitSystemView {
    #[schema(value_type = String)]
    pub system: SystemId,
    #[schema(value_type = crate::openapi::NeedSchema)]
    pub need: Need,
    /// For a system needed isolated: a Verified certificate covering it,
    /// one the permit joined if any, else one it could join; null when
    /// none (always null for `live`). It may name a certificate the permit
    /// has not joined: read `satisfied` for the gate.
    #[schema(value_type = Option<String>)]
    pub covered_by: Option<CertificateId>,
    /// The certificates covering the system that the permit joined (any
    /// state), in id order.
    #[schema(value_type = Vec<String>)]
    pub joined: Vec<CertificateId>,
    /// Whether this system is in order for the work. `isolated`: the
    /// permit joined a Verified certificate covering it and no Lost one
    /// covering it (the `Issue`/`Resume` gate for this system; the gate
    /// also refuses while the permit is joined to any Lost certificate).
    /// `live`: no certificate holds the system (live work on a held
    /// system is Red).
    pub satisfied: bool,
}

impl PermitSystemView {
    fn new(permit: &PermitId, n: &SystemNeed, book: &IsolationBook) -> PermitSystemView {
        let covering: Vec<&Certificate> = book
            .certificates()
            .filter(|c| c.covers(&n.system))
            .collect();
        let joined: Vec<CertificateId> = covering
            .iter()
            .filter(|c| c.joined.contains(permit))
            .map(|c| c.id.clone())
            .collect();
        let verified = |c: &&&Certificate| c.state == CertificateState::Verified;
        let covered_by = match n.need {
            Need::Live => None,
            Need::Isolated => covering
                .iter()
                .filter(verified)
                .find(|c| c.joined.contains(permit))
                .or_else(|| covering.iter().find(verified))
                .map(|c| c.id.clone()),
        };
        let satisfied = match n.need {
            Need::Isolated => {
                let mine = || covering.iter().filter(|c| c.joined.contains(permit));
                mine().any(|c| c.state == CertificateState::Verified)
                    && !mine().any(|c| matches!(c.state, CertificateState::Lost { .. }))
            }
            Need::Live => !covering.iter().any(|c| c.holds()),
        };
        PermitSystemView {
            system: n.system.clone(),
            need: n.need,
            covered_by,
            joined,
            satisfied,
        }
    }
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

/// What the server says a caller may do with a permit now.
pub struct PermitAbilities {
    pub allowed_transitions: Vec<TransitionName>,
    pub can_override: bool,
    pub can_confirm: Vec<ControlKindId>,
    pub can_join: Vec<CertificateId>,
    pub can_leave: Vec<CertificateId>,
    pub override_blocked: Option<String>,
    /// The steps refused only for training, with their reasons.
    pub blocked: Vec<(TransitionName, String)>,
    /// The control kinds the packs confirm by gas-test evidence.
    pub evidence_kinds: BTreeSet<ControlKindId>,
    /// The gas-test evidence of the permit's volume now; `None` when the
    /// runtime cannot say (shown as no evidence, never as satisfied).
    pub evidence: Option<Evidence>,
}

/// `d` as a client reads it: a `SystemLockedOut` reason names the system
/// by its display name (when the system is known); the reason code keeps
/// the id. The recorded decision is unchanged.
pub fn decision_view(d: &permo_core::Decision, book: &IsolationBook) -> DecisionDto {
    let mut dto = DecisionDto::from(d);
    for (reason, out) in d.reasons.iter().zip(dto.reasons.iter_mut()) {
        if let ReasonCode::SystemLockedOut {
            system,
            certificates,
        } = &reason.code
            && let Some(known) = book.system(system)
        {
            out.message = locked_out_message(&known.name, certificates);
        }
    }
    dto
}

impl PermitView {
    /// The view of `p` for a caller, with what the server says that caller
    /// may do with it.
    pub fn new(p: &Permit, book: &IsolationBook, can: PermitAbilities) -> PermitView {
        let PermitAbilities {
            allowed_transitions,
            can_override,
            can_confirm,
            can_join,
            can_leave,
            override_blocked,
            blocked,
            evidence_kinds,
            evidence,
        } = can;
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
                    evidence: evidence
                        .as_ref()
                        .filter(|_| evidence_kinds.contains(&c.control.kind))
                        .map(ControlEvidenceView::from),
                })
                .collect(),
            last_decision: p.last_decision.as_ref().map(|d| decision_view(d, book)),
            override_: current_override(p).map(OverrideView::from),
            pending_handover: p.pending_handover.as_ref().map(PendingHandoverView::from),
            allowed_transitions,
            can_override,
            can_confirm: can_confirm.iter().map(|k| k.as_str().to_string()).collect(),
            systems: p
                .systems
                .iter()
                .map(|n| PermitSystemView::new(&p.id, n, book))
                .collect(),
            can_join,
            can_leave,
            override_blocked,
            blocked: blocked
                .into_iter()
                .map(|(transition, reason)| BlockedView { transition, reason })
                .collect(),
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
    /// `required`: a permit of this type cannot be requested without naming
    /// at least one system it needs isolated; `none`: no such rule.
    #[schema(value_type = crate::openapi::IsolationRuleSchema)]
    pub isolation: &'static str,
    /// `required`: work of this permit type needs a passing gas test of
    /// every leaf space it overlaps to be issued; `none`: no such rule.
    #[schema(value_type = crate::openapi::GasTestRuleSchema)]
    pub gas_test: &'static str,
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
            isolation: match pt.isolation {
                IsolationRule::Required => "required",
                IsolationRule::None => "none",
            },
            gas_test: match pt.gas_test {
                GasTestRule::Required => "required",
                GasTestRule::None => "none",
            },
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

/// `GET /api/sites/{site}/isolations`: every system (retired included) and
/// every isolation certificate (removed included), in id order.
#[derive(Debug, Serialize, ToSchema)]
pub struct IsolationsView {
    pub systems: Vec<SystemView>,
    pub certificates: Vec<CertificateView>,
}

/// A system that can be locked out.
#[derive(Debug, Serialize, ToSchema)]
pub struct SystemView {
    #[schema(value_type = String)]
    pub id: SystemId,
    pub name: String,
    /// Free text for display (electrical, mechanical, process).
    pub kind: String,
    /// The spaces it serves (display only: it does not block by space).
    #[schema(value_type = Vec<String>)]
    pub serves: Vec<SpaceId>,
    pub points: Vec<PointView>,
    /// Retired: hidden from new permits and certificates.
    pub retired: bool,
    /// The certificates holding the system now (a Draft with a locked
    /// point, Applied, Verified or Lost), in id order; empty when not
    /// held. Live work on a held system is Red.
    #[schema(value_type = Vec<String>)]
    pub held_by: Vec<CertificateId>,
}

/// One isolation point of a system.
#[derive(Debug, Serialize, ToSchema)]
pub struct PointView {
    #[schema(value_type = String)]
    pub id: PointId,
    pub name: String,
    #[schema(value_type = String)]
    pub space: SpaceId,
    /// Free text, e.g. "Open breaker 2.4, lock and tag".
    pub method: String,
}

/// An isolation certificate.
#[derive(Debug, Serialize, ToSchema)]
pub struct CertificateView {
    #[schema(value_type = String)]
    pub id: CertificateId,
    #[schema(value_type = Vec<String>)]
    pub systems: Vec<SystemId>,
    /// `draft`, `applied`, `verified`, `removed` or `lost`.
    #[schema(value_type = crate::openapi::CertificateStateSchema)]
    pub state: &'static str,
    /// Every point of its systems, snapshotted when planned.
    pub points: Vec<PointLockView>,
    /// The permits joined to it, in id order.
    #[schema(value_type = Vec<String>)]
    pub joined: Vec<PermitId>,
    #[schema(value_type = Option<String>)]
    pub verified_by: Option<ActorId>,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub verified_at: Option<Timestamp>,
    /// The loss report when the state is `lost`, else null.
    pub lost: Option<LostView>,
}

/// One point of a certificate and who locked it.
#[derive(Debug, Serialize, ToSchema)]
pub struct PointLockView {
    #[schema(value_type = String)]
    pub system: SystemId,
    #[schema(value_type = String)]
    pub point: PointId,
    #[schema(value_type = Option<String>)]
    pub locked_by: Option<ActorId>,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub locked_at: Option<Timestamp>,
}

/// The report that made a certificate Lost.
#[derive(Debug, Serialize, ToSchema)]
pub struct LostView {
    pub reason: String,
    #[schema(value_type = String)]
    pub by: ActorId,
    #[schema(value_type = String, format = DateTime)]
    pub at: Timestamp,
}

impl IsolationsView {
    pub fn new(book: &IsolationBook) -> IsolationsView {
        let held = book.held();
        IsolationsView {
            systems: book
                .systems()
                .map(|s| SystemView::new(s, held.get(&s.id).cloned().unwrap_or_default()))
                .collect(),
            certificates: book.certificates().map(CertificateView::from).collect(),
        }
    }
}

impl SystemView {
    fn new(s: &System, held_by: Vec<CertificateId>) -> SystemView {
        SystemView {
            id: s.id.clone(),
            name: s.name.clone(),
            kind: s.kind.clone(),
            serves: s.serves.clone(),
            points: s
                .points
                .iter()
                .map(|p| PointView {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    space: p.space.clone(),
                    method: p.method.clone(),
                })
                .collect(),
            retired: s.retired,
            held_by,
        }
    }
}

impl From<&Certificate> for CertificateView {
    fn from(c: &Certificate) -> CertificateView {
        CertificateView {
            id: c.id.clone(),
            systems: c.systems.clone(),
            state: c.state.name(),
            points: c
                .points
                .iter()
                .map(|p| PointLockView {
                    system: p.system.clone(),
                    point: p.point.clone(),
                    locked_by: p.locked_by.clone(),
                    locked_at: p.locked_at,
                })
                .collect(),
            joined: c.joined.iter().cloned().collect(),
            verified_by: c.verified_by.clone(),
            verified_at: c.verified_at,
            lost: match &c.state {
                CertificateState::Lost { reason, by, at } => Some(LostView {
                    reason: reason.clone(),
                    by: by.clone(),
                    at: *at,
                }),
                _ => None,
            },
        }
    }
}

/// `GET /api/sites/{site}/gas`: the gases the active pack defines, every
/// leaf space's atmosphere and each floor's (a level's or the site's own
/// marking), and every test and report in log order.
#[derive(Debug, Serialize, ToSchema)]
pub struct GasView {
    /// The gases of the active gas pack with their limits; empty when no
    /// active pack defines gases.
    pub gases: Vec<GasDefView>,
    /// Whether the active gas pack marks floors (`[gas_test] mark_floor`):
    /// a report on a level or the site marks that space's own shape, and
    /// levels and the site may be tested (competency design §5.4).
    pub mark_floor: bool,
    /// In id order: every leaf space of the site model (`floor` false),
    /// and every level or the site (`floor` true) that has an atmosphere
    /// state or, when `mark_floor`, may be tested. A floor's state is its
    /// own marking: a pass of it clears only that, and is never evidence.
    pub spaces: Vec<SpaceAtmosphereView>,
    pub tests: Vec<GasTestView>,
    pub reports: Vec<GasReportView>,
}

/// A gas and its limits.
#[derive(Debug, Serialize, ToSchema)]
pub struct GasDefView {
    #[schema(value_type = String)]
    pub id: GasId,
    pub name: String,
    pub unit: String,
    /// Readings below this fail (at it, only when not inclusive).
    pub low: Option<LimitView>,
    /// Readings above this fail (at it, only when not inclusive).
    pub high: Option<LimitView>,
}

/// One side of a gas's safe range.
#[derive(Debug, Serialize, ToSchema)]
pub struct LimitView {
    /// Decimal string.
    pub value: String,
    /// Whether the value itself passes.
    pub inclusive: bool,
}

/// The atmosphere state of a leaf space, or a floor's own marking.
#[derive(Debug, Serialize, ToSchema)]
pub struct SpaceAtmosphereView {
    #[schema(value_type = String)]
    pub space: SpaceId,
    /// A level or the site (a space with spaces beneath it), not a room.
    pub floor: bool,
    /// `never_tested`; `clear` (a passing test, still valid); `expired`
    /// (cleared by a passing test whose validity has ended: not evidence,
    /// but not unsafe); `unsafe` (a failed test or report, until a passing
    /// test).
    #[schema(value_type = crate::openapi::AtmosphereStateSchema)]
    pub state: &'static str,
    /// Clear or expired: when the passing test stops being evidence.
    #[schema(value_type = Option<String>, format = DateTime)]
    pub until: Option<Timestamp>,
    /// Unsafe: the hazard tags the space is unsafe for, in id order.
    #[schema(value_type = Vec<String>)]
    pub tags: Vec<String>,
    /// Unsafe: since when.
    #[schema(value_type = Option<String>, format = DateTime)]
    pub since: Option<Timestamp>,
    /// Unsafe: the tests and reports that made it so, oldest first.
    pub sources: Vec<String>,
    /// The newest test of this space (any outcome), `GT-<n>`.
    pub latest_test: Option<String>,
}

/// The result of a gas test.
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum GasOutcomeView {
    /// Every pack gas read, all within limits.
    Pass,
    /// Some reading was outside a limit.
    Fail {
        #[schema(value_type = Vec<String>)]
        failed: Vec<GasId>,
    },
    /// No reading failed but some gas was not read.
    Incomplete {
        #[schema(value_type = Vec<String>)]
        missing: Vec<GasId>,
    },
}

/// A rule pack and version.
#[derive(Debug, Serialize, ToSchema)]
pub struct PackRefView {
    pub id: String,
    pub version: String,
}

/// One recorded gas test.
#[derive(Debug, Serialize, ToSchema)]
pub struct GasTestView {
    /// `GT-<n>`.
    pub id: String,
    #[schema(value_type = String)]
    pub space: SpaceId,
    /// By gas id, decimal strings.
    pub readings: BTreeMap<String, String>,
    pub instrument: String,
    #[schema(value_type = String)]
    pub tested_by: ActorId,
    #[schema(value_type = String, format = DateTime)]
    pub tested_at: Timestamp,
    /// The pack whose limits judged the readings.
    pub pack: PackRefView,
    pub outcome: GasOutcomeView,
    /// Tags of the failed limits (fail only), in id order.
    #[schema(value_type = Vec<String>)]
    pub raised: Vec<String>,
    /// A pass only: when it stops being evidence.
    #[schema(value_type = Option<String>, format = DateTime)]
    pub valid_until: Option<Timestamp>,
}

/// One recorded report of gas.
#[derive(Debug, Serialize, ToSchema)]
pub struct GasReportView {
    /// `GR-<n>`.
    pub id: String,
    #[schema(value_type = String)]
    pub space: SpaceId,
    #[schema(value_type = Vec<String>)]
    pub gases: Vec<GasId>,
    pub note: String,
    #[schema(value_type = String)]
    pub reported_by: ActorId,
    #[schema(value_type = String, format = DateTime)]
    pub reported_at: Timestamp,
    /// The leaf spaces the report marked unsafe, in id order.
    #[schema(value_type = Vec<String>)]
    pub leaves: Vec<SpaceId>,
    /// Every tag either limit of a reported gas raises, in id order.
    #[schema(value_type = Vec<String>)]
    pub raised: Vec<String>,
}

impl GasView {
    pub fn new(book: &GasBook, model: &SiteModel, packs: &PackSet, now: Timestamp) -> GasView {
        let latest = |space: &SpaceId| {
            book.tests()
                .iter()
                .rev()
                .find(|t| &t.space == space)
                .map(|t| t.id.to_string())
        };
        let mark_floor = packs
            .gas_pack()
            .and_then(|(_, pack)| pack.gas_test.as_ref())
            .is_some_and(|settings| settings.mark_floor);
        let leaves = permo_mod_gas_tests::leaf_spaces(model);
        // Floors: a level or the site with a marking (also one made under an
        // earlier mark_floor pack, still testable: ruling C8), and every one
        // while the pack marks floors.
        let listed: BTreeSet<&SpaceId> = model
            .spaces
            .keys()
            .filter(|id| leaves.contains(*id) || mark_floor || book.atmospheres().contains_key(*id))
            .collect();
        GasView {
            gases: packs
                .gas_pack()
                .map(|(_, pack)| pack.gases.iter().map(GasDefView::from).collect())
                .unwrap_or_default(),
            mark_floor,
            spaces: listed
                .into_iter()
                .map(|space| {
                    SpaceAtmosphereView::new(
                        space,
                        !leaves.contains(space),
                        book.atmosphere(space),
                        latest(space),
                        now,
                    )
                })
                .collect(),
            tests: book.tests().iter().map(GasTestView::from).collect(),
            reports: book.reports().iter().map(GasReportView::from).collect(),
        }
    }
}

impl From<&GasDef> for GasDefView {
    fn from(g: &GasDef) -> GasDefView {
        let limit = |l: &Limit| LimitView {
            value: l.value.to_string(),
            inclusive: l.inclusive,
        };
        GasDefView {
            id: g.id.clone(),
            name: g.name.clone(),
            unit: g.unit.clone(),
            low: g.low.as_ref().map(limit),
            high: g.high.as_ref().map(limit),
        }
    }
}

impl SpaceAtmosphereView {
    fn new(
        space: &SpaceId,
        floor: bool,
        state: &Atmosphere,
        latest_test: Option<String>,
        now: Timestamp,
    ) -> SpaceAtmosphereView {
        let mut view = SpaceAtmosphereView {
            space: space.clone(),
            floor,
            state: "never_tested",
            until: None,
            tags: Vec::new(),
            since: None,
            sources: Vec::new(),
            latest_test,
        };
        match state {
            Atmosphere::NeverTested => {}
            Atmosphere::Clear { until, .. } => {
                view.state = if *until > now { "clear" } else { "expired" };
                view.until = Some(*until);
            }
            Atmosphere::Unsafe {
                tags,
                since,
                sources,
                ..
            } => {
                view.state = "unsafe";
                view.tags = tags.iter().map(|t| t.as_str().to_string()).collect();
                view.since = Some(*since);
                view.sources = sources.clone();
            }
        }
        view
    }
}

impl From<&GasTest> for GasTestView {
    fn from(t: &GasTest) -> GasTestView {
        GasTestView {
            id: t.id.to_string(),
            space: t.space.clone(),
            readings: t
                .readings
                .iter()
                .map(|(gas, reading)| (gas.as_str().to_string(), reading.to_string()))
                .collect(),
            instrument: t.instrument.clone(),
            tested_by: t.tested_by.clone(),
            tested_at: t.tested_at,
            pack: PackRefView {
                id: t.pack.id.clone(),
                version: t.pack.version.to_string(),
            },
            outcome: match &t.outcome {
                Outcome::Pass => GasOutcomeView::Pass,
                Outcome::Fail { failed } => GasOutcomeView::Fail {
                    failed: failed.clone(),
                },
                Outcome::Incomplete { missing } => GasOutcomeView::Incomplete {
                    missing: missing.clone(),
                },
            },
            raised: t.raised.iter().map(|g| g.as_str().to_string()).collect(),
            valid_until: t.valid_until,
        }
    }
}

impl From<&GasReport> for GasReportView {
    fn from(r: &GasReport) -> GasReportView {
        GasReportView {
            id: r.id.to_string(),
            space: r.space.clone(),
            gases: r.gases.clone(),
            note: r.note.clone(),
            reported_by: r.reported_by.clone(),
            reported_at: r.reported_at,
            leaves: r.leaves.clone(),
            raised: r.raised.iter().map(|g| g.as_str().to_string()).collect(),
        }
    }
}

// ---------------------------------------------------------------------------
// Competency: people, training records and pack activation previews
// ---------------------------------------------------------------------------

/// Longest certificate reference a request may carry, in characters.
pub const MAX_CERTIFICATE_CHARS: usize = 200;
/// Longest withdrawal reason a request may carry, in characters.
pub const MAX_REASON_CHARS: usize = 1000;

/// `text` trimmed, if it is not blank and at most `max` characters;
/// otherwise `422 invalid_input` naming `field`.
fn bounded_text(field: &str, text: &str, max: usize) -> Result<String, ApiError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(ApiError::InvalidInput(format!(
            "`{field}` must not be blank"
        )));
    }
    if text.chars().count() > max {
        return Err(ApiError::InvalidInput(format!(
            "`{field}` must be at most {max} characters"
        )));
    }
    Ok(text.to_string())
}

/// `POST /api/sites/{site}/training`: records `actor` passing `course`.
/// Competency assessor or site admin, never the trainee. The certificate
/// reference is personal data: it is kept in the erasable store and the
/// event carries only its salted hash. No `Debug`: it carries that text.
#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordTrainingRequest {
    #[schema(value_type = String)]
    pub actor: ActorId,
    #[schema(value_type = String)]
    pub course: CourseId,
    /// The day the course was passed (`YYYY-MM-DD`), not after today.
    #[schema(value_type = String, format = Date)]
    pub passed_on: NaiveDate,
    /// The last day the training counts (`YYYY-MM-DD`); omitted or null
    /// for the course's validity (the pass day plus its months, less a
    /// day). A later day than that is refused (`BadTrainingDates`).
    #[schema(value_type = Option<String>, format = Date)]
    pub expires_on: Option<NaiveDate>,
    /// The certificate reference (not blank, at most 200 characters).
    pub certificate: String,
    /// From `POST /api/auth/signing-ticket`; consumed by this request.
    pub signing_ticket: String,
    /// The `hash` (from `GET /statements`) of the statement the signer was
    /// shown for this action: 64 lowercase hex characters.
    pub statement_hash: String,
}

impl RecordTrainingRequest {
    /// The command (unsigned, carrying the certificate's salted hash), the
    /// signing fields and the certificate text to keep with the event. A
    /// blank or over-long certificate is `422 invalid_input`.
    pub fn into_command(self) -> Result<(Command, Signing, TrainingText), ApiError> {
        let certificate = bounded_text("certificate", &self.certificate, MAX_CERTIFICATE_CHARS)?;
        let salted = SaltedText::new(&certificate)?;
        let command = Command::RecordTraining {
            actor: self.actor,
            course: self.course,
            passed_on: self.passed_on,
            expires_on: self.expires_on,
            certificate_sha256: salted.sha256.clone(),
            signature: None,
        };
        Ok((
            command,
            signing(self.signing_ticket, self.statement_hash),
            TrainingText::Certificate(salted),
        ))
    }
}

/// `POST /api/sites/{site}/training/{record}/withdraw`: withdraws a
/// training record. A competency assessor or site admin holding the role
/// (training current or not), never its subject. The reason is personal
/// data, kept like a certificate. No `Debug`: it carries that text.
#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct WithdrawTrainingRequest {
    /// Why (not blank, at most 1000 characters).
    pub reason: String,
    /// From `POST /api/auth/signing-ticket`; consumed by this request.
    pub signing_ticket: String,
    /// The `hash` (from `GET /statements`) of the statement the signer was
    /// shown for this action: 64 lowercase hex characters.
    pub statement_hash: String,
}

impl WithdrawTrainingRequest {
    pub fn into_command(
        self,
        record: TrainingRecordId,
    ) -> Result<(Command, Signing, TrainingText), ApiError> {
        let reason = bounded_text("reason", &self.reason, MAX_REASON_CHARS)?;
        let salted = SaltedText::new(&reason)?;
        let command = Command::WithdrawTraining {
            record,
            reason_sha256: salted.sha256.clone(),
            signature: None,
        };
        Ok((
            command,
            signing(self.signing_ticket, self.statement_hash),
            TrainingText::WithdrawalReason(salted),
        ))
    }
}

/// `POST /api/sites/{site}/packs/activate/preview`: the body of an
/// activation. Only `packs` is read: the signing fields may be sent (the
/// same body as the activation) and are ignored, nothing is consumed.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ActivationPreviewRequest {
    #[schema(value_type = Vec<crate::openapi::PackPin>)]
    pub packs: Vec<PackPin>,
    /// Ignored (never consumed).
    #[serde(default)]
    pub signing_ticket: Option<String>,
    /// Ignored.
    #[serde(default)]
    pub statement_hash: Option<String>,
}

/// What activating packs would change for people.
#[derive(Debug, Serialize, ToSchema)]
pub struct ActivationPreviewView {
    /// Each role someone may use now and would no longer be able to use
    /// under the new packs, because they lack courses the new packs
    /// require of it; by actor, then role.
    pub lose_roles: Vec<LostRoleView>,
}

/// A role someone would lose the use of.
#[derive(Debug, Serialize, ToSchema)]
pub struct LostRoleView {
    #[schema(value_type = String)]
    pub actor: ActorId,
    #[schema(value_type = String)]
    pub role: RoleId,
    /// The courses the new packs require of the role that the actor has
    /// no current record of, in id order.
    #[schema(value_type = Vec<String>)]
    pub courses: BTreeSet<CourseId>,
}

/// The details of a refused command's training refusal, added to its
/// `201` body as `refusal` (the event's outcome names only the error).
#[derive(Debug, Serialize, ToSchema)]
pub struct RefusalView {
    /// `TrainingNotCurrent` (the signer's role) or
    /// `HolderTrainingNotCurrent` (the permit holder).
    pub error: String,
    /// For `TrainingNotCurrent`: the role whose courses are not current.
    pub role: Option<String>,
    /// The courses not current, in id order.
    pub courses: Vec<String>,
}

impl From<&TrainingRefusal> for RefusalView {
    fn from(r: &TrainingRefusal) -> RefusalView {
        let names = |c: &BTreeSet<CourseId>| c.iter().map(|c| c.as_str().to_string()).collect();
        match r {
            TrainingRefusal::TrainingNotCurrent { role, courses } => RefusalView {
                error: r.error().to_string(),
                role: Some(role.as_str().to_string()),
                courses: names(courses),
            },
            TrainingRefusal::HolderTrainingNotCurrent { courses } => RefusalView {
                error: r.error().to_string(),
                role: None,
                courses: names(courses),
            },
        }
    }
}

/// `GET /api/sites/{site}/people`: the courses of the active packs and
/// every person with a role at the site or a training record there.
#[derive(Debug, Serialize, ToSchema)]
pub struct PeopleView {
    pub courses: Vec<CourseView>,
    /// In actor-id order.
    pub people: Vec<PersonView>,
}

/// A course of the active packs.
#[derive(Debug, Serialize, ToSchema)]
pub struct CourseView {
    #[schema(value_type = String)]
    pub id: CourseId,
    pub name: String,
    /// How long a pass lasts; null when each record names its expiry.
    pub valid_for_months: Option<u32>,
}

/// One person: their roles (usable or not, and why not) and their
/// training records.
#[derive(Debug, Serialize, ToSchema)]
pub struct PersonView {
    #[schema(value_type = String)]
    pub actor: ActorId,
    /// The display name; null when it has none or was erased.
    pub name: Option<String>,
    /// Every role granted, in id order.
    pub roles: Vec<PersonRoleView>,
    /// Every training record of the person, in record order.
    pub training: Vec<TrainingView>,
}

/// A granted role and whether its training is current.
#[derive(Debug, Serialize, ToSchema)]
pub struct PersonRoleView {
    #[schema(value_type = String)]
    pub role: RoleId,
    /// Every course the role requires is current (always true for the
    /// site admin and a role with no requirements).
    pub usable: bool,
    /// The required courses that are not current, in id order.
    #[schema(value_type = Vec<String>)]
    pub missing: BTreeSet<CourseId>,
}

/// The state of a training record now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TrainingStateView {
    /// Current, expiring more than 30 days from today.
    Current,
    /// Current, its last day within 30 days.
    Expiring,
    /// Past its last day.
    Expired,
    /// Withdrawn.
    Withdrawn,
}

/// Days before its last day from which a current record is `expiring`.
pub const EXPIRING_WITHIN_DAYS: i64 = 30;

/// One training record.
#[derive(Debug, Serialize, ToSchema)]
pub struct TrainingView {
    /// `TR-<n>`.
    #[schema(value_type = String)]
    pub id: TrainingRecordId,
    #[schema(value_type = String)]
    pub course: CourseId,
    #[schema(value_type = String, format = Date)]
    pub passed_on: NaiveDate,
    /// The last day the training counts.
    #[schema(value_type = String, format = Date)]
    pub expires_on: NaiveDate,
    pub state: TrainingStateView,
    /// The certificate reference; null once the person was erased (the
    /// record and its hash stay), and null for a viewer who is not the
    /// record's subject, a competency assessor or a site admin.
    pub certificate: Option<String>,
    #[schema(value_type = String)]
    pub recorded_by: ActorId,
    #[schema(value_type = String, format = DateTime)]
    pub recorded_at: Timestamp,
    pub withdrawn: Option<WithdrawalView>,
}

/// A record's withdrawal.
#[derive(Debug, Serialize, ToSchema)]
pub struct WithdrawalView {
    #[schema(value_type = String)]
    pub by: ActorId,
    #[schema(value_type = String, format = DateTime)]
    pub at: Timestamp,
    /// Why; null once the person was erased, and null for a viewer who is
    /// not the record's subject, a competency assessor or a site admin.
    pub reason: Option<String>,
}

impl TrainingView {
    /// `r` at `now`, with its stored texts (if any).
    pub fn new(r: &TrainingRecord, texts: Option<&TrainingTexts>, now: Timestamp) -> TrainingView {
        let today = now.date_naive();
        let state = if r.withdrawn.is_some() {
            TrainingStateView::Withdrawn
        } else if !r.is_current(now) {
            TrainingStateView::Expired
        } else if (r.expires_on - today).num_days() <= EXPIRING_WITHIN_DAYS {
            TrainingStateView::Expiring
        } else {
            TrainingStateView::Current
        };
        TrainingView {
            id: r.id.clone(),
            course: r.course.clone(),
            passed_on: r.passed_on,
            expires_on: r.expires_on,
            state,
            certificate: texts.and_then(|t| t.certificate.clone()),
            recorded_by: r.recorded_by.clone(),
            recorded_at: r.recorded_at,
            withdrawn: r.withdrawn.as_ref().map(|w| WithdrawalView {
                by: w.by.clone(),
                at: w.at,
                reason: texts.and_then(|t| t.withdrawal_reason.clone()),
            }),
        }
    }
}

/// Who reads the people view, for the visibility of the training texts
/// (ruling C10).
#[derive(Debug, Clone)]
pub struct TextViewer {
    pub actor: ActorId,
    /// Holds (is granted) `competency-assessor` or the site admin role,
    /// training current or not (ruling C11).
    pub privileged: bool,
}

impl TextViewer {
    /// `actor` as `state` grants its roles.
    pub fn of(state: &SiteState, actor: &ActorId) -> TextViewer {
        TextViewer {
            actor: actor.clone(),
            privileged: state.roles.has(actor, COMPETENCY_ASSESSOR)
                || state.roles.has(actor, SITE_ADMIN),
        }
    }

    /// Whether the certificate and reason texts of a record of `subject`
    /// are shown: to the subject, competency assessors and site admins.
    pub fn sees_texts_of(&self, subject: &ActorId) -> bool {
        self.privileged || &self.actor == subject
    }
}

impl PeopleView {
    /// Everyone holding a role in `state` or with a training record there,
    /// at `now`, named by `names` and with the stored `texts`, as `viewer`
    /// may see them: the texts of a record are null unless the viewer is
    /// its subject, a competency assessor or a site admin (ruling C10).
    pub fn new(
        state: &SiteState,
        names: &BTreeMap<ActorId, Option<String>>,
        texts: &BTreeMap<String, TrainingTexts>,
        viewer: &TextViewer,
        now: Timestamp,
    ) -> PeopleView {
        let packs = state.runtime.site.packs();
        let records = state.runtime.competency.records();
        let people: BTreeSet<&ActorId> = state
            .roles
            .members()
            .map(|(actor, _)| actor)
            .chain(records.iter().map(|r| &r.actor))
            .collect();
        PeopleView {
            courses: packs
                .courses()
                .into_iter()
                .map(|c| CourseView {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    valid_for_months: c.valid_for_months,
                })
                .collect(),
            people: people
                .into_iter()
                .map(|actor| {
                    let ctx = state.ctx(actor, now);
                    PersonView {
                        actor: actor.clone(),
                        name: names.get(actor).cloned().flatten(),
                        roles: state
                            .roles
                            .roles_of(actor)
                            .into_iter()
                            .map(|role| PersonRoleView {
                                usable: ctx.roles.contains(&role),
                                missing: ctx.lapsed.get(&role).cloned().unwrap_or_default(),
                                role,
                            })
                            .collect(),
                        training: records
                            .iter()
                            .filter(|r| &r.actor == actor)
                            .map(|r| {
                                let shown = viewer
                                    .sees_texts_of(&r.actor)
                                    .then(|| texts.get(r.id.as_str()))
                                    .flatten();
                                TrainingView::new(r, shown, now)
                            })
                            .collect(),
                    }
                })
                .collect(),
        }
    }

    /// Every actor [`PeopleView::new`] lists, for looking up names.
    pub fn actors(state: &SiteState) -> Vec<ActorId> {
        let people: BTreeSet<&ActorId> = state
            .roles
            .members()
            .map(|(actor, _)| actor)
            .chain(state.runtime.competency.records().iter().map(|r| &r.actor))
            .collect();
        people.into_iter().cloned().collect()
    }
}
