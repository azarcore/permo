//! The HTTP API: router, tower layers and server lifecycle.

use std::collections::BTreeMap;
use std::future::Future;
use std::net::SocketAddr;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{
    ConnectInfo, DefaultBodyLimit, FromRequest, FromRequestParts, Path, Query, Request, State,
};
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, delete, get, post};
use axum::{Json, Router};
use futures::{FutureExt, StreamExt};
use permo_core::{
    ActivityId, ActorId, CertificateId, Clock, PermitId, RoleId, SiteId, SystemClock, SystemId,
    Timestamp, TrainingRecordId,
};
use permo_events::WindowDto;
use permo_events::dto::DecisionDto;
use permo_events::{
    AREA_AUTHORITY, Command, MemoryResolver, RoleBook, SITE_ADMIN, SignatureInput, decode,
};
use permo_mod_permits::{ActorContext, Permit, evidence_linked};
use permo_service::SiteService;
use permo_store::throttle::{LoginAttempt, UNKNOWN_IP};
use permo_store::{Principal, Store, StoreError, StoreOptions, TrainingText};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

use crate::actor::{ActorConfig, EventTime};
use crate::actor::{ActorError, HandleError, SiteSnapshot};
use crate::auth::{Authenticated, AuthenticatedToken};
use crate::config::ServerConfig;
use crate::error::{ApiError, error_body};
use crate::instance;
use crate::listener::Listener;
use crate::registry::{SiteRegistry, is_unknown_site};
use crate::views::{
    ActivatePacksRequest, AreaView, CatalogView, CheckRequest, CloseAreaRequest,
    ConfirmControlRequest, CreatePermitRequest, CreateSiteRequest, EventView, EventsQuery,
    GrantRoleRequest, MemberView, OverrideReportRow, OverrideRequest, PermitView, SiteListItem,
    SiteModelView, SiteView, SpaceVerdict, SpaceView, StatementView, TransitionRequest,
    VerdictMapQuery, VerifyView, event_json, override_report, recorded_view,
};
use crate::views::{
    ActivationPreviewRequest, ActivationPreviewView, LostRoleView, PeopleView,
    RecordTrainingRequest, TextViewer, WithdrawTrainingRequest,
};
use crate::views::{
    DefineSystemRequest, GasView, IsolationsView, JoinIsolationRequest, LockPointRequest,
    PermitAbilities, PlanIsolationRequest, RecordGasTestRequest, ReportGasRequest,
    ReportLostRequest, SignedRequest, Signing, SigningTicketRequest,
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

/// The request header a client sends with a read to see its own writes
/// through any instance: the highest event seq it has seen.
pub const MIN_SEQ_HEADER: &str = "permo-min-seq";

/// The optional `Permo-Min-Seq` header: a non-negative integer (ASCII
/// digits only), else `400 bad_request`. A read that carries it is answered
/// from state at least that recent: an instance that is behind catches up
/// from the log first (`422` if the log does not reach that seq).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MinSeq(pub Option<i64>);

impl<S: Send + Sync> FromRequestParts<S> for MinSeq {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let mut values = parts.headers.get_all(MIN_SEQ_HEADER).iter();
        let Some(value) = values.next() else {
            return Ok(MinSeq(None));
        };
        let bad = || ApiError::BadRequest("Permo-Min-Seq must be a non-negative integer".into());
        if values.next().is_some() {
            return Err(bad());
        }
        let text = value.to_str().map_err(|_| bad())?;
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad());
        }
        Ok(MinSeq(Some(text.parse().map_err(|_| bad())?)))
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
        method: "GET",
        path: "/api/ready",
    },
    Route {
        method: "POST",
        path: "/api/auth/token",
    },
    Route {
        method: "POST",
        path: "/api/auth/signing-ticket",
    },
    Route {
        method: "POST",
        path: "/api/auth/sign-out",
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
        method: "POST",
        path: "/api/sites/{site}/permits/{permit}/override",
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
        method: "GET",
        path: "/api/sites/{site}/statements",
    },
    Route {
        method: "GET",
        path: "/api/sites/{site}/overrides",
    },
    Route {
        method: "GET",
        path: "/api/sites/{site}/model",
    },
    Route {
        method: "GET",
        path: "/api/sites/{site}/areas",
    },
    Route {
        method: "GET",
        path: "/api/sites/{site}/members",
    },
    Route {
        method: "GET",
        path: "/api/sites/{site}/catalog",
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
    Route {
        method: "POST",
        path: "/api/sites/{site}/release",
    },
    Route {
        method: "GET",
        path: "/api/sites/{site}/isolations",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/systems",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/systems/{system}/retire",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/certificates",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/certificates/{certificate}/locks",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/certificates/{certificate}/verify",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/certificates/{certificate}/remove",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/certificates/{certificate}/lost",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/permits/{permit}/isolations",
    },
    Route {
        method: "DELETE",
        path: "/api/sites/{site}/permits/{permit}/isolations/{certificate}",
    },
    Route {
        method: "GET",
        path: "/api/sites/{site}/gas",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/gas-tests",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/gas-reports",
    },
    Route {
        method: "GET",
        path: "/api/sites/{site}/people",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/training",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/training/{record}/withdraw",
    },
    Route {
        method: "POST",
        path: "/api/sites/{site}/packs/activate/preview",
    },
];

/// Whether `route` executes a command (records an event). A timed-out
/// request on such a route may or may not have recorded it; on any other
/// route a timeout is just a timeout.
pub fn records_command(route: &Route) -> bool {
    matches!(route.method, "POST" | "DELETE")
        && !matches!(
            route.path,
            "/api/auth/token"
                | "/api/auth/signing-ticket"
                | "/api/auth/sign-out"
                | "/api/sites/{site}/release"
                | "/api/sites/{site}/packs/activate/preview"
        )
}

