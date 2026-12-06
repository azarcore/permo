//! The OpenAPI 3.1 document served at `GET /api/openapi.json`.
//!
//! Server DTOs derive `ToSchema`; domain types (event bodies, shapes,
//! decisions, transitions) are described as generic objects naming their
//! discriminator, so utoipa stays out of the domain crates. The path stubs
//! below only carry the `#[utoipa::path]` documentation; the
//! `openapi_lists_every_route` test proves the document covers exactly the
//! routes of [`crate::routes::ROUTES`].

use serde::Serialize;
use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi, ToSchema};

use crate::views::{
    ActivatePacksRequest, AreaView, CatalogView, CertificateView, CheckRequest, CloseAreaRequest,
    ConfirmControlRequest, ControlDefView, ControlEvidenceView, ControlView, CoveredSpaceView,
    CreatePermitRequest, CreateSiteRequest, DefineSystemRequest, EventView, GasDefView,
    GasOutcomeView, GasReportView, GasTestView, GasView, GrantRoleRequest, IsolationsView,
    JoinIsolationRequest, LimitView, LockPointRequest, LostView, MemberView, OverrideReportRow,
    OverrideRequest, OverrideRulesView, OverrideView, PackRefView, PendingHandoverView,
    PermitSystemView, PermitTypeView, PermitView, PlanIsolationRequest, PointLockView, PointView,
    RecordGasTestRequest, ReportGasRequest, ReportLostRequest, SegmentModeView, SegmentView,
    SignedRequest, SiteListItem, SiteModelView, SiteView, SpaceAtmosphereView, SpaceVerdict,
    SpaceView, StatementView, SystemView, TransitionRequest, VerifyView, WorkTypeView,
};
use crate::views::{
    ActivationPreviewRequest, ActivationPreviewView, BlockedView, CourseView, LostRoleView,
    PeopleView, PersonRoleView, PersonView, RecordTrainingRequest, RefusalView, TrainingStateView,
    TrainingView, WithdrawTrainingRequest, WithdrawalView,
};

/// A rule pack pin (`permo_events::PackPin`).
#[derive(Serialize, ToSchema)]
#[schema(as = PackPin)]
pub struct PackPinSchema {
    pub id: String,
    pub version: String,
    pub content_hash: String,
}

/// A time window (`permo_events::WindowDto`); `end` null means open-ended.
#[derive(Serialize, ToSchema)]
#[schema(as = Window)]
pub struct WindowSchema {
    #[schema(value_type = String, format = DateTime)]
    pub start: String,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub end: Option<String>,
}

/// What a permit needs of one system (`permo_core::SystemNeed`).
#[derive(Serialize, ToSchema)]
#[schema(as = SystemNeed)]
pub struct SystemNeedSchema {
    pub system: String,
    pub need: NeedSchema,
}

/// Whether work needs a system isolated (locked out) or live (running).
#[derive(Serialize, ToSchema)]
#[schema(as = Need)]
#[serde(rename_all = "snake_case")]
pub enum NeedSchema {
    Isolated,
    Live,
}

/// A system as a define request gives it (`permo_events::SystemDto`): at
/// least one point and one served space, every space id in the site model.
#[derive(Serialize, ToSchema)]
#[schema(as = SystemDefinition)]
pub struct SystemDefinitionSchema {
    pub id: String,
    pub name: String,
    /// Free text for display (electrical, mechanical, process).
    pub kind: String,
    /// Space ids.
    pub serves: Vec<String>,
    pub points: Vec<PointDefinitionSchema>,
}

/// One isolation point of a system definition (`permo_events::PointDto`).
#[derive(Serialize, ToSchema)]
#[schema(as = PointDefinition)]
pub struct PointDefinitionSchema {
    pub id: String,
    pub name: String,
    /// A space id.
    pub space: String,
    /// Free text, e.g. "Open breaker 2.4, lock and tag".
    pub method: String,
}

/// A permit type's isolation rule.
#[derive(Serialize, ToSchema)]
#[schema(as = IsolationRule)]
#[serde(rename_all = "snake_case")]
pub enum IsolationRuleSchema {
    Required,
    None,
}

/// A permit type's gas-test rule.
#[derive(Serialize, ToSchema)]
#[schema(as = GasTestRule)]
#[serde(rename_all = "snake_case")]
pub enum GasTestRuleSchema {
    Required,
    None,
}

/// The atmosphere state of a leaf space.
#[derive(Serialize, ToSchema)]
#[schema(as = AtmosphereState)]
#[serde(rename_all = "snake_case")]
pub enum AtmosphereStateSchema {
    NeverTested,
    Clear,
    Expired,
    Unsafe,
}

/// The state of an isolation certificate.
#[derive(Serialize, ToSchema)]
#[schema(as = CertificateState)]
#[serde(rename_all = "snake_case")]
pub enum CertificateStateSchema {
    Draft,
    Applied,
    Verified,
    Removed,
    Lost,
}

pub use PackPinSchema as PackPin;
pub use SystemDefinitionSchema as SystemDefinition;
pub use SystemNeedSchema as SystemNeed;
pub use WindowSchema as Window;

/// `GET /api/health`.
#[derive(Serialize, ToSchema)]
pub struct HealthResponse {
    pub status: String,
}

/// `GET /api/ready`: `{"ready": true}`, or `{"ready": false, "reason":
/// "draining"}` with `503`.
#[derive(Serialize, ToSchema)]
pub struct ReadyResponse {
    pub ready: bool,
    /// Why the instance is not ready: `draining` once any site is upgraded
    /// past this instance's engine.
    pub reason: Option<String>,
}

/// `POST /api/auth/token`: the token is shown once.
#[derive(Serialize, ToSchema)]
pub struct TokenResponse {
    pub token_id: String,
    pub token: String,
}

/// `POST /api/auth/signing-ticket`: the ticket is shown once.
#[derive(Serialize, ToSchema)]
pub struct SigningTicketResponse {
    pub ticket: String,
    #[schema(value_type = String, format = DateTime)]
    pub expires_at: String,
}

/// `GET /api/whoami`.
#[derive(Serialize, ToSchema)]
pub struct WhoamiResponse {
    pub actor: String,
    pub account: String,
}

/// `POST /api/sites`.
#[derive(Serialize, ToSchema)]
pub struct SeqResponse {
    pub seq: i64,
}

