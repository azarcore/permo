//! The HTTP API: router, tower layers and server lifecycle.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Path, Query, Request, State};
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, delete, get, post};
use axum::{Json, Router};
use permo_core::{ActivityId, ActorId, Clock, PermitId, RoleId, SiteId, SystemClock};
use permo_events::dto::DecisionDto;
use permo_events::{Command, SITE_ADMIN, decode};
use permo_store::{Principal, Store};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

use crate::actor::ActorConfig;
use crate::actor::{HandleError, SiteSnapshot};
use crate::auth::Authenticated;
use crate::config::ServerConfig;
use crate::error::{ApiError, error_body};
use crate::registry::{RegistryError, SiteRegistry};
use crate::views::{
    ActivatePacksRequest, CheckRequest, CloseAreaRequest, ConfirmControlRequest,
    CreatePermitRequest, CreateSiteRequest, EventView, EventsQuery, GrantRoleRequest, PermitView,
    SiteListItem, SiteView, SpaceVerdict, TransitionRequest, VerdictMapQuery, VerifyView,
    recorded_view,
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

/// A JSON body checked strictly at every depth: after deserializing `T`,
/// `T` is serialized again and every key of the input must exist there
/// (an absent input key is fine only where the re-serialized value is
/// `null`), with the same shape and equal numbers (compared as `f64`;
/// strings may be normalized). Nested domain
/// types (shapes, transitions) do not all deny unknown fields and their
/// serde must not change (canonical encodings), so the boundary does it:
/// an extra `now` or `actor` anywhere in a body is `422 invalid_input`
/// naming its JSON path.
pub struct StrictJson<T>(pub T);

impl<T: DeserializeOwned + Serialize, S: Send + Sync> FromRequest<S> for StrictJson<T> {
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let Json(input) = Json::<Value>::from_request(req, state).await?;
        let value: T = serde_path_to_error::deserialize(&input)
            .map_err(|e| ApiError::InvalidInput(format!("`{}`: {}", e.path(), e.inner())))?;
        let echoed = serde_json::to_value(&value)
            .map_err(|e| ApiError::Internal(format!("request re-serialization: {e}")))?;
        if let Some(path) = strict_mismatch(&input, &echoed, "") {
            return Err(ApiError::InvalidInput(format!(
                "unknown or unexpected field `{path}`"
            )));
        }
        Ok(StrictJson(value))
    }
}

/// The first JSON path where `input` says something `echoed` (the parsed
/// body serialized again) does not.
fn strict_mismatch(input: &Value, echoed: &Value, path: &str) -> Option<String> {
    let at = |key: &str| {
        if path.is_empty() {
            key.to_string()
        } else {
            format!("{path}.{key}")
        }
    };
    let here = || {
        if path.is_empty() {
            "<body>".to_string()
        } else {
            path.to_string()
        }
    };
    match (input, echoed) {
        (Value::Object(i), Value::Object(e)) => {
            for (key, iv) in i {
                match e.get(key) {
                    None => return Some(at(key)),
                    Some(ev) => {
                        if let Some(p) = strict_mismatch(iv, ev, &at(key)) {
                            return Some(p);
                        }
                    }
                }
            }
            e.iter()
                .find(|(key, ev)| !i.contains_key(*key) && !ev.is_null())
                .map(|(key, _)| at(key))
        }
        (Value::Array(i), Value::Array(e)) => {
            if i.len() != e.len() {
                return Some(here());
            }
            i.iter()
                .zip(e)
                .enumerate()
                .find_map(|(n, (iv, ev))| strict_mismatch(iv, ev, &format!("{path}[{n}]")))
        }
        (Value::Number(i), Value::Number(e)) => (i.as_f64() != e.as_f64()).then(here),
        // Strings may be normalized by the round trip (e.g. `+00:00` and
        // `Z` timestamps) without losing anything the client said.
        (Value::String(_), Value::String(_)) => None,
        (i, e) => (i != e).then(here),
    }
}

