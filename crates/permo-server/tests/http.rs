#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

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
    ActorConfig, ApiError, AppState, ConfigError, EventTime, HandleError, ServerConfig,
    SiteRegistry, router, serve_on_with,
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
    ServerConfig::from_toml(
        "database_url = \"postgres://unused\"\nrequest_timeout_secs = 30",
        &BTreeMap::new(),
    )
    .unwrap()
}

async fn app(pool: PgPool) -> Router {
    let store = store_of(pool).await;
    let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(at(7, 0)));
    let registry = SiteRegistry::new(
        store.clone(),
        clock.clone(),
        ActorConfig::with_injected_time(),
    );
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
async fn ready_ok_without_authentication(pool: PgPool) {
    let app = app(pool).await;
    let (status, body) = send(&app, get("/api/ready", None)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"ready": true}));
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
    let (s, _, b) = error_parts(ApiError::from(permo_service::ServiceError::OutcomeUnknown(
        permo_store::StoreError::Crypto("SELECT secret".into()),
    )))
    .await;
    assert_eq!(
        (s, b["error"].as_str()),
        (StatusCode::SERVICE_UNAVAILABLE, Some("outcome_unknown"))
    );
    assert!(!b.to_string().contains("SELECT"), "{b}");
    assert!(b["message"].as_str().unwrap().contains("may or may not"));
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
fn config_multi_instance_keys() {
    let from = |file: &str, env: &[(&str, &str)]| {
        let env: BTreeMap<String, String> = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        ServerConfig::from_toml(file, &env)
    };
    // Defaults: 8 writer connections, the listener uses the main URL.
    let cfg = from("database_url = \"postgres://main/db\"", &[]).unwrap();
    assert_eq!(cfg.writer_max_connections, 8);
    assert_eq!(cfg.listen_database_url, None);
    assert_eq!(cfg.listen_url(), "postgres://main/db");
    // File keys.
    let cfg = from(
        "database_url = \"postgres://main/db\"\n\
         writer_max_connections = 3\n\
         listen_database_url = \"postgres://direct/db\"",
        &[],
    )
    .unwrap();
    assert_eq!(cfg.writer_max_connections, 3);
    assert_eq!(cfg.listen_url(), "postgres://direct/db");
    // Environment overrides the file.
    let cfg = from(
        "database_url = \"postgres://main/db\"\nwriter_max_connections = 3",
        &[
            ("PERMO_WRITER_MAX_CONNECTIONS", "5"),
            ("PERMO_LISTEN_DATABASE_URL", "postgres://env-direct/db"),
        ],
    )
    .unwrap();
    assert_eq!(cfg.writer_max_connections, 5);
    assert_eq!(cfg.listen_url(), "postgres://env-direct/db");
    // An empty listen URL means "unset".
    let cfg = from(
        "database_url = \"postgres://main/db\"",
        &[("PERMO_LISTEN_DATABASE_URL", "  ")],
    )
    .unwrap();
    assert_eq!(cfg.listen_url(), "postgres://main/db");
    // Invalid values.
    assert!(matches!(
        from("database_url = \"x\"\nwriter_max_connections = 0", &[]),
        Err(ConfigError::Invalid {
            field: "writer_max_connections",
            ..
        })
    ));
    assert!(matches!(
        from(
            "database_url = \"x\"",
            &[("PERMO_WRITER_MAX_CONNECTIONS", "many")]
        ),
        Err(ConfigError::Env { .. })
    ));
    // Neither database password is ever printed.
    let cfg = from(
        "database_url = \"postgres://u:main-secret@h/db\"\n\
         listen_database_url = \"postgres://u:listen-secret@h/db\"",
        &[],
    )
    .unwrap();
    let shown = format!("{cfg:?}");
    assert!(!shown.contains("main-secret"), "{shown}");
    assert!(!shown.contains("listen-secret"), "{shown}");
    assert!(shown.contains("writer_max_connections"), "{shown}");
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
    assert_eq!(cfg.stream_reauth_interval, Duration::from_secs(15));

    let env: BTreeMap<String, String> = [
        ("PERMO_BIND", "127.0.0.1:1234"),
        ("PERMO_DATABASE_URL", "postgres://env"),
        ("PERMO_TICK_INTERVAL_SECS", "7"),
        ("PERMO_REQUEST_TIMEOUT_SECS", "3"),
        ("PERMO_SITE_CHANNEL_CAPACITY", "8"),
        ("PERMO_MAX_BODY_BYTES", "4096"),
        ("PERMO_STREAM_REAUTH_SECS", "2"),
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
    assert_eq!(cfg.stream_reauth_interval, Duration::from_secs(2));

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
    assert!(matches!(
        ServerConfig::from_toml(
            "database_url = \"x\"\nstream_reauth_secs = 0",
            &BTreeMap::new()
        ),
        Err(ConfigError::Invalid {
            field: "stream_reauth_secs",
            ..
        })
    ));
    // The database URL (it may hold a password) is not printed.
    assert!(!format!("{cfg:?}").contains("postgres://env"));
}

/// `web_root` (file key or `PERMO_WEB_ROOT`) must name an existing
/// directory holding `index.html`; unset, no web UI is served.
#[test]
fn web_root_must_contain_index() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("permo-webroot-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = |root: &std::path::Path| {
        format!(
            "database_url = \"x\"\nweb_root = {}",
            toml_string(root.to_str().unwrap())
        )
    };
    let invalid = |r: Result<ServerConfig, ConfigError>| {
        matches!(
            r,
            Err(ConfigError::Invalid {
                field: "web_root",
                ..
            })
        )
    };

    let cfg = ServerConfig::from_toml("database_url = \"x\"", &BTreeMap::new()).unwrap();
    assert_eq!(cfg.web_root, None);
    // A directory without index.html.
    assert!(invalid(ServerConfig::from_toml(
        &file(&dir),
        &BTreeMap::new()
    )));
    // A missing directory.
    assert!(invalid(ServerConfig::from_toml(
        &file(&dir.join("missing")),
        &BTreeMap::new()
    )));
    std::fs::write(dir.join("index.html"), "<!doctype html>").unwrap();
    // A file, not a directory.
    assert!(invalid(ServerConfig::from_toml(
        &file(&dir.join("index.html")),
        &BTreeMap::new()
    )));
    let cfg = ServerConfig::from_toml(&file(&dir), &BTreeMap::new()).unwrap();
    assert_eq!(cfg.web_root.as_deref(), Some(dir.as_path()));
    // The environment overrides the file.
    let other = dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let env = BTreeMap::from([(
        "PERMO_WEB_ROOT".to_string(),
        other.to_str().unwrap().to_string(),
    )]);
    assert!(invalid(ServerConfig::from_toml(&file(&dir), &env)));
    std::fs::write(other.join("index.html"), "<!doctype html>").unwrap();
    let cfg = ServerConfig::from_toml(&file(&dir), &env).unwrap();
    assert_eq!(cfg.web_root.as_deref(), Some(other.as_path()));
    let cfg = ServerConfig::from_toml("database_url = \"x\"", &env).unwrap();
    assert_eq!(cfg.web_root.as_deref(), Some(other.as_path()));

    std::fs::remove_dir_all(&dir).unwrap();
}

