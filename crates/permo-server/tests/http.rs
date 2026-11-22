#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::response::IntoResponse;
use chrono::{TimeZone, Utc};
use permo_core::{ActorId, Clock, ManualClock, Timestamp};
use permo_events::CommandRejected;
use permo_server::{
    ActorConfig, ApiError, AppState, ConfigError, HandleError, ServerConfig, SiteRegistry, router,
    serve_on,
};
use permo_store::Store;
use serde_json::{Value, json};
use sqlx::ConnectOptions;
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery";

fn at(h: u32, m: u32) -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 23, h, m, 0).unwrap()
}

/// A store with actor `alice` holding the login `alice`.
async fn store_of(pool: PgPool) -> Store {
    sqlx::query("INSERT INTO actors (actor_id, display_name, created_at) VALUES ($1, $1, $2)")
        .bind("alice")
        .bind(at(6, 0))
        .execute(&pool)
        .await
        .unwrap();
    let store = Store::from_pool(pool);
    store
        .create_account(&ActorId::new("alice"), "alice", PASSWORD, at(6, 0))
        .await
        .unwrap();
    store
}

fn config() -> ServerConfig {
    ServerConfig::from_toml("database_url = \"postgres://unused\"", &BTreeMap::new()).unwrap()
}

async fn app(pool: PgPool) -> Router {
    let store = store_of(pool).await;
    let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(at(7, 0)));
    let registry = SiteRegistry::new(store.clone(), clock.clone(), ActorConfig::default());
    router(AppState {
        store,
        registry,
        clock,
        config: config(),
    })
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let body = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| panic!("not JSON: {}", String::from_utf8_lossy(&bytes)));
    (status, body)
}

fn get(uri: &str, auth: Option<&str>) -> Request<Body> {
    let mut req = Request::get(uri);
    if let Some(auth) = auth {
        req = req.header(header::AUTHORIZATION, auth);
    }
    req.body(Body::empty()).unwrap()
}