/// A query string whose rejections are `422 invalid_input`.
pub struct ApiQuery<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for ApiQuery<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let Query(value) = Query::<T>::from_request_parts(parts, state)
            .await
            .map_err(|e| ApiError::InvalidInput(e.body_text()))?;
        Ok(ApiQuery(value))
    }
}

/// One registered route: HTTP method and path pattern (`{name}` segments).
#[derive(Clone, Copy, Debug)]
pub struct Route {
    pub method: &'static str,
    pub path: &'static str,
}

/// Every route of the API. The router is built from this table (see
/// [`handler_of`]) and the OpenAPI document must cover exactly these
/// routes; both are tested against it.
pub const ROUTES: &[Route] = &[
    Route {
        method: "GET",
        path: "/api/health",
    },
    Route {
        method: "POST",
        path: "/api/auth/token",
    },
    Route {
        method: "GET",
        path: "/api/whoami",
    },
    Route {
        method: "GET",
        path: "/api/openapi.json",
    },
    Route {
        method: "GET",
        path: "/api/sites",
    },
    Route {
        method: "POST",
        path: "/api/sites",
    },
    Route {
        method: "GET",
        path: "/api/sites/{site}",
    },
    Route {
        method: "GET",
        path: "/api/sites/{site}/permits",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/permits",
    },
    Route {
        method: "GET",
        path: "/api/sites/{site}/permits/{permit}",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/permits/{permit}/transitions",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/permits/{permit}/controls",
    },
    Route {
        method: "GET",
        path: "/api/sites/{site}/events",
    },
    Route {
        method: "GET",
        path: "/api/sites/{site}/stream",
    },
    Route {
        method: "GET",
        path: "/api/sites/{site}/verify",
    },
    Route {
        method: "GET",
        path: "/api/sites/{site}/verdict-map",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/areas",
    },
    Route {
        method: "DELETE",
        path: "/api/sites/{site}/areas/{area}",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/roles",
    },
    Route {
        method: "DELETE",
        path: "/api/sites/{site}/roles/{actor}/{role}",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/packs/activate",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/checks",
    },
];

/// The handler of a [`ROUTES`] entry; `None` only for a table entry without
/// a handler (a bug caught by the `every_route_has_a_handler` test).
pub fn handler_of(route: &Route) -> Option<MethodRouter<AppState>> {
    Some(match (route.method, route.path) {
        ("GET", "/api/health") => get(health),
        ("POST", "/api/auth/token") => post(issue_token),
        ("GET", "/api/whoami") => get(whoami),
        ("GET", "/api/openapi.json") => get(openapi_json),
        ("GET", "/api/sites") => get(list_sites),
        ("POST", "/api/sites") => post(create_site),
        ("GET", "/api/sites/{site}") => get(site_info),
        ("GET", "/api/sites/{site}/permits") => get(list_permits),
        ("POST", "/api/sites/{site}/permits") => post(create_permit),
        ("GET", "/api/sites/{site}/permits/{permit}") => get(permit_info),
        ("POST", "/api/sites/{site}/permits/{permit}/transitions") => post(transition_permit),
        ("POST", "/api/sites/{site}/permits/{permit}/controls") => post(confirm_control),
        ("GET", "/api/sites/{site}/events") => get(events),
        ("GET", "/api/sites/{site}/stream") => get(crate::stream::stream),
        ("GET", "/api/sites/{site}/verify") => get(verify),
        ("GET", "/api/sites/{site}/verdict-map") => get(verdict_map),
        ("POST", "/api/sites/{site}/areas") => post(close_area),
        ("DELETE", "/api/sites/{site}/areas/{area}") => delete(reopen_area),
        ("POST", "/api/sites/{site}/roles") => post(grant_role),
        ("DELETE", "/api/sites/{site}/roles/{actor}/{role}") => delete(revoke_role),
        ("POST", "/api/sites/{site}/packs/activate") => post(activate_packs),
        ("POST", "/api/sites/{site}/checks") => post(check),
        _ => return None,
    })
}

