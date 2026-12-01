//! API errors: JSON `{"error": "<snake_case code>", "message": "<text>"}`.
//!
//! Messages never carry secrets or SQL: store, chain and replay failures
//! answer a generic 500 and their details go to the log only.

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use permo_core::ActorId;
use permo_events::CommandRejected;
use permo_service::ServiceError;
use permo_store::{ChainError, StoreError};
use serde_json::json;

use crate::actor::{ActorError, HandleError};
use crate::registry::RegistryError;

/// Said whenever the server cannot tell whether a command was recorded.
const OUTCOME_UNKNOWN: &str = "the site did not confirm the command; it may or may not have \
     been recorded — read the site's events before retrying";

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// Missing, malformed, unknown or revoked token.
    #[error("missing or invalid API token")]
    Unauthorized,
    /// Login failed. Identical for an unknown user and a wrong password.
    #[error("invalid username or password")]
    InvalidCredentials,
    /// A signable request whose signing ticket is unknown, expired, already
    /// used or another actor's: nothing is executed or recorded.
    #[error("a valid signing ticket is required; re-authenticate and retry")]
    ReauthenticationRequired,
    /// Too many failed logins / re-authentications for the username or the
    /// client IP (`429`, `Retry-After`). Identical for known and unknown
    /// usernames.
    #[error("too many failed attempts; retry later")]
    TooManyAttempts { retry_after_secs: u64 },
    #[error("forbidden")]
    Forbidden,
    #[error("not found")]
    NotFound,
    #[error("invalid input: {0}")]
    InvalidInput(String),
    /// A read asked for a sequence number the site's log does not reach
    /// (`422 beyond_head`): a client holding a stale `Permo-Min-Seq` drops
    /// it and retries.
    #[error("the requested sequence number is beyond the last recorded event ({head})")]
    BeyondHead { head: i64 },
    /// A request the server cannot parse (`400`), e.g. a malformed
    /// `Permo-Min-Seq` header.
    #[error("bad request: {0}")]
    BadRequest(String),
    #[error("request body too large")]
    PayloadTooLarge,
    #[error("command rejected: {0}")]
    Rejected(CommandRejected),
    /// The site's command channel is full, or its write lock was not granted
    /// within the lock timeout (`503`, `Retry-After: 1`); nothing was recorded.
    #[error("the site is busy; retry shortly")]
    Busy,
    /// The site actor stopped before replying: outcome unknown.
    #[error("{OUTCOME_UNKNOWN}")]
    Stopped,
    /// The site actor did not reply in time: outcome unknown.
    #[error("{OUTCOME_UNKNOWN}")]
    Timeout,
    /// The append failed ambiguously (e.g. the connection dropped during
    /// `COMMIT`); the site was reloaded from the log. Details are logged.
    #[error("{OUTCOME_UNKNOWN}")]
    OutcomeUnknown(String),
    #[error("the site is out of service after repeated failures")]
    Quarantined,
    #[error("the server is shutting down")]
    ShuttingDown,
    /// The site was upgraded to a newer engine than this instance's: it no
    /// longer serves the site and never writes it again (`503`); use a newer
    /// instance.
    #[error("the site was upgraded past this server instance's engine; use a newer instance")]
    Upgraded,
    /// This instance lost the database's instance lock to an old
    /// single-instance server and refuses writes (`503`).
    #[error("this server instance may no longer write; use another instance")]
    Fenced,
    /// Every live-stream slot (`max_streams`) is taken (`503`).
    #[error("too many live streams are open; retry later")]
    TooManyStreams,
    #[error("the site changed concurrently; the command was not executed")]
    Conflict,
    #[error("the site already exists")]
    SiteExists,
    #[error("unknown or erased actor {0}")]
    UnknownActor(ActorId),
    /// `/verify` found the event chain broken. `detail` is the integrity
    /// error's text (no secrets); `seq` the offending event, if it has one.
    #[error("{detail}")]
    ChainBroken { seq: Option<i64>, detail: String },
    /// Details are logged when the response is built, never sent.
    #[error("internal server error")]
    Internal(String),
}

