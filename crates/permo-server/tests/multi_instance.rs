#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! Several server instances against one database: two `serve_on`
//! incarnations in one test process, each with its own pools, registry,
//! listener and ephemeral port, sharing one per-test database. Event times
//! come from the database clock (the production setting), so permit windows
//! here are relative to the real time.

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::TimeDelta;
use common::{Server, Sse, World, boxed};
use permo_core::{Clock, SiteId, SystemClock, Timestamp};
use permo_events::ENGINE_VERSION;
use permo_server::{ServerConfig, serve_on};
use permo_store::Store;
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{ConnectOptions, PgPool};
use tokio::sync::oneshot;

/// The header a client sends with a read to see its own writes.
const MIN_SEQ_HEADER: &str = "Permo-Min-Seq";

const NAMES: &[&str] = &["root", "alice", "bob", "ivan", "carol"];

/// A clock that runs `delta` ahead of (or behind) the real time.
struct Skewed(TimeDelta);

impl Clock for Skewed {
    fn now(&self) -> Timestamp {
        chrono::Utc::now() + self.0
    }
}

/// The server configuration of an instance: the test database, ticks that
/// never fire during a test, and `extra` environment overrides.
fn config(opts: &PgConnectOptions, extra: &[(&str, &str)]) -> ServerConfig {
    let mut env = BTreeMap::from([
        (
            "PERMO_DATABASE_URL".to_string(),
            opts.to_url_lossy().to_string(),
        ),
        ("PERMO_TICK_INTERVAL_SECS".to_string(), "3600".to_string()),
    ]);
    for (key, value) in extra {
        env.insert((*key).to_string(), (*value).to_string());
    }
    ServerConfig::from_toml("request_timeout_secs = 30", &env).unwrap()
}