async fn openapi_json() -> Json<utoipa::openapi::OpenApi> {
    Json(<crate::openapi::ApiDoc as utoipa::OpenApi>::openapi())
}

/// The API router with its tower layers (outermost first): tracing (method
/// and path only — no headers or bodies), JSON error bodies for responses
/// the layers and the router produce themselves, the request timeout and
/// the body limit.
pub fn router(state: AppState) -> Router {
    let timeout = Duration::from_secs(state.config.request_timeout_secs);
    let max_body = state.config.max_body_bytes;
    let mut by_path: BTreeMap<&'static str, MethodRouter<AppState>> = BTreeMap::new();
    for route in ROUTES {
        let Some(handler) = handler_of(route) else {
            continue;
        };
        let merged = match by_path.remove(route.path) {
            Some(existing) => existing.merge(handler),
            None => handler,
        };
        by_path.insert(route.path, merged);
    }
    by_path
        .into_iter()
        .fold(Router::new(), |router, (path, handler)| {
            router.route(path, handler)
        })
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

#[derive(Deserialize, Serialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct TokenRequest {
    username: String,
    password: String,
    label: String,
}

async fn issue_token(
    State(state): State<AppState>,
    StrictJson(req): StrictJson<TokenRequest>,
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
    StrictJson(req): StrictJson<CreateSiteRequest>,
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
    // Members only (any role, including site-admin): an outsider cannot
    // tell the site exists, read decisions or append events. A member
    // lacking the command's role still reaches it and is recorded
    // `Forbidden`. A role revoked between this check and execution is
    // still enforced by the site state itself.
    readable(state, site, &principal).await?;
    let handle = state.registry.get(site).await?;
    let recorded = handle.execute(Some(principal.actor), command).await?;
    Ok((StatusCode::CREATED, Json(recorded_view(&recorded)?)).into_response())
}

async fn create_permit(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    StrictJson(req): StrictJson<CreatePermitRequest>,
) -> Result<Response, ApiError> {
    execute(&state, &site, principal, req.into_command()?).await
}

async fn transition_permit(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, permit)): Path<(SiteId, PermitId)>,
    StrictJson(req): StrictJson<TransitionRequest>,
) -> Result<Response, ApiError> {
    execute(&state, &site, principal, req.into_command(permit)).await
}

async fn confirm_control(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, permit)): Path<(SiteId, PermitId)>,
    StrictJson(req): StrictJson<ConfirmControlRequest>,
) -> Result<Response, ApiError> {
    execute(&state, &site, principal, req.into_command(permit)).await
}

async fn close_area(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    StrictJson(req): StrictJson<CloseAreaRequest>,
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
    StrictJson(req): StrictJson<GrantRoleRequest>,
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
    StrictJson(req): StrictJson<ActivatePacksRequest>,
) -> Result<Response, ApiError> {
    execute(&state, &site, principal, req.into_command()).await
}

async fn check(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    StrictJson(req): StrictJson<CheckRequest>,
) -> Result<Response, ApiError> {
    execute(&state, &site, principal, req.into_command()?).await
}

// ---------------------------------------------------------------------------
// Read endpoints
// ---------------------------------------------------------------------------

/// Most sites `GET /api/sites` answers.
const MAX_LISTED_SITES: usize = 200;

/// A snapshot of `site` for a caller who holds at least one role there.
/// A site that does not exist and a site where the caller has no role are
/// the same `404`.
pub(crate) async fn readable(
    state: &AppState,
    site: &SiteId,
    principal: &Principal,
) -> Result<SiteSnapshot, ApiError> {
    let snapshot = state.registry.get(site).await?.snapshot().await?;
    if snapshot.state.roles.roles_of(&principal.actor).is_empty() {
        return Err(ApiError::NotFound);
    }
    Ok(snapshot)
}

fn roles_of_caller(snapshot: &SiteSnapshot, principal: &Principal) -> Vec<String> {
    snapshot
        .state
        .roles
        .roles_of(&principal.actor)
        .iter()
        .map(|r| r.as_str().to_string())
        .collect()
}