/// The handler of a [`ROUTES`] entry; `None` only for a table entry without
/// a handler (a bug caught by the `every_route_has_a_handler` test).
pub fn handler_of(route: &Route) -> Option<MethodRouter<AppState>> {
    Some(match (route.method, route.path) {
        ("GET", "/api/health") => get(health),
        ("GET", "/api/ready") => get(ready),
        ("POST", "/api/auth/token") => post(issue_token),
        ("POST", "/api/auth/signing-ticket") => post(issue_signing_ticket),
        ("POST", "/api/auth/sign-out") => post(sign_out),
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
        ("POST", "/api/sites/{site}/permits/{permit}/override") => post(override_permit),
        ("GET", "/api/sites/{site}/events") => get(events),
        ("GET", "/api/sites/{site}/stream") => get(crate::stream::stream),
        ("GET", "/api/sites/{site}/verify") => get(verify),
        ("GET", "/api/sites/{site}/verdict-map") => get(verdict_map),
        ("GET", "/api/sites/{site}/statements") => get(statements),
        ("GET", "/api/sites/{site}/overrides") => get(overrides),
        ("GET", "/api/sites/{site}/model") => get(site_model),
        ("GET", "/api/sites/{site}/areas") => get(closed_areas),
        ("GET", "/api/sites/{site}/members") => get(members),
        ("GET", "/api/sites/{site}/catalog") => get(catalog),
        ("POST", "/api/sites/{site}/areas") => post(close_area),
        ("DELETE", "/api/sites/{site}/areas/{area}") => delete(reopen_area),
        ("POST", "/api/sites/{site}/roles") => post(grant_role),
        ("DELETE", "/api/sites/{site}/roles/{actor}/{role}") => delete(revoke_role),
        ("POST", "/api/sites/{site}/packs/activate") => post(activate_packs),
        ("POST", "/api/sites/{site}/checks") => post(check),
        ("POST", "/api/sites/{site}/release") => post(release_site),
        ("GET", "/api/sites/{site}/isolations") => get(isolations),
        ("POST", "/api/sites/{site}/systems") => post(define_system),
        ("POST", "/api/sites/{site}/systems/{system}/retire") => post(retire_system),
        ("POST", "/api/sites/{site}/certificates") => post(plan_isolation),
        ("POST", "/api/sites/{site}/certificates/{certificate}/locks") => post(lock_point),
        ("POST", "/api/sites/{site}/certificates/{certificate}/verify") => post(verify_isolation),
        ("POST", "/api/sites/{site}/certificates/{certificate}/remove") => post(remove_isolation),
        ("POST", "/api/sites/{site}/certificates/{certificate}/lost") => {
            post(report_isolation_lost)
        }
        ("POST", "/api/sites/{site}/permits/{permit}/isolations") => post(join_isolation),
        ("DELETE", "/api/sites/{site}/permits/{permit}/isolations/{certificate}") => {
            delete(leave_isolation)
        }
        ("GET", "/api/sites/{site}/gas") => get(gas),
        ("POST", "/api/sites/{site}/gas-tests") => post(record_gas_test),
        ("POST", "/api/sites/{site}/gas-reports") => post(report_gas),
        ("GET", "/api/sites/{site}/people") => get(people),
        ("POST", "/api/sites/{site}/training") => post(record_training),
        ("POST", "/api/sites/{site}/training/{record}/withdraw") => post(withdraw_training),
        ("POST", "/api/sites/{site}/packs/activate/preview") => post(preview_activation),
        _ => return None,
    })
}

async fn openapi_json() -> Json<utoipa::openapi::OpenApi> {
    Json(<crate::openapi::ApiDoc as utoipa::OpenApi>::openapi())
}

/// The API router with its tower layers (outermost first): tracing (method
/// and path only — no headers or bodies), JSON error bodies for responses
/// the layers and the router produce themselves, the request timeout and
/// the body limit; per route, one of the two server-wide limits.
///
/// Every route except the live stream takes a general slot
/// (`max_concurrent_requests`) for as long as its handler runs; a request
/// waiting for one is bounded by the request timeout. The live stream
/// takes only a stream slot (`max_streams`), held until the stream ends,
/// and never waits for one: when none is free it is refused at once with
/// `503 too_many_streams`. Open streams therefore cannot starve commands
/// and reads.
pub fn router(state: AppState) -> Router {
    let timeout = Duration::from_secs(state.config.request_timeout_secs);
    let max_body = state.config.max_body_bytes;
    let permits = Arc::new(tokio::sync::Semaphore::new(
        state.config.max_concurrent_requests,
    ));
    let streams = Arc::new(tokio::sync::Semaphore::new(state.config.max_streams));
    let web_root = state.config.web_root.clone();
    // A renamed stream route would silently fall under the general limit
    // (and lose its own); pinned by the `stream_path_is_the_stream_route`
    // test as well.
    debug_assert!(
        ROUTES
            .iter()
            .any(|r| r.method == "GET" && r.path == STREAM_PATH),
        "STREAM_PATH is not a route"
    );
    let mut by_path: BTreeMap<&'static str, MethodRouter<AppState>> = BTreeMap::new();
    for route in ROUTES {
        let Some(mut handler) = handler_of(route) else {
            continue;
        };
        if records_command(route) {
            handler = handler.route_layer(axum::middleware::from_fn(mark_command));
        }
        handler = if route.path == STREAM_PATH {
            handler.route_layer(axum::middleware::from_fn_with_state(
                streams.clone(),
                limit_streams,
            ))
        } else {
            handler.route_layer(axum::middleware::from_fn_with_state(
                permits.clone(),
                limit_concurrency,
            ))
        };
        let merged = match by_path.remove(route.path) {
            Some(existing) => existing.merge(handler),
            None => handler,
        };
        by_path.insert(route.path, merged);
    }
    let routed = by_path
        .into_iter()
        .fold(Router::new(), |router, (path, handler)| {
            router.route(path, handler)
        })
        .with_state(state);
    let routed = match web_root {
        Some(root) => routed.fallback_service(web_ui(root)),
        None => routed.fallback(not_found),
    };
    routed
        .layer(RequestBodyLimitLayer::new(max_body))
        // The limit above applies; axum's own default (2 MiB) would not
        // follow the configuration.
        .layer(DefaultBodyLimit::disable())
        // 503: a timed-out request may have queued a command.
        .layer(TimeoutLayer::with_status_code(
            StatusCode::SERVICE_UNAVAILABLE,
            timeout,
        ))
        .layer(axum::middleware::from_fn(json_errors))
        .layer(TraceLayer::new_for_http())
}

/// Set (by [`mark_command`]) once a request has reached a command route.
#[derive(Clone, Default)]
struct CommandRoute(Arc<AtomicBool>);

async fn mark_command(req: Request, next: Next) -> Response {
    if let Some(flag) = req.extensions().get::<CommandRoute>() {
        flag.0.store(true, Ordering::SeqCst);
    }
    next.run(req).await
}

/// The live stream route: limited by [`limit_streams`], not by the
/// general request limit.
const STREAM_PATH: &str = "/api/sites/{site}/stream";

/// Waits for one of the server-wide general request slots and holds it
/// while the handler runs.
async fn limit_concurrency(
    State(permits): State<Arc<tokio::sync::Semaphore>>,
    req: Request,
    next: Next,
) -> Response {
    let Ok(_permit) = permits.acquire_owned().await else {
        // The semaphore is never closed.
        return ApiError::ShuttingDown.into_response();
    };
    next.run(req).await
}

/// Takes one of the server-wide stream slots without waiting (`503
/// too_many_streams` when none is free) and holds it until the response
/// body — the stream — ends or is dropped.
async fn limit_streams(
    State(streams): State<Arc<tokio::sync::Semaphore>>,
    req: Request,
    next: Next,
) -> Response {
    let Ok(permit) = streams.try_acquire_owned() else {
        return ApiError::TooManyStreams.into_response();
    };
    let (parts, body) = next.run(req).await.into_parts();
    let held = body.into_data_stream().map(move |chunk| {
        let _slot = &permit;
        chunk
    });
    Response::from_parts(parts, Body::from_stream(held))
}

/// `Content-Security-Policy` of every web UI response.
const WEB_CSP: &str = "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'";
/// `Cache-Control` of a hashed asset (its name changes with its content).
const ASSET_CACHE: &str = "public, max-age=31536000, immutable";
/// Where the build puts its content-hashed assets.
const ASSETS_PREFIX: &str = "/assets/";