/// Starts an instance (database event times) and waits until it is healthy;
/// the error `serve_on` ended with when it refused to start.
async fn try_start(
    cfg: &ServerConfig,
    clock: Arc<dyn Clock>,
    http: &reqwest::Client,
) -> Result<Server, anyhow::Error> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (stop, stopped) = oneshot::channel::<()>();
    let mut task = tokio::spawn(serve_on(listener, cfg.clone(), clock, async {
        let _ = stopped.await;
    }));
    for _ in 0..500 {
        if task.is_finished() {
            return Err((&mut task).await.unwrap().unwrap_err());
        }
        if let Ok(resp) = http.get(format!("{base}/api/health")).send().await
            && resp.status() == StatusCode::OK
        {
            return Ok(Server { base, stop, task });
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("instance did not become healthy");
}

async fn start(cfg: &ServerConfig, http: &reqwest::Client) -> Server {
    try_start(cfg, Arc::new(SystemClock), http).await.unwrap()
}

/// A world with two instances (A and B) running before any site exists.
async fn two_instances(opts: &PgConnectOptions) -> (World, Server, Server) {
    let w = World::new(opts, NAMES).await;
    let a = start(&w.cfg, &w.client.http).await;
    let b = start(&w.cfg, &w.client.http).await;
    (w, a, b)
}

/// A permit window starting `from_min` and ending `to_min` minutes from now.
fn window_from_now(from_min: i64, to_min: i64) -> Value {
    let now = chrono::Utc::now();
    json!({
        "start": now + TimeDelta::minutes(from_min),
        "end": now + TimeDelta::minutes(to_min),
    })
}

/// A read with an optional `Permo-Min-Seq`.
async fn get_at(
    w: &World,
    server: &Server,
    who: &str,
    path: &str,
    min_seq: Option<&str>,
) -> (StatusCode, Value) {
    let mut req = w
        .client
        .http
        .get(format!("{}{path}", server.base))
        .bearer_auth(&w.client.tokens[who]);
    if let Some(min_seq) = min_seq {
        req = req.header(MIN_SEQ_HEADER, min_seq);
    }
    common::json_of(req.send().await.unwrap()).await
}

/// `root` grants `role` to `who` through `server`; the event's seq.
async fn grant(w: &World, server: &Server, who: &str, role: &str) -> i64 {
    let (status, body) = w
        .client
        .post(
            server,
            "root",
            "/api/sites/demo/roles",
            &json!({"actor": w.actors[who], "role": role}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["seq"].as_i64().unwrap()
}

async fn site_seq(w: &World, server: &Server, min_seq: Option<&str>) -> i64 {
    let (status, body) = get_at(w, server, "root", "/api/sites/demo", min_seq).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["seq"].as_i64().unwrap()
}

/// The ids of the next `n` frames of `feed`.
async fn next_ids(feed: &mut Sse, n: usize) -> Vec<i64> {
    let mut ids = Vec::new();
    for _ in 0..n {
        ids.push(feed.next().await.id.unwrap());
    }
    ids
}

/// Nothing more arrives on `feed` for a moment (no duplicate, no extra).
async fn assert_quiet(feed: &mut Sse) {
    let more = feed.next_within(Duration::from_millis(400)).await;
    assert!(more.is_err(), "unexpected frame: {more:?}");
}

/// The roles `carol` is granted one after another, one event each.
const CAROL_ROLES: [&str; 6] = [
    "requester",
    "area-authority",
    "issuer",
    "fire-watch",
    "gas-tester",
    "override-authority",
];

async fn permit_states(w: &World, server: &Server, min_seq: i64) -> BTreeMap<String, String> {
    let (status, permits) = get_at(
        w,
        server,
        "alice",
        "/api/sites/demo/permits",
        Some(&min_seq.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{permits}");
    permits
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["id"].as_str().unwrap().to_string(),
                p["state"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn two_instances_conflicting_approvals_over_http(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let (w, a, b) = two_instances(&opts).await;
    w.demo_site(
        &a,
        &[
            ("alice", "requester"),
            ("bob", "area-authority"),
            ("ivan", "issuer"),
        ],
    )
    .await;
    // Hot work and gas-line work in one room at one time are forbidden.
    let room = boxed([22.0, 2.0, 4.0], [30.0, 10.0, 8.0]);
    let mut seq = 0;
    for (id, ty) in [("hot", "hot-work"), ("gas", "gas-line-work")] {
        let (status, body) = w
            .client
            .post(
                &a,
                "alice",
                "/api/sites/demo/permits",
                &json!({
                    "permit": id,
                    "permit_type": format!("facility-maintenance/{ty}"),
                    "holder": w.actors["alice"],
                    "volume": room,
                    "window": window_from_now(60, 300),
                }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");
        let (status, body) = w
            .client
            .post_signed(
                &a,
                "alice",
                &format!("/api/sites/demo/permits/{id}/transitions"),
                &json!({"transition": {"name": "request"}}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        seq = body["seq"].as_i64().unwrap();
    }
    // The area authority approves one permit through each instance at once.
    let approve = json!({"transition": {"name": "approve"}});
    let (ra, rb) = tokio::join!(
        w.client.post_signed(
            &a,
            "bob",
            "/api/sites/demo/permits/hot/transitions",
            &approve,
        ),
        w.client.post_signed(
            &b,
            "bob",
            "/api/sites/demo/permits/gas/transitions",
            &approve,
        ),
    );
    for (status, body) in [&ra, &rb] {
        assert_eq!(*status, StatusCode::CREATED, "{body}");
    }
    let outcomes = [&ra.1, &rb.1].map(|body| body["event"]["outcome"].clone());
    let approved = json!({"result": "state", "state": "approved"});
    assert_eq!(
        outcomes.iter().filter(|o| **o == approved).count(),
        1,
        "exactly one approval wins: {outcomes:?}"
    );
    let loser = outcomes.iter().find(|o| **o != approved).unwrap();
    assert_eq!(loser["result"], "error", "{loser}");
    let head = ra.1["seq"]
        .as_i64()
        .unwrap()
        .max(rb.1["seq"].as_i64().unwrap());
    assert!(head > seq);
    // Both instances agree: one approved, one still requested.
    for server in [&a, &b] {
        let states = permit_states(&w, server, head).await;
        let mut got: Vec<&str> = states.values().map(String::as_str).collect();
        got.sort_unstable();
        assert_eq!(got, ["approved", "requested"], "{states:?}");
    }
    w.store.verify_chain(&SiteId::new("demo")).await.unwrap();
    a.stop().await;
    b.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn live_stream_on_b_delivers_write_on_a(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let (w, a, b) = two_instances(&opts).await;
    w.demo_site(&a, &[("alice", "requester")]).await;
    // B opens the site (it was created on A) and a stream starts live.
    let mut live = w.client.stream(&b, "alice", "/api/sites/demo/stream").await;
    let head = site_seq(&w, &b, None).await;
    let mut last = head;
    for role in CAROL_ROLES {
        last = grant(&w, &a, "carol", role).await;
    }
    let want: Vec<i64> = (head + 1..=last).collect();
    assert_eq!(want.len(), CAROL_ROLES.len());
    assert_eq!(next_ids(&mut live, want.len()).await, want);
    assert_quiet(&mut live).await;
    // A stream resuming from the old head replays and joins the live part
    // without a gap or a duplicate.
    let mut resumed = w
        .client
        .stream(&b, "alice", &format!("/api/sites/demo/stream?from={head}"))
        .await;
    assert_eq!(next_ids(&mut resumed, want.len()).await, want);
    grant(&w, &a, "alice", "fire-watch").await;
    assert_eq!(next_ids(&mut resumed, 1).await, [last + 1]);
    assert_eq!(next_ids(&mut live, 1).await, [last + 1]);
    assert_quiet(&mut resumed).await;
    a.stop().await;
    b.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_015_streams_deliver_events_from_every_instance(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let (w, a, b) = two_instances(&opts).await;
    w.demo_site(&a, &[("alice", "requester")]).await;
    let head = site_seq(&w, &a, None).await;
    assert_eq!(site_seq(&w, &b, None).await, head);
    let mut on_a = w.client.stream(&a, "alice", "/api/sites/demo/stream").await;
    let mut on_b = w.client.stream(&b, "alice", "/api/sites/demo/stream").await;
    // Writes alternate between the instances.
    for (n, role) in CAROL_ROLES.into_iter().enumerate() {
        let server = if n % 2 == 0 { &a } else { &b };
        assert_eq!(grant(&w, server, "carol", role).await, head + 1 + n as i64);
    }
    let want: Vec<i64> = (head + 1..=head + CAROL_ROLES.len() as i64).collect();
    // Every stream carries every instance's events, in order, once.
    assert_eq!(next_ids(&mut on_a, want.len()).await, want);
    assert_eq!(next_ids(&mut on_b, want.len()).await, want);
    assert_quiet(&mut on_a).await;
    assert_quiet(&mut on_b).await;
    a.stop().await;
    b.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn min_seq_read_sees_write_from_other_instance(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let a = start(&w.cfg, &w.client.http).await;
    // B's `LISTEN` connection cannot connect: it learns of nothing by
    // notification, so only the header can make its read current.
    let blind = config(
        &opts,
        &[(
            "PERMO_LISTEN_DATABASE_URL",
            "postgres://nobody:x@127.0.0.1:1/none",
        )],
    );
    let b = start(&blind, &w.client.http).await;
    w.demo_site(&a, &[("alice", "requester")]).await;
    let before = site_seq(&w, &b, None).await;
    let written = grant(&w, &a, "carol", "requester").await;
    assert_eq!(written, before + 1);
    // Without the header B answers from what it has seen.
    assert_eq!(site_seq(&w, &b, None).await, before);
    // With it, B catches up first and answers from state that has the write.
    assert_eq!(site_seq(&w, &b, Some(&written.to_string())).await, written);
    let (status, members) = get_at(
        &w,
        &b,
        "root",
        "/api/sites/demo/members",
        Some(&written.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{members}");
    let carol = w.actors["carol"].as_str();
    assert!(
        members
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["actor"] == carol),
        "{members}"
    );
    // A stream resumed from a seq B has not seen replays it, too.
    let again = grant(&w, &a, "carol", "issuer").await;
    let mut resumed = w
        .client
        .stream(
            &b,
            "alice",
            &format!("/api/sites/demo/stream?from={}", again - 1),
        )
        .await;
    assert_eq!(next_ids(&mut resumed, 1).await, [again]);
    // A seq the log does not have is refused, not answered with stale state.
    let beyond = (again + 100).to_string();
    let (status, body) = get_at(&w, &b, "root", "/api/sites/demo", Some(&beyond)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"], "invalid_input", "{body}");
    a.stop().await;
    b.stop().await;
}

/// Backends currently running `LISTEN` in the test database.
async fn listener_pids(pool: &PgPool) -> Vec<i32> {
    sqlx::query_scalar(
        "SELECT pid FROM pg_stat_activity \
         WHERE datname = current_database() AND query LIKE 'LISTEN %' ORDER BY pid",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn listener_reconnect_catches_up(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let (w, a, b) = two_instances(&opts).await;
    w.demo_site(&a, &[("alice", "requester")]).await;
    let mut feed = w.client.stream(&b, "alice", "/api/sites/demo/stream").await;
    let head = site_seq(&w, &b, None).await;
    let admin = PgPool::connect_with(opts.clone()).await.unwrap();
    let old = listener_pids(&admin).await;
    assert_eq!(old.len(), 2, "one LISTEN connection per instance: {old:?}");
    for pid in &old {
        let (killed,): (bool,) = sqlx::query_as("SELECT pg_terminate_backend($1)")
            .bind(pid)
            .fetch_one(&admin)
            .await
            .unwrap();
        assert!(killed);
    }
    // Written while no instance listens: B hears nothing of it.
    let written = grant(&w, &a, "carol", "requester").await;
    assert_eq!(written, head + 1);
    // B's listener reconnects and every open site catches up: its stream
    // and its reads (no header) see the write.
    assert_eq!(next_ids(&mut feed, 1).await, [written]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while site_seq(&w, &b, None).await != written {
        assert!(Instant::now() < deadline, "B never caught up");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut renewed = listener_pids(&admin).await;
    while renewed.len() != 2 || renewed.iter().any(|pid| old.contains(pid)) {
        assert!(Instant::now() < deadline, "listeners never reconnected");
        tokio::time::sleep(Duration::from_millis(50)).await;
        renewed = listener_pids(&admin).await;
    }
    // And notifications flow again.
    let next = grant(&w, &a, "carol", "issuer").await;
    assert_eq!(next_ids(&mut feed, 1).await, [next]);
    a.stop().await;
    b.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn lock_timeout_answers_503_and_records_nothing(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let (w, a, b) = two_instances(&opts).await;
    w.demo_site(&a, &[("alice", "requester")]).await;
    let demo = SiteId::new("demo");
    let before = w.store.head(&demo).await.unwrap().0;
    // Something else holds the site's write lock (a stuck writer).
    let holder = Store::connect(opts.to_url_lossy().as_ref()).await.unwrap();
    let held = holder.begin_site_write(&demo).await.unwrap();
    let started = Instant::now();
    let (status, body) = w
        .client
        .post(
            &b,
            "root",
            "/api/sites/demo/roles",
            &json!({"actor": w.actors["carol"], "role": "requester"}),
        )
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["error"], "busy", "{body}");
    assert!(
        started.elapsed() >= Duration::from_secs(3),
        "answered before the lock timeout: {:?}",
        started.elapsed()
    );
    assert_eq!(w.store.head(&demo).await.unwrap().0, before);
    // Released: the same command now records.
    drop(held);
    let seq = grant(&w, &b, "carol", "requester").await;
    assert_eq!(seq, before + 1);
    a.stop().await;
    b.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn site_created_on_a_opens_on_b(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let (w, a, b) = two_instances(&opts).await;
    // Unknown on B: not found, and not remembered as unknown.
    let (status, _) = get_at(&w, &b, "root", "/api/sites/demo", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    w.demo_site(&a, &[("alice", "requester")]).await;
    let (status, body) = get_at(&w, &b, "alice", "/api/sites/demo", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["roles_of_caller"], json!(["requester"]), "{body}");
    // And B writes to it.
    let seq = grant(&w, &b, "carol", "requester").await;
    assert_eq!(site_seq(&w, &a, Some(&seq.to_string())).await, seq);
    a.stop().await;
    b.stop().await;
}

#[sqlx::test(migrations = false)]
async fn concurrent_first_start_migrates_once(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let cfg = config(&opts, &[]);
    let http = reqwest::Client::new();
    let (a, b) = tokio::join!(
        try_start(&cfg, Arc::new(SystemClock), &http),
        try_start(&cfg, Arc::new(SystemClock), &http),
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    let pool = PgPool::connect_with(opts.clone()).await.unwrap();
    let applied: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE success")
        .fetch_one(&pool)
        .await
        .unwrap();
    let files = std::fs::read_dir(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../permo-store/migrations"
    ))
    .unwrap()
    .filter(|e| {
        e.as_ref()
            .unwrap()
            .path()
            .extension()
            .is_some_and(|x| x == "sql")
    })
    .count();
    assert_eq!(applied, i64::try_from(files).unwrap());
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(total, applied, "every migration recorded once");
    let live = Store::from_pool(pool).live_instances(30).await.unwrap();
    assert_eq!(live.len(), 2, "{live:?}");
    a.stop().await;
    b.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_016_clock_check(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let cfg = config(&opts, &[]);
    let http = reqwest::Client::new();
    let store = Store::connect(opts.to_url_lossy().as_ref()).await.unwrap();
    // 31 s off, either way: refused, and nothing registered.
    for delta in [31, -31] {
        let err = try_start(&cfg, Arc::new(Skewed(TimeDelta::seconds(delta))), &http)
            .await
            .err()
            .expect("a clock 31 s off must refuse to start");
        assert!(format!("{err:#}").contains("clock"), "{err:#}");
        assert!(store.live_instances(30).await.unwrap().is_empty());
    }
    // 3 s off: warned about (see `skew_thresholds`), and it starts.
    let skewed = try_start(&cfg, Arc::new(Skewed(TimeDelta::seconds(3))), &http)
        .await
        .unwrap();
    assert_eq!(store.live_instances(30).await.unwrap().len(), 1);
    skewed.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_017_mixed_engine_versions_refused(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let cfg = config(&opts, &[]);
    let http = reqwest::Client::new();
    let pool = PgPool::connect_with(opts.clone()).await.unwrap();
    let store = Store::from_pool(pool.clone());
    // A live peer on another engine version.
    store
        .register_instance("peer-on-another-version", "0.0.0-other")
        .await
        .unwrap();
    let err = try_start(&cfg, Arc::new(SystemClock), &http)
        .await
        .err()
        .expect("a live peer on another engine version must refuse the start");
    let message = format!("{err:#}");
    assert!(message.contains("engine version"), "{message}");
    assert!(message.contains("0.0.0-other"), "{message}");
    // The same peer, long silent, is not live: the start goes through.
    sqlx::query(
        "UPDATE instances SET last_seen = now() - interval '60 seconds' \
         WHERE instance = 'peer-on-another-version'",
    )
    .execute(&pool)
    .await
    .unwrap();
    let server = start(&cfg, &http).await;
    let live = store.live_instances(30).await.unwrap();
    assert_eq!(live.len(), 1, "{live:?}");
    assert_eq!(live[0].engine_version, ENGINE_VERSION);
    // A second instance of the same version is fine; both leave on stop.
    let second = start(&cfg, &http).await;
    assert_eq!(store.live_instances(30).await.unwrap().len(), 2);
    server.stop().await;
    second.stop().await;
    assert!(store.live_instances(30).await.unwrap().is_empty());
}

/// Whether a session can take the instance key exclusively, as an old
/// single-instance binary would (released again at once when it can).
async fn exclusive_available(pool: &PgPool) -> bool {
    let mut conn = pool.acquire().await.unwrap().detach();
    let (got,): (bool,) = sqlx::query_as("SELECT pg_try_advisory_lock($1)")
        .bind(0x0050_4552_4D4F_i64)
        .fetch_one(&mut conn)
        .await
        .unwrap();
    got
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn old_single_instance_server_excluded(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let cfg = config(&opts, &[]);
    let http = reqwest::Client::new();
    let pool = PgPool::connect_with(opts.clone()).await.unwrap();
    let a = start(&cfg, &http).await;
    let b = start(&cfg, &http).await;
    // While any new instance runs, an old binary cannot take the key.
    assert!(!exclusive_available(&pool).await);
    a.stop().await;
    assert!(!exclusive_available(&pool).await, "B still holds it");
    b.stop().await;
    // Once all are gone, an old binary can; while it runs, new ones refuse.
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
    let err = try_start(&cfg, Arc::new(SystemClock), &http)
        .await
        .err()
        .expect("an old single-instance server must exclude new instances");
    assert!(
        matches!(
            err.downcast_ref::<permo_store::StoreError>(),
            Some(permo_store::StoreError::InstanceLocked)
        ),
        "{err:#}"
    );
    assert!(format!("{err:#}").contains("single-instance"), "{err:#}");
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn min_seq_header_rejects_garbage(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let a = start(&w.cfg, &w.client.http).await;
    w.demo_site(&a, &[("alice", "requester")]).await;
    let head = site_seq(&w, &a, None).await;
    for bad in ["abc", "-1", "1.5", "+1", "", "0x10", "99999999999999999999"] {
        let (status, body) = get_at(&w, &a, "alice", "/api/sites/demo/permits", Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad:?}: {body}");
        assert_eq!(body["error"], "bad_request", "{bad:?}: {body}");
    }
    // Two values are as bad as a malformed one.
    let resp = w
        .client
        .http
        .get(format!("{}/api/sites/demo", a.base))
        .bearer_auth(&w.client.tokens["alice"])
        .header(MIN_SEQ_HEADER, "1")
        .header(MIN_SEQ_HEADER, "2")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    // Well-formed values are fine, at or below the head...
    for ok in ["0", "1", &head.to_string()] {
        let (status, body) = get_at(&w, &a, "alice", "/api/sites/demo/permits", Some(ok)).await;
        assert_eq!(status, StatusCode::OK, "{ok:?}: {body}");
    }
    // ...and beyond it the log cannot answer.
    let (status, body) = get_at(
        &w,
        &a,
        "alice",
        "/api/sites/demo/permits",
        Some(&(head + 1).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    // Authentication still comes first.
    let resp = w
        .client
        .http
        .get(format!("{}/api/sites/demo/permits", a.base))
        .header(MIN_SEQ_HEADER, "abc")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    a.stop().await;
}
