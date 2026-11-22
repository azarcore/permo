//! The HTTP API: router, tower layers and server lifecycle.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, FromRequest, Path, Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use permo_core::{ActivityId, ActorId, Clock, PermitId, RoleId, SiteId, SystemClock};
use permo_events::Command;
use permo_store::{Principal, Store};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

use crate::actor::ActorConfig;
use crate::auth::Authenticated;
use crate::config::ServerConfig;
use crate::error::{ApiError, error_body};
use crate::registry::SiteRegistry;
use crate::views::{
    ActivatePacksRequest, CheckRequest, CloseAreaRequest, ConfirmControlRequest,
    CreatePermitRequest, CreateSiteRequest, GrantRoleRequest, TransitionRequest, recorded_view,
};

/// Shared by every request handler. Cheap to clone.
#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub registry: SiteRegistry,
    pub clock: Arc<dyn Clock>,
    /// Request timeout and body limit of the router.
    pub config: ServerConfig,
}

/// A JSON body whose rejections (bad JSON, unknown fields, wrong types) are
/// `422 invalid_input`, or `413` when the body is too large.
pub struct ApiJson<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for ApiJson<T> {
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let Json(value) = Json::<T>::from_request(req, state).await?;
        Ok(ApiJson(value))
    }
}

/// The API router with its tower layers (outermost first): tracing (method
/// and path only — no headers or bodies), JSON error bodies for responses
/// the layers and the router produce themselves, the request timeout and
/// the body limit.
pub fn router(state: AppState) -> Router {
    let timeout = Duration::from_secs(state.config.request_timeout_secs);
    let max_body = state.config.max_body_bytes;
    Router::new()
        .route("/api/health", get(health))
        .route("/api/auth/token", post(issue_token))
        .route("/api/whoami", get(whoami))
        .route("/api/sites", post(create_site))
        .route("/api/sites/{site}/permits", post(create_permit))
        .route(
            "/api/sites/{site}/permits/{permit}/transitions",
            post(transition_permit),
        )
        .route(
            "/api/sites/{site}/permits/{permit}/controls",
            post(confirm_control),
        )
        .route("/api/sites/{site}/areas", post(close_area))
        .route("/api/sites/{site}/areas/{area}", delete(reopen_area))
        .route("/api/sites/{site}/roles", post(grant_role))
        .route(
            "/api/sites/{site}/roles/{actor}/{role}",
            delete(revoke_role),
        )
        .route("/api/sites/{site}/packs/activate", post(activate_packs))
        .route("/api/sites/{site}/checks", post(check))
        .fallback(not_found)
        .with_state(state)
        .layer(RequestBodyLimitLayer::new(max_body))
        // The limit above applies; axum's own default (2 MiB) would not
        // follow the configuration.
        .layer(DefaultBodyLimit::disable())
        // 503: a timed-out request may have queued a command.
        .layer(TimeoutLayer::with_status_code(
            StatusCode::SERVICE_UNAVAILABLE,
            timeout,
        ))
        .layer(axum::middleware::map_response(json_errors))
        .layer(TraceLayer::new_for_http())
}

async fn health() -> Json<Value> {
    Json(json!({"status": "ok"}))
}

async fn not_found() -> ApiError {
    ApiError::NotFound
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TokenRequest {
    username: String,
    password: String,
    label: String,
}

async fn issue_token(
    State(state): State<AppState>,
    ApiJson(req): ApiJson<TokenRequest>,
) -> Result<Response, ApiError> {
    let principal = state
        .store
        .verify_password(&req.username, &req.password)
        .await?
        .ok_or(ApiError::InvalidCredentials)?;
    let (token_id, token) = state
        .store
        .issue_token(&principal.account, &req.label, state.clock.now())
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({"token_id": token_id.as_str(), "token": token})),
    )
        .into_response())
}

async fn whoami(Authenticated(principal): Authenticated) -> Json<Value> {
    Json(json!({
        "actor": principal.actor.as_str(),
        "account": principal.account.as_str(),
    }))
}

/// `POST /api/sites`: the caller must be one of the new site's admins.
/// Answers `201 {"seq": 1}` (the `SiteCreated` event).
async fn create_site(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    ApiJson(req): ApiJson<CreateSiteRequest>,
) -> Result<Response, ApiError> {
    if !req.admins.contains(&principal.actor) {
        return Err(ApiError::Forbidden);
    }
    state
        .registry
        .create_site(
            req.site,
            req.site_model_toml,
            req.vocabulary_toml,
            req.packs,
            req.admins,
        )
        .await?;
    Ok((StatusCode::CREATED, Json(json!({"seq": 1}))).into_response())
}

/// Runs `command` on `site`'s actor as the authenticated caller; the actor
/// stamps the server time. Answers `201 {seq, event}` for every recorded
/// command, whatever its outcome.
async fn execute(
    state: &AppState,
    site: &SiteId,
    principal: Principal,
    command: Command,
) -> Result<Response, ApiError> {
    let handle = state.registry.get(site).await?;
    let recorded = handle.execute(Some(principal.actor), command).await?;
    Ok((StatusCode::CREATED, Json(recorded_view(&recorded)?)).into_response())
}