/// The fallback when `web_root` is set: the built web app for every
/// non-`/api` path. Unknown `/api` paths stay a JSON `404`. Hashed assets
/// under `/assets/` are cached for a year and never fall back (a missing
/// one is a `404`); any other GET that is not a file gets `index.html`
/// (the client routes), which is revalidated on every use (`no-cache`).
/// Every response carries [`WEB_CSP`]. Only GET and HEAD are served (else
/// `405`).
///
/// These requests take no general request slot: they never touch the
/// store or a site actor, so they cannot starve the API of its slots.
/// They are bounded by the request timeout like any other request.
fn web_ui(
    root: std::path::PathBuf,
) -> impl tower::Service<
    Request,
    Response = Response,
    Error = std::convert::Infallible,
    Future = impl Send,
> + Clone
+ Send
+ Sync
+ 'static {
    use axum::http::HeaderValue;
    use tower_http::services::{ServeDir, ServeFile};
    use tower_http::set_header::SetResponseHeader;

    let csp = HeaderValue::from_static(WEB_CSP);
    let pages = SetResponseHeader::overriding(
        ServeDir::new(&root).fallback(ServeFile::new(root.join("index.html"))),
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache"),
    );
    let pages = SetResponseHeader::overriding(pages, header::CONTENT_SECURITY_POLICY, csp.clone());
    // Only a served asset may be cached; an error must not be.
    let assets = SetResponseHeader::overriding(
        ServeDir::new(root),
        header::CACHE_CONTROL,
        |resp: &Response<_>| {
            resp.status()
                .is_success()
                .then(|| HeaderValue::from_static(ASSET_CACHE))
        },
    );
    let assets = SetResponseHeader::overriding(assets, header::CONTENT_SECURITY_POLICY, csp);
    tower::service_fn(move |req: Request| {
        let path = req.uri().path();
        let api = path == "/api" || path.starts_with("/api/");
        let asset = path.starts_with(ASSETS_PREFIX);
        let (mut pages, mut assets) = (pages.clone(), assets.clone());
        async move {
            // Both services are always ready (`ServeDir`, `ServeFile`).
            Ok(if api {
                ApiError::NotFound.into_response()
            } else if asset {
                let resp = tower::Service::call(&mut assets, req).await;
                resp.map_or_else(|never| match never {}, IntoResponse::into_response)
            } else {
                let resp = tower::Service::call(&mut pages, req).await;
                resp.map_or_else(|never| match never {}, IntoResponse::into_response)
            })
        }
    })
}

async fn health() -> Json<Value> {
    Json(json!({"status": "ok"}))
}

/// `GET /api/ready`: `200 {"ready": true}`, or `503 {"ready": false,
/// "reason": "draining"}` once any site is upgraded past this instance's
/// engine (it serves nothing for that site any more): load balancers move
/// traffic to a newer instance. `/api/health` (liveness) is unaffected.
async fn ready(State(state): State<AppState>) -> Response {
    if state.registry.draining().await {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"ready": false, "reason": "draining"})),
        )
            .into_response()
    } else {
        Json(json!({"ready": true})).into_response()
    }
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

/// Longest token label, in characters.
const MAX_TOKEN_LABEL: usize = 128;

async fn issue_token(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    StrictJson(req): StrictJson<TokenRequest>,
) -> Result<Response, ApiError> {
    if req.label.chars().count() > MAX_TOKEN_LABEL {
        return Err(ApiError::InvalidInput(format!(
            "label is longer than {MAX_TOKEN_LABEL} characters"
        )));
    }
    if req.label.chars().any(char::is_control) {
        return Err(ApiError::InvalidInput(
            "label contains control characters".into(),
        ));
    }
    let now = state.clock.now();
    // Admitted (and recorded as a pending failure) before any hashing.
    let attempt = admit(&state, &req.username, &peer, now).await?;
    let verified = state
        .store
        .verify_password(&req.username, &req.password)
        .await?;
    state
        .store
        .finish_login(attempt, verified.is_some())
        .await?;
    let principal = verified.ok_or(ApiError::InvalidCredentials)?;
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

/// `POST /api/auth/sign-out`: revokes the presenting token (other tokens of
/// the account are untouched); afterwards it no longer authenticates.
async fn sign_out(
    State(state): State<AppState>,
    presented: AuthenticatedToken,
) -> Result<StatusCode, ApiError> {
    match state
        .store
        .revoke_token_by_plaintext(&presented.token, state.clock.now())
        .await
    {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(StoreError::TokenNotFound) => Err(ApiError::Unauthorized),
        Err(e) => Err(e.into()),
    }
}

/// `POST /api/auth/signing-ticket`: re-verifies the token's own account
/// password; a wrong one answers the same `401 invalid_credentials` as a
/// failed login.
async fn issue_signing_ticket(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    Authenticated(principal): Authenticated,
    // Flat and `deny_unknown_fields`, so as strict as `StrictJson` without
    // being serialisable (it carries a password).
    ApiJson(req): ApiJson<SigningTicketRequest>,
) -> Result<Response, ApiError> {
    let now = state.clock.now();
    // Counters are per account, apart from anonymous logins (ruling S19):
    // keyed by the token's own account username in the re-authentication
    // namespace, never by IP. An account that vanished since authentication
    // fails closed.
    let username = state
        .store
        .username_of(&principal.account)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    let attempt = retry_after(state.store.begin_reauth(&username, &peer, now).await?)?;
    // Database-stamped unless the test-only injected clock is in use: the
    // signature must not be later than the (database-time) command.
    let issued = match state.registry.event_time() {
        EventTime::Database => {
            state
                .store
                .issue_signing_ticket_db(&principal, &req.password)
                .await?
        }
        #[cfg(feature = "test-seams")]
        EventTime::Injected => {
            state
                .store
                .issue_signing_ticket(&principal, &req.password, now)
                .await?
        }
    };
    state.store.finish_login(attempt, issued.is_some()).await?;
    let (ticket, expires_at) = issued.ok_or(ApiError::InvalidCredentials)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({"ticket": ticket, "expires_at": expires_at})),
    )
        .into_response())
}

/// The client address of the connection (the peer `SocketAddr`; no proxy
/// header is ever trusted), or [`UNKNOWN_IP`] when the request carries none
/// (e.g. a router driven directly in tests).
struct PeerIp(String);

impl<S: Send + Sync> FromRequestParts<S> for PeerIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(PeerIp(
            parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map_or_else(
                    || UNKNOWN_IP.to_string(),
                    |ConnectInfo(addr)| addr.ip().to_canonical().to_string(),
                ),
        ))
    }
}

/// Atomically admits an attempt (recording it as a pending failure) or
/// refuses with `429 too_many_attempts` while `username` or `ip` is
/// blocked. Runs before any password hashing and answers the same whether
/// or not the username exists. `Retry-After` rounds up to whole seconds.
async fn admit(
    state: &AppState,
    username: &str,
    ip: &str,
    now: Timestamp,
) -> Result<LoginAttempt, ApiError> {
    retry_after(state.store.begin_login(username, ip, now).await?)
}