fn post_json(uri: &str, body: &Value) -> Request<Body> {
    Request::post(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn login(app: &Router, username: &str, password: &str) -> (StatusCode, Value) {
    send(
        app,
        post_json(
            "/api/auth/token",
            &json!({"username": username, "password": password, "label": "laptop"}),
        ),
    )
    .await
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn health_ok(pool: PgPool) {
    let app = app(pool).await;
    let (status, body) = send(&app, get("/api/health", None)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"status": "ok"}));
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn login_issues_token_and_whoami_works(pool: PgPool) {
    let app = app(pool).await;
    let (status, body) = login(&app, "alice", PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let token = body["token"].as_str().unwrap();
    assert!(token.starts_with("pm_"));
    assert!(body["token_id"].as_str().unwrap().starts_with("tok_"));

    let (status, who) = send(&app, get("/api/whoami", Some(&format!("Bearer {token}")))).await;
    assert_eq!(status, StatusCode::OK, "{who}");
    assert_eq!(who["actor"], "alice");
    assert!(who["account"].as_str().unwrap().starts_with("acc_"));
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn missing_or_bad_token_401(pool: PgPool) {
    let app = app(pool).await;
    let (_, body) = login(&app, "alice", PASSWORD).await;
    let token = body["token"].as_str().unwrap().to_string();

    let bad = [
        None,
        Some("Bearer pm_bogus".to_string()),
        Some(format!("bearer {token}")),
        Some(format!("Bearer  {token}")),
        Some(format!("Bearer {token} ")),
        Some(format!("Basic {token}")),
        Some(token.clone()),
        Some("Bearer ".to_string()),
    ];
    for auth in bad {
        let (status, body) = send(&app, get("/api/whoami", auth.as_deref())).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{auth:?}");
        assert_eq!(body["error"], "unauthorized", "{auth:?}");
        assert!(body["message"].is_string());
    }
    // Two Authorization headers are refused too.
    let req = Request::get("/api/whoami")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&app, req).await.0, StatusCode::UNAUTHORIZED);
    // The well-formed header works.
    let ok = send(&app, get("/api/whoami", Some(&format!("Bearer {token}")))).await;
    assert_eq!(ok.0, StatusCode::OK);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn wrong_password_401_generic_message(pool: PgPool) {
    let app = app(pool).await;
    let wrong = login(&app, "alice", "not the password at all").await;
    let unknown = login(&app, "mallory", PASSWORD).await;
    assert_eq!(wrong.0, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong.1["error"], "invalid_credentials");
    assert_eq!(
        wrong, unknown,
        "unknown user and wrong password must look alike"
    );
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn login_rejects_bad_json_422(pool: PgPool) {
    let app = app(pool).await;
    let extra = json!({"username": "alice", "password": PASSWORD, "label": "x", "actor": "root"});
    let (status, body) = send(&app, post_json("/api/auth/token", &extra)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"], "invalid_input");

    let req = Request::post("/api/auth/token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{not json"))
        .unwrap();
    let (status, body) = send(&app, req).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"], "invalid_input");
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn body_limit_413(pool: PgPool) {
    let app = app(pool).await;
    let big = vec![b' '; 1024 * 1024 + 1];
    // Declared length over the limit.
    let req = Request::post("/api/auth/token")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CONTENT_LENGTH, big.len())
        .body(Body::from(big.clone()))
        .unwrap();
    let (status, body) = send(&app, req).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["error"], "payload_too_large");
    // Streamed without a declared length.
    let stream = futures::stream::iter(vec![Ok::<_, std::io::Error>(big)]);
    let req = Request::post("/api/auth/token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from_stream(stream))
        .unwrap();
    let (status, body) = send(&app, req).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["error"], "payload_too_large");
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn unknown_route_404_json(pool: PgPool) {
    let app = app(pool).await;
    let (status, body) = send(&app, get("/api/nowhere", None)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "not_found");
}

async fn error_parts(e: ApiError) -> (StatusCode, Option<String>, Value) {
    let resp = e.into_response();
    let status = resp.status();
    let retry = resp
        .headers()
        .get(header::RETRY_AFTER)
        .map(|v| v.to_str().unwrap().to_string());
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, retry, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn api_error_status_mapping() {
    let (s, retry, b) = error_parts(ApiError::from(HandleError::Busy)).await;
    assert_eq!(
        (s, retry.as_deref()),
        (StatusCode::SERVICE_UNAVAILABLE, Some("1"))
    );
    assert_eq!(b["error"], "busy");
    for e in [HandleError::Stopped, HandleError::Timeout] {
        let (s, _, b) = error_parts(ApiError::from(e)).await;
        assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
        assert!(
            b["message"].as_str().unwrap().contains("may or may not"),
            "{b}"
        );
    }
    let rejected = |r| ApiError::from(permo_service::ServiceError::Rejected(r));
    for r in [
        CommandRejected::InvalidInput { reason: "x".into() },
        CommandRejected::Unrecordable { reason: "x".into() },
        CommandRejected::FutureTime {
            now: at(8, 0),
            server: at(7, 0),
        },
        CommandRejected::TimeWentBackwards {
            last: at(8, 0),
            now: at(7, 0),
        },
    ] {
        assert_eq!(
            error_parts(rejected(r)).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    let (s, _, b) = error_parts(ApiError::from(permo_service::ServiceError::Conflict)).await;
    assert_eq!(
        (s, b["error"].as_str()),
        (StatusCode::CONFLICT, Some("conflict"))
    );
    let (s, _, b) = error_parts(ApiError::from(permo_service::ServiceError::UnknownActor(
        ActorId::new("ghost"),
    )))
    .await;
    assert_eq!(
        (s, b["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("unknown_actor"))
    );
    let (s, _, b) = error_parts(ApiError::from(permo_server::RegistryError::Quarantined)).await;
    assert_eq!(
        (s, b["error"].as_str()),
        (StatusCode::SERVICE_UNAVAILABLE, Some("quarantined"))
    );
    let (s, _, b) = error_parts(ApiError::from(permo_server::RegistryError::Closed)).await;
    assert_eq!(
        (s, b["error"].as_str()),
        (StatusCode::SERVICE_UNAVAILABLE, Some("shutting_down"))
    );
    let (s, _, b) = error_parts(ApiError::from(permo_server::RegistryError::UnknownSite)).await;
    assert_eq!(
        (s, b["error"].as_str()),
        (StatusCode::NOT_FOUND, Some("not_found"))
    );
    // Store errors never leak their details.
    let (s, _, b) = error_parts(ApiError::from(permo_store::StoreError::Crypto(
        "SELECT secret".into(),
    )))
    .await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(b["error"], "internal");
    assert!(!b.to_string().contains("SELECT"));
    assert_eq!(
        error_parts(ApiError::Forbidden).await.0,
        StatusCode::FORBIDDEN
    );
}

#[test]
fn config_env_overrides_file() {
    let file = r#"
        bind = "0.0.0.0:9000"
        database_url = "postgres://file"
        tick_interval_secs = 5
    "#;
    let cfg = ServerConfig::from_toml(file, &BTreeMap::new()).unwrap();
    assert_eq!(cfg.bind, "0.0.0.0:9000".parse().unwrap());
    assert_eq!(cfg.database_url, "postgres://file");
    assert_eq!(cfg.tick_interval_secs, 5);
    // Defaults for what the file leaves out.
    assert_eq!(cfg.request_timeout_secs, 10);
    assert_eq!(cfg.site_channel_capacity, 256);
    assert_eq!(cfg.max_body_bytes, 1024 * 1024);

    let env: BTreeMap<String, String> = [
        ("PERMO_BIND", "127.0.0.1:1234"),
        ("PERMO_DATABASE_URL", "postgres://env"),
        ("PERMO_TICK_INTERVAL_SECS", "7"),
        ("PERMO_REQUEST_TIMEOUT_SECS", "3"),
        ("PERMO_SITE_CHANNEL_CAPACITY", "8"),
        ("PERMO_MAX_BODY_BYTES", "4096"),
        ("UNRELATED", "x"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let cfg = ServerConfig::from_toml(file, &env).unwrap();
    assert_eq!(cfg.bind, "127.0.0.1:1234".parse().unwrap());
    assert_eq!(cfg.database_url, "postgres://env");
    assert_eq!(cfg.tick_interval_secs, 7);
    assert_eq!(cfg.request_timeout_secs, 3);
    assert_eq!(cfg.site_channel_capacity, 8);
    assert_eq!(cfg.max_body_bytes, 4096);

    // Defaults: bind 127.0.0.1:8480; the database URL may come from env alone.
    let only_env: BTreeMap<String, String> = [(
        "PERMO_DATABASE_URL".to_string(),
        "postgres://env".to_string(),
    )]
    .into();
    let cfg = ServerConfig::from_toml("", &only_env).unwrap();
    assert_eq!(cfg.bind, "127.0.0.1:8480".parse().unwrap());
    assert_eq!(cfg.tick_interval_secs, 30);

    // Fail closed: no database URL, unparsable or zero values.
    assert!(matches!(
        ServerConfig::from_toml("", &BTreeMap::new()),
        Err(ConfigError::Missing(_))
    ));
    let bad: BTreeMap<String, String> =
        [("PERMO_TICK_INTERVAL_SECS".to_string(), "soon".to_string())].into();
    assert!(matches!(
        ServerConfig::from_toml(file, &bad),
        Err(ConfigError::Env { .. })
    ));
    assert!(matches!(
        ServerConfig::from_toml(
            "database_url = \"x\"\nrequest_timeout_secs = 0",
            &BTreeMap::new()
        ),
        Err(ConfigError::Invalid { .. })
    ));
    // The database URL (it may hold a password) is not printed.
    assert!(!format!("{cfg:?}").contains("postgres://env"));
}

#[test]
fn config_rejects_unknown_keys() {
    let err = ServerConfig::from_toml(
        "database_url = \"postgres://x\"\nbind_addr = \"0.0.0.0:1\"",
        &BTreeMap::new(),
    )
    .unwrap_err();
    assert!(matches!(err, ConfigError::Toml(_)), "{err}");
}

/// Sends one HTTP/1.1 request and returns the raw response text.
async fn raw_http(addr: std::net::SocketAddr, request: &str) -> String {
    let mut conn = tokio::net::TcpStream::connect(addr).await.unwrap();
    conn.write_all(request.as_bytes()).await.unwrap();
    let mut out = String::new();
    conn.read_to_string(&mut out).await.unwrap();
    out
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn serve_on_serves_and_refuses_second_instance(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let url = opts.to_url_lossy().to_string();
    let cfg = ServerConfig::from_toml(
        "",
        &BTreeMap::from([("PERMO_DATABASE_URL".to_string(), url)]),
    )
    .unwrap();
    let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(at(7, 0)));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(serve_on(listener, cfg.clone(), clock.clone(), async {
        let _ = stopped.await;
    }));

    let mut response = String::new();
    for _ in 0..100 {
        response = raw_http(
            addr,
            "GET /api/health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
        )
        .await;
        if !response.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.contains(r#"{"status":"ok"}"#), "{response}");

    // A second instance against the same database is refused.
    let second = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let refused = serve_on(second, cfg, clock, std::future::pending()).await;
    let err = refused.unwrap_err();
    assert!(
        matches!(
            err.downcast_ref::<permo_store::StoreError>(),
            Some(permo_store::StoreError::InstanceLocked)
        ),
        "{err:#}"
    );

    stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}