async fn create_permit(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    ApiJson(req): ApiJson<CreatePermitRequest>,
) -> Result<Response, ApiError> {
    execute(&state, &site, principal, req.into_command()?).await
}

async fn transition_permit(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, permit)): Path<(SiteId, PermitId)>,
    ApiJson(req): ApiJson<TransitionRequest>,
) -> Result<Response, ApiError> {
    execute(&state, &site, principal, req.into_command(permit)).await
}

async fn confirm_control(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, permit)): Path<(SiteId, PermitId)>,
    ApiJson(req): ApiJson<ConfirmControlRequest>,
) -> Result<Response, ApiError> {
    execute(&state, &site, principal, req.into_command(permit)).await
}

async fn close_area(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    ApiJson(req): ApiJson<CloseAreaRequest>,
) -> Result<Response, ApiError> {
    execute(&state, &site, principal, req.into_command()?).await
}

async fn reopen_area(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, area)): Path<(SiteId, ActivityId)>,
) -> Result<Response, ApiError> {
    execute(&state, &site, principal, Command::ReopenArea { area }).await
}

async fn grant_role(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    ApiJson(req): ApiJson<GrantRoleRequest>,
) -> Result<Response, ApiError> {
    execute(&state, &site, principal, req.into_command()).await
}

async fn revoke_role(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, actor, role)): Path<(SiteId, ActorId, RoleId)>,
) -> Result<Response, ApiError> {
    execute(
        &state,
        &site,
        principal,
        Command::RevokeRole { actor, role },
    )
    .await
}

async fn activate_packs(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    ApiJson(req): ApiJson<ActivatePacksRequest>,
) -> Result<Response, ApiError> {
    execute(&state, &site, principal, req.into_command()).await
}

async fn check(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    ApiJson(req): ApiJson<CheckRequest>,
) -> Result<Response, ApiError> {
    execute(&state, &site, principal, req.into_command()?).await
}

/// Gives error responses made outside the handlers (timeout, body limit,
/// unknown method) the JSON error body. Handler errors are JSON already.
async fn json_errors(resp: Response) -> Response {
    let status = resp.status();
    let is_json = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    if !(status.is_client_error() || status.is_server_error()) || is_json {
        return resp;
    }
    let (code, message) = match status {
        StatusCode::PAYLOAD_TOO_LARGE => ("payload_too_large", "request body too large"),
        StatusCode::SERVICE_UNAVAILABLE | StatusCode::REQUEST_TIMEOUT => (
            "timeout",
            "the request timed out; a command it carried may or may not have been recorded",
        ),
        StatusCode::NOT_FOUND => ("not_found", "not found"),
        StatusCode::METHOD_NOT_ALLOWED => ("method_not_allowed", "method not allowed"),
        StatusCode::UNSUPPORTED_MEDIA_TYPE => ("invalid_input", "unsupported media type"),
        s if s.is_client_error() => ("bad_request", "bad request"),
        _ => ("internal", "internal server error"),
    };
    let (mut parts, _) = resp.into_parts();
    let mut fresh = error_body(status, code, message);
    parts.headers.remove(header::CONTENT_LENGTH);
    parts.headers.remove(header::CONTENT_TYPE);
    for (name, value) in &parts.headers {
        fresh.headers_mut().append(name.clone(), value.clone());
    }
    fresh
}

/// Runs the server on `listener` until `shutdown` completes: connects,
/// takes the single-instance lock, migrates, serves, then drains in-flight
/// requests and stops every site actor (`SiteRegistry::shutdown`).
pub async fn serve_on(
    listener: tokio::net::TcpListener,
    cfg: ServerConfig,
    clock: Arc<dyn Clock>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    let store = Store::connect(&cfg.database_url).await?;
    // Lock before migrating: a second instance touches nothing.
    let lock = store.acquire_instance_lock().await?;
    store.migrate().await?;
    let registry = SiteRegistry::new(
        store.clone(),
        clock.clone(),
        ActorConfig {
            channel_capacity: cfg.site_channel_capacity,
            tick_interval: Duration::from_secs(cfg.tick_interval_secs),
            ..ActorConfig::default()
        },
    );
    let app = router(AppState {
        store,
        registry: registry.clone(),
        clock,
        config: cfg,
    });
    tracing::info!(addr = ?listener.local_addr().ok(), "permo server listening");
    let served = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await;
    registry.shutdown().await;
    drop(lock);
    tracing::info!("permo server stopped");
    served?;
    Ok(())
}

/// Binds `cfg.bind` and serves with the system clock until SIGINT or
/// SIGTERM.
pub async fn serve(cfg: ServerConfig) -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind(cfg.bind).await?;
    serve_on(listener, cfg, Arc::new(SystemClock), shutdown_signal()).await
}

/// Completes on SIGINT (Ctrl-C) or, on Unix, SIGTERM. A signal handler that
/// cannot be installed never fires (logged), it does not stop the server.
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "cannot listen for SIGINT");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(error) => {
                tracing::error!(%error, "cannot listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
    tracing::info!("shutdown signal received");
}