/// An admission result as a `429 too_many_attempts` when blocked.
fn retry_after(admitted: Result<LoginAttempt, chrono::Duration>) -> Result<LoginAttempt, ApiError> {
    admitted.map_err(|retry| ApiError::TooManyAttempts {
        retry_after_secs: u64::try_from((retry.num_milliseconds() + 999) / 1000)
            .unwrap_or(1)
            .max(1),
    })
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
        .await
        .map_err(create_site_error)?;
    Ok((StatusCode::CREATED, Json(json!({"seq": 1}))).into_response())
}

/// Client mistakes in a new site (TOML that does not parse or validate, a
/// site id that is not the model's, an unknown or wrong pack pin) are
/// `422 invalid_input`, logged at warn; anything else maps as usual.
fn create_site_error(e: crate::registry::RegistryError) -> ApiError {
    use crate::registry::RegistryError;
    use permo_service::ServiceError;
    use permo_store::StoreError;
    let message = match &e {
        RegistryError::Open(ServiceError::Replay(error)) => format!("invalid site: {error}"),
        RegistryError::Open(ServiceError::Store(error @ StoreError::PackNotFound { .. })) => {
            format!("invalid site: {error}")
        }
        _ => return ApiError::from(e),
    };
    tracing::warn!(%message, "site creation refused");
    ApiError::InvalidInput(message)
}

/// `POST /api/sites/{site}/release`: site admins only (`403` for other
/// roles, `404` for none). Takes the site out of quarantine; `204`, whether
/// or not it was quarantined. Membership is read from the running actor's
/// snapshot when the site is running; otherwise (quarantined, restarting
/// or idle: no running actor) by replaying the log, once the site is known
/// to exist.
async fn release_site(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
) -> Result<StatusCode, ApiError> {
    let roles = match state.registry.running(&site).await {
        Some(handle) => handle.snapshot().await?.state.roles,
        None => replayed_roles(&state, &site).await?,
    };
    if roles.roles_of(&principal.actor).is_empty() {
        return Err(ApiError::NotFound);
    }
    if !roles.has(&principal.actor, SITE_ADMIN) {
        return Err(ApiError::Forbidden);
    }
    let was_quarantined = state.registry.release(&site).await;
    tracing::info!(site = %site, actor = %principal.actor, was_quarantined, "site release requested");
    Ok(StatusCode::NO_CONTENT)
}

/// The roles of a site that has no running actor, by replaying its log
/// (`404` for a site that does not exist; nothing is replayed then).
async fn replayed_roles(state: &AppState, site: &SiteId) -> Result<RoleBook, ApiError> {
    match state.store.head(site).await {
        Ok(_) => {}
        Err(StoreError::SiteNotFound) => return Err(ApiError::NotFound),
        Err(e) => return Err(e.into()),
    }
    let opened = AssertUnwindSafe(SiteService::open(
        state.store.clone(),
        state.clock.clone(),
        site.clone(),
    ))
    .catch_unwind()
    .await
    .map_err(|_| ApiError::Internal("replaying the site panicked".into()))?;
    match opened {
        Ok(service) => Ok(service.state().roles.clone()),
        Err(e) if is_unknown_site(&e) => Err(ApiError::NotFound),
        Err(e) => Err(e.into()),
    }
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
    execute_with(state, site, principal, command, None).await
}

/// [`execute`], keeping `text` with the event, in its transaction, when the
/// command is accepted (a refused command keeps nothing).
async fn execute_with(
    state: &AppState,
    site: &SiteId,
    principal: Principal,
    command: Command,
    text: Option<TrainingText>,
) -> Result<Response, ApiError> {
    // Members only (any role, including site-admin): an outsider cannot
    // tell the site exists, read decisions or append events. A member
    // lacking the command's role still reaches it and is recorded
    // `Forbidden`. A role revoked between this check and execution is
    // still enforced by the site state itself.
    readable(state, site, &principal).await?;
    let handle = state.registry.get(site).await?;
    let recorded = handle
        .execute_with(Some(principal.actor), command, text)
        .await?;
    Ok((StatusCode::CREATED, Json(recorded_view(&recorded)?)).into_response())
}

/// Runs a signable `command` signed with the caller's signing ticket. A
/// `statement_hash` that is not 64 lowercase hex characters is
/// `422 invalid_input` and nothing is consumed or recorded. The ticket is
/// then consumed (single use, bound to the caller, 120 s) before anything
/// runs; an unknown, expired, used or other actor's ticket is
/// `401 reauthentication_required` and nothing is executed or recorded. A
/// ticket consumed here stays consumed even if the command then fails to be
/// recorded (`503 busy`, a timeout): no event, a new ticket is needed. The
/// signature names the statement for the command's action in the caller's
/// snapshot of the site's packs, with the hash the client says the signer
/// was shown (ruling S20), re-authenticated when the ticket was issued.
/// The site records `SignatureRequired` if the packs define no statement
/// for the action, and `StatementMismatch` if the hash is not that of the
/// current statement (an outdated text shown, or packs changed
/// concurrently).
async fn execute_signed(
    state: &AppState,
    site: &SiteId,
    principal: Principal,
    signed: (Command, Signing),
) -> Result<Response, ApiError> {
    execute_signed_with(state, site, principal, signed, None).await
}

/// [`execute_signed`], keeping `text` as [`execute_with`] does.
async fn execute_signed_with(
    state: &AppState,
    site: &SiteId,
    principal: Principal,
    (mut command, signing): (Command, Signing),
    text: Option<TrainingText>,
) -> Result<Response, ApiError> {
    let hash = &signing.statement_hash;
    if hash.len() != 64 || !hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(ApiError::InvalidInput(
            "statement_hash must be 64 lowercase hex characters".into(),
        ));
    }
    let snapshot = readable(state, site, &principal).await?;
    let consumed = match state.registry.event_time() {
        EventTime::Database => {
            state
                .store
                .consume_signing_ticket_db(&principal.actor, &signing.ticket)
                .await?
        }
        #[cfg(feature = "test-seams")]
        EventTime::Injected => {
            state
                .store
                .consume_signing_ticket(&principal.actor, &signing.ticket, state.clock.now())
                .await?
        }
    };
    let reauth = consumed.ok_or(ApiError::ReauthenticationRequired)?;
    let sig = command
        .signable_action()
        .and_then(|action| snapshot.state.runtime.site.packs().statement(action))
        .map(|(_, statement)| SignatureInput {
            statement_id: statement.id.clone(),
            statement_version: statement.version,
            statement_hash: signing.statement_hash.clone(),
            reauthenticated_at: reauth.at,
        });
    match command.signature_mut() {
        Some(signature) => *signature = sig,
        None => return Err(ApiError::Internal("command is not signable".into())),
    }
    execute_with(state, site, principal, command, text).await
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
    execute_signed(&state, &site, principal, req.into_command(permit)).await
}

async fn confirm_control(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, permit)): Path<(SiteId, PermitId)>,
    StrictJson(req): StrictJson<ConfirmControlRequest>,
) -> Result<Response, ApiError> {
    execute_signed(&state, &site, principal, req.into_command(permit)).await
}