impl ApiError {
    pub fn status(&self) -> StatusCode {
        match self {
            ApiError::Unauthorized
            | ApiError::InvalidCredentials
            | ApiError::ReauthenticationRequired => StatusCode::UNAUTHORIZED,
            ApiError::TooManyAttempts { .. } => StatusCode::TOO_MANY_REQUESTS,
            ApiError::Forbidden => StatusCode::FORBIDDEN,
            ApiError::NotFound => StatusCode::NOT_FOUND,
            ApiError::InvalidInput(_) | ApiError::BeyondHead { .. } | ApiError::UnknownActor(_) => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            ApiError::BadRequest(_) => StatusCode::BAD_REQUEST,
            ApiError::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            ApiError::Rejected(r) => match r {
                CommandRejected::InvalidInput { .. }
                | CommandRejected::Unrecordable { .. }
                | CommandRejected::FutureTime { .. }
                | CommandRejected::TimeWentBackwards { .. }
                | CommandRejected::PackUnavailable { .. } => StatusCode::UNPROCESSABLE_ENTITY,
                CommandRejected::LastLiveAdmin => StatusCode::CONFLICT,
                // The server always supplies the actor; a missing one is a bug.
                CommandRejected::MissingActor => StatusCode::INTERNAL_SERVER_ERROR,
            },
            ApiError::Busy
            | ApiError::Stopped
            | ApiError::Timeout
            | ApiError::OutcomeUnknown(_)
            | ApiError::Quarantined
            | ApiError::ShuttingDown
            | ApiError::Upgraded
            | ApiError::Fenced
            | ApiError::TooManyStreams => StatusCode::SERVICE_UNAVAILABLE,
            ApiError::Conflict | ApiError::SiteExists | ApiError::ChainBroken { .. } => {
                StatusCode::CONFLICT
            }
            ApiError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            ApiError::Unauthorized => "unauthorized",
            ApiError::InvalidCredentials => "invalid_credentials",
            ApiError::ReauthenticationRequired => "reauthentication_required",
            ApiError::TooManyAttempts { .. } => "too_many_attempts",
            ApiError::Forbidden => "forbidden",
            ApiError::NotFound => "not_found",
            ApiError::InvalidInput(_) => "invalid_input",
            ApiError::BeyondHead { .. } => "beyond_head",
            ApiError::BadRequest(_) => "bad_request",
            ApiError::PayloadTooLarge => "payload_too_large",
            ApiError::Rejected(r) => match r {
                CommandRejected::InvalidInput { .. } => "invalid_input",
                CommandRejected::Unrecordable { .. } => "unrecordable",
                CommandRejected::FutureTime { .. } => "future_time",
                CommandRejected::TimeWentBackwards { .. } => "time_went_backwards",
                CommandRejected::PackUnavailable { .. } => "pack_unavailable",
                CommandRejected::LastLiveAdmin => "last_live_admin",
                CommandRejected::MissingActor => "internal",
            },
            ApiError::Busy => "busy",
            ApiError::Stopped => "site_stopped",
            ApiError::Timeout => "timeout",
            ApiError::OutcomeUnknown(_) => "outcome_unknown",
            ApiError::Quarantined => "quarantined",
            ApiError::ShuttingDown => "shutting_down",
            ApiError::Upgraded => "upgraded",
            ApiError::Fenced => "fenced",
            ApiError::TooManyStreams => "too_many_streams",
            ApiError::Conflict => "conflict",
            ApiError::SiteExists => "site_exists",
            ApiError::ChainBroken { .. } => "chain_broken",
            ApiError::UnknownActor(_) => "unknown_actor",
            ApiError::Internal(_) => "internal",
        }
    }
}