/// The `201` body of every recorded command.
#[derive(Serialize, ToSchema)]
pub struct RecordedResponse {
    pub seq: i64,
    /// An event body: a JSON object discriminated by its `kind` field. A
    /// rejected or failed command is still recorded; read `outcome`.
    #[schema(value_type = Object)]
    pub event: serde_json::Value,
    /// Present only when the outcome is `TrainingNotCurrent` or
    /// `HolderTrainingNotCurrent`: the role (for the former) and the
    /// courses that are not current.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refusal: Option<RefusalView>,
}

/// The JSON error body of every error response.
#[derive(Serialize, ToSchema)]
pub struct ErrorBody {
    /// Machine-readable code, e.g. `unauthorized`, `forbidden`, `not_found`,
    /// `invalid_input`, `conflict`, `busy`, `timeout`, `outcome_unknown`.
    pub error: String,
    pub message: String,
}

/// The `chain_broken` error body of `/verify`.
#[derive(Serialize, ToSchema)]
pub struct ChainBrokenBody {
    pub error: String,
    pub message: String,
    /// The offending event, when it has one.
    pub seq: Option<i64>,
}

/// Errors of the read endpoints.
#[derive(utoipa::IntoResponses)]
#[allow(dead_code)]
pub enum ReadErrors {
    #[response(
        status = 400,
        description = "bad_request (a request the server cannot parse, e.g. a malformed Permo-Min-Seq header)"
    )]
    BadRequest(ErrorBody),
    #[response(status = 405, description = "method_not_allowed")]
    MethodNotAllowed(ErrorBody),
    #[response(
        status = 415,
        description = "invalid_input (unsupported media type: JSON bodies need `Content-Type: application/json`)"
    )]
    UnsupportedMediaType(ErrorBody),
    #[response(status = 401, description = "unauthorized")]
    Unauthorized(ErrorBody),
    #[response(
        status = 404,
        description = "not_found (also for a site the caller is not a member of)"
    )]
    NotFound(ErrorBody),
    #[response(
        status = 422,
        description = "invalid_input; beyond_head for a Permo-Min-Seq (or stream from) beyond the site's last recorded event (a client drops its stale seq and reads again)"
    )]
    Invalid(ErrorBody),
    #[response(status = 500, description = "internal")]
    Internal(ErrorBody),
    #[response(
        status = 503,
        description = "busy, site_stopped, timeout, quarantined, upgraded (the site was upgraded past this server instance's engine: use a newer instance; see /api/ready) or shutting_down"
    )]
    Unavailable(ErrorBody),
}

/// Errors of the restricted read endpoints (`/verify`: site admins;
/// `/overrides`: site admins and area authorities).
#[derive(utoipa::IntoResponses)]
#[allow(dead_code)]
pub enum AdminReadErrors {
    #[response(
        status = 400,
        description = "bad_request (a request the server cannot parse, e.g. a malformed Permo-Min-Seq header)"
    )]
    BadRequest(ErrorBody),
    #[response(status = 405, description = "method_not_allowed")]
    MethodNotAllowed(ErrorBody),
    #[response(
        status = 415,
        description = "invalid_input (unsupported media type: JSON bodies need `Content-Type: application/json`)"
    )]
    UnsupportedMediaType(ErrorBody),
    #[response(status = 401, description = "unauthorized")]
    Unauthorized(ErrorBody),
    #[response(
        status = 403,
        description = "forbidden (a member of the site without the required role: site-admin for /verify and /release; site-admin or area-authority for /overrides)"
    )]
    Forbidden(ErrorBody),
    #[response(
        status = 404,
        description = "not_found (also for a site the caller is not a member of)"
    )]
    NotFound(ErrorBody),
    #[response(status = 500, description = "internal")]
    Internal(ErrorBody),
    #[response(
        status = 503,
        description = "busy, site_stopped, timeout, quarantined, upgraded (the site was upgraded past this server instance's engine: use a newer instance; see /api/ready) or shutting_down"
    )]
    Unavailable(ErrorBody),
}

/// Errors of the command endpoints.
#[derive(utoipa::IntoResponses)]
#[allow(dead_code)]
pub enum CommandErrors {
    #[response(
        status = 400,
        description = "bad_request (a request the server cannot parse)"
    )]
    BadRequest(ErrorBody),
    #[response(status = 405, description = "method_not_allowed")]
    MethodNotAllowed(ErrorBody),
    #[response(
        status = 415,
        description = "invalid_input (unsupported media type: JSON bodies need `Content-Type: application/json`)"
    )]
    UnsupportedMediaType(ErrorBody),
    #[response(
        status = 401,
        description = "unauthorized, or reauthentication_required (signed requests — transitions, controls, override, packs/activate — whose signing_ticket is unknown, expired, already used or another actor's; nothing is executed or recorded)"
    )]
    Unauthorized(ErrorBody),
    #[response(
        status = 404,
        description = "not_found (also for a site the caller is not a member of)"
    )]
    NotFound(ErrorBody),
    #[response(status = 409, description = "last_live_admin or conflict")]
    Conflict(ErrorBody),
    #[response(status = 413, description = "payload_too_large")]
    TooLarge(ErrorBody),
    #[response(
        status = 422,
        description = "invalid_input and the other rejected-command codes"
    )]
    Invalid(ErrorBody),
    #[response(status = 500, description = "internal")]
    Internal(ErrorBody),
    #[response(
        status = 503,
        description = "busy (the site's command queue is full, or another instance held the site's write lock past the 4 s lock timeout: nothing was recorded), site_stopped, timeout, outcome_unknown, quarantined, upgraded (the site was upgraded past this server instance's engine: use a newer instance; see /api/ready), shutting_down or fenced (this instance lost the database's instance lock to an old single-instance server and refuses writes: use another instance); for site_stopped, timeout and outcome_unknown the command may or may not have been recorded (read the site's events before retrying). A signed request's signing_ticket is consumed before the command runs: after any 503 it is burned even when no event was recorded, so get a new ticket before retrying"
    )]
    Unavailable(ErrorBody),
}

struct BearerAuth;

impl Modify for BearerAuth {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        // `security(())` renders `[{}]`; the unauthenticated operations say
        // `security: []` (no requirement) instead.
        for item in openapi.paths.paths.values_mut() {
            for op in [&mut item.get, &mut item.post, &mut item.delete]
                .into_iter()
                .flatten()
            {
                if op.security.as_ref().is_some_and(|reqs| {
                    reqs.iter()
                        .all(|r| serde_json::to_value(r).is_ok_and(|v| v == serde_json::json!({})))
                }) {
                    op.security = Some(Vec::new());
                }
            }
        }
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "bearer",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .description(Some("Token from POST /api/auth/token"))
                        .build(),
                ),
            );
        }
    }
}