/// `POST /override`: an emergency override, signed with the packs'
/// `override` statement. Whether it is allowed (role, reason, category,
/// duration, a Red verdict, the permit's state) is the site's decision,
/// recorded either way.
async fn override_permit(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, permit)): Path<(SiteId, PermitId)>,
    StrictJson(req): StrictJson<OverrideRequest>,
) -> Result<Response, ApiError> {
    execute_signed(&state, &site, principal, req.into_command(permit)).await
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
    execute_signed(&state, &site, principal, req.into_command()).await
}

async fn define_system(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    StrictJson(req): StrictJson<DefineSystemRequest>,
) -> Result<Response, ApiError> {
    execute_signed(&state, &site, principal, req.into_command()).await
}

async fn retire_system(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, system)): Path<(SiteId, SystemId)>,
    StrictJson(req): StrictJson<SignedRequest>,
) -> Result<Response, ApiError> {
    let command = Command::RetireSystem {
        system,
        signature: None,
    };
    execute_signed(&state, &site, principal, req.with(command)).await
}

async fn plan_isolation(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    StrictJson(req): StrictJson<PlanIsolationRequest>,
) -> Result<Response, ApiError> {
    execute_signed(&state, &site, principal, req.into_command()).await
}

async fn lock_point(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, certificate)): Path<(SiteId, CertificateId)>,
    StrictJson(req): StrictJson<LockPointRequest>,
) -> Result<Response, ApiError> {
    execute_signed(&state, &site, principal, req.into_command(certificate)).await
}

async fn verify_isolation(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, certificate)): Path<(SiteId, CertificateId)>,
    StrictJson(req): StrictJson<SignedRequest>,
) -> Result<Response, ApiError> {
    let command = Command::VerifyIsolation {
        certificate,
        signature: None,
    };
    execute_signed(&state, &site, principal, req.with(command)).await
}

async fn remove_isolation(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, certificate)): Path<(SiteId, CertificateId)>,
    StrictJson(req): StrictJson<SignedRequest>,
) -> Result<Response, ApiError> {
    let command = Command::RemoveIsolation {
        certificate,
        signature: None,
    };
    execute_signed(&state, &site, principal, req.with(command)).await
}

async fn report_isolation_lost(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, certificate)): Path<(SiteId, CertificateId)>,
    StrictJson(req): StrictJson<ReportLostRequest>,
) -> Result<Response, ApiError> {
    execute_signed(&state, &site, principal, req.into_command(certificate)).await
}

async fn join_isolation(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, permit)): Path<(SiteId, PermitId)>,
    StrictJson(req): StrictJson<JoinIsolationRequest>,
) -> Result<Response, ApiError> {
    execute_signed(&state, &site, principal, req.into_command(permit)).await
}

/// `DELETE /permits/{permit}/isolations/{certificate}`: leaves a
/// certificate; the signing fields go in the JSON body.
async fn leave_isolation(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, permit, certificate)): Path<(SiteId, PermitId, CertificateId)>,
    StrictJson(req): StrictJson<SignedRequest>,
) -> Result<Response, ApiError> {
    let command = Command::LeaveIsolation {
        certificate,
        permit,
        signature: None,
    };
    execute_signed(&state, &site, principal, req.with(command)).await
}

async fn record_gas_test(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    StrictJson(req): StrictJson<RecordGasTestRequest>,
) -> Result<Response, ApiError> {
    execute_signed(&state, &site, principal, req.into_command()?).await
}

async fn report_gas(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    StrictJson(req): StrictJson<ReportGasRequest>,
) -> Result<Response, ApiError> {
    execute_signed(&state, &site, principal, req.into_command()).await
}

/// `POST /training`: the certificate text is kept in the erasable store
/// with the event (accepted commands only); the event carries its salted
/// hash.
async fn record_training(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    StrictJson(req): StrictJson<RecordTrainingRequest>,
) -> Result<Response, ApiError> {
    let (command, signing, text) = req.into_command()?;
    execute_signed_with(&state, &site, principal, (command, signing), Some(text)).await
}

/// `POST /training/{record}/withdraw`: the reason is kept like a
/// certificate.
async fn withdraw_training(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path((site, record)): Path<(SiteId, TrainingRecordId)>,
    StrictJson(req): StrictJson<WithdrawTrainingRequest>,
) -> Result<Response, ApiError> {
    let (command, signing, text) = req.into_command(record)?;
    execute_signed_with(&state, &site, principal, (command, signing), Some(text)).await
}

/// `POST /packs/activate/preview` (site admins): who would lose the use of
/// a role if the packs were activated. Nothing is signed, consumed or
/// recorded. A pack that is not published is `422`, as is a set that does
/// not load.
async fn preview_activation(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    StrictJson(req): StrictJson<ActivationPreviewRequest>,
) -> Result<Json<ActivationPreviewView>, ApiError> {
    let snapshot = readable(&state, &site, &principal).await?;
    if !snapshot.state.roles.has(&principal.actor, SITE_ADMIN) {
        return Err(ApiError::Forbidden);
    }
    let mut sources = BTreeMap::new();
    for pin in &req.packs {
        match state.store.pack_sources(pin).await {
            Ok(found) => {
                sources.insert(pin.clone(), found);
            }
            Err(StoreError::PackNotFound { id, version }) => {
                return Err(ApiError::InvalidInput(format!(
                    "pack {id}@{version} is not published"
                )));
            }
            Err(e) => return Err(e.into()),
        }
    }
    let next = snapshot
        .state
        .pack_set_of(&req.packs, &MemoryResolver(sources))
        .map_err(|e| ApiError::InvalidInput(format!("the packs do not load: {e}")))?;
    let lose_roles = snapshot
        .state
        .runtime
        .roles_lost_under(&next, snapshot.state.roles.members(), state.clock.now())
        .into_iter()
        .map(|(actor, role, courses)| LostRoleView {
            actor,
            role,
            courses,
        })
        .collect();
    Ok(Json(ActivationPreviewView { lose_roles }))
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
    readable_at(state, site, principal, MinSeq(None)).await
}