/// `GET /api/sites`: the sites where the caller holds a role (at most 200).
/// Opens every site to read its roles: acceptable for v1.
async fn list_sites(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
) -> Result<Json<Vec<SiteListItem>>, ApiError> {
    let mut out = Vec::new();
    for site in state.store.list_sites().await? {
        if out.len() >= MAX_LISTED_SITES {
            break;
        }
        // A site that cannot be served right now is left out of the list;
        // any other failure (store, replay) fails it.
        let handle = match state.registry.get(&site).await {
            Ok(handle) => handle,
            Err(RegistryError::Quarantined | RegistryError::Closed) => continue,
            Err(e) => return Err(e.into()),
        };
        let snapshot = match handle.snapshot().await {
            Ok(snapshot) => snapshot,
            Err(HandleError::Busy | HandleError::Timeout) => continue,
            Err(e) => return Err(e.into()),
        };
        let roles = roles_of_caller(&snapshot, &principal);
        if !roles.is_empty() {
            out.push(SiteListItem {
                site,
                roles_of_caller: roles,
            });
        }
    }
    Ok(Json(out))
}

async fn site_info(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
) -> Result<Json<SiteView>, ApiError> {
    let snapshot = readable(&state, &site, &principal).await?;
    Ok(Json(SiteView {
        site,
        seq: snapshot.seq,
        roles_of_caller: roles_of_caller(&snapshot, &principal),
        packs: snapshot.state.packs,
    }))
}

async fn list_permits(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
) -> Result<Json<Vec<PermitView>>, ApiError> {
    let snapshot = readable(&state, &site, &principal).await?;
    Ok(Json(
        snapshot
            .state
            .runtime
            .permits
            .permits()
            .map(PermitView::from)
            .collect(),
    ))
}

async fn permit_info(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, permit)): Path<(SiteId, PermitId)>,
) -> Result<Json<PermitView>, ApiError> {
    let snapshot = readable(&state, &site, &principal).await?;
    let found = snapshot.state.runtime.permits.get(&permit);
    Ok(Json(PermitView::from(found.ok_or(ApiError::NotFound)?)))
}

/// `GET /events?from=<seq>&limit=<n>`: events with `seq >= from`, at most
/// `limit` (default 100, at most 500). Chain verification is `/verify`'s job.
async fn events(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    ApiQuery(query): ApiQuery<EventsQuery>,
) -> Result<Json<Vec<EventView>>, ApiError> {
    let (from, limit) = query.validated()?;
    readable(&state, &site, &principal).await?;
    let stored = state
        .store
        .read_events_page(&site, from, i64::try_from(limit).unwrap_or(i64::MAX))
        .await?;
    let mut out = Vec::new();
    for e in stored {
        let body = decode(&e.payload)
            .map_err(|err| ApiError::Internal(format!("event {} undecodable: {err}", e.seq)))?;
        let event = serde_json::to_value(&body)
            .map_err(|err| ApiError::Internal(format!("event serialization: {err}")))?;
        out.push(EventView {
            seq: e.seq,
            kind: e.kind,
            recorded_at: e.recorded_at,
            hash: e.hash,
            event,
        });
    }
    Ok(Json(out))
}

/// `GET /verify`: site admins only (`403` for other roles, `404` for none).
async fn verify(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
) -> Result<Json<VerifyView>, ApiError> {
    let snapshot = readable(&state, &site, &principal).await?;
    if !snapshot.state.roles.has(&principal.actor, SITE_ADMIN) {
        return Err(ApiError::Forbidden);
    }
    let report = state.store.verify_chain(&site).await?;
    Ok(Json(VerifyView::from(report)))
}