/// The API description. `/api/health`, `/api/auth/token` and
/// `/api/openapi.json` are unauthenticated (`security: []`); every other
/// operation requires the `bearer` scheme.
#[derive(OpenApi)]
#[openapi(
    info(title = "Permo server", version = "0.1.0",
        description = "Permit-to-work safety interlock: real-time server core."),
    paths(health, ready, openapi_doc, auth_token, auth_signing_ticket, auth_sign_out, whoami, list_sites, create_site, site_info, list_permits, create_permit, permit_info, transition_permit, confirm_control, override_permit, events, stream, verify, verdict_map, statements, overrides, site_model, closed_areas, members, catalog, close_area, reopen_area, grant_role, revoke_role, activate_packs, check, release_site, isolations, define_system, retire_system, plan_isolation, lock_point, verify_isolation, remove_isolation, report_isolation_lost, join_isolation, leave_isolation, gas, record_gas_test, report_gas, people, record_training, withdraw_training, preview_activation),
    components(schemas(
        PackPinSchema, WindowSchema, HealthResponse, ReadyResponse, TokenResponse, SigningTicketResponse, WhoamiResponse,
        SeqResponse, RecordedResponse, ErrorBody, ChainBrokenBody, ControlView,
        crate::routes::TokenRequest, crate::views::SigningTicketRequest, CreateSiteRequest, CreatePermitRequest,
        TransitionRequest, ConfirmControlRequest, CloseAreaRequest, GrantRoleRequest,
        ActivatePacksRequest, CheckRequest, PermitView, SiteView, SiteListItem,
        EventView, SpaceVerdict, VerifyView, SegmentView, SegmentModeView, OverrideRequest, OverrideView, PendingHandoverView,
        OverrideReportRow, StatementView, SiteModelView, SpaceView, AreaView, MemberView,
        CatalogView, WorkTypeView, PermitTypeView, ControlDefView, OverrideRulesView,
        SystemNeedSchema, NeedSchema, IsolationRuleSchema, CertificateStateSchema, SystemDefinitionSchema, PointDefinitionSchema, PermitSystemView,
        IsolationsView, SystemView, PointView, CertificateView, PointLockView, LostView,
        DefineSystemRequest, SignedRequest, PlanIsolationRequest, LockPointRequest, ReportLostRequest,
        JoinIsolationRequest,
        GasTestRuleSchema, AtmosphereStateSchema, GasView, GasDefView, LimitView, SpaceAtmosphereView, GasOutcomeView,
        GasTestView, GasReportView, PackRefView, ControlEvidenceView, CoveredSpaceView,
        RecordGasTestRequest, ReportGasRequest,
        PeopleView, CourseView, PersonView, PersonRoleView, TrainingView, TrainingStateView, WithdrawalView,
        RecordTrainingRequest, WithdrawTrainingRequest, RefusalView, BlockedView,
        ActivationPreviewRequest, ActivationPreviewView, LostRoleView,
    )),
    modifiers(&BearerAuth),
)]
pub struct ApiDoc;

/// The OpenAPI document as pretty-printed JSON (what `GET /api/openapi.json`
/// serves); static, needs no database or running server.
pub fn document_json() -> Result<String, serde_json::Error> {
    <ApiDoc as OpenApi>::openapi().to_pretty_json()
}

#[utoipa::path(get, path = "/api/health", tag = "meta", summary = "Liveness probe",
    responses((status = 200, body = HealthResponse)),
    security(()))]
#[allow(dead_code)]
fn health() {}

#[utoipa::path(get, path = "/api/ready", tag = "meta", summary = "Readiness probe",
    description = "Whether this instance should receive traffic. `200 {\"ready\": true}`, or `503 {\"ready\": false, \"reason\": \"draining\"}` once any site is upgraded past this instance's engine (a newer instance recorded an `engine_upgraded` event this build cannot apply; this instance then answers `503 upgraded` for that site and ends its live streams). Load balancers should move traffic away; stop the instance once it has drained. `/api/health` (liveness) is unaffected.",
    responses((status = 200, description = "ready", body = ReadyResponse), (status = 503, description = "draining", body = ReadyResponse)),
    security(()))]
#[allow(dead_code)]
fn ready() {}

#[utoipa::path(get, path = "/api/openapi.json", tag = "meta", summary = "This document",
    responses((status = 200, description = "The OpenAPI 3.1 document", body = Object)),
    security(()))]
#[allow(dead_code)]
fn openapi_doc() {}

#[utoipa::path(post, path = "/api/auth/token", tag = "auth", summary = "Exchange username and password for a bearer token",
    request_body = crate::routes::TokenRequest,
    responses((status = 201, body = TokenResponse), (status = 400, description = "bad_request", body = ErrorBody), (status = 401, description = "Invalid credentials", body = ErrorBody), (status = 405, description = "method_not_allowed", body = ErrorBody), (status = 415, description = "invalid_input (unsupported media type)", body = ErrorBody), (status = 429, description = "too_many_attempts (5 failures within 15 minutes for the username or the client IP; Retry-After seconds)", body = ErrorBody), (status = 422, description = "invalid_input (also a label longer than 128 characters or with control characters)", body = ErrorBody), (status = 503, description = "timeout", body = ErrorBody)),
    security(()))]
#[allow(dead_code)]
fn auth_token() {}

#[utoipa::path(post, path = "/api/auth/signing-ticket", tag = "auth", summary = "Re-enter your password for a single-use signing ticket (valid 120 s)",
    request_body = crate::views::SigningTicketRequest,
    responses((status = 201, body = SigningTicketResponse), (status = 400, description = "bad_request", body = ErrorBody), (status = 401, description = "unauthorized (bad token) or invalid_credentials (wrong password)", body = ErrorBody), (status = 405, description = "method_not_allowed", body = ErrorBody), (status = 415, description = "invalid_input (unsupported media type)", body = ErrorBody), (status = 422, description = "invalid_input", body = ErrorBody), (status = 429, description = "too_many_attempts (as for login; counted by the token's username and the client IP)", body = ErrorBody), (status = 503, description = "timeout", body = ErrorBody)),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn auth_signing_ticket() {}

#[utoipa::path(post, path = "/api/auth/sign-out", tag = "auth", summary = "Sign out: revoke the presenting token",
    description = "Revokes the token this request authenticates with; other tokens of the account are untouched. Afterwards the token gets 401 everywhere.",
    responses((status = 204, description = "Signed out"), (status = 401, body = ErrorBody), (status = 405, description = "method_not_allowed", body = ErrorBody), (status = 503, description = "timeout", body = ErrorBody)),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn auth_sign_out() {}