/// [`readable`], from state at least as recent as `min_seq` (an instance
/// that is behind catches up from the log first).
pub(crate) async fn readable_at(
    state: &AppState,
    site: &SiteId,
    principal: &Principal,
    MinSeq(min_seq): MinSeq,
) -> Result<SiteSnapshot, ApiError> {
    let handle = state.registry.get(site).await?;
    let mut snapshot = handle.snapshot_at_least(min_seq).await?;
    if snapshot.state.roles.roles_of(&principal.actor).is_empty() {
        // A role granted through another instance a moment ago may not have
        // reached this one: catch up once and look again before answering
        // "not found".
        snapshot = match handle
            .snapshot_at_least(Some(snapshot.seq.saturating_add(1)))
            .await
        {
            Ok(fresh) => fresh,
            // Nothing newer in the log: the state is current.
            Err(HandleError::Actor(ActorError::BeyondHead { .. })) => handle.snapshot().await?,
            Err(e) => return Err(e.into()),
        };
    }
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

/// `GET /api/sites`: the running sites where the caller holds a role (at
/// most 200). Every site is opened at startup; a site that is not running
/// (it failed to open, is restarting or quarantined) is left out — this
/// endpoint never opens one. A site another instance created since this
/// one started is opened by the registry when the creation notification (or
/// the listener's reconciliation) arrives, and listed from then on.
async fn list_sites(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
) -> Result<Json<Vec<SiteListItem>>, ApiError> {
    let mut out = Vec::new();
    for handle in state.registry.running_sites().await {
        if out.len() >= MAX_LISTED_SITES {
            break;
        }
        let site = handle.site.clone();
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
    min_seq: MinSeq,
    Path(site): Path<SiteId>,
) -> Result<Json<SiteView>, ApiError> {
    let snapshot = readable_at(&state, &site, &principal, min_seq).await?;
    Ok(Json(SiteView {
        site,
        seq: snapshot.seq,
        roles_of_caller: roles_of_caller(&snapshot, &principal),
        packs: snapshot.state.packs,
    }))
}

/// The caller as the permit book sees it at `now`: its actor and its
/// roles at the site, usable or only held (as commands see it).
fn caller_context(snapshot: &SiteSnapshot, principal: &Principal, now: Timestamp) -> ActorContext {
    snapshot.state.ctx(&principal.actor, now)
}

/// The view of `p` with what `caller` may do with it at `now`.
fn permit_view(
    snapshot: &SiteSnapshot,
    caller: &ActorContext,
    p: &Permit,
    now: Timestamp,
) -> PermitView {
    let runtime = &snapshot.state.runtime;
    PermitView::new(
        p,
        runtime.isolations(),
        PermitAbilities {
            allowed_transitions: runtime.allowed_transitions(caller, &p.id, now),
            can_override: runtime.can_override(caller, &p.id, now),
            can_confirm: runtime.confirmable_controls(caller, &p.id, now),
            can_join: runtime.joinable_certificates(caller, &p.id),
            can_leave: runtime.leavable_certificates(caller, &p.id),
            override_blocked: runtime.override_blocked(caller, &p.id, now),
            blocked: runtime.blocked_transitions(caller, &p.id, now),
            evidence_kinds: p
                .controls
                .iter()
                .map(|c| &c.control.kind)
                .filter(|k| evidence_linked(runtime.site.packs(), k))
                .cloned()
                .collect(),
            evidence: runtime.gas_evidence(&p.id, now),
        },
    )
}

/// `GET /gas`: the gases, every leaf space's atmosphere, tests and reports.
async fn gas(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    min_seq: MinSeq,
    Path(site): Path<SiteId>,
) -> Result<Json<GasView>, ApiError> {
    let snapshot = readable_at(&state, &site, &principal, min_seq).await?;
    let runtime = &snapshot.state.runtime;
    Ok(Json(GasView::new(
        runtime.gas(),
        &runtime.model,
        runtime.site.packs(),
        state.clock.now(),
    )))
}

/// `GET /people`: the courses of the active packs and everyone with a role
/// or a training record, with their roles' usability and their records
/// (texts from the erasable store; null once erased, and shown only to the
/// record's subject, competency assessors and site admins). Names never come
/// from, nor go into, the event log.
async fn people(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    min_seq: MinSeq,
    Path(site): Path<SiteId>,
) -> Result<Json<PeopleView>, ApiError> {
    let snapshot = readable_at(&state, &site, &principal, min_seq).await?;
    let names = state
        .store
        .actor_names(&PeopleView::actors(&snapshot.state))
        .await?;
    let texts = state.store.training_texts(&site).await?;
    let viewer = TextViewer::of(&snapshot.state, &principal.actor);
    Ok(Json(PeopleView::new(
        &snapshot.state,
        &names,
        &texts,
        &viewer,
        state.clock.now(),
    )))
}

/// `GET /isolations`: every system and isolation certificate of the site.
async fn isolations(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    min_seq: MinSeq,
    Path(site): Path<SiteId>,
) -> Result<Json<IsolationsView>, ApiError> {
    let snapshot = readable_at(&state, &site, &principal, min_seq).await?;
    Ok(Json(IsolationsView::new(
        snapshot.state.runtime.isolations(),
    )))
}

async fn list_permits(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    min_seq: MinSeq,
    Path(site): Path<SiteId>,
) -> Result<Json<Vec<PermitView>>, ApiError> {
    let snapshot = readable_at(&state, &site, &principal, min_seq).await?;
    let now = state.clock.now();
    let caller = caller_context(&snapshot, &principal, now);
    Ok(Json(
        snapshot
            .state
            .runtime
            .permits
            .permits()
            .map(|p| permit_view(&snapshot, &caller, p, now))
            .collect(),
    ))
}

async fn permit_info(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    min_seq: MinSeq,
    Path((site, permit)): Path<(SiteId, PermitId)>,
) -> Result<Json<PermitView>, ApiError> {
    let snapshot = readable_at(&state, &site, &principal, min_seq).await?;
    let now = state.clock.now();
    let caller = caller_context(&snapshot, &principal, now);
    let found = snapshot
        .state
        .runtime
        .permits
        .get(&permit)
        .ok_or(ApiError::NotFound)?;
    Ok(Json(permit_view(&snapshot, &caller, found, now)))
}

/// `GET /statements`: the statement a signature of each action names, from
/// the site's active packs, so a client can show the text before signing.
async fn statements(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    min_seq: MinSeq,
    Path(site): Path<SiteId>,
) -> Result<Json<Vec<StatementView>>, ApiError> {
    let snapshot = readable_at(&state, &site, &principal, min_seq).await?;
    Ok(Json(
        snapshot
            .state
            .runtime
            .site
            .packs()
            .statements()
            .into_iter()
            .map(|(pack, s)| StatementView::new(pack, s))
            .collect(),
    ))
}

/// `GET /overrides`: every override of the site's permits, current and
/// past, from the site state. Site admins and area authorities only (`403`
/// for other roles, `404` for none).
async fn overrides(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    min_seq: MinSeq,
    Path(site): Path<SiteId>,
) -> Result<Json<Vec<OverrideReportRow>>, ApiError> {
    let snapshot = readable_at(&state, &site, &principal, min_seq).await?;
    let roles = &snapshot.state.roles;
    if !(roles.has(&principal.actor, SITE_ADMIN) || roles.has(&principal.actor, AREA_AUTHORITY)) {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(override_report(
        snapshot.state.runtime.permits.permits(),
    )))
}

/// `GET /model`: the site's building model (every space, in id order).
async fn site_model(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    min_seq: MinSeq,
    Path(site): Path<SiteId>,
) -> Result<Json<SiteModelView>, ApiError> {
    let snapshot = readable_at(&state, &site, &principal, min_seq).await?;
    let model = &snapshot.state.runtime.model;
    Ok(Json(SiteModelView {
        site,
        name: model.name.clone(),
        seq: snapshot.seq,
        spaces: model
            .spaces
            .values()
            .map(|s| SpaceView {
                id: s.id.clone(),
                name: s.name.clone(),
                parent: s.parent.clone(),
                level: s.level,
                tags: s.tags.iter().cloned().collect(),
                shape: s.shape.clone(),
            })
            .collect(),
    }))
}

/// `GET /areas`: the areas closed and not yet reopened (an ended window
/// is still listed; the window says when it applies), in area-id order.
async fn closed_areas(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    min_seq: MinSeq,
    Path(site): Path<SiteId>,
) -> Result<Json<Vec<AreaView>>, ApiError> {
    let snapshot = readable_at(&state, &site, &principal, min_seq).await?;
    Ok(Json(
        snapshot
            .state
            .runtime
            .closed_areas()
            .into_iter()
            .map(|(area, label, volume, window)| AreaView {
                area,
                label,
                volume,
                window: WindowDto::from(&window),
            })
            .collect(),
    ))
}

/// `GET /members`: every actor holding a role at the site, in actor-id
/// order, with its display name from the store (null when it has none or
/// was erased). Names never come from, nor go into, the event log.
async fn members(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    min_seq: MinSeq,
    Path(site): Path<SiteId>,
) -> Result<Json<Vec<MemberView>>, ApiError> {
    let snapshot = readable_at(&state, &site, &principal, min_seq).await?;
    let roles = &snapshot.state.roles;
    let ids: Vec<ActorId> = roles.members().map(|(actor, _)| actor.clone()).collect();
    let mut names = state.store.actor_names(&ids).await?;
    Ok(Json(
        roles
            .members()
            .map(|(actor, held)| MemberView {
                actor: actor.clone(),
                name: names.remove(actor).flatten(),
                roles: held.iter().map(|r| r.as_str().to_string()).collect(),
            })
            .collect(),
    ))
}

/// `GET /catalog`: the work types, permit types, control kinds and
/// override rules of the site's active packs.
async fn catalog(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    min_seq: MinSeq,
    Path(site): Path<SiteId>,
) -> Result<Json<CatalogView>, ApiError> {
    let snapshot = readable_at(&state, &site, &principal, min_seq).await?;
    Ok(Json(CatalogView::new(
        snapshot.seq,
        snapshot.state.runtime.site.packs(),
    )))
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
        let event = event_json(&body)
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
    let (report, bodies) = state.store.verify_chain_bodies(&site).await?;
    // A build unable to plan the log (unknown engine, ...) keeps the chain
    // verdict and withholds the segment list with the reason; any other
    // planning error is a failure.
    let plan = permo_events::replay_plan(&bodies);
    if let Err(e) = &plan
        && !e.is_inability()
    {
        return Err(ApiError::Internal(format!("verify: segments: {e} ({e:?})")));
    }
    Ok(Json(VerifyView::new(report, plan)))
}

/// `GET /verdict-map`: the advisory decision for every space of the site
/// model, from a copy of the state at the server's time. Nothing is
/// recorded per decision (spec §15.8); the request itself goes to the
/// non-chained view log.
async fn verdict_map(
    State(state): State<AppState>,
    Authenticated(principal): Authenticated,
    min_seq: MinSeq,
    Path(site): Path<SiteId>,
    ApiQuery(query): ApiQuery<VerdictMapQuery>,
) -> Result<Json<Vec<SpaceVerdict>>, ApiError> {
    let window = query.window()?;
    let snapshot = readable_at(&state, &site, &principal, min_seq).await?;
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
/// unknown method) the JSON error body. Handler errors are JSON already. A
/// timeout says a command may have been recorded only on a command route
/// the request had reached ([`records_command`]).
async fn json_errors(mut req: Request, next: Next) -> Response {
    let command = CommandRoute::default();
    req.extensions_mut().insert(command.clone());
    let resp = next.run(req).await;
    let reached_command = command.0.load(Ordering::SeqCst);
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
        StatusCode::SERVICE_UNAVAILABLE | StatusCode::REQUEST_TIMEOUT if reached_command => (
            "timeout",
            "the request timed out; a command it carried may or may not have been recorded",
        ),
        StatusCode::SERVICE_UNAVAILABLE | StatusCode::REQUEST_TIMEOUT => {
            ("timeout", "the request timed out")
        }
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

/// How long a client may take to send a request's headers (HTTP/1.1).
const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// How long stopping the site actors may take once connections are closed.
const ACTOR_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);
/// How long startup waits for the `LISTEN` connection's first attempt.
const LISTENER_START_WAIT: Duration = Duration::from_secs(5);

/// Runs the server on `listener` until `shutdown` completes, as one of any
/// number of instances sharing the database.
///
/// Startup, in this order: connect (a main pool and a writer pool of
/// `writer_max_connections`); take the shared instance lock (refused while
/// an old single-instance server holds it exclusively); migrate (concurrent
/// first starts serialise on sqlx's own lock); check the clock against the
/// database's (refuse above 30 s, warn above 2 s, then hourly); refuse when
/// a live peer runs another engine version; register this instance (and
/// heartbeat every 10 s); open every site; start the `LISTEN` task; serve.
/// Then, at shutdown: drain in-flight connections (for at most
/// `shutdown_grace_secs`; the rest are abandoned), stop the `LISTEN` task,
/// stop every site actor (for at most 10 s; abandoned actors are logged,
/// and the instance lock is then kept until the process exits: an abandoned
/// actor may still write, so no old single-instance server may start
/// meanwhile) and deregister the instance. A client that does not finish
/// sending its request headers within 10 s is disconnected.
pub async fn serve_on(
    listener: tokio::net::TcpListener,
    cfg: ServerConfig,
    clock: Arc<dyn Clock>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    serve_inner(listener, cfg, clock, EventTime::Database, shutdown).await
}

/// [`serve_on`] with the source of command times chosen (feature
/// `test-seams`, enabled only by dev-dependencies: production builds do not
/// have it). Production is `EventTime::Database` (that is [`serve_on`]);
/// **test-only** `EventTime::Injected` stamps commands from `clock` (a `ManualClock`
/// the test moves) and skips the clock check, since such a clock is
/// deliberately far from the database's.
#[cfg(feature = "test-seams")]
pub async fn serve_on_with(
    listener: tokio::net::TcpListener,
    cfg: ServerConfig,
    clock: Arc<dyn Clock>,
    event_time: EventTime,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    serve_inner(listener, cfg, clock, event_time, shutdown).await
}

async fn serve_inner(
    listener: tokio::net::TcpListener,
    cfg: ServerConfig,
    clock: Arc<dyn Clock>,
    event_time: EventTime,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    let store = Store::connect_with(
        &cfg.database_url,
        StoreOptions {
            writer_max_connections: u32::try_from(cfg.writer_max_connections).unwrap_or(u32::MAX),
            ..StoreOptions::default()
        },
    )
    .await?;
    // The instance lock, the migrations and `LISTEN` need direct
    // connections (session-level advisory locks do not survive a
    // transaction-mode pooler): all three go to `listen_url()`.
    // Lock before migrating: an old single-instance server touches nothing.
    let lock = match Store::acquire_instance_lock_at(cfg.listen_url().to_string()).await {
        Ok(lock) => lock,
        Err(error @ StoreError::InstanceLocked) => {
            return Err(anyhow::Error::new(error).context(
                "an old single-instance Permo server is running against this database; \
                 stop it before starting multi-instance servers",
            ));
        }
        Err(error) => return Err(error.into()),
    };
    if event_time == EventTime::Database {
        instance::check_clock_at_startup(&store, clock.as_ref()).await?;
    }
    // Checks before migrations: a build that must refuse (another engine
    // version is running) changes nothing. A fresh database has no
    // `instances` table yet: it is migrated first.
    let instance_id = instance::new_instance_id()?;
    let registered_early = store.instances_table_exists().await?;
    if registered_early {
        instance::register_checked(&store, &instance_id).await?;
    }
    let migrated = Store::migrate_at(cfg.listen_url().to_string()).await;
    if migrated.is_err() && registered_early {
        let _ = store.deregister_instance(&instance_id).await;
    }
    migrated?;
    if !registered_early {
        instance::register_checked(&store, &instance_id).await?;
    }
    serve_registered(
        listener,
        cfg,
        clock,
        event_time,
        shutdown,
        &store,
        &instance_id,
        lock,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn serve_registered(
    listener: tokio::net::TcpListener,
    cfg: ServerConfig,
    clock: Arc<dyn Clock>,
    event_time: EventTime,
    shutdown: impl Future<Output = ()> + Send + 'static,
    store: &Store,
    instance_id: &str,
    lock: permo_store::InstanceLock,
) -> anyhow::Result<()> {
    let (upkeep_stop, upkeep_stopped) = tokio::sync::watch::channel(false);
    let fence = Arc::new(AtomicBool::new(false));
    let upkeep = instance::spawn_upkeep(
        store.clone(),
        clock.clone(),
        instance::Upkeep {
            instance: instance_id.to_string(),
            clock_check: event_time == EventTime::Database,
            lock,
            lock_url: cfg.listen_url().to_string(),
            fence: fence.clone(),
        },
        upkeep_stopped,
    );
    let registry = SiteRegistry::new(
        store.clone(),
        clock.clone(),
        ActorConfig {
            channel_capacity: cfg.site_channel_capacity,
            tick_interval: Duration::from_secs(cfg.tick_interval_secs),
            event_time,
            fence: Some(fence),
            ..ActorConfig::default()
        },
    );
    let opened = open_every_site(store, &registry).await;
    let (listening, ready) = Listener::start(cfg.listen_url().to_string(), registry.clone());
    if opened.is_ok() {
        // Not for long: a listener that cannot connect keeps retrying in
        // the background (reads with `Permo-Min-Seq` and every write still
        // catch up on their own).
        let _ = tokio::time::timeout(LISTENER_START_WAIT, ready).await;
    }
    let grace = Duration::from_secs(cfg.shutdown_grace_secs);
    let app = router(AppState {
        store: store.clone(),
        registry: registry.clone(),
        clock,
        config: cfg,
    });
    let served = match opened {
        Ok(()) => {
            tracing::info!(addr = ?listener.local_addr().ok(), instance = instance_id, "permo server listening");
            // Live streams never end on their own: close them when the
            // shutdown begins, so draining the in-flight requests can
            // finish.
            let streams = registry.clone();
            let shutdown = async move {
                shutdown.await;
                streams.close_streams();
            };
            serve_connections(listener, app, grace, shutdown).await;
            Ok(())
        }
        Err(error) => Err(error),
    };
    listening.stop().await;
    let abandoned = registry.shutdown_within(ACTOR_SHUTDOWN_TIMEOUT).await;
    upkeep_stop.send_replace(true);
    let lock = upkeep.await.ok();
    if abandoned.is_empty() {
        if let Err(error) = store.deregister_instance(instance_id).await {
            tracing::warn!(%error, "cannot deregister the instance");
        }
        drop(lock);
    } else {
        let sites: Vec<String> = abandoned.iter().map(|s| s.as_str().to_string()).collect();
        tracing::error!(
            ?sites,
            "site actors did not stop in time; abandoned — keeping the instance lock and registration until the process exits"
        );
        // Never released by this process: its session ends with the process.
        std::mem::forget(lock);
    }
    tracing::info!("permo server stopped");
    served
}

/// Accepts HTTP/1.1 connections on `listener` and serves `app` until
/// `shutdown` completes; then stops accepting, asks every connection to
/// finish its current request, and waits at most `grace` before abandoning
/// (aborting) the connections still open.
async fn serve_connections(
    listener: tokio::net::TcpListener,
    app: Router,
    grace: Duration,
    shutdown: impl Future<Output = ()>,
) {
    use hyper_util::rt::{TokioIo, TokioTimer};
    use hyper_util::server::graceful::GracefulShutdown;

    let mut builder = hyper::server::conn::http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_READ_TIMEOUT);
    let graceful = GracefulShutdown::new();
    let mut connections = tokio::task::JoinSet::new();
    let mut shutdown = std::pin::pin!(shutdown);
    loop {
        let accepted = tokio::select! {
            () = &mut shutdown => break,
            accepted = listener.accept() => accepted,
        };
        while connections.try_join_next().is_some() {}
        let stream = match accepted {
            Ok((stream, peer)) => (stream, peer),
            Err(error) => {
                // E.g. out of file descriptors: back off instead of spinning.
                tracing::error!(%error, "accepting a connection failed");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let (stream, peer) = stream;
        // The handlers see the connection's peer address (`ConnectInfo`).
        let app = app.clone();
        let service =
            hyper::service::service_fn(move |mut req: hyper::Request<hyper::body::Incoming>| {
                req.extensions_mut().insert(ConnectInfo(peer));
                let mut app = app.clone();
                async move { tower::Service::call(&mut app, req).await }
            });
        let conn = builder.serve_connection(TokioIo::new(stream), service);
        let conn = graceful.watch(conn);
        connections.spawn(async move {
            if let Err(error) = conn.await {
                tracing::debug!(%error, "connection ended with an error");
            }
        });
    }
    drop(listener);
    tokio::select! {
        () = graceful.shutdown() => {}
        () = tokio::time::sleep(grace) => {
            tracing::warn!(
                abandoned = connections.len(),
                "connections still open after the shutdown grace period; abandoned"
            );
        }
    }
    connections.abort_all();
}

/// Opens every site at startup, one after another, so each actor's startup
/// tick applies whatever fell due while the server was down without waiting
/// for a request. A site that fails to open — including one whose replay
/// panics — is logged and left to [`SiteRegistry::get`]'s normal path
/// (retried by the next request, toward quarantine); it does not stop the
/// server.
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
    use super::{ROUTES, STREAM_PATH, handler_of, strict_mismatch};
    use serde_json::json;

    /// The stream limit is attached by path: `STREAM_PATH` must name the
    /// live stream route, or streams would fall under the general limit.
    #[test]
    fn stream_path_is_the_stream_route() {
        let streams: Vec<_> = ROUTES
            .iter()
            .filter(|r| r.path.ends_with("/stream"))
            .map(|r| (r.method, r.path))
            .collect();
        assert_eq!(streams, [("GET", STREAM_PATH)]);
    }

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