/// `GET /verdict-map`: the advisory decision for every space of the site
/// model, from a copy of the state at the server's time. Nothing is
/// recorded per decision (spec §15.8); the request itself goes to the
/// non-chained view log.
async fn verdict_map(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    ApiQuery(query): ApiQuery<VerdictMapQuery>,
) -> Result<Json<Vec<SpaceVerdict>>, ApiError> {
    let window = query.window()?;
    let snapshot = readable(&state, &site, &principal).await?;
    let now = state.clock.now();
    let runtime = &snapshot.state.runtime;
    let map = runtime
        .model
        .spaces
        .values()
        .map(|space| SpaceVerdict {
            space: space.id.clone(),
            name: space.name.clone(),
            decision: DecisionDto::from(&runtime.check(
                &query.work_type,
                space.shape.clone(),
                window,
                now,
            )),
        })
        .collect();
    state
        .store
        .log_view(
            &site,
            &principal.actor,
            &query.work_type,
            query.start,
            query.end,
            now,
        )
        .await?;
    Ok(Json(map))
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
    open_every_site(&store, &registry).await?;
    let app = router(AppState {
        store,
        registry: registry.clone(),
        clock,
        config: cfg,
    });
    tracing::info!(addr = ?listener.local_addr().ok(), "permo server listening");
    // Live streams never end on their own: close them when the shutdown
    // begins, so draining the in-flight requests can finish.
    let streams = registry.clone();
    let shutdown = async move {
        shutdown.await;
        streams.close_streams();
    };
    let served = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await;
    registry.shutdown().await;
    drop(lock);
    tracing::info!("permo server stopped");
    served?;
    Ok(())
}

/// Opens every site at startup, one after another, so each actor's startup
/// tick applies whatever fell due while the server was down without waiting
/// for a request. A site that fails to open is logged and left to
/// [`SiteRegistry::get`]'s normal path (retried by the next request); it
/// does not stop the server.
async fn open_every_site(store: &Store, registry: &SiteRegistry) -> anyhow::Result<()> {
    for site in store.list_sites().await? {
        if let Err(error) = registry.get(&site).await {
            tracing::error!(site = %site, %error, "cannot open the site at startup");
        }
    }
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

#[cfg(test)]
mod tests {
    use super::{ROUTES, handler_of, strict_mismatch};
    use serde_json::json;

    #[test]
    fn every_route_has_a_handler() {
        for route in ROUTES {
            assert!(
                handler_of(route).is_some(),
                "{} {}",
                route.method,
                route.path
            );
        }
    }

    #[test]
    fn strict_mismatch_paths() {
        let echoed = json!({"a": {"b": 0.0, "c": null}, "l": [{"x": 1}]});
        // `0` and `0.0` are the same number; an absent key that echoes as
        // `null` is fine.
        assert_eq!(
            strict_mismatch(&json!({"a": {"b": 0}, "l": [{"x": 1.0}]}), &echoed, ""),
            None
        );
        assert_eq!(
            strict_mismatch(
                &json!({"a": {"b": 0, "now": 1}, "l": [{"x": 1}]}),
                &echoed,
                ""
            ),
            Some("a.now".into())
        );
        assert_eq!(
            strict_mismatch(
                &json!({"a": {"b": 0}, "l": [{"x": 1, "actor": "r"}]}),
                &echoed,
                ""
            ),
            Some("l[0].actor".into())
        );
        assert_eq!(
            strict_mismatch(&json!({"a": {"b": 2}, "l": [{"x": 1}]}), &echoed, ""),
            Some("a.b".into())
        );
        assert_eq!(
            strict_mismatch(&json!({"a": {"b": 0}, "l": []}), &echoed, ""),
            Some("l".into())
        );
        // Strings are not compared (normalization), but types are.
        assert_eq!(
            strict_mismatch(&json!({"s": "+00:00"}), &json!({"s": "Z"}), ""),
            None
        );
        assert_eq!(
            strict_mismatch(&json!({"s": "1"}), &json!({"s": 1}), ""),
            Some("s".into())
        );
        // A non-null value the input never gave (a serde default) is refused.
        assert_eq!(
            strict_mismatch(&json!({"a": {}, "l": [{"x": 1}]}), &echoed, ""),
            Some("a.b".into())
        );
    }
}