#[utoipa::path(get, path = "/api/whoami", tag = "auth", summary = "The authenticated principal",
    responses((status = 200, body = WhoamiResponse), (status = 401, body = ErrorBody)),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn whoami() {}

#[utoipa::path(get, path = "/api/sites", tag = "sites", summary = "Sites where the caller holds a role",
    responses((status = 200, body = Vec<SiteListItem>), (status = 401, body = ErrorBody)),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn list_sites() {}

#[utoipa::path(post, path = "/api/sites", tag = "sites", summary = "Create a site (the caller must be one of its admins)",
    request_body = CreateSiteRequest,
    responses((status = 201, description = "Site created; seq is that of the SiteCreated event", body = SeqResponse), (status = 400, description = "bad_request", body = ErrorBody), (status = 401, body = ErrorBody), (status = 403, description = "forbidden (the caller is not one of the admins)", body = ErrorBody), (status = 405, description = "method_not_allowed", body = ErrorBody), (status = 409, description = "site_exists", body = ErrorBody), (status = 413, description = "payload_too_large", body = ErrorBody), (status = 415, description = "invalid_input (unsupported media type)", body = ErrorBody), (status = 422, description = "invalid_input (TOML that does not parse or validate, a site id that is not the model's, an unknown or wrong pack pin) or unknown_actor", body = ErrorBody), (status = 503, description = "timeout (the site may or may not have been created) or shutting_down", body = ErrorBody)),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn create_site() {}