/// The JSON error body.
pub(crate) fn error_body(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({"error": code, "message": message}))).into_response()
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status();
        let message = match &self {
            ApiError::Internal(detail) => {
                tracing::error!(%detail, "internal error");
                "internal server error".to_string()
            }
            ApiError::OutcomeUnknown(detail) => {
                tracing::error!(%detail, "command outcome unknown");
                OUTCOME_UNKNOWN.to_string()
            }
            ApiError::Rejected(CommandRejected::Unrecordable { reason }) => {
                // Includes the recorded-effects guard: worth an operator's look.
                tracing::warn!(%reason, "command refused as unrecordable");
                self.to_string()
            }
            ApiError::Rejected(CommandRejected::MissingActor) => {
                tracing::error!("command reached the service without an actor");
                "internal server error".to_string()
            }
            other => other.to_string(),
        };
        let mut resp = match &self {
            ApiError::ChainBroken { seq, .. } => (
                status,
                Json(json!({"error": self.code(), "message": message, "seq": seq})),
            )
                .into_response(),
            _ => error_body(status, self.code(), &message),
        };
        match self {
            ApiError::Busy => {
                resp.headers_mut()
                    .insert(header::RETRY_AFTER, HeaderValue::from_static("1"));
            }
            ApiError::TooManyAttempts { retry_after_secs } => {
                resp.headers_mut()
                    .insert(header::RETRY_AFTER, HeaderValue::from(retry_after_secs));
            }
            ApiError::Unauthorized => {
                resp.headers_mut()
                    .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
            }
            _ => {}
        }
        resp
    }
}

impl From<ChainError> for ApiError {
    fn from(e: ChainError) -> Self {
        let seq = match &e {
            ChainError::Gap { found_seq, .. } => Some(*found_seq),
            ChainError::HeadMismatch { last_seq, .. } => Some(*last_seq),
            ChainError::BrokenLink { seq }
            | ChainError::HashMismatch { seq }
            | ChainError::UnsupportedSchema { seq }
            | ChainError::Undecodable { seq }
            | ChainError::KindMismatch { seq } => Some(*seq),
            ChainError::Empty | ChainError::NotSiteCreated => None,
            ChainError::Store(e) => return ApiError::Internal(format!("verify: {e}")),
        };
        ApiError::ChainBroken {
            seq,
            detail: e.to_string(),
        }
    }
}

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        ApiError::Internal(format!("store: {e}"))
    }
}

impl From<ServiceError> for ApiError {
    fn from(e: ServiceError) -> Self {
        match e {
            ServiceError::Rejected(r) => ApiError::Rejected(r),
            ServiceError::Conflict => ApiError::Conflict,
            ServiceError::UnknownActor(a) => ApiError::UnknownActor(a),
            ServiceError::OutcomeUnknown(e) => ApiError::OutcomeUnknown(format!("store: {e}")),
            ServiceError::Store(StoreError::SiteExists) => ApiError::SiteExists,
            ServiceError::Store(StoreError::InstanceLocked) => ApiError::Fenced,
            // Another instance holds the site's write lock past the 4 s
            // lock timeout: nothing was recorded; the caller retries.
            ServiceError::Store(StoreError::LockTimeout) => {
                tracing::warn!("site write lock timed out; answering busy");
                ApiError::Busy
            }
            ServiceError::Store(e) => ApiError::Internal(format!("store: {e}")),
            ServiceError::Chain(e) => ApiError::Internal(format!("chain: {e}")),
            ServiceError::Replay(e) => ApiError::Internal(format!("replay: {e}")),
            ServiceError::Upgraded { .. } => ApiError::Upgraded,
        }
    }
}

impl From<HandleError> for ApiError {
    fn from(e: HandleError) -> Self {
        match e {
            HandleError::Actor(ActorError::BeyondHead { head }) => ApiError::BeyondHead { head },
            HandleError::Actor(ActorError::Upgraded) => ApiError::Upgraded,
            HandleError::Busy => ApiError::Busy,
            HandleError::Stopped | HandleError::Actor(ActorError::Stopped) => ApiError::Stopped,
            HandleError::Timeout => ApiError::Timeout,
            HandleError::Actor(ActorError::Service(e)) => ApiError::from(e),
        }
    }
}

impl From<RegistryError> for ApiError {
    fn from(e: RegistryError) -> Self {
        match e {
            RegistryError::UnknownSite => ApiError::NotFound,
            RegistryError::Quarantined => ApiError::Quarantined,
            RegistryError::Closed => ApiError::ShuttingDown,
            RegistryError::Upgraded => ApiError::Upgraded,
            RegistryError::Open(e) => ApiError::from(e),
            RegistryError::OpenPanicked => ApiError::Internal("replaying the site panicked".into()),
        }
    }
}

impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::PayloadTooLarge
        } else {
            ApiError::InvalidInput(rejection.body_text())
        }
    }
}