/// `text` as a TOML basic string.
fn toml_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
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
async fn serve_on_serves_and_refuses_an_exclusive_holder(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let url = opts.to_url_lossy().to_string();
    let cfg = ServerConfig::from_toml(
        "request_timeout_secs = 30",
        &BTreeMap::from([("PERMO_DATABASE_URL".to_string(), url)]),
    )
    .unwrap();
    let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(at(7, 0)));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(serve_on_with(
        listener,
        cfg.clone(),
        clock.clone(),
        EventTime::Injected,
        async {
            let _ = stopped.await;
        },
    ));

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

    stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();

    // An old single-instance binary (exclusive holder) makes startup refuse.
    let mut old = opts.connect().await.unwrap();
    let mut got = false;
    for _ in 0..100 {
        (got,) = sqlx::query_as("SELECT pg_try_advisory_lock($1)")
            .bind(0x0050_4552_4D4F_i64)
            .fetch_one(&mut old)
            .await
            .unwrap();
        if got {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(got, "the instance lock was never released");
    let second = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let refused = serve_on_with(
        second,
        cfg,
        clock,
        EventTime::Injected,
        std::future::pending(),
    )
    .await;
    let err = refused.unwrap_err();
    assert!(
        matches!(
            err.downcast_ref::<permo_store::StoreError>(),
            Some(permo_store::StoreError::InstanceLocked)
        ),
        "{err:#}"
    );
}

// ---------------------------------------------------------------------------
// Command endpoints
// ---------------------------------------------------------------------------

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// The gas-leak staff and their roles.
const STAFF: [(&str, &str); 3] = [
    ("alice", "requester"),
    ("bob", "area-authority"),
    ("ivan", "issuer"),
];

/// An app with actors `root` (site admin), `alice`, `bob`, `ivan` and
/// `mallory`, each with a login and a token, and the facility-maintenance
/// pack published. Actor ids are generated by the store.
struct World {
    app: Router,
    clock: Arc<ManualClock>,
    actors: BTreeMap<&'static str, ActorId>,
    tokens: BTreeMap<&'static str, String>,
    pin: permo_events::PackPin,
    pool: PgPool,
    /// The app's store (clones share the test fault hook).
    store: Store,
    registry: SiteRegistry,
    /// The competency assessor recording the staff's training over the
    /// training API (token `assessor`; not in `actors`).
    assessor: ActorId,
}

impl World {
    fn actor(&self, name: &str) -> &ActorId {
        &self.actors[name]
    }

    fn auth(&self, name: &str) -> String {
        format!("Bearer {}", self.tokens[name])
    }

    async fn post(&self, who: &str, uri: &str, body: &Value) -> (StatusCode, Value) {
        let mut req = post_json(uri, body);
        req.headers_mut()
            .insert(header::AUTHORIZATION, self.auth(who).parse().unwrap());
        send(&self.app, req).await
    }

    /// A fresh signing ticket for `who` (re-entering the password).
    async fn ticket(&self, who: &str) -> String {
        let (status, body) = self
            .post(
                who,
                "/api/auth/signing-ticket",
                &json!({"password": PASSWORD}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["ticket"].as_str().unwrap().to_string()
    }

    /// `post` of a signable request, with a fresh signing ticket of `who`
    /// and (unless `body` has one) the hash of the statement for its action
    /// as `GET /statements` shows it to `who`.
    async fn post_signed(&self, who: &str, uri: &str, body: &Value) -> (StatusCode, Value) {
        let mut body = body.clone();
        body["signing_ticket"] = json!(self.ticket(who).await);
        if body.get("statement_hash").is_none() {
            body["statement_hash"] = json!(self.statement_hash(who, uri, &body).await);
        }
        self.post(who, uri, &body).await
    }

    /// The hash of the statement `who` is shown for the action of a signed
    /// request to `uri` with `body`; 64 zeros when there is none.
    async fn statement_hash(&self, who: &str, uri: &str, body: &Value) -> String {
        let site = uri.split('/').nth(3).unwrap_or_default();
        let (_, statements) = self
            .get(who, &format!("/api/sites/{site}/statements"))
            .await;
        let action = common::signed_action(uri, body);
        statements
            .as_array()
            .and_then(|a| a.iter().find(|s| s["action"] == action.as_str()))
            .and_then(|s| s["hash"].as_str())
            .map_or_else(|| "0".repeat(64), str::to_string)
    }

    /// `root` (site admin) defines `gas-supply` and takes certificate
    /// `c-gas` over it to Verified: gas-line work (`isolation = "required"`)
    /// names `gas-supply` isolated and joins `c-gas` before it is issued.
    async fn verified_gas_isolation(&self) {
        for (uri, body) in common::gas_isolation_requests() {
            let (status, resp) = self.post_signed("root", uri, &body).await;
            assert_eq!(status, StatusCode::CREATED, "{uri}: {resp}");
            assert_eq!(
                resp["event"]["outcome"],
                json!({"result": "ok"}),
                "{uri}: {resp}"
            );
        }
    }

    /// The holder `who` joins `permit` to `c-gas`.
    async fn join_gas(&self, who: &str, permit: &str) {
        let (status, resp) = self
            .post_signed(
                who,
                &format!("/api/sites/demo/permits/{permit}/isolations"),
                &json!({"certificate": "c-gas"}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{resp}");
        assert_eq!(resp["event"]["outcome"], json!({"result": "ok"}), "{resp}");
    }

    async fn get(&self, who: &str, uri: &str) -> (StatusCode, Value) {
        let req = Request::get(uri)
            .header(header::AUTHORIZATION, self.auth(who))
            .body(Body::empty())
            .unwrap();
        send(&self.app, req).await
    }

    async fn delete(&self, who: &str, uri: &str) -> (StatusCode, Value) {
        let req = Request::delete(uri)
            .header(header::AUTHORIZATION, self.auth(who))
            .body(Body::empty())
            .unwrap();
        send(&self.app, req).await
    }

    fn site_body(&self, site: &str) -> Value {
        let model = std::fs::read_to_string(format!("{ROOT}/scenarios/sites/demo-building.toml"))
            .unwrap()
            .replacen("id = \"demo\"", &format!("id = \"{site}\""), 1);
        json!({
            "site": site,
            "site_model_toml": model,
            "vocabulary_toml": std::fs::read_to_string(format!("{ROOT}/packs/_vocabulary/hazards.toml")).unwrap(),
            "packs": [self.pin],
            "admins": [self.actor("root")],
        })
    }

    /// `root` creates `site` and grants the gas-leak staff their roles.
    async fn site(&self, site: &str) {
        let (status, body) = self.post("root", "/api/sites", &self.site_body(site)).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body, json!({"seq": 1}));
        for (who, role) in STAFF {
            let (status, body) = self
                .post(
                    "root",
                    &format!("/api/sites/{site}/roles"),
                    &json!({"actor": self.actor(who), "role": role}),
                )
                .await;
            assert_eq!(status, StatusCode::CREATED, "{body}");
            assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");
        }
    }

    /// [`World::site`], then the staff's training
    /// (`common::staff_training`), over the training API; the site's seq
    /// after it.
    async fn trained_site(&self, site: &str) -> i64 {
        self.site(site).await;
        let grants: Vec<(ActorId, &str)> = STAFF
            .iter()
            .map(|&(who, role)| (self.actor(who).clone(), role))
            .collect();
        for (who, courses) in common::staff_training(self.actor("root"), &grants) {
            let clock: Arc<dyn Clock> = self.clock.clone();
            let requests = common::training_requests(
                &self.store,
                clock,
                site,
                self.actor("root"),
                &self.assessor,
                &who,
                courses,
            )
            .await;
            for request in requests {
                let (status, resp) = if request.signed {
                    self.post_signed(request.who, &request.path, &request.body)
                        .await
                } else {
                    self.post(request.who, &request.path, &request.body).await
                };
                assert_eq!(status, StatusCode::CREATED, "{}: {resp}", request.path);
                assert_eq!(
                    resp["event"]["outcome"],
                    json!({"result": "ok"}),
                    "{}: {resp}",
                    request.path
                );
            }
        }
        self.store
            .head(&permo_core::SiteId::new(site))
            .await
            .unwrap()
            .0
    }
}

async fn world(pool: PgPool, mut cfg: ActorConfig) -> World {
    let store = Store::from_pool(pool.clone());
    let mut actors = BTreeMap::new();
    let mut tokens = BTreeMap::new();
    for name in ["root", "alice", "bob", "ivan", "mallory"] {
        let actor = store
            .create_actor(Some(name), None, at(6, 0))
            .await
            .unwrap();
        let account = store
            .create_account(&actor, name, PASSWORD, at(6, 0))
            .await
            .unwrap();
        let (_, token) = store.issue_token(&account, "test", at(6, 0)).await.unwrap();
        actors.insert(name, actor);
        tokens.insert(name, token);
    }
    let pin = store
        .publish_pack(
            &permo_pack::read_pack_sources(std::path::Path::new(&format!(
                "{ROOT}/packs/facility-maintenance"
            )))
            .unwrap(),
            at(6, 0),
        )
        .await
        .unwrap();
    let assessor = store
        .create_actor(Some(common::support::ASSESSOR), None, at(6, 0))
        .await
        .unwrap();
    let account = store
        .create_account(&assessor, common::support::ASSESSOR, PASSWORD, at(6, 0))
        .await
        .unwrap();
    let (_, token) = store.issue_token(&account, "test", at(6, 0)).await.unwrap();
    tokens.insert(common::support::ASSESSOR, token);
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let dyn_clock: Arc<dyn Clock> = clock.clone();
    cfg.tick_interval = Duration::from_secs(3600);
    let registry = SiteRegistry::new(store.clone(), dyn_clock.clone(), cfg);
    let app = router(AppState {
        store: store.clone(),
        registry: registry.clone(),
        clock: dyn_clock,
        config: config(),
    });
    World {
        app,
        clock,
        actors,
        tokens,
        pin,
        pool,
        store,
        registry,
        assessor,
    }
}

fn boxed(min: [f64; 3], max: [f64; 3]) -> Value {
    json!({
        "type": "box",
        "min": {"x": min[0], "y": min[1], "z": min[2]},
        "max": {"x": max[0], "y": max[1], "z": max[2]},
    })
}

fn window(from: u32, to: u32) -> Value {
    json!({"start": at(from, 0), "end": at(to, 0)})
}

fn hot_work_check() -> Value {
    json!({
        "work_type": "facility-maintenance/hot-work",
        "volume": boxed([55.0, 0.0, 4.0], [58.0, 5.0, 8.0]),
        "window": window(9, 11),
    })
}

fn ts(v: &Value) -> Timestamp {
    serde_json::from_value(v.clone()).unwrap()
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_003_client_cannot_choose_actor_or_time(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.site("demo").await;

    // Bodies never carry an actor, roles or a time.
    for (field, value) in [
        ("actor", json!(w.actor("root"))),
        ("by", json!(w.actor("root"))),
        ("roles", json!(["site-admin"])),
        ("now", json!(at(23, 0))),
    ] {
        let mut body = hot_work_check();
        body[field] = value.clone();
        let (status, resp) = w.post("alice", "/api/sites/demo/checks", &body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{field}: {resp}");
        assert_eq!(resp["error"], "invalid_input", "{field}");

        let mut body = json!({
            "permit": "P1",
            "permit_type": "facility-maintenance/hot-work",
            "holder": w.actor("alice"),
            "volume": boxed([55.0, 0.0, 4.0], [58.0, 5.0, 8.0]),
            "window": window(8, 12),
        });
        body[field] = value;
        let (status, resp) = w.post("alice", "/api/sites/demo/permits", &body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{field}: {resp}");
        assert_eq!(resp["error"], "invalid_input", "{field}");
    }
    // Nested extra keys are refused too (shapes and transitions do not deny
    // unknown fields themselves; the server boundary does).
    w.post(
        "alice",
        "/api/sites/demo/permits",
        &json!({
            "permit": "P1",
            "permit_type": "facility-maintenance/hot-work",
            "holder": w.actor("alice"),
            "volume": boxed([55.0, 0.0, 4.0], [58.0, 5.0, 8.0]),
            "window": window(8, 12),
        }),
    )
    .await;
    let mut volume_actor = hot_work_check();
    volume_actor["volume"]["actor"] = json!(w.actor("root"));
    let mut window_now = hot_work_check();
    window_now["window"]["now"] = json!(at(23, 0));
    let mut corner_now = hot_work_check();
    corner_now["volume"]["min"]["now"] = json!(at(23, 0));
    for (uri, body, path) in [
        (
            "/api/sites/demo/permits/P1/transitions",
            json!({"transition": {"name": "issue", "now": at(23, 0)}, "signing_ticket": "pst_x", "statement_hash": H0}),
            "transition.now",
        ),
        (
            "/api/sites/demo/permits/P1/transitions",
            json!({"transition": {"name": "request", "actor": w.actor("root")}, "signing_ticket": "pst_x", "statement_hash": H0}),
            "transition.actor",
        ),
        ("/api/sites/demo/checks", volume_actor, "volume.actor"),
        ("/api/sites/demo/checks", window_now, "window.now"),
        ("/api/sites/demo/checks", corner_now, "volume.min.now"),
    ] {
        let (status, resp) = w.post("alice", uri, &body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{path}: {resp}");
        assert_eq!(resp["error"], "invalid_input", "{path}");
        assert!(
            resp["message"].as_str().unwrap().contains(path),
            "{path}: {resp}"
        );
    }
    // Only the permit P1 was recorded (seq 5): the next event is seq 6

    // (1 site created + 3 role grants + P1).
    let mut sub_micro = at(7, 30);
    sub_micro += chrono::TimeDelta::nanoseconds(1_234_567);
    w.clock.set(sub_micro);
    let (status, resp) = w
        .post("alice", "/api/sites/demo/checks", &hot_work_check())
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["seq"], 6);
    let event = &resp["event"];
    assert_eq!(event["kind"], "check_recorded");
    assert_eq!(event["by"], json!(w.actor("alice")));
    assert_eq!(ts(&event["now"]), permo_events::truncate_micros(sub_micro));
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn gas_leak_flow_over_http(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.trained_site("demo").await;
    w.verified_gas_isolation().await;

    let plant_room = boxed([0.0, 0.0, 4.0], [10.0, 10.0, 8.0]);
    let (status, resp) = w
        .post(
            "alice",
            "/api/sites/demo/permits",
            &json!({
                "permit": "GAS",
                "permit_type": "facility-maintenance/gas-line-work",
                "holder": w.actor("alice"),
                "volume": plant_room,
                "window": window(8, 16),
                "systems": common::gas_needs(),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["event"]["kind"], "permit_created");
    assert_eq!(resp["event"]["outcome"], json!({"result": "ok"}), "{resp}");
    w.join_gas("alice", "GAS").await;

    let step = |who: &'static str, permit: &'static str, name: &'static str| {
        let w = &w;
        async move {
            w.post_signed(
                who,
                &format!("/api/sites/demo/permits/{permit}/transitions"),
                &json!({"transition": {"name": name}}),
            )
            .await
        }
    };
    let (status, resp) = step("alice", "GAS", "request").await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(
        resp["event"]["outcome"],
        json!({"result": "state", "state": "requested"})
    );
    let (_, resp) = step("bob", "GAS", "approve").await;
    assert_eq!(
        resp["event"]["outcome"],
        json!({"result": "state", "state": "approved"}),
        "{resp}"
    );
    w.clock.set(at(8, 0));
    let (_, resp) = step("ivan", "GAS", "issue").await;
    assert_eq!(
        resp["event"]["outcome"],
        json!({"result": "state", "state": "active"}),
        "{resp}"
    );

    // Hot work 5 m from the plant room.
    w.clock.set(at(8, 5));
    let (status, resp) = w
        .post(
            "alice",
            "/api/sites/demo/permits",
            &json!({
                "permit": "HOT",
                "permit_type": "facility-maintenance/hot-work",
                "holder": w.actor("alice"),
                "volume": boxed([15.0, 0.0, 4.0], [16.0, 10.0, 8.0]),
                "window": window(8, 12),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    step("alice", "HOT", "request").await;
    let (status, resp) = step("bob", "HOT", "approve").await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    let event = &resp["event"];
    assert_eq!(event["kind"], "permit_transitioned");
    assert_eq!(event["outcome"]["result"], "error", "{resp}");
    assert_eq!(event["outcome"]["error"], "Blocked", "{resp}");
    assert_eq!(event["decision"]["verdict"], "red", "{resp}");
    assert_eq!(event["by"], json!(w.actor("bob")));
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn forbidden_actions_recorded(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.site("demo").await;

    // Alice is a member (requester) without the site-admin role.
    let (status, resp) = w
        .post(
            "alice",
            "/api/sites/demo/roles",
            &json!({"actor": w.actor("alice"), "role": "site-admin"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["seq"], 5);
    assert_eq!(resp["event"]["kind"], "role_granted");
    assert_eq!(resp["event"]["by"], json!(w.actor("alice")));
    assert_eq!(
        resp["event"]["outcome"],
        json!({"result": "error", "error": "Forbidden"})
    );
    let (status, resp) = w
        .delete(
            "alice",
            &format!("/api/sites/demo/roles/{}/issuer", w.actor("ivan")),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["event"]["kind"], "role_revoked");
    assert_eq!(
        resp["event"]["outcome"],
        json!({"result": "error", "error": "Forbidden"})
    );
    let (status, resp) = w
        .post_signed(
            "alice",
            "/api/sites/demo/packs/activate",
            &json!({"packs": [w.pin]}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["event"]["kind"], "packs_activated");
    assert_eq!(
        resp["event"]["outcome"],
        json!({"result": "error", "error": "Forbidden"})
    );

    // Areas, controls and reopening go through the actor too.
    let (status, resp) = w
        .post(
            "bob",
            "/api/sites/demo/areas",
            &json!({
                "area": "A1",
                "label": "spill",
                "volume": boxed([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
                "window": window(7, 9),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["event"]["kind"], "area_closed");
    let (status, resp) = w.delete("bob", "/api/sites/demo/areas/A1").await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["event"]["kind"], "area_reopened");
    let (status, resp) = w
        .post_signed(
            "alice",
            "/api/sites/demo/permits/NOPE/controls",
            &json!({"control": "fire-watch"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["event"]["kind"], "control_confirmed");
    assert_eq!(resp["event"]["outcome"]["result"], "error");

    // An inverted window writes nothing.
    let (status, resp) = w
        .post(
            "alice",
            "/api/sites/demo/checks",
            &json!({
                "work_type": "facility-maintenance/hot-work",
                "volume": boxed([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
                "window": window(11, 9),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{resp}");
    assert_eq!(resp["error"], "invalid_input");
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn create_site_requires_admin_and_is_unique(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    // The caller must be one of the admins.
    let (status, resp) = w.post("alice", "/api/sites", &w.site_body("demo")).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{resp}");
    assert_eq!(resp["error"], "forbidden");
    w.site("demo").await;
    let (status, resp) = w.post("root", "/api/sites", &w.site_body("demo")).await;
    assert_eq!(status, StatusCode::CONFLICT, "{resp}");
    assert_eq!(resp["error"], "site_exists");
    // Unknown site: 404; no token: 401.
    let (status, _) = w
        .post("alice", "/api/sites/nowhere/checks", &hot_work_check())
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = send(
        &w.app,
        post_json("/api/sites/demo/checks", &hot_work_check()),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn full_site_channel_answers_503(pool: PgPool) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    // The first check executed anywhere waits inside its site actor until
    // released.
    let release = Arc::new(tokio::sync::Notify::new());
    let checks = Arc::new(AtomicUsize::new(0));
    let (seen, hook_release) = (checks.clone(), release.clone());
    let hook: permo_server::Hook = Arc::new(move |command| match command {
        permo_events::Command::Check { .. } if seen.fetch_add(1, Ordering::SeqCst) == 0 => {
            permo_server::HookAction::Wait(hook_release.clone())
        }
        _ => permo_server::HookAction::Proceed,
    });
    let w = Arc::new(
        world(
            pool,
            ActorConfig {
                channel_capacity: 1,
                hook: Some(hook),
                ..ActorConfig::with_injected_time()
            },
        )
        .await,
    );
    w.site("demo").await;
    w.site("other").await;

    let check = |site: &'static str| {
        let w = w.clone();
        tokio::spawn(async move {
            let req = Request::post(format!("/api/sites/{site}/checks"))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, w.auth("alice"))
                .body(Body::from(hot_work_check().to_string()))
                .unwrap();
            let resp = w.app.clone().oneshot(req).await.unwrap();
            let retry = resp
                .headers()
                .get(header::RETRY_AFTER)
                .map(|v| v.to_str().unwrap().to_string());
            let status = resp.status();
            let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
                .await
                .unwrap();
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            (status, retry, body)
        })
    };
    let until = |what: &'static str, ready: Box<dyn Fn() -> bool + Send>| async move {
        tokio::time::timeout(Duration::from_secs(10), async {
            while !ready() {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("timed out waiting: {what}"));
    };

    // The slow check is being executed: the channel is empty again.
    let slow = check("demo");
    let executing = checks.clone();
    until(
        "the slow check executes",
        Box::new(move || executing.load(Ordering::SeqCst) > 0),
    )
    .await;
    // The next request fills the channel (capacity 1) — whichever of its
    // requests (membership snapshot or command) it is.
    let queued = check("demo");
    let demo = w
        .registry
        .get(&permo_core::SiteId::new("demo"))
        .await
        .unwrap();
    let tx = demo.tx.clone();
    until("the channel is full", Box::new(move || tx.capacity() == 0)).await;
    // The next one is refused at once, without waiting.
    let refused = check("demo").await.unwrap();
    assert_eq!(refused.0, StatusCode::SERVICE_UNAVAILABLE, "{}", refused.2);
    assert_eq!(refused.1.as_deref(), Some("1"));
    assert_eq!(refused.2["error"], "busy");
    // Another site answers while `demo` is still executing the slow check.
    let other = check("other").await.unwrap();
    assert_eq!(other.0, StatusCode::CREATED, "{}", other.2);
    assert!(!slow.is_finished(), "the slow check finished early");

    release.notify_one();
    let (status, _, body) = slow.await.unwrap();
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, _, body) = queued.await.unwrap();
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

/// The connection drops after PostgreSQL committed a command's event: the
/// caller gets `503 outcome_unknown`, the actor reloads from the log and
/// publishes the event to live subscribers, reads show the logged state,
/// and a retry is a new command recorded after it.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_006_ambiguous_commit_reloads_and_publishes(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.site("demo").await;
    let demo = permo_core::SiteId::new("demo");
    let mut live = w.registry.get(&demo).await.unwrap().subscribe();

    w.store.fail_next_append_after_commit();
    let (status, body) = w
        .post("alice", "/api/sites/demo/checks", &hot_work_check())
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["error"], "outcome_unknown", "{body}");
    assert!(
        body["message"].as_str().unwrap().contains("may or may not"),
        "{body}"
    );
    // The committed event reached the live feed.
    let event = tokio::time::timeout(Duration::from_secs(5), live.recv())
        .await
        .expect("the reloaded event was not published")
        .unwrap();
    assert_eq!(event.seq, 5);
    assert_eq!(event.body.kind(), "check_recorded");
    // Reads agree with the log.
    assert_eq!(w.store.head(&demo).await.unwrap().0, 5);
    let (status, site) = w.get("alice", "/api/sites/demo").await;
    assert_eq!(status, StatusCode::OK, "{site}");
    assert_eq!(site["seq"], 5, "{site}");

    // A retry is a new command, recorded (once) after the first.
    let (status, body) = w
        .post("alice", "/api/sites/demo/checks", &hot_work_check())
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["seq"], 6, "{body}");
    assert_eq!(live.recv().await.unwrap().seq, 6);
    assert_eq!(w.store.verify_chain(&demo).await.unwrap().head_seq, 6);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn future_time_impossible(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.site("demo").await;
    // A time in the body is refused outright …
    let mut body = hot_work_check();
    body["now"] = json!(at(23, 0));
    let (status, _) = w.post("alice", "/api/sites/demo/checks", &body).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    // … and every recorded time is the injected clock's.
    for t in [at(7, 10), at(9, 45)] {
        w.clock.set(t);
        let (status, resp) = w
            .post("alice", "/api/sites/demo/checks", &hot_work_check())
            .await;
        assert_eq!(status, StatusCode::CREATED, "{resp}");
        assert_eq!(resp["event"]["kind"], "check_recorded");
        assert_eq!(ts(&resp["event"]["now"]), t);
    }
}

// ---------------------------------------------------------------------------
// Read endpoints
// ---------------------------------------------------------------------------

/// `root` verifies `c-gas`; `alice` creates GAS (gas-line-work in the L2
/// plant room, `gas-supply` isolated), joins it to `c-gas` and takes it to
/// `active` (clock 08:00).
async fn gas_active(w: &World) {
    w.verified_gas_isolation().await;
    let (status, resp) = w
        .post(
            "alice",
            "/api/sites/demo/permits",
            &json!({
                "permit": "GAS",
                "permit_type": "facility-maintenance/gas-line-work",
                "holder": w.actor("alice"),
                "volume": boxed([0.0, 0.0, 4.0], [10.0, 10.0, 8.0]),
                "window": window(8, 16),
                "systems": common::gas_needs(),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    w.join_gas("alice", "GAS").await;
    for (who, name) in [("alice", "request"), ("bob", "approve")] {
        let (status, resp) = w
            .post_signed(
                who,
                "/api/sites/demo/permits/GAS/transitions",
                &json!({"transition": {"name": name}}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{resp}");
    }
    w.clock.set(at(8, 0));
    let (status, resp) = w
        .post_signed(
            "ivan",
            "/api/sites/demo/permits/GAS/transitions",
            &json!({"transition": {"name": "issue"}}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["event"]["outcome"]["state"], "active", "{resp}");
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn permit_view_matches_state(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    let trained = w.trained_site("demo").await;
    gas_active(&w).await;

    let (status, one) = w.get("alice", "/api/sites/demo/permits/GAS").await;
    assert_eq!(status, StatusCode::OK, "{one}");
    assert_eq!(one["id"], "GAS");
    assert_eq!(one["permit_type"], "facility-maintenance/gas-line-work");
    assert_eq!(one["holder"], json!(w.actor("alice")));
    assert_eq!(one["state"], "active");
    assert_eq!(one["window"], window(8, 16));
    assert_eq!(one["volume"], boxed([0.0, 0.0, 4.0], [10.0, 10.0, 8.0]));
    assert!(one["controls"].is_array(), "{one}");
    assert!(one["work_type"].is_string(), "{one}");
    assert!(
        ["green", "conditional", "red"]
            .contains(&one["last_decision"]["verdict"].as_str().unwrap()),
        "{one}"
    );

    let (status, all) = w.get("alice", "/api/sites/demo/permits").await;
    assert_eq!(status, StatusCode::OK, "{all}");
    assert_eq!(all, json!([one]));
    // Another member reads the same permit; only what the caller may do
    // with it differs.
    let (status, mut bobs) = w.get("bob", "/api/sites/demo/permits").await;
    assert_eq!(status, StatusCode::OK, "{bobs}");
    let mut alices = one.clone();
    for key in ["allowed_transitions", "can_override", "can_confirm"] {
        alices.as_object_mut().unwrap().remove(key);
        bobs[0].as_object_mut().unwrap().remove(key);
    }
    assert_eq!(bobs, json!([alices]));

    // A permit that does not exist is 404 for a member too.
    let (status, body) = w.get("alice", "/api/sites/demo/permits/NOPE").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"], "not_found");

    let (status, site) = w.get("alice", "/api/sites/demo").await;
    assert_eq!(status, StatusCode::OK, "{site}");
    assert_eq!(site["site"], "demo");
    // The site events and training, 4 isolation set-up, created, joined,
    // 3 transitions.
    assert_eq!(site["seq"], trained + 9);
    assert_eq!(site["packs"], json!([w.pin]));
    assert_eq!(site["roles_of_caller"], json!(["requester"]));
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn events_paging(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.site("demo").await; // seq 1..=4
    let seqs = |v: &Value| -> Vec<i64> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|e| e["seq"].as_i64().unwrap())
            .collect()
    };

    let (status, page) = w.get("alice", "/api/sites/demo/events?limit=2").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(seqs(&page), [1, 2]);
    assert_eq!(page[0]["kind"], "site_created");
    assert_eq!(page[0]["event"]["kind"], "site_created");
    assert_eq!(page[0]["hash"].as_str().unwrap().len(), 64);
    assert!(page[0]["recorded_at"].is_string());
    assert_eq!(page[1]["kind"], "role_granted");

    let (_, page) = w
        .get("alice", "/api/sites/demo/events?from=3&limit=2")
        .await;
    assert_eq!(seqs(&page), [3, 4]);
    let (_, page) = w.get("alice", "/api/sites/demo/events?from=4").await;
    assert_eq!(seqs(&page), [4]);
    let (_, page) = w.get("alice", "/api/sites/demo/events?from=5").await;
    assert_eq!(seqs(&page), Vec::<i64>::new());
    let (_, page) = w.get("alice", "/api/sites/demo/events").await;
    assert_eq!(seqs(&page), [1, 2, 3, 4]);
    let (status, page) = w.get("alice", "/api/sites/demo/events?limit=500").await;
    assert_eq!((status, seqs(&page).len()), (StatusCode::OK, 4));

    for bad in ["limit=501", "limit=0", "from=-1", "limit=x", "bogus=1"] {
        let (status, body) = w
            .get("alice", &format!("/api/sites/demo/events?{bad}"))
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {body}");
        assert_eq!(body["error"], "invalid_input", "{bad}");
    }
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn read_requires_role_404_otherwise(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.site("demo").await;

    let (status, unknown) = w.get("mallory", "/api/sites/nowhere").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(unknown["error"], "not_found");
    for uri in [
        "/api/sites/demo",
        "/api/sites/demo/permits",
        "/api/sites/demo/permits/GAS",
        "/api/sites/demo/events",
        "/api/sites/demo/verify",
        "/api/sites/demo/verdict-map?work_type=facility-maintenance/hot-work&start=2026-11-23T09:00:00Z&end=2026-11-23T11:00:00Z",
    ] {
        // No role at the site: the same 404 as for a site that is not there.
        let (status, body) = w.get("mallory", uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}: {body}");
        assert_eq!(body, unknown, "{uri}");
        // Unauthenticated: 401.
        let (status, _) = send(&w.app, get(uri, None)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
    }
    // A role (any role) is enough to read.
    for uri in [
        "/api/sites/demo",
        "/api/sites/demo/permits",
        "/api/sites/demo/events",
    ] {
        let (status, body) = w.get("ivan", uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {body}");
    }
    // Revoking the last role closes the door again.
    let (status, _) = w
        .delete(
            "root",
            &format!("/api/sites/demo/roles/{}/issuer", w.actor("ivan")),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, body) = w.get("ivan", "/api/sites/demo").await;
    assert_eq!((status, body), (StatusCode::NOT_FOUND, unknown));
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn verify_admin_only(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.site("demo").await;
    let (status, report) = w.get("root", "/api/sites/demo/verify").await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["events"], 4);
    assert_eq!(report["head_seq"], 4);
    assert_eq!(report["head_hash"].as_str().unwrap().len(), 64);
    // Other roles: forbidden. No role: not found.
    let (status, body) = w.get("alice", "/api/sites/demo/verify").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"], "forbidden");
    let (status, _) = w.get("mallory", "/api/sites/demo/verify").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn verdict_map_colours_and_logs_view(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.trained_site("demo").await;
    gas_active(&w).await;
    let (_, before) = w.get("root", "/api/sites/demo/verify").await;

    w.clock.set(at(8, 30));
    let uri = "/api/sites/demo/verdict-map?work_type=facility-maintenance/hot-work\
               &start=2026-11-23T09:00:00Z&end=2026-11-23T11:00:00Z";
    let (status, map) = w.get("alice", uri).await;
    assert_eq!(status, StatusCode::OK, "{map}");
    let verdict = |space: &str| -> String {
        let entry = map
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["space"] == space)
            .unwrap_or_else(|| panic!("no {space} in {map}"));
        assert!(entry["name"].is_string());
        assert_eq!(ts(&entry["decision"]["evaluated_at"]), at(8, 30));
        entry["decision"]["verdict"].as_str().unwrap().to_string()
    };
    assert_eq!(verdict("L2-office"), "red", "{map}");
    assert_eq!(verdict("L3-roof-access"), "green", "{map}");
    assert_eq!(map.as_array().unwrap().len(), 8); // every space of the model

    // The view is logged once, outside the chain …
    let rows: Vec<(String, String, String, Option<Timestamp>)> =
        sqlx::query_as("SELECT site_id, actor_id, work_type, window_end FROM view_log ORDER BY id")
            .fetch_all(&w.pool)
            .await
            .unwrap();
    assert_eq!(
        rows,
        [(
            "demo".to_string(),
            w.actor("alice").as_str().to_string(),
            "facility-maintenance/hot-work".to_string(),
            Some(at(11, 0)),
        )]
    );
    // … and neither a decision nor the view itself is an event.
    let (_, after) = w.get("root", "/api/sites/demo/verify").await;
    assert_eq!(after, before);

    // A bad window logs nothing.
    let (status, body) = w
        .get(
            "alice",
            "/api/sites/demo/verdict-map?work_type=facility-maintenance/hot-work\
             &start=2026-11-23T11:00:00Z&end=2026-11-23T09:00:00Z",
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM view_log")
        .fetch_one(&w.pool)
        .await
        .unwrap();
    assert_eq!(n, 1);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn site_list_only_my_sites(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.site("demo").await;
    w.site("other").await;
    // `hidden`: only root holds a role.
    let (status, body) = w.post("root", "/api/sites", &w.site_body("hidden")).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let names = |v: &Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|s| s["site"].as_str().unwrap().to_string())
            .collect()
    };
    let (status, mine) = w.get("alice", "/api/sites").await;
    assert_eq!(status, StatusCode::OK, "{mine}");
    assert_eq!(names(&mine), ["demo", "other"]);
    assert_eq!(mine[0]["roles_of_caller"], json!(["requester"]));
    let (_, root) = w.get("root", "/api/sites").await;
    assert_eq!(names(&root), ["demo", "hidden", "other"]);
    assert_eq!(root[1]["roles_of_caller"], json!(["site-admin"]));
    let (_, nobody) = w.get("mallory", "/api/sites").await;
    assert_eq!(nobody, json!([]));
    let (status, _) = send(&w.app, get("/api/sites", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn non_member_commands_404(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.site("demo").await;
    let unknown = w
        .post("mallory", "/api/sites/nowhere/checks", &hot_work_check())
        .await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND);

    // Mallory holds no role at demo: every command looks like an unknown
    // site, and nothing is appended.
    let posts = [
        ("/api/sites/demo/checks", hot_work_check()),
        (
            "/api/sites/demo/permits",
            json!({
                "permit": "P1",
                "permit_type": "facility-maintenance/hot-work",
                "holder": w.actor("mallory"),
                "volume": boxed([55.0, 0.0, 4.0], [58.0, 5.0, 8.0]),
                "window": window(8, 12),
            }),
        ),
        (
            "/api/sites/demo/permits/P1/transitions",
            json!({"transition": {"name": "request"}, "signing_ticket": "pst_x", "statement_hash": H0}),
        ),
        (
            "/api/sites/demo/permits/P1/controls",
            json!({"control": "fire-watch", "signing_ticket": "pst_x", "statement_hash": H0}),
        ),
        (
            "/api/sites/demo/areas",
            json!({
                "area": "A1",
                "label": "x",
                "volume": boxed([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
                "window": window(7, 9),
            }),
        ),
        (
            "/api/sites/demo/roles",
            json!({"actor": w.actor("mallory"), "role": "site-admin"}),
        ),
        (
            "/api/sites/demo/packs/activate",
            json!({"packs": [w.pin], "signing_ticket": "pst_x", "statement_hash": H0}),
        ),
    ];
    for (uri, body) in posts {
        let resp = w.post("mallory", uri, &body).await;
        assert_eq!(resp, unknown, "{uri}");
    }
    for uri in [
        "/api/sites/demo/areas/A1".to_string(),
        format!("/api/sites/demo/roles/{}/issuer", w.actor("ivan")),
    ] {
        let resp = w.delete("mallory", &uri).await;
        assert_eq!(resp, unknown, "{uri}");
    }
    // Nothing was appended: alice's next check is seq 5.
    let (status, resp) = w
        .post("alice", "/api/sites/demo/checks", &hot_work_check())
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["seq"], 5);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn verify_reports_tamper_as_chain_broken(pool: PgPool) {
    let w = world(pool.clone(), ActorConfig::with_injected_time()).await;
    w.site("demo").await;
    let (status, _) = w.get("root", "/api/sites/demo/verify").await;
    assert_eq!(status, StatusCode::OK);

    sqlx::query("ALTER TABLE events DISABLE TRIGGER ALL")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE events SET payload = payload || ' ' WHERE site_id = 'demo' AND seq = 2")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE events ENABLE TRIGGER ALL")
        .execute(&pool)
        .await
        .unwrap();

    let (status, body) = w.get("root", "/api/sites/demo/verify").await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "chain_broken");
    assert_eq!(body["seq"], 2);
    assert!(body["message"].as_str().unwrap().contains("hash"), "{body}");
}

/// A concrete URI for a route pattern.
fn concrete(path: &str) -> String {
    path.replace("{site}", "s1")
        .replace("{permit}", "p1")
        .replace("{area}", "a1")
        .replace("{actor}", "alice")
        .replace("{role}", "r1")
        .replace("{system}", "sys1")
        .replace("{certificate}", "c1")
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn openapi_lists_every_route(pool: PgPool) {
    let app = app(pool).await;
    // No authentication needed.
    let (status, doc) = send(&app, get("/api/openapi.json", None)).await;
    assert_eq!(status, StatusCode::OK, "{doc}");
    assert!(doc["openapi"].as_str().unwrap().starts_with("3.1"), "{doc}");

    let unauthenticated = [
        "/api/health",
        "/api/ready",
        "/api/auth/token",
        "/api/openapi.json",
    ];
    let mut operations = 0;
    for route in permo_server::routes::ROUTES {
        let op = &doc["paths"][route.path][route.method.to_lowercase()];
        assert!(
            op.is_object(),
            "{} {} missing from the document",
            route.method,
            route.path
        );
        operations += 1;
        if unauthenticated.contains(&route.path) {
            assert_eq!(op["security"], json!([]), "{}", route.path);
        } else {
            assert_eq!(op["security"], json!([{"bearer": []}]), "{}", route.path);
        }
    }
    // Nothing documented that is not registered.
    let documented: usize = doc["paths"]
        .as_object()
        .unwrap()
        .values()
        .map(|item| item.as_object().unwrap().len())
        .sum();
    assert_eq!(documented, operations);

    assert_eq!(
        doc["components"]["securitySchemes"]["bearer"]["scheme"],
        "bearer"
    );
    assert!(
        doc["paths"]["/api/sites/{site}/stream"]["get"]["responses"]["200"]["content"]
            ["text/event-stream"]
            .is_object()
    );
    for schema in [
        "CreateSiteRequest",
        "PermitView",
        "ErrorBody",
        "RecordedResponse",
    ] {
        assert!(doc["components"]["schemas"][schema].is_object(), "{schema}");
    }
    // Signed requests require a signing ticket and the statement's hash.
    for schema in [
        "TransitionRequest",
        "ConfirmControlRequest",
        "ActivatePacksRequest",
        "OverrideRequest",
        "DefineSystemRequest",
        "SignedRequest",
        "PlanIsolationRequest",
        "LockPointRequest",
        "ReportLostRequest",
        "JoinIsolationRequest",
    ] {
        let s = &doc["components"]["schemas"][schema];
        for field in ["signing_ticket", "statement_hash"] {
            assert_eq!(s["properties"][field]["type"], "string", "{s}");
            assert!(
                s["required"].as_array().unwrap().contains(&json!(field)),
                "{field}: {s}"
            );
        }
    }
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn every_table_route_is_registered(pool: PgPool) {
    let app = app(pool).await;
    for route in permo_server::routes::ROUTES {
        let req = Request::builder()
            .method(route.method)
            .uri(concrete(route.path))
            .body(Body::empty())
            .unwrap();
        let (status, body) = send(&app, req).await;
        assert!(
            status != StatusCode::NOT_FOUND && status != StatusCode::METHOD_NOT_ALLOWED,
            "{} {} is not routed: {status} {body}",
            route.method,
            route.path
        );
    }
}

// ---------------------------------------------------------------------------
// Final-review fixes
// ---------------------------------------------------------------------------

/// Configuration errors never print a value from the file: the database URL
/// may hold a password.
#[test]
fn sr_srv_009_config_errors_never_print_secrets() {
    for file in [
        // Unquoted: the TOML parser's own message would quote the line.
        "database_url = postgres://u:SECRETPW@h/db",
        "database_url = \"postgres://u:SECRETPW@h/db",
        "database_url = \"postgres://u:SECRETPW@h/db\"\ntick_interval_secs = \"SECRETPW\"",
        "database_url = \"postgres://u:SECRETPW@h/db\"\nbind = \"SECRETPW\"",
        "database_url = \"postgres://u:SECRETPW@h/db\"\nSECRETPW = 1",
        "database_url = \"postgres://u:SECRETPW@h/db\" SECRETPW",
    ] {
        let err = ServerConfig::from_toml(file, &BTreeMap::new()).unwrap_err();
        assert!(matches!(err, ConfigError::Toml(_)), "{err}");
        for text in [err.to_string(), format!("{err:?}")] {
            assert!(!text.contains("SECRETPW"), "{file:?} printed: {text}");
        }
    }
    let err = ServerConfig::from_toml(
        "database_url = postgres://u:SECRETPW@h/db",
        &BTreeMap::new(),
    )
    .unwrap_err();
    let ConfigError::Toml(toml) = &err else {
        panic!("{err}");
    };
    assert_eq!((toml.line, toml.column), (Some(1), Some(16)), "{err}");
    assert!(err.to_string().contains("line 1, column 16"), "{err}");
    // Key names are still named.
    let err = ServerConfig::from_toml("database_url = \"x\"\nbind_addr = 1", &BTreeMap::new())
        .unwrap_err();
    assert!(err.to_string().contains("`database_url`"), "{err}");
}

#[test]
fn config_shutdown_and_concurrency_fields() {
    let cfg = ServerConfig::from_toml("database_url = \"x\"", &BTreeMap::new()).unwrap();
    assert_eq!(cfg.shutdown_grace_secs, 30);
    assert_eq!(cfg.max_concurrent_requests, 512);
    assert_eq!(cfg.max_streams, 256);
    let env: BTreeMap<String, String> = [
        ("PERMO_SHUTDOWN_GRACE_SECS", "5"),
        ("PERMO_MAX_CONCURRENT_REQUESTS", "16"),
        ("PERMO_MAX_STREAMS", "8"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let cfg = ServerConfig::from_toml("database_url = \"x\"", &env).unwrap();
    assert_eq!(cfg.shutdown_grace_secs, 5);
    assert_eq!(cfg.max_concurrent_requests, 16);
    assert_eq!(cfg.max_streams, 8);
    for zero in [
        "shutdown_grace_secs = 0",
        "max_concurrent_requests = 0",
        "max_streams = 0",
    ] {
        assert!(matches!(
            ServerConfig::from_toml(&format!("database_url = \"x\"\n{zero}"), &BTreeMap::new()),
            Err(ConfigError::Invalid { .. })
        ));
    }
    // Unset, the stream cap adapts to leave room for commands and reads.
    for (limits, streams) in [
        ("max_concurrent_requests = 16", 15),
        ("max_concurrent_requests = 257", 256),
        ("max_concurrent_requests = 10000", 256),
        ("max_concurrent_requests = 2", 1),
    ] {
        let cfg =
            ServerConfig::from_toml(&format!("database_url = \"x\"\n{limits}"), &BTreeMap::new())
                .unwrap();
        assert_eq!(cfg.max_streams, streams, "{limits}");
    }
    // Explicit values (and the default when no room is left) must leave
    // room for commands and reads.
    for (limits, ok) in [
        ("max_concurrent_requests = 16\nmax_streams = 16", false),
        ("max_concurrent_requests = 16\nmax_streams = 17", false),
        ("max_concurrent_requests = 16\nmax_streams = 15", true),
    ] {
        let parsed =
            ServerConfig::from_toml(&format!("database_url = \"x\"\n{limits}"), &BTreeMap::new());
        if ok {
            assert!(parsed.is_ok(), "{limits}: {parsed:?}");
        } else {
            assert!(
                matches!(
                    parsed,
                    Err(ConfigError::Invalid {
                        field: "max_streams",
                        ..
                    })
                ),
                "{limits}: {parsed:?}"
            );
        }
    }
    // A single request slot leaves none for streams: the error names
    // max_concurrent_requests, whether or not max_streams is set.
    for limits in [
        "max_concurrent_requests = 1",
        "max_concurrent_requests = 1\nmax_streams = 1",
    ] {
        let parsed =
            ServerConfig::from_toml(&format!("database_url = \"x\"\n{limits}"), &BTreeMap::new());
        assert!(
            matches!(
                parsed,
                Err(ConfigError::Invalid {
                    field: "max_concurrent_requests",
                    reason,
                }) if reason.contains("at least 2")
            ),
            "{limits}: {parsed:?}"
        );
    }
}

/// Redaction understands escaped quotes inside a quoted value: no part of
/// the value is ever printed.
#[test]
fn redaction_handles_escaped_quotes() {
    for file in [
        r#"tick_interval_secs = "ab\"SECRETPW""#,
        r#"tick_interval_secs = "\"SECRETPW\"""#,
        r#"tick_interval_secs = 'a"SECRETPW'"#,
        r#"tick_interval_secs = 'a\"SECRETPW'"#,
        r#"tick_interval_secs = "a\\\"SECRETPW""#,
        r#"bind = "x\"SECRETPW\"y""#,
        r#"bind = 'SECRETPW\'"#,
    ] {
        let file = format!("database_url = \"x\"\n{file}");
        let err = ServerConfig::from_toml(&file, &BTreeMap::new()).unwrap_err();
        assert!(matches!(err, ConfigError::Toml(_)), "{file:?}: {err}");
        for text in [err.to_string(), format!("{err:?}")] {
            assert!(!text.contains("SECRETPW"), "{file:?} printed: {text}");
            assert!(!text.contains("SECRET"), "{file:?} printed: {text}");
        }
    }
}

/// A `serve_on` incarnation on an ephemeral port, healthy.
async fn start_server(
    cfg: &ServerConfig,
) -> (
    std::net::SocketAddr,
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<anyhow::Result<()>>,
) {
    let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(at(7, 0)));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(serve_on_with(
        listener,
        cfg.clone(),
        clock,
        EventTime::Injected,
        async {
            let _ = stopped.await;
        },
    ));
    for _ in 0..250 {
        let response = raw_http(
            addr,
            "GET /api/health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
        )
        .await;
        if response.starts_with("HTTP/1.1 200") {
            return (addr, stop, server);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("server did not become healthy");
}

/// A client that sends half a request header and then stalls.
async fn stalled_client(addr: std::net::SocketAddr) -> tokio::net::TcpStream {
    let mut conn = tokio::net::TcpStream::connect(addr).await.unwrap();
    conn.write_all(b"GET /api/health HTTP/1.1\r\nHost: x\r\n")
        .await
        .unwrap();
    conn
}

fn server_config(opts: &PgConnectOptions, extra: &str) -> ServerConfig {
    ServerConfig::from_toml(
        &format!("request_timeout_secs = 30\n{extra}"),
        &BTreeMap::from([(
            "PERMO_DATABASE_URL".to_string(),
            opts.to_url_lossy().to_string(),
        )]),
    )
    .unwrap()
}

/// A client that never finishes its request header is disconnected after
/// the 10 s header-read timeout.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn stalled_header_is_disconnected(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let (addr, stop, server) = start_server(&server_config(&opts, "")).await;
    let mut conn = stalled_client(addr).await;
    let started = std::time::Instant::now();
    let mut rest = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(20), conn.read_to_end(&mut rest)).await;
    assert!(read.is_ok(), "the stalled connection was not closed");
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_secs(8) && waited <= Duration::from_secs(14),
        "closed after {waited:?}"
    );
    stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(15), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

/// A stalled connection cannot hold up a shutdown: it is abandoned after
/// the grace period (here 1 s, well before the header timeout), and the
/// server stops.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_008_stalled_connection_cannot_block_shutdown(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let (addr, stop, server) = start_server(&server_config(&opts, "shutdown_grace_secs = 1")).await;
    let mut conn = stalled_client(addr).await;
    // Let the server accept it.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let started = std::time::Instant::now();
    stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .expect("shutdown held up by a stalled connection")
        .unwrap()
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
    // The abandoned connection is closed.
    let mut rest = Vec::new();
    tokio::time::timeout(Duration::from_secs(2), conn.read_to_end(&mut rest))
        .await
        .expect("the abandoned connection stayed open")
        .unwrap();
}

/// A timeout says a command may have been recorded only on a command route;
/// the general concurrency limit makes requests wait while every slot is
/// taken, and an open live stream takes none of those slots.
///
/// (Every request shares one timeout and the limiter sits inside it, and
/// the semaphore is FIFO: a slot holder ahead of a waiting request always
/// times out first, so a waiter cannot be made to time out *while waiting*.
/// The test therefore proves the wait itself.)
///
/// No fixed sleeps: the hook counts the checks that have reached it, and a
/// check inside the hook is known to hold its general slot (the limiter
/// wraps the handler). Checks on two sites run in two actors, so both can
/// be inside the hook at once.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn timeouts_and_concurrency_limit(pool: PgPool) {
    // One gate per check that reached the hook: releasing a gate never
    // wakes the wrong check, and a release before the actor waits is kept.
    let gates: Arc<std::sync::Mutex<Vec<Arc<tokio::sync::Notify>>>> = Arc::default();
    let hook_gates = gates.clone();
    let (entered_tx, entered) = tokio::sync::watch::channel(0_usize);
    let hook: permo_server::Hook = Arc::new(move |command| match command {
        permo_events::Command::Check { .. } => {
            let gate = Arc::new(tokio::sync::Notify::new());
            hook_gates.lock().unwrap().push(gate.clone());
            entered_tx.send_modify(|n| *n += 1);
            permo_server::HookAction::Wait(gate)
        }
        _ => permo_server::HookAction::Proceed,
    });
    // Lets every check that has reached the hook so far proceed.
    let release_all = || {
        for gate in gates.lock().unwrap().drain(..) {
            gate.notify_one();
        }
    };
    // Waits (generously) until `n` checks in total have reached the hook.
    let entered_reaches = |n: usize| {
        let mut entered = entered.clone();
        async move {
            tokio::time::timeout(Duration::from_secs(30), entered.wait_for(|e| *e >= n))
                .await
                .expect("a check never reached its actor")
                .unwrap();
        }
    };
    let w = world(
        pool,
        ActorConfig {
            hook: Some(hook),
            ..ActorConfig::with_injected_time()
        },
    )
    .await;
    w.site("demo").await;
    w.site("demo2").await;
    let app_with = |timeout: u64, extra: &str| {
        let clock: Arc<dyn Clock> = w.clock.clone();
        router(AppState {
            store: w.store.clone(),
            registry: w.registry.clone(),
            clock,
            config: ServerConfig::from_toml(
                &format!(
                    "database_url = \"postgres://unused\"\nrequest_timeout_secs = {timeout}\n{extra}"
                ),
                &BTreeMap::new(),
            )
            .unwrap(),
        })
    };

    // A command stuck in its actor: the outcome is unknown.
    let app = app_with(1, "");
    let mut req = post_json("/api/sites/demo/checks", &hot_work_check());
    req.headers_mut()
        .insert(header::AUTHORIZATION, w.auth("alice").parse().unwrap());
    let (status, body) = send(&app, req).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["error"], "timeout");
    assert!(
        body["message"].as_str().unwrap().contains("may or may not"),
        "{body}"
    );
    release_all();

    // Wait until the stuck check has run (the hook's notification is spent).
    let probe = || async {
        let (status, body) = w.get("alice", "/api/sites/demo").await;
        assert_eq!(status, StatusCode::OK, "{body}");
    };
    tokio::time::timeout(Duration::from_secs(5), probe())
        .await
        .unwrap();

    let base = *entered.borrow();
    let app = app_with(60, "max_concurrent_requests = 2\nmax_streams = 1");
    let check = |site: &str| {
        let mut req = post_json(&format!("/api/sites/{site}/checks"), &hot_work_check());
        req.headers_mut()
            .insert(header::AUTHORIZATION, w.auth("alice").parse().unwrap());
        let app = app.clone();
        tokio::spawn(async move { app.oneshot(req).await.unwrap().status() })
    };
    let health = || {
        let app = app.clone();
        tokio::spawn(async move {
            app.oneshot(get("/api/health", None))
                .await
                .unwrap()
                .status()
        })
    };
    // Releases the waiting checks; each is then recorded.
    let release_checks = |held: Vec<tokio::task::JoinHandle<StatusCode>>| {
        release_all();
        async move {
            for task in held {
                let status = tokio::time::timeout(Duration::from_secs(30), task)
                    .await
                    .expect("a released check did not finish")
                    .unwrap();
                assert_eq!(status, StatusCode::CREATED);
            }
        }
    };

    // Two checks stuck in their actors hold both general slots: a health
    // probe waits for a slot, and is served once one is free.
    let held = vec![check("demo"), check("demo2")];
    entered_reaches(base + 2).await;
    let mut waiting = health();
    assert!(
        tokio::time::timeout(Duration::from_millis(500), &mut waiting)
            .await
            .is_err(),
        "a request was served while every general slot was taken"
    );
    release_checks(held).await;
    let status = tokio::time::timeout(Duration::from_secs(30), waiting)
        .await
        .expect("the waiting request was not served once slots were free")
        .unwrap();
    assert_eq!(status, StatusCode::OK);

    // With a stream established (its response is out, so it holds its
    // stream slot) and one check holding a general slot, the other general
    // slot is still free: the stream took a stream slot only.
    let stream = app
        .clone()
        .oneshot(
            Request::get("/api/sites/demo/stream")
                .header(header::AUTHORIZATION, w.auth("alice"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(stream.status(), StatusCode::OK);
    let held = vec![check("demo")];
    entered_reaches(base + 3).await;
    let status = tokio::time::timeout(Duration::from_secs(5), health())
        .await
        .expect("the open stream took a general slot")
        .unwrap();
    assert_eq!(status, StatusCode::OK);
    release_checks(held).await;
    drop(stream);
}

/// `GET /api/sites` lists only running sites and never opens one: a site
/// that cannot be opened is not touched (and does not fail the list).
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn site_list_never_opens_sites(pool: PgPool) {
    let w = world(pool.clone(), ActorConfig::with_injected_time()).await;
    w.site("demo").await;
    w.site("broken").await;
    // `broken` no longer opens (a tampered event).
    sqlx::query("ALTER TABLE events DISABLE TRIGGER ALL")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE events SET payload = payload || ' ' WHERE site_id = 'broken' AND seq = 2")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE events ENABLE TRIGGER ALL")
        .execute(&pool)
        .await
        .unwrap();
    // A fresh server process: nothing is running yet.
    let registry = SiteRegistry::new(
        w.store.clone(),
        w.clock.clone(),
        ActorConfig::with_injected_time(),
    );
    let clock: Arc<dyn Clock> = w.clock.clone();
    let app = router(AppState {
        store: w.store.clone(),
        registry: registry.clone(),
        clock,
        config: config(),
    });
    let req = |uri: &str| {
        Request::get(uri)
            .header(header::AUTHORIZATION, w.auth("alice"))
            .body(Body::empty())
            .unwrap()
    };
    let (status, list) = send(&app, req("/api/sites")).await;
    assert_eq!((status, list), (StatusCode::OK, json!([])));
    assert!(registry.running_sites().await.is_empty());
    // Once `demo` is open it is listed; `broken` is still never opened.
    let (status, _) = send(&app, req("/api/sites/demo")).await;
    assert_eq!(status, StatusCode::OK);
    let (status, list) = send(&app, req("/api/sites")).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list[0]["site"], "demo");
    let running: Vec<String> = registry
        .running_sites()
        .await
        .iter()
        .map(|h| h.site.as_str().to_string())
        .collect();
    assert_eq!(running, ["demo"]);
}

/// Client mistakes in `POST /api/sites` are `422 invalid_input`, not `500`.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn create_site_client_mistakes_422(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    let mut bad_toml = w.site_body("s1");
    bad_toml["site_model_toml"] = json!("this is = = not toml");
    let mut other_id = w.site_body("s2");
    other_id["site"] = json!("not-the-model");
    let mut unknown_pin = w.site_body("s3");
    unknown_pin["packs"][0]["version"] = json!("9.9.9");
    let mut wrong_hash = w.site_body("s4");
    wrong_hash["packs"][0]["content_hash"] = json!("0".repeat(64));
    let mut bad_vocabulary = w.site_body("s5");
    bad_vocabulary["vocabulary_toml"] = json!("[[hazard]]\nnonsense = 1");
    for (name, body) in [
        ("bad toml", bad_toml),
        ("site is not the model's", other_id),
        ("unknown pin", unknown_pin),
        ("wrong pin hash", wrong_hash),
        ("bad vocabulary", bad_vocabulary),
    ] {
        let (status, resp) = w.post("root", "/api/sites", &body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{name}: {resp}");
        assert_eq!(resp["error"], "invalid_input", "{name}: {resp}");
    }
    let (status, list) = w.get("root", "/api/sites").await;
    assert_eq!((status, list), (StatusCode::OK, json!([])));
}

/// Token labels: at most 128 characters, no control characters.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn token_label_validated(pool: PgPool) {
    let app = app(pool).await;
    for label in [
        "x".repeat(129),
        "line\nbreak".to_string(),
        "tab\there".to_string(),
    ] {
        let (status, body) = send(
            &app,
            post_json(
                "/api/auth/token",
                &json!({"username": "alice", "password": PASSWORD, "label": label}),
            ),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{label:?}: {body}"
        );
        assert_eq!(body["error"], "invalid_input");
    }
    let (status, body) = send(
        &app,
        post_json(
            "/api/auth/token",
            &json!({"username": "alice", "password": PASSWORD, "label": "é".repeat(128)}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

/// `POST /api/sites/{site}/release`: site admins only.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn release_is_site_admin_only(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.site("demo").await;
    let (status, body) = w
        .post("mallory", "/api/sites/demo/release", &json!({}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = w.post("alice", "/api/sites/demo/release", &json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, body) = w
        .post("root", "/api/sites/nowhere/release", &json!({}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let req = Request::post("/api/sites/demo/release")
        .header(header::AUTHORIZATION, w.auth("root"))
        .body(Body::empty())
        .unwrap();
    let resp = w.app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
}

/// `POST /release` checks the caller's role on the running actor's snapshot
/// when the site is running (no replay: here a replay would panic), and
/// replays the log only for a site that is not running.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn release_role_check_uses_snapshot(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.site("release-from-snapshot").await;
    w.site("release-by-replay").await;
    permo_store::Store::panic_reading_events_of(&permo_core::SiteId::new("release-from-snapshot"));
    let release = |app: &Router, who: &str, site: &str| {
        let req = Request::post(format!("/api/sites/{site}/release"))
            .header(header::AUTHORIZATION, w.auth(who))
            .body(Body::empty())
            .unwrap();
        let app = app.clone();
        async move { app.oneshot(req).await.unwrap().status() }
    };
    let site = "release-from-snapshot";
    assert_eq!(
        release(&w.app, "mallory", site).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(release(&w.app, "alice", site).await, StatusCode::FORBIDDEN);
    assert_eq!(release(&w.app, "root", site).await, StatusCode::NO_CONTENT);
    assert_eq!(
        release(&w.app, "root", "release-nowhere").await,
        StatusCode::NOT_FOUND
    );
    // A server where nothing is running: the role check replays the log.
    let clock: Arc<dyn Clock> = w.clock.clone();
    let idle = router(AppState {
        store: w.store.clone(),
        registry: SiteRegistry::new(
            w.store.clone(),
            clock.clone(),
            ActorConfig::with_injected_time(),
        ),
        clock,
        config: config(),
    });
    let site = "release-by-replay";
    assert_eq!(release(&idle, "mallory", site).await, StatusCode::NOT_FOUND);
    assert_eq!(release(&idle, "alice", site).await, StatusCode::FORBIDDEN);
    assert_eq!(release(&idle, "root", site).await, StatusCode::NO_CONTENT);
    assert_eq!(
        release(&idle, "root", "release-nowhere").await,
        StatusCode::NOT_FOUND
    );
}

fn post_json_auth(uri: &str, body: &Value, token: &str) -> Request<Body> {
    Request::post(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::from(body.to_string()))
        .unwrap()
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn signing_ticket_endpoint_requires_own_password(pool: PgPool) {
    let app = app(pool).await;
    let (_, body) = login(&app, "alice", PASSWORD).await;
    let token = body["token"].as_str().unwrap().to_string();

    // Unauthenticated: 401 unauthorized.
    let (status, _) = send(
        &app,
        post_json("/api/auth/signing-ticket", &json!({"password": PASSWORD})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Right password: 201 with a pst_ ticket and an expiry 120 s ahead.
    let (status, ok) = send(
        &app,
        post_json_auth(
            "/api/auth/signing-ticket",
            &json!({"password": PASSWORD}),
            &token,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{ok}");
    assert!(ok["ticket"].as_str().unwrap().starts_with("pst_"));
    let expires = chrono::DateTime::parse_from_rfc3339(ok["expires_at"].as_str().unwrap()).unwrap();
    assert_eq!(expires.with_timezone(&Utc), at(7, 2));

    // Wrong password, an over-long one: 401 invalid_credentials, the same
    // body as a failed login.
    let (status, wrong) = send(
        &app,
        post_json_auth(
            "/api/auth/signing-ticket",
            &json!({"password": "not the password at all"}),
            &token,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong["error"], "invalid_credentials");
    let (login_status, login_body) = login(&app, "alice", "not the password at all").await;
    assert_eq!(login_status, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong, login_body);
    let (status, long) = send(
        &app,
        post_json_auth(
            "/api/auth/signing-ticket",
            &json!({"password": "x".repeat(1025)}),
            &token,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(long, login_body);

    // Unknown fields are rejected.
    let (status, _) = send(
        &app,
        post_json_auth(
            "/api/auth/signing-ticket",
            &json!({"password": PASSWORD, "actor": "bob"}),
            &token,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

// ---------------------------------------------------------------------------
// Signed actions (signing tickets → signatures)
// ---------------------------------------------------------------------------

/// `alice` creates the hot-work permit P1 (draft).
async fn draft_p1(w: &World) {
    let (status, resp) = w
        .post(
            "alice",
            "/api/sites/demo/permits",
            &json!({
                "permit": "P1",
                "permit_type": "facility-maintenance/hot-work",
                "holder": w.actor("alice"),
                "volume": boxed([55.0, 0.0, 4.0], [58.0, 5.0, 8.0]),
                "window": window(8, 12),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
}

async fn head(w: &World) -> i64 {
    w.store
        .head(&permo_core::SiteId::new("demo"))
        .await
        .unwrap()
        .0
}

fn request_with(ticket: &str) -> Value {
    json!({
        "transition": {"name": "request"},
        "signing_ticket": ticket,
        "statement_hash": facility_hash(permo_pack::SignableAction::Request),
    })
}

/// A well-formed statement hash that is no statement's.
const H0: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// The hash of the facility pack's statement for `action`.
fn facility_hash(action: permo_pack::SignableAction) -> String {
    let pack = permo_pack::load_pack(std::path::Path::new(&format!(
        "{ROOT}/packs/facility-maintenance"
    )))
    .unwrap();
    let statement = pack.statements.iter().find(|s| s.action == action).unwrap();
    permo_pack::statement_hash(&statement.text)
}

const P1_TRANSITIONS: &str = "/api/sites/demo/permits/P1/transitions";

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn transition_without_ticket_401_no_event(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.trained_site("demo").await;
    draft_p1(&w).await;
    let before = head(&w).await;

    // No ticket at all: the body is invalid.
    let (status, resp) = w
        .post(
            "alice",
            P1_TRANSITIONS,
            &json!({"transition": {"name": "request"}}),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{resp}");
    assert!(
        resp["message"].as_str().unwrap().contains("signing_ticket"),
        "{resp}"
    );

    // An unknown ticket, on every signable endpoint.
    for (uri, body) in [
        (P1_TRANSITIONS, request_with("pst_unknown")),
        (
            "/api/sites/demo/permits/P1/controls",
            json!({"control": "fire-watch", "signing_ticket": "pst_unknown", "statement_hash": H0}),
        ),
        (
            "/api/sites/demo/packs/activate",
            json!({"packs": [w.pin], "signing_ticket": "pst_unknown", "statement_hash": H0}),
        ),
    ] {
        let who = if uri.ends_with("activate") {
            "root"
        } else {
            "alice"
        };
        let (status, resp) = w.post(who, uri, &body).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}: {resp}");
        assert_eq!(resp["error"], "reauthentication_required", "{uri}");
    }

    // A used ticket.
    let ticket = w.ticket("alice").await;
    w.clock.set(at(7, 1));
    let (status, resp) = w
        .post("alice", P1_TRANSITIONS, &request_with(&ticket))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["event"]["outcome"]["state"], "requested", "{resp}");
    let after_first = head(&w).await;
    assert_eq!(after_first, before + 1);
    let (status, resp) = w
        .post("alice", P1_TRANSITIONS, &request_with(&ticket))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{resp}");
    assert_eq!(resp["error"], "reauthentication_required");

    // An expired ticket (expiry is exclusive at +120 s).
    let ticket = w.ticket("alice").await;
    w.clock.set(at(7, 3));
    let (status, resp) = w
        .post(
            "alice",
            P1_TRANSITIONS,
            &json!({
                "transition": {"name": "cancel"},
                "signing_ticket": ticket,
                "statement_hash": facility_hash(permo_pack::SignableAction::Cancel),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{resp}");
    assert_eq!(resp["error"], "reauthentication_required");
    assert_eq!(head(&w).await, after_first, "no event for a refused ticket");
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn ticket_from_other_actor_401(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.site("demo").await;
    draft_p1(&w).await;
    let before = head(&w).await;
    let bobs = w.ticket("bob").await;
    let (status, resp) = w.post("alice", P1_TRANSITIONS, &request_with(&bobs)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{resp}");
    assert_eq!(resp["error"], "reauthentication_required");
    assert_eq!(head(&w).await, before);
    // Bob's ticket was not consumed by alice's attempt.
    let (status, resp) = w.post("bob", P1_TRANSITIONS, &request_with(&bobs)).await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["event"]["by"], json!(w.actor("bob")));
}

/// A non-member's request with a valid ticket is `404` before the ticket is
/// looked at: the ticket stays unconsumed and still signs at a site where
/// the actor is a member.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn non_member_valid_ticket_not_consumed(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.trained_site("demo").await;
    draft_p1(&w).await;
    // A site alice is not a member of.
    let (status, body) = w.post("root", "/api/sites", &w.site_body("other")).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let ticket = w.ticket("alice").await;
    let (status, resp) = w
        .post(
            "alice",
            "/api/sites/other/permits/P1/transitions",
            &request_with(&ticket),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{resp}");
    let unconsumed: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM signing_tickets WHERE used_at IS NULL")
            .fetch_one(&w.store.pool)
            .await
            .unwrap();
    assert_eq!(unconsumed, 1);
    // The same ticket signs at demo.
    let (status, resp) = w
        .post("alice", P1_TRANSITIONS, &request_with(&ticket))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["event"]["outcome"]["state"], "requested", "{resp}");
}

/// The client says which statement it showed (ruling S20): a hash that is
/// not the site's current statement for the action (an outdated text) is
/// recorded as `StatementMismatch`, the ticket consumed and the permit
/// unchanged; a malformed hash is `422` and consumes nothing.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn stale_statement_hash_recorded_as_mismatch(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.site("demo").await;
    draft_p1(&w).await;
    let before = head(&w).await;

    let stale = permo_pack::statement_hash("I request this permit (old wording).");
    let ticket = w.ticket("alice").await;
    for bad in ["", "ABC", &"A".repeat(64), &"0".repeat(63)] {
        let mut body = request_with(&ticket);
        body["statement_hash"] = json!(bad);
        let (status, resp) = w.post("alice", P1_TRANSITIONS, &body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad:?}: {resp}");
        assert!(resp["message"].as_str().unwrap().contains("statement_hash"));
    }
    assert_eq!(head(&w).await, before, "no event for a malformed hash");

    let mut body = request_with(&ticket);
    body["statement_hash"] = json!(stale);
    let (status, resp) = w.post("alice", P1_TRANSITIONS, &body).await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    let event = &resp["event"];
    assert_eq!(event["outcome"]["error"], "StatementMismatch", "{resp}");
    // The signature records what the signer was shown.
    assert_eq!(event["signature"]["statement_hash"], json!(stale), "{resp}");
    assert_eq!(event["signature"]["statement_id"], "request", "{resp}");
    let (_, p1) = w.get("alice", "/api/sites/demo/permits/P1").await;
    assert_eq!(p1["state"], "draft", "{p1}");
    // The ticket was consumed.
    let (status, resp) = w
        .post("alice", P1_TRANSITIONS, &request_with(&ticket))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{resp}");
    assert_eq!(resp["error"], "reauthentication_required");
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn signed_transition_records_statement_hash(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.trained_site("demo").await;
    draft_p1(&w).await;
    let ticket = w.ticket("alice").await;
    w.clock.set(at(7, 1));
    let (status, resp) = w
        .post("alice", P1_TRANSITIONS, &request_with(&ticket))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    let event = &resp["event"];
    assert_eq!(event["outcome"]["state"], "requested", "{resp}");

    let pack = permo_pack::load_pack(std::path::Path::new(&format!(
        "{ROOT}/packs/facility-maintenance"
    )))
    .unwrap();
    let statement = pack
        .statements
        .iter()
        .find(|s| s.action == permo_pack::SignableAction::Request)
        .unwrap();
    let signature = &event["signature"];
    assert_eq!(signature["statement_id"], json!(statement.id), "{resp}");
    assert_eq!(signature["statement_version"], json!(statement.version));
    assert_eq!(
        signature["statement_hash"],
        json!(permo_pack::statement_hash(&statement.text))
    );
    // Re-authenticated when the ticket was issued, before the command time.
    assert_eq!(ts(&signature["reauthenticated_at"]), at(7, 0));
    assert_eq!(ts(&event["now"]), at(7, 1));

    // The stored event carries the same signature, and the site replays.
    let (_, events) = w.get("alice", "/api/sites/demo/events?from=0").await;
    let stored = events.as_array().unwrap().last().unwrap();
    assert_eq!(stored["event"]["signature"], *signature, "{stored}");
    let (status, verify) = w.get("root", "/api/sites/demo/verify").await;
    assert_eq!(status, StatusCode::OK, "{verify}");
}

// ---------------------------------------------------------------------------
// Handover, emergency override and statements
// ---------------------------------------------------------------------------

/// The facility pack as loaded from disk.
fn facility_pack() -> permo_pack::Pack {
    permo_pack::load_pack(std::path::Path::new(&format!(
        "{ROOT}/packs/facility-maintenance"
    )))
    .unwrap()
}

/// `root` grants `who` the role `role` at `demo`.
async fn grant(w: &World, who: &str, role: &str) {
    let (status, body) = w
        .post(
            "root",
            "/api/sites/demo/roles",
            &json!({"actor": w.actor(who), "role": role}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");
}

/// GAS active (08:00); HOT next to it, requested and refused approval
/// (Red) at 08:05.
async fn hot_blocked_next_to_gas(w: &World) {
    gas_active(w).await;
    w.clock.set(at(8, 5));
    let (status, resp) = w
        .post(
            "alice",
            "/api/sites/demo/permits",
            &json!({
                "permit": "HOT",
                "permit_type": "facility-maintenance/hot-work",
                "holder": w.actor("alice"),
                "volume": boxed([15.0, 0.0, 4.0], [16.0, 10.0, 8.0]),
                "window": window(8, 12),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    for (who, name) in [("alice", "request"), ("bob", "approve")] {
        let (status, resp) = w
            .post_signed(
                who,
                "/api/sites/demo/permits/HOT/transitions",
                &json!({"transition": {"name": name}}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{resp}");
    }
    // Approval was refused (Red): still requested.
    let (_, hot) = w.get("alice", "/api/sites/demo/permits/HOT").await;
    assert_eq!(hot["state"], "requested", "{hot}");
}

const HOT_OVERRIDE: &str = "/api/sites/demo/permits/HOT/override";

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn override_over_http_and_report(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.trained_site("demo").await;
    grant(&w, "ivan", "override-authority").await;
    hot_blocked_next_to_gas(&w).await;
    let hot_state = w.get("alice", "/api/sites/demo/permits/HOT").await.1["state"].clone();
    let reason = "Leaking gas line must be cut and capped now";
    let body = json!({"reason": reason, "category": "life-safety", "duration_minutes": 60});

    // Without a valid ticket: 422 (missing) or 401 (unknown), no event.
    let before = head(&w).await;
    let (status, resp) = w.post("ivan", HOT_OVERRIDE, &body).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{resp}");
    assert!(
        resp["message"].as_str().unwrap().contains("signing_ticket"),
        "{resp}"
    );
    let mut unknown = body.clone();
    unknown["signing_ticket"] = json!("pst_unknown");
    unknown["statement_hash"] = json!(H0);
    let (status, resp) = w.post("ivan", HOT_OVERRIDE, &unknown).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{resp}");
    assert_eq!(resp["error"], "reauthentication_required");
    // Unknown fields (a client-chosen actor or time) are refused.
    let mut extra = body.clone();
    extra["expires_at"] = json!(at(23, 0));
    let (status, resp) = w.post_signed("ivan", HOT_OVERRIDE, &extra).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{resp}");
    assert_eq!(head(&w).await, before, "no event without a valid request");

    // Outside the pack's rules: recorded errors, permit unchanged.
    for bad in [
        json!({"reason": reason, "category": "convenience", "duration_minutes": 60}),
        json!({"reason": reason, "category": "life-safety", "duration_minutes": 121}),
        json!({"reason": "", "category": "life-safety", "duration_minutes": 60}),
    ] {
        let (status, resp) = w.post_signed("ivan", HOT_OVERRIDE, &bad).await;
        assert_eq!(status, StatusCode::CREATED, "{resp}");
        assert_eq!(resp["event"]["kind"], "permit_overridden", "{resp}");
        assert_eq!(
            resp["event"]["outcome"]["error"], "InvalidOverride",
            "{resp}"
        );
    }
    // Without the override-authority role: recorded Forbidden.
    let (status, resp) = w.post_signed("bob", HOT_OVERRIDE, &body).await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["event"]["outcome"]["error"], "Forbidden", "{resp}");
    let (_, hot) = w.get("alice", "/api/sites/demo/permits/HOT").await;
    assert_eq!(hot["state"], hot_state, "{hot}");
    assert_eq!(hot["override"], Value::Null, "{hot}");

    // The override, signed with the pack's override statement.
    let (status, resp) = w.post_signed("ivan", HOT_OVERRIDE, &body).await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    let event = &resp["event"];
    assert_eq!(event["kind"], "permit_overridden", "{resp}");
    assert_eq!(event["by"], json!(w.actor("ivan")));
    assert_eq!(
        event["outcome"],
        json!({"result": "state", "state": "active_overridden"}),
        "{resp}"
    );
    let pack = facility_pack();
    let statement = pack
        .statements
        .iter()
        .find(|s| s.action == permo_pack::SignableAction::Override)
        .unwrap();
    assert_eq!(event["signature"]["statement_id"], json!(statement.id));
    assert_eq!(
        event["signature"]["statement_hash"],
        json!(permo_pack::statement_hash(&statement.text))
    );

    // The permit view shows it; the neighbour is suspended by the system.
    let (_, hot) = w.get("alice", "/api/sites/demo/permits/HOT").await;
    assert_eq!(hot["state"], "active_overridden", "{hot}");
    assert_eq!(hot["last_decision"]["verdict"], "red", "{hot}");
    let ov = &hot["override"];
    assert_eq!(ov["by"], json!(w.actor("ivan")), "{hot}");
    assert_eq!(ov["reason"], reason);
    assert_eq!(ov["category"], "life-safety");
    assert_eq!(ts(&ov["signed_at"]), at(8, 5));
    assert_eq!(ts(&ov["expires_at"]), at(9, 5));
    assert_eq!(hot["pending_handover"], Value::Null, "{hot}");
    let (_, gas) = w.get("alice", "/api/sites/demo/permits/GAS").await;
    assert_eq!(gas["state"], "suspended_system", "{gas}");
    assert_eq!(gas["override"], Value::Null, "{gas}");

    // The overrides report: site admins and area authorities.
    for who in ["bob", "root"] {
        let (status, report) = w.get(who, "/api/sites/demo/overrides").await;
        assert_eq!(status, StatusCode::OK, "{who}: {report}");
        let rows = report.as_array().unwrap();
        assert_eq!(rows.len(), 1, "{report}");
        let row = &rows[0];
        assert_eq!(row["permit"], "HOT");
        assert_eq!(row["by"], json!(w.actor("ivan")));
        assert_eq!(row["reason"], reason);
        assert_eq!(row["category"], "life-safety");
        assert_eq!(ts(&row["signed_at"]), at(8, 5));
        assert_eq!(ts(&row["expires_at"]), at(9, 5));
        assert_eq!(row["active"], true);
    }
    // A plain requester (and the override authority itself): 403.
    for who in ["alice", "ivan"] {
        let (status, body) = w.get(who, "/api/sites/demo/overrides").await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{who}: {body}");
        assert_eq!(body["error"], "forbidden");
    }
    // A non-member: 404, for the report and the override alike.
    let (status, resp) = w.get("mallory", "/api/sites/demo/overrides").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{resp}");
    let before = head(&w).await;
    let (status, resp) = w.post_signed("mallory", HOT_OVERRIDE, &body).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{resp}");
    assert_eq!(head(&w).await, before);

    let (status, verify) = w.get("root", "/api/sites/demo/verify").await;
    assert_eq!(status, StatusCode::OK, "{verify}");
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn handover_over_http_two_parties(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.trained_site("demo").await;
    grant(&w, "ivan", "requester").await;
    gas_active(&w).await;
    const GAS: &str = "/api/sites/demo/permits/GAS";
    const GAS_TRANSITIONS: &str = "/api/sites/demo/permits/GAS/transitions";
    let step = |who: &'static str, transition: Value| {
        let w = &w;
        async move {
            let (status, resp) = w
                .post_signed(who, GAS_TRANSITIONS, &json!({"transition": transition}))
                .await;
            assert_eq!(status, StatusCode::CREATED, "{resp}");
            resp
        }
    };
    let offer = json!({"name": "handover", "to": w.actor("ivan")});

    // The holder offers: the holder is unchanged, the offer is shown.
    w.clock.set(at(8, 10));
    let resp = step("alice", offer.clone()).await;
    assert_eq!(resp["event"]["outcome"]["state"], "active", "{resp}");
    let (_, gas) = w.get("bob", GAS).await;
    assert_eq!(gas["holder"], json!(w.actor("alice")), "{gas}");
    let pending = &gas["pending_handover"];
    assert_eq!(pending["to"], json!(w.actor("ivan")), "{gas}");
    assert_eq!(pending["offered_by"], json!(w.actor("alice")));
    assert_eq!(ts(&pending["offered_at"]), at(8, 10));

    // Someone other than the recipient cannot accept.
    let resp = step("bob", json!({"name": "accept_handover"})).await;
    assert_eq!(resp["event"]["outcome"]["result"], "error", "{resp}");
    let (_, gas) = w.get("bob", GAS).await;
    assert_eq!(gas["holder"], json!(w.actor("alice")), "{gas}");
    assert!(gas["pending_handover"].is_object(), "{gas}");

    // The holder withdraws the offer.
    let resp = step("alice", json!({"name": "withdraw_handover"})).await;
    assert_eq!(resp["event"]["outcome"]["state"], "active", "{resp}");
    let (_, gas) = w.get("bob", GAS).await;
    assert_eq!(gas["pending_handover"], Value::Null, "{gas}");
    // Nothing to accept any more.
    let resp = step("ivan", json!({"name": "accept_handover"})).await;
    assert_eq!(
        resp["event"]["outcome"]["error"], "InvalidTransition",
        "{resp}"
    );

    // Offered again and accepted by the recipient, each signing.
    step("alice", offer.clone()).await;
    w.clock.set(at(8, 20));
    let resp = step("ivan", json!({"name": "accept_handover"})).await;
    assert_eq!(resp["event"]["outcome"]["state"], "active", "{resp}");
    assert_eq!(resp["event"]["by"], json!(w.actor("ivan")));
    let statement = facility_pack()
        .statements
        .into_iter()
        .find(|s| s.action == permo_pack::SignableAction::AcceptHandover)
        .unwrap();
    assert_eq!(
        resp["event"]["signature"]["statement_id"],
        json!(statement.id)
    );
    let (_, gas) = w.get("bob", GAS).await;
    assert_eq!(gas["holder"], json!(w.actor("ivan")), "{gas}");
    assert_eq!(gas["pending_handover"], Value::Null, "{gas}");

    // Only the holder offers (S8), and never to themself.
    let resp = step("alice", json!({"name": "handover", "to": w.actor("alice")})).await;
    assert_eq!(resp["event"]["outcome"]["error"], "Forbidden", "{resp}");
    let resp = step("ivan", json!({"name": "handover", "to": w.actor("ivan")})).await;
    assert_eq!(
        resp["event"]["outcome"]["error"], "InvalidTransition",
        "{resp}"
    );
    let (_, gas) = w.get("bob", GAS).await;
    assert_eq!(gas["holder"], json!(w.actor("ivan")), "{gas}");
    assert_eq!(gas["pending_handover"], Value::Null, "{gas}");

    // accept/withdraw take no fields.
    let (status, resp) = w
        .post_signed(
            "ivan",
            GAS_TRANSITIONS,
            &json!({"transition": {"name": "accept_handover", "to": w.actor("ivan")}}),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{resp}");
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn statements_endpoint_lists_text(pool: PgPool) {
    let w = world(pool, ActorConfig::with_injected_time()).await;
    w.site("demo").await;
    let pack = facility_pack();

    let (status, listed) = w.get("alice", "/api/sites/demo/statements").await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    let rows = listed.as_array().unwrap();
    assert_eq!(rows.len(), pack.statements.len(), "{listed}");
    for s in &pack.statements {
        let row = rows
            .iter()
            .find(|r| r["id"] == json!(s.id))
            .unwrap_or_else(|| panic!("statement {} missing: {listed}", s.id));
        assert_eq!(row["version"], json!(s.version), "{row}");
        assert_eq!(row["text"], json!(s.text), "{row}");
        assert_eq!(
            row["hash"],
            json!(permo_pack::statement_hash(&s.text)),
            "{row}"
        );
        assert!(row["action"].is_string(), "{row}");
    }
    let ov = pack
        .statements
        .iter()
        .find(|s| s.action == permo_pack::SignableAction::Override)
        .unwrap();
    let row = rows.iter().find(|r| r["id"] == json!(ov.id)).unwrap();
    assert_eq!(row["action"], "override");

    // Every member may read them; a non-member gets 404.
    let (status, same) = w.get("bob", "/api/sites/demo/statements").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(same, listed);
    let (status, body) = w.get("mallory", "/api/sites/demo/statements").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"], "not_found");
}

// ---------------------------------------------------------------------------
// Login and re-authentication throttling
// ---------------------------------------------------------------------------

/// A router over `store` with a clock the test controls.
fn throttled_app(store: Store) -> (Router, Arc<ManualClock>) {
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let dyn_clock: Arc<dyn Clock> = clock.clone();
    let registry = SiteRegistry::new(
        store.clone(),
        dyn_clock.clone(),
        ActorConfig::with_injected_time(),
    );
    let app = router(AppState {
        store,
        registry,
        clock: dyn_clock,
        config: config(),
    });
    (app, clock)
}

/// `req` as if it arrived on a connection from `ip`.
fn from_peer(mut req: Request<Body>, ip: &str) -> Request<Body> {
    let addr = std::net::SocketAddr::new(ip.parse().unwrap(), 40000);
    req.extensions_mut()
        .insert(axum::extract::ConnectInfo(addr));
    req
}

fn login_req(username: &str, password: &str, ip: &str) -> Request<Body> {
    from_peer(
        post_json(
            "/api/auth/token",
            &json!({"username": username, "password": password, "label": "laptop"}),
        ),
        ip,
    )
}

/// Status, `Retry-After` and body of a response.
async fn send_full(app: &Router, req: Request<Body>) -> (StatusCode, Option<String>, Value) {
    let resp = app.clone().oneshot(req).await.unwrap();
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

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_011_login_throttled_after_five_failures(pool: PgPool) {
    let (app, clock) = throttled_app(store_of(pool).await);
    for _ in 0..5 {
        let (status, retry, _) =
            send_full(&app, login_req("alice", "wrong password!!", "10.0.0.1")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(retry, None);
    }
    // The 6th attempt is refused even with the right password.
    let (status, retry, body) = send_full(&app, login_req("alice", PASSWORD, "10.0.0.1")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert_eq!(body["error"], "too_many_attempts");
    assert_eq!(retry.as_deref(), Some("900"));
    // The block runs from the 5th failure; waiting shortens Retry-After.
    clock.advance(chrono::Duration::minutes(10));
    let (status, retry, _) = send_full(&app, login_req("alice", PASSWORD, "10.0.0.1")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(retry.as_deref(), Some("300"));
    // The username is blocked from any address; an unknown user is
    // indistinguishable (same body and headers).
    let (status, _, same) = send_full(&app, login_req("alice", PASSWORD, "10.0.0.2")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    for _ in 0..5 {
        send_full(&app, login_req("ghost", "wrong password!!", "10.0.0.3")).await;
    }

    let (status, ghost_retry, ghost) = send_full(&app, login_req("ghost", "x", "10.0.0.4")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(ghost, same);
    assert_eq!(ghost_retry.as_deref(), Some("900"));
    // After 15 minutes from the 5th failure the right password works again.
    clock.advance(chrono::Duration::minutes(5));
    let (status, body) = send(&app, login_req("alice", PASSWORD, "10.0.0.1")).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn throttle_by_ip_across_usernames(pool: PgPool) {
    let (app, _clock) = throttled_app(store_of(pool).await);
    for user in ["u1", "u2", "u3", "u4", "u5"] {
        let (status, _, _) = send_full(&app, login_req(user, "wrong password!!", "10.0.0.1")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    // A fresh username (even the real one) from that IP is refused …
    let (status, _, _) = send_full(&app, login_req("alice", PASSWORD, "10.0.0.1")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    // … but not from another IP.
    let (status, body) = send(&app, login_req("alice", PASSWORD, "10.0.0.2")).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // Without a peer address the username is still throttled, no IP is shared.
    for _ in 0..5 {
        let (status, _) = login(&app, "bob", "wrong password!!").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _) = login(&app, "bob", "x").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let (status, _) = login(&app, "alice", PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn success_resets_username_counter(pool: PgPool) {
    let (app, _clock) = throttled_app(store_of(pool).await);
    for round in 0..3 {
        for _ in 0..4 {
            let (status, _, _) = send_full(
                &app,
                login_req("alice", "wrong password!!", &format!("10.0.1.{round}")),
            )
            .await;
            assert_eq!(status, StatusCode::UNAUTHORIZED);
        }
        let (status, body) = send(
            &app,
            login_req("alice", PASSWORD, &format!("10.0.1.{round}")),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "round {round}: {body}");
    }
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn throttled_before_hashing(pool: PgPool) {
    let store = store_of(pool.clone()).await;
    let now = at(7, 0);
    for _ in 0..5 {
        let a = store
            .begin_login("alice", "10.0.0.1", now)
            .await
            .unwrap()
            .unwrap();
        store.finish_login(a, false).await.unwrap();
    }
    // A store that has never hashed anything: its peak must stay 0.
    let fresh = Store::from_pool(pool);
    assert_eq!(fresh.hashing_stats().1, 0);
    let (app, _clock) = throttled_app(fresh.clone());
    for (user, pw) in [("alice", PASSWORD), ("ghost", "whatever password")] {
        let (status, _, _) = send_full(&app, login_req(user, pw, "10.0.0.1")).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    }
    let (status, _, _) = send_full(&app, login_req("alice", PASSWORD, "10.9.9.9")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        fresh.hashing_stats().1,
        0,
        "argon2 ran for a throttled attempt"
    );
}

/// A signing-ticket request for `token` with `pw`, from `ip`.
fn ticket_req(token: &str, pw: &str, ip: &str) -> Request<Body> {
    from_peer(
        post_json_auth("/api/auth/signing-ticket", &json!({"password": pw}), token),
        ip,
    )
}

/// Re-authentication is throttled per account, apart from logins (ruling
/// S19): five wrong passwords block that account's signing tickets from
/// any address, but neither its login nor another account's tickets.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn reauth_failures_throttled_per_account(pool: PgPool) {
    let store = store_of(pool.clone()).await;
    sqlx::query("INSERT INTO actors (actor_id, display_name, created_at) VALUES ($1, $1, $2)")
        .bind("bob")
        .bind(at(6, 0))
        .execute(&pool)
        .await
        .unwrap();
    store
        .create_account(&ActorId::new("bob"), "bob", PASSWORD, at(6, 0))
        .await
        .unwrap();
    let (app, clock) = throttled_app(store);
    let (_, _, body) = send_full(&app, login_req("alice", PASSWORD, "10.0.0.1")).await;
    let alice = body["token"].as_str().unwrap().to_string();
    let (_, _, body) = send_full(&app, login_req("bob", PASSWORD, "10.0.0.1")).await;
    let bob = body["token"].as_str().unwrap().to_string();
    for _ in 0..5 {
        let (status, _, _) =
            send_full(&app, ticket_req(&alice, "wrong password!!", "10.0.0.1")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    // Right password, any address: the account is blocked.
    let (status, retry, body) = send_full(&app, ticket_req(&alice, PASSWORD, "10.0.0.7")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert_eq!(body["error"], "too_many_attempts");
    assert_eq!(retry.as_deref(), Some("900"));
    // Another account from the same address is not.
    let (status, _, body) = send_full(&app, ticket_req(&bob, PASSWORD, "10.0.0.1")).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // The failures do not count toward the login lockout of the username
    // or of the address.
    let (status, _, body) = send_full(&app, login_req("alice", PASSWORD, "10.0.0.1")).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // The block ends 15 minutes after the 5th failure.
    clock.advance(chrono::Duration::minutes(15));
    let (status, _, body) = send_full(&app, ticket_req(&alice, PASSWORD, "10.0.0.1")).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

/// Anonymous login failures (for the username and from the address) never
/// block a signed-in person's re-authentication, so stop-work and override
/// signing cannot be locked out by anonymous guessing (ruling S19).
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn anonymous_lockout_does_not_block_reauth(pool: PgPool) {
    let (app, _clock) = throttled_app(store_of(pool).await);
    let (_, _, body) = send_full(&app, login_req("alice", PASSWORD, "10.0.0.1")).await;
    let alice = body["token"].as_str().unwrap().to_string();
    // Lock out alice's username and the 10.0.0.1 address for logins.
    for _ in 0..5 {
        let (status, _, _) =
            send_full(&app, login_req("alice", "wrong password!!", "10.0.0.1")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _, _) = send_full(&app, login_req("alice", PASSWORD, "10.0.0.2")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let (status, _, _) = send_full(&app, login_req("bob", PASSWORD, "10.0.0.1")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    // Alice's re-authentication still works, from that very address.
    let (status, _, body) = send_full(&app, ticket_req(&alice, PASSWORD, "10.0.0.1")).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert!(body["ticket"].is_string(), "{body}");
    // A wrong re-authentication password is still refused, not throttled.
    let (status, _, _) = send_full(&app, ticket_req(&alice, "wrong password!!", "10.0.0.1")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// Through a real socket the handlers see the peer address: five failures
/// of five usernames from 127.0.0.1 block a sixth, fresh username.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn throttle_uses_the_connection_peer_address(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let url = opts.to_url_lossy().to_string();
    let cfg = ServerConfig::from_toml(
        "request_timeout_secs = 30",
        &BTreeMap::from([("PERMO_DATABASE_URL".to_string(), url)]),
    )
    .unwrap();
    let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(at(7, 0)));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(serve_on_with(
        listener,
        cfg,
        clock,
        EventTime::Injected,
        async {
            let _ = stopped.await;
        },
    ));
    let attempt = |user: &str| {
        let body =
            json!({"username": user, "password": "wrong password!!", "label": "x"}).to_string();
        format!(
            "POST /api/auth/token HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    let mut first = String::new();
    for _ in 0..100 {
        first = raw_http(addr, &attempt("u0")).await;
        if !first.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(first.starts_with("HTTP/1.1 401"), "{first}");
    for user in ["u1", "u2", "u3", "u4"] {
        let r = raw_http(addr, &attempt(user)).await;
        assert!(r.starts_with("HTTP/1.1 401"), "{r}");
    }
    let blocked = raw_http(addr, &attempt("fresh")).await;
    assert!(blocked.starts_with("HTTP/1.1 429"), "{blocked}");
    assert!(
        blocked.to_lowercase().contains("retry-after: 900"),
        "{blocked}"
    );

    stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

/// Racing guesses are admitted atomically: of 50 concurrent wrong-password
/// logins for one username, at most 5 are verified (401), the rest 429.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn concurrent_guesses_are_bounded(pool: PgPool) {
    let (app, _clock) = throttled_app(store_of(pool).await);
    let mut tasks = Vec::new();
    for i in 0..50 {
        let app = app.clone();
        tasks.push(tokio::spawn(async move {
            let ip = format!("10.0.2.{i}");
            send_full(&app, login_req("alice", "wrong password!!", &ip))
                .await
                .0
        }));
    }
    let (mut unauthorized, mut throttled) = (0, 0);
    for t in tasks {
        match t.await.unwrap() {
            StatusCode::UNAUTHORIZED => unauthorized += 1,
            StatusCode::TOO_MANY_REQUESTS => throttled += 1,
            other => panic!("unexpected {other}"),
        }
    }
    assert_eq!((unauthorized, throttled), (5, 45));
}