#[utoipa::path(get, path = "/api/sites/{site}", tag = "sites", summary = "Site head, packs and the caller's roles",
    params(("site" = String, Path, description = "Site id"), ("Permo-Min-Seq" = Option<i64>, Header, description = "Highest event seq the client has seen (a non-negative integer). When this instance is behind it, it catches up from the log before answering, so the read includes a write another instance acknowledged. 400 when malformed; 422 when the log does not reach it.")),
    responses((status = 200, body = SiteView), ReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn site_info() {}

#[utoipa::path(get, path = "/api/sites/{site}/permits", tag = "permits", summary = "List permits",
    params(("site" = String, Path, description = "Site id"), ("Permo-Min-Seq" = Option<i64>, Header, description = "Highest event seq the client has seen (a non-negative integer). When this instance is behind it, it catches up from the log before answering, so the read includes a write another instance acknowledged. 400 when malformed; 422 when the log does not reach it.")),
    responses((status = 200, body = Vec<PermitView>), ReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn list_permits() {}

#[utoipa::path(post, path = "/api/sites/{site}/permits", tag = "permits", summary = "Create a permit",
    params(("site" = String, Path, description = "Site id")),
    request_body = CreatePermitRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn create_permit() {}

#[utoipa::path(get, path = "/api/sites/{site}/permits/{permit}", tag = "permits", summary = "One permit",
    params(("site" = String, Path, description = "Site id"), ("permit" = String, Path, description = "Permit id"), ("Permo-Min-Seq" = Option<i64>, Header, description = "Highest event seq the client has seen (a non-negative integer). When this instance is behind it, it catches up from the log before answering, so the read includes a write another instance acknowledged. 400 when malformed; 422 when the log does not reach it.")),
    responses((status = 200, body = PermitView), ReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn permit_info() {}

#[utoipa::path(post, path = "/api/sites/{site}/permits/{permit}/transitions", tag = "permits", summary = "Transition a permit (signed: consumes signing_ticket)",
    description = "Signed: the body carries a signing_ticket (from POST /api/auth/signing-ticket, consumed by this request) and statement_hash, the hash from GET /statements of the statement shown to the signer for this action. A malformed statement_hash is 422 and consumes nothing. The ticket is then consumed before anything runs; a hash that is not the site's current statement for the action is recorded as StatementMismatch (nothing changes). The ticket records when the signer re-authenticated; the signature must be no older than 120 s when the site executes the command, so a ticket used close to its 120 s expiry can be recorded as ReauthenticationStale (the site actor's queue adds a little delay): sign promptly after getting the ticket.",
    params(("site" = String, Path, description = "Site id"), ("permit" = String, Path, description = "Permit id")),
    request_body = TransitionRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn transition_permit() {}

#[utoipa::path(post, path = "/api/sites/{site}/permits/{permit}/controls", tag = "permits", summary = "Confirm a control of a permit (signed: consumes signing_ticket)",
    description = "Signed: the body carries a signing_ticket (from POST /api/auth/signing-ticket, consumed by this request) and statement_hash, the hash from GET /statements of the statement shown to the signer for this action. A malformed statement_hash is 422 and consumes nothing. The ticket is then consumed before anything runs; a hash that is not the site's current statement for the action is recorded as StatementMismatch (nothing changes). The ticket records when the signer re-authenticated; the signature must be no older than 120 s when the site executes the command, so a ticket used close to its 120 s expiry can be recorded as ReauthenticationStale (the site actor's queue adds a little delay): sign promptly after getting the ticket.",
    params(("site" = String, Path, description = "Site id"), ("permit" = String, Path, description = "Permit id")),
    request_body = ConfirmControlRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn confirm_control() {}

#[utoipa::path(post, path = "/api/sites/{site}/permits/{permit}/override", tag = "permits", summary = "Emergency override of a Red verdict (signed: consumes signing_ticket)",
    description = "Signed like a transition (signing_ticket and statement_hash of the override statement). Requires the pack role override-authority, a reason (1-500 characters, free text kept in the log and the overrides report: no personal data), a category from the packs' list and a duration of at most the packs' max_override_minutes; the permit must be requested, approved or suspended and its verdict Red without the permit's own activity (the check excludes it, as for approve). Anything else is recorded as an error outcome (InvalidOverride, Forbidden, ...). On success the permit becomes active_overridden until expires_at; conflicting neighbours are suspended. An override from requested is not an approval: if the permit is then suspended it must be approved before it can be resumed. An override never skips isolation: it is refused unless every system the work needs isolated is under a verified isolation the permit joined (IsolationNotVerified, JoinedToLostIsolation), and it never covers live work on a locked-out system (SystemLockedOut); an overridden permit whose live system becomes locked out is suspended by the system.",
    params(("site" = String, Path, description = "Site id"), ("permit" = String, Path, description = "Permit id")),
    request_body = OverrideRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn override_permit() {}

#[utoipa::path(get, path = "/api/sites/{site}/events", tag = "audit", summary = "Events of the log, paged",
    params(("site" = String, Path, description = "Site id"), ("from" = Option<i64>, Query, description = "First seq to return (default 0)"), ("limit" = Option<i64>, Query, description = "Page size, 1 to 500 (default 100)")),
    responses((status = 200, body = Vec<EventView>), ReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn events() {}

#[utoipa::path(get, path = "/api/sites/{site}/stream", tag = "audit", summary = "Live event stream (server-sent events)",
    params(("site" = String, Path, description = "Site id"), ("from" = Option<i64>, Query, description = "Replay stored events with seq > from first")),
    responses((status = 200, content_type = "text/event-stream", body = String, description = "Server-sent events. Each message has `id: <seq>`, `event: <kind>` and `data: <EventBody JSON>` (an `engine_upgraded` event is sent as a summary: from, to, now and rechecks, never its checkpoint). Event names are the event kinds: site_created, packs_activated, role_granted, role_revoked, area_closed, area_reopened, permit_created, permit_transitioned, control_confirmed, permit_overridden, ticked, check_recorded, engine_upgraded, system_defined, system_retired, isolation_planned, point_locked, isolation_verified, isolation_joined, isolation_left, isolation_removed, isolation_lost, gas_test_recorded, gas_reported, training_recorded, training_withdrawn; `resync` (data {missed, last_seq}) after which the stream closes; `unavailable` (data {reason: \"quarantined\", last_seq}) when the site is quarantined, or (data {reason: \"upgraded\", last_seq}) when the site was upgraded past this server instance's engine (reconnect to a newer instance), after which the stream closes; `revoked` (data {last_seq}) when the subscriber loses access, after which the stream closes: after a role_revoked event leaves the subscriber with no role at the site, or when the stream's token no longer authenticates (revoked token, disabled account, erased actor; re-checked every stream_reauth_secs, default 15 s); and `unavailable` (data {reason: \"auth_check_failed\", last_seq}) when that access check cannot be completed (fail-closed), after which the stream closes. After `revoked`, reconnecting is refused (401 or 404) until access is restored. On ANY disconnect (resync, unavailable, revoked, server shutdown, network error) the client must reconnect with from=<last received id>; the Last-Event-ID header is not honoured. The stream holds one of the server's live-stream slots (max_streams, separate from the request slots) while open; when every stream slot is taken the stream is refused at once with 503 too_many_streams."), ReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn stream() {}

#[utoipa::path(get, path = "/api/sites/{site}/verify", tag = "audit", summary = "Verify the hash chain of the log and list its engine segments",
    params(("site" = String, Path, description = "Site id")),
    responses((status = 200, body = VerifyView), (status = 409, description = "chain_broken; the body also carries the offending seq", body = ChainBrokenBody), AdminReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn verify() {}

#[utoipa::path(get, path = "/api/sites/{site}/verdict-map", tag = "verdicts", summary = "Advisory decision for every space of the site model",
    params(("site" = String, Path, description = "Site id"), ("work_type" = String, Query, description = "Work type id"), ("start" = String, Query, description = "RFC 3339 timestamp with Z"), ("end" = Option<String>, Query, description = "RFC 3339 timestamp with Z"), ("Permo-Min-Seq" = Option<i64>, Header, description = "Highest event seq the client has seen (a non-negative integer). When this instance is behind it, it catches up from the log before answering, so the read includes a write another instance acknowledged. 400 when malformed; 422 when the log does not reach it.")),
    responses((status = 200, body = Vec<SpaceVerdict>), ReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn verdict_map() {}

#[utoipa::path(get, path = "/api/sites/{site}/statements", tag = "packs", summary = "The statement each signed action names (show it before signing)",
    params(("site" = String, Path, description = "Site id"), ("Permo-Min-Seq" = Option<i64>, Header, description = "Highest event seq the client has seen (a non-negative integer). When this instance is behind it, it catches up from the log before answering, so the read includes a write another instance acknowledged. 400 when malformed; 422 when the log does not reach it.")),
    responses((status = 200, body = Vec<StatementView>), ReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn statements() {}

#[utoipa::path(get, path = "/api/sites/{site}/overrides", tag = "permits", summary = "Overrides report: every override, current and past (site admins and area authorities)",
    params(("site" = String, Path, description = "Site id"), ("Permo-Min-Seq" = Option<i64>, Header, description = "Highest event seq the client has seen (a non-negative integer). When this instance is behind it, it catches up from the log before answering, so the read includes a write another instance acknowledged. 400 when malformed; 422 when the log does not reach it.")),
    responses((status = 200, body = Vec<OverrideReportRow>), AdminReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn overrides() {}

#[utoipa::path(get, path = "/api/sites/{site}/model", tag = "sites", summary = "The site's building model: every space with its shape, in id order",
    params(("site" = String, Path, description = "Site id"), ("Permo-Min-Seq" = Option<i64>, Header, description = "Highest event seq the client has seen (a non-negative integer). When this instance is behind it, it catches up from the log before answering, so the read includes a write another instance acknowledged. 400 when malformed; 422 when the log does not reach it.")),
    responses((status = 200, body = SiteModelView), ReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn site_model() {}

#[utoipa::path(get, path = "/api/sites/{site}/areas", tag = "areas", summary = "The areas closed and not yet reopened, in area-id order (an ended window is still listed; the window says when it applies)",
    params(("site" = String, Path, description = "Site id"), ("Permo-Min-Seq" = Option<i64>, Header, description = "Highest event seq the client has seen (a non-negative integer). When this instance is behind it, it catches up from the log before answering, so the read includes a write another instance acknowledged. 400 when malformed; 422 when the log does not reach it.")),
    responses((status = 200, body = Vec<AreaView>), ReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn closed_areas() {}

#[utoipa::path(get, path = "/api/sites/{site}/members", tag = "roles", summary = "Actors holding a role at the site, with their roles and display names",
    description = "Every actor holding at least one role, in actor-id order. `name` is the actor's display name from the actor register; null when the actor has none or was erased.",
    params(("site" = String, Path, description = "Site id"), ("Permo-Min-Seq" = Option<i64>, Header, description = "Highest event seq the client has seen (a non-negative integer). When this instance is behind it, it catches up from the log before answering, so the read includes a write another instance acknowledged. 400 when malformed; 422 when the log does not reach it.")),
    responses((status = 200, body = Vec<MemberView>), ReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn members() {}

#[utoipa::path(get, path = "/api/sites/{site}/catalog", tag = "packs", summary = "What the active packs define: work types, permit types, control kinds and override rules",
    description = "For building forms. Permit type ids are namespaced (`<pack-id>/<permit-type-id>`), as a create request names them; `approvals` maps each transition name to the roles that may apply it. `override` is null when no pack defines override rules. What a caller may do with a given permit is in its `allowed_transitions`, `can_override` and `can_confirm`.",
    params(("site" = String, Path, description = "Site id"), ("Permo-Min-Seq" = Option<i64>, Header, description = "Highest event seq the client has seen (a non-negative integer). When this instance is behind it, it catches up from the log before answering, so the read includes a write another instance acknowledged. 400 when malformed; 422 when the log does not reach it.")),
    responses((status = 200, body = CatalogView), ReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn catalog() {}

#[utoipa::path(post, path = "/api/sites/{site}/areas", tag = "areas", summary = "Close an area",
    params(("site" = String, Path, description = "Site id")),
    request_body = CloseAreaRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn close_area() {}

#[utoipa::path(delete, path = "/api/sites/{site}/areas/{area}", tag = "areas", summary = "Reopen an area",
    params(("site" = String, Path, description = "Site id"), ("area" = String, Path, description = "Area (activity) id")),
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn reopen_area() {}

#[utoipa::path(post, path = "/api/sites/{site}/roles", tag = "roles", summary = "Grant a role to an actor",
    params(("site" = String, Path, description = "Site id")),
    request_body = GrantRoleRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn grant_role() {}

#[utoipa::path(delete, path = "/api/sites/{site}/roles/{actor}/{role}", tag = "roles", summary = "Revoke a role from an actor",
    params(("site" = String, Path, description = "Site id"), ("actor" = String, Path, description = "Actor id"), ("role" = String, Path, description = "Role id")),
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn revoke_role() {}

#[utoipa::path(post, path = "/api/sites/{site}/packs/activate", tag = "packs", summary = "Activate rule packs (signed: consumes signing_ticket)",
    description = "Signed: the body carries a signing_ticket (from POST /api/auth/signing-ticket, consumed by this request) and statement_hash, the hash from GET /statements of the statement shown to the signer for this action. A malformed statement_hash is 422 and consumes nothing. The ticket is then consumed before anything runs; a hash that is not the site's current statement for the action is recorded as StatementMismatch (nothing changes). The ticket records when the signer re-authenticated; the signature must be no older than 120 s when the site executes the command, so a ticket used close to its 120 s expiry can be recorded as ReauthenticationStale (the site actor's queue adds a little delay): sign promptly after getting the ticket. While any isolation certificate is not removed, packs that do not define every isolation statement are refused (IsolationStatementsMissing), so a loss report, leave and removal stay signable.",
    params(("site" = String, Path, description = "Site id")),
    request_body = ActivatePacksRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn activate_packs() {}

#[utoipa::path(post, path = "/api/sites/{site}/checks", tag = "checks", summary = "Record an explicit check",
    params(("site" = String, Path, description = "Site id")),
    request_body = CheckRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn check() {}

#[utoipa::path(post, path = "/api/sites/{site}/release", tag = "sites", summary = "Take a quarantined site out of quarantine (site admins only)",
    params(("site" = String, Path, description = "Site id")),
    responses((status = 204, description = "Released (or was not quarantined); the next request reopens the site from the log"), AdminReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn release_site() {}

#[utoipa::path(get, path = "/api/sites/{site}/isolations", tag = "isolations", summary = "Every system and isolation certificate of the site",
    description = "Systems (retired included) with the certificates holding each, and certificates (removed included) with their points, who locked each, joined permits and any loss report; in id order.",
    params(("site" = String, Path, description = "Site id"), ("Permo-Min-Seq" = Option<i64>, Header, description = "Highest event seq the client has seen (a non-negative integer). When this instance is behind it, it catches up from the log before answering, so the read includes a write another instance acknowledged. 400 when malformed; 422 when the log does not reach it.")),
    responses((status = 200, body = IsolationsView), ReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn isolations() {}

#[utoipa::path(post, path = "/api/sites/{site}/systems", tag = "isolations", summary = "Define or replace a system (signed: consumes signing_ticket)",
    description = "Signed: the body carries a signing_ticket (from POST /api/auth/signing-ticket, consumed by this request) and statement_hash, the hash from GET /statements of the statement shown to the signer for this action. A malformed statement_hash is 422 and consumes nothing. The ticket is then consumed before anything runs; a hash that is not the site's current statement for the action is recorded as StatementMismatch (nothing changes). Isolation authority or site admin. Every point and served space must exist in the site model; replacing is refused (SystemHeld) while a certificate other than a removed one covers the system. Refusals are recorded as error outcomes (Forbidden, InvalidSystem, UnknownSpace, InvalidId, SystemHeld).",
    params(("site" = String, Path, description = "Site id")),
    request_body = DefineSystemRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn define_system() {}

#[utoipa::path(post, path = "/api/sites/{site}/systems/{system}/retire", tag = "isolations", summary = "Retire a system (signed: consumes signing_ticket)",
    description = "Signed: the body carries a signing_ticket (from POST /api/auth/signing-ticket, consumed by this request) and statement_hash, the hash from GET /statements of the statement shown to the signer for this action. A malformed statement_hash is 422 and consumes nothing. The ticket is then consumed before anything runs; a hash that is not the site's current statement for the action is recorded as StatementMismatch (nothing changes). Isolation authority or site admin. A retired system cannot be named by new permits or certificates; refused (SystemHeld) while held. Refusals are recorded as error outcomes (Forbidden, UnknownSystem, SystemHeld).",
    params(("site" = String, Path, description = "Site id"), ("system" = String, Path, description = "System id")),
    request_body = SignedRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn retire_system() {}

#[utoipa::path(post, path = "/api/sites/{site}/certificates", tag = "isolations", summary = "Plan a Draft isolation certificate (signed: consumes signing_ticket)",
    description = "Signed: the body carries a signing_ticket (from POST /api/auth/signing-ticket, consumed by this request) and statement_hash, the hash from GET /statements of the statement shown to the signer for this action. A malformed statement_hash is 422 and consumes nothing. The ticket is then consumed before anything runs; a hash that is not the site's current statement for the action is recorded as StatementMismatch (nothing changes). Isolation authority or site admin. The points of the systems are snapshotted. Refusals are recorded as error outcomes (Forbidden, DuplicateCertificate, NoSystems, UnknownSystem, SystemRetired, DuplicateSystem, InvalidId).",
    params(("site" = String, Path, description = "Site id")),
    request_body = PlanIsolationRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn plan_isolation() {}

#[utoipa::path(post, path = "/api/sites/{site}/certificates/{certificate}/locks", tag = "isolations", summary = "Lock one point of a certificate (signed: consumes signing_ticket)",
    description = "Signed: the body carries a signing_ticket (from POST /api/auth/signing-ticket, consumed by this request) and statement_hash, the hash from GET /statements of the statement shown to the signer for this action. A malformed statement_hash is 422 and consumes nothing. The ticket is then consumed before anything runs; a hash that is not the site's current statement for the action is recorded as StatementMismatch (nothing changes). Isolation authority or site admin, per point. The first lock makes the certificate hold its systems (live work on them turns Red); locking the last point makes it Applied. Refusals are recorded as error outcomes (Forbidden, UnknownCertificate, UnknownPoint, CertificateState).",
    params(("site" = String, Path, description = "Site id"), ("certificate" = String, Path, description = "Isolation certificate id")),
    request_body = LockPointRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn lock_point() {}

#[utoipa::path(post, path = "/api/sites/{site}/certificates/{certificate}/verify", tag = "isolations", summary = "Verify an applied isolation: zero-energy test done (signed: consumes signing_ticket)",
    description = "Signed: the body carries a signing_ticket (from POST /api/auth/signing-ticket, consumed by this request) and statement_hash, the hash from GET /statements of the statement shown to the signer for this action. A malformed statement_hash is 422 and consumes nothing. The ticket is then consumed before anything runs; a hash that is not the site's current statement for the action is recorded as StatementMismatch (nothing changes). Isolation authority or site admin; Applied to Verified. Refusals are recorded as error outcomes (Forbidden, UnknownCertificate, CertificateState).",
    params(("site" = String, Path, description = "Site id"), ("certificate" = String, Path, description = "Isolation certificate id")),
    request_body = SignedRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn verify_isolation() {}

#[utoipa::path(post, path = "/api/sites/{site}/certificates/{certificate}/remove", tag = "isolations", summary = "Remove an isolation certificate (signed: consumes signing_ticket)",
    description = "Signed: the body carries a signing_ticket (from POST /api/auth/signing-ticket, consumed by this request) and statement_hash, the hash from GET /statements of the statement shown to the signer for this action. A malformed statement_hash is 422 and consumes nothing. The ticket is then consumed before anything runs; a hash that is not the site's current statement for the action is recorded as StatementMismatch (nothing changes). Isolation authority or site admin. Refused while any permit is joined (PermitsJoined, also for an expired permit); otherwise from draft, applied, verified or lost. Refusals are recorded as error outcomes (Forbidden, UnknownCertificate, CertificateState, PermitsJoined).",
    params(("site" = String, Path, description = "Site id"), ("certificate" = String, Path, description = "Isolation certificate id")),
    request_body = SignedRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn remove_isolation() {}

#[utoipa::path(post, path = "/api/sites/{site}/certificates/{certificate}/lost", tag = "isolations", summary = "Report an isolation lost (signed: consumes signing_ticket)",
    description = "Signed: the body carries a signing_ticket (from POST /api/auth/signing-ticket, consumed by this request) and statement_hash, the hash from GET /statements of the statement shown to the signer for this action. A malformed statement_hash is 422 and consumes nothing. The ticket is then consumed before anything runs; a hash that is not the site's current statement for the action is recorded as StatementMismatch (nothing changes). Any actor holding a role at the site. Never refused for a known certificate: every joined active permit is suspended by the system (reason names the certificate) and stays joined; resume is refused (JoinedToLostIsolation) until it leaves. Reporting again, or a certificate holding nothing, is an accepted no-op. reason is free text kept in the log: no personal data. Refusals are recorded as error outcomes (UnknownCertificate, NoSiteRole).",
    params(("site" = String, Path, description = "Site id"), ("certificate" = String, Path, description = "Isolation certificate id")),
    request_body = ReportLostRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn report_isolation_lost() {}

#[utoipa::path(post, path = "/api/sites/{site}/permits/{permit}/isolations", tag = "isolations", summary = "Join a permit to a verified isolation certificate (signed: consumes signing_ticket)",
    description = "Signed: the body carries a signing_ticket (from POST /api/auth/signing-ticket, consumed by this request) and statement_hash, the hash from GET /statements of the statement shown to the signer for this action. A malformed statement_hash is 422 and consumes nothing. The ticket is then consumed before anything runs; a hash that is not the site's current statement for the action is recorded as StatementMismatch (nothing changes). The permit holder only. The certificate must be Verified and cover a system the permit needs isolated; the permit must not be closed, cancelled, rejected or expired. Issue and resume need every isolated system covered by a Verified certificate the permit joined (IsolationNotVerified otherwise). Refusals are recorded as error outcomes (NotHolder, JoinNotAllowed, UnknownPermit, UnknownCertificate, CertificateState, NotCovered).",
    params(("site" = String, Path, description = "Site id"), ("permit" = String, Path, description = "Permit id")),
    request_body = JoinIsolationRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn join_isolation() {}

#[utoipa::path(delete, path = "/api/sites/{site}/permits/{permit}/isolations/{certificate}", tag = "isolations", summary = "Leave an isolation certificate (signed: the signing fields go in the JSON body)",
    description = "Signed: the body carries a signing_ticket (from POST /api/auth/signing-ticket, consumed by this request) and statement_hash, the hash from GET /statements of the statement shown to the signer for this action. A malformed statement_hash is 422 and consumes nothing. The ticket is then consumed before anything runs; a hash that is not the site's current statement for the action is recorded as StatementMismatch (nothing changes). The permit holder or an area authority, while the permit is draft, requested, approved or awaiting_close; a lost certificate may be left in any state. Refusals are recorded as error outcomes (LeaveNotAllowed, Forbidden, UnknownPermit, UnknownCertificate, NotJoined).",
    params(("site" = String, Path, description = "Site id"), ("permit" = String, Path, description = "Permit id"), ("certificate" = String, Path, description = "Isolation certificate id")),
    request_body = SignedRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn leave_isolation() {}

#[utoipa::path(get, path = "/api/sites/{site}/gas", tag = "gas", summary = "The gases, every leaf space's atmosphere, gas tests and gas reports",
    description = "The gases of the active gas pack with their limits; the atmosphere of every leaf space of the site model (never_tested, clear, expired or unsafe, with the clear-until time, or the tags, since and sources of unsafe air, and the newest test); every gas test (readings as decimal strings, the outcome tagged pass, fail or incomplete) and every gas report, in log order.",
    params(("site" = String, Path, description = "Site id"), ("Permo-Min-Seq" = Option<i64>, Header, description = "Highest event seq the client has seen (a non-negative integer). When this instance is behind it, it catches up from the log before answering, so the read includes a write another instance acknowledged. 400 when malformed; 422 when the log does not reach it.")),
    responses((status = 200, body = GasView), ReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn gas() {}

#[utoipa::path(post, path = "/api/sites/{site}/gas-tests", tag = "gas", summary = "Record a gas test of a leaf space (signed: consumes signing_ticket)",
    description = "Signed: the body carries a signing_ticket (from POST /api/auth/signing-ticket, consumed by this request) and statement_hash, the hash from GET /statements of the statement shown to the signer for this action. A malformed statement_hash is 422 and consumes nothing. The ticket is then consumed before anything runs; a hash that is not the site's current statement for the action is recorded as StatementMismatch (nothing changes). Gas tester or site admin. The space must be a leaf space of the site model; readings are decimal strings by gas id (a non-negative decimal with at most three decimals; anything else is 400 and consumes nothing). The runtime assigns the id GT-<n> and judges the readings against the active gas pack: a pass clears the space until the pack's validity ends and becomes evidence, a fail makes the space unsafe and suspends or blocks sensitive work, an incomplete test (a gas not read, none failing) changes nothing. Refusals are recorded as error outcomes (Forbidden, UnknownSpace, UnknownGas, NoGases).",
    params(("site" = String, Path, description = "Site id")),
    request_body = RecordGasTestRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn record_gas_test() {}

#[utoipa::path(post, path = "/api/sites/{site}/gas-reports", tag = "gas", summary = "Report gas in a space (signed: consumes signing_ticket)",
    description = "Signed: the body carries a signing_ticket (from POST /api/auth/signing-ticket, consumed by this request) and statement_hash, the hash from GET /statements of the statement shown to the signer for this action. A malformed statement_hash is 422 and consumes nothing. The ticket is then consumed before anything runs; a hash that is not the site's current statement for the action is recorded as StatementMismatch (nothing changes). Any actor holding a role at the site. The space may be a level or the site: every leaf at or beneath it becomes unsafe with the tags either limit of each reported gas raises, until a passing test clears it. The runtime assigns the id GR-<n>. note is free text kept in the log: no personal data. Refusals are recorded as error outcomes (NoSiteRole, UnknownSpace, UnknownGas, NoGasNamed, NoGases).",
    params(("site" = String, Path, description = "Site id")),
    request_body = ReportGasRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn report_gas() {}

#[utoipa::path(get, path = "/api/sites/{site}/people", tag = "competency", summary = "People: everyone's roles and training records",
    description = "Any site member. The courses of the active packs; then everyone holding a role or with a training record, in actor-id order: the display name (null when none or erased), each granted role with whether it is usable now (every course it requires is current; the site admin role always is) and the courses missing for it, and each training record with its state now (current; expiring: its last day within 30 days; expired; withdrawn), its certificate reference and any withdrawal reason (null once the person was erased: the record and its hash stay; and null unless the caller is the record's subject, a competency assessor or a site admin, by granted role).",
    params(("site" = String, Path, description = "Site id"), ("Permo-Min-Seq" = Option<i64>, Header, description = "Highest event seq the client has seen (a non-negative integer). When this instance is behind it, it catches up from the log before answering, so the read includes a write another instance acknowledged. 400 when malformed; 422 when the log does not reach it.")),
    responses((status = 200, body = PeopleView), ReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn people() {}

#[utoipa::path(post, path = "/api/sites/{site}/training", tag = "competency", summary = "Record training (signed: consumes signing_ticket)",
    description = "Signed: the body carries a signing_ticket (from POST /api/auth/signing-ticket, consumed by this request) and statement_hash, the hash from GET /statements of the statement shown to the signer for this action. A malformed statement_hash is 422 and consumes nothing; so is a blank certificate or one over 200 characters. The ticket is then consumed before anything runs; a hash that is not the site's current statement for the action is recorded as StatementMismatch (nothing changes). Competency assessor or site admin, never the trainee (SelfRecording). The runtime assigns the id TR-<n>. expires_on defaults to the course's validity and may not be later. The certificate reference is personal data: the server keeps it in the erasable store, with a random salt, and the event carries only sha256(salt || certificate); it is kept only when the command is accepted. Refusals are recorded as error outcomes (Forbidden, SelfRecording, UnknownCourse, BadTrainingDates); an unknown or erased trainee is 422 unknown_actor.",
    params(("site" = String, Path, description = "Site id")),
    request_body = RecordTrainingRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn record_training() {}

#[utoipa::path(post, path = "/api/sites/{site}/training/{record}/withdraw", tag = "competency", summary = "Withdraw training (signed: consumes signing_ticket)",
    description = "Signed: the body carries a signing_ticket (from POST /api/auth/signing-ticket, consumed by this request) and statement_hash, the hash from GET /statements of the statement shown to the signer for this action. A malformed statement_hash is 422 and consumes nothing; so is a blank reason or one over 1000 characters. The ticket is then consumed before anything runs. A competency assessor or site admin holding the role, training current or not, never the record's subject. The reason is kept like a certificate (erasable store, salted hash in the event). Refusals are recorded as error outcomes (Forbidden, SelfRecording, UnknownTrainingRecord, AlreadyWithdrawn).",
    params(("site" = String, Path, description = "Site id"), ("record" = String, Path, description = "Training record id, TR-<n>")),
    request_body = WithdrawTrainingRequest,
    responses((status = 201, description = "Recorded command; the outcome is in event.outcome", body = RecordedResponse), CommandErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn withdraw_training() {}

#[utoipa::path(post, path = "/api/sites/{site}/packs/activate/preview", tag = "packs", summary = "Preview an activation: who would lose the use of a role (site admins)",
    description = "Site admins only (403 forbidden otherwise). The same body as POST /packs/activate; the signing fields are optional and ignored, nothing is consumed or recorded. Lists each role someone may use now that they could no longer use under the new packs, with the courses the new packs require of it that they have no current record of. Activation itself is not refused for this. A pack that is not published, or a set that does not load, is 422.",
    params(("site" = String, Path, description = "Site id")),
    request_body = ActivationPreviewRequest,
    responses((status = 200, body = ActivationPreviewView), (status = 403, description = "forbidden (not a site admin)", body = ErrorBody), ReadErrors),
    security(("bearer" = [])))]
#[allow(dead_code)]
fn preview_activation() {}
