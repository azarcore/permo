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
use sqlx::{ConnectOptions, Connection, PgPool};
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

/// An instance whose `LISTEN` connection is cut right after startup (the
/// instance lock and the migrations use the same direct URL, so it has to be
/// reachable while starting): it hears of no write by notification. The
/// forwarder must outlive the instance.
async fn blind_instance(w: &World, opts: &PgConnectOptions) -> (Server, Proxy) {
    let proxy = Proxy::start(([127, 0, 0, 1], opts.get_port()).into()).await;
    let via_proxy = opts
        .clone()
        .host("127.0.0.1")
        .port(proxy.addr.port())
        .to_url_lossy()
        .to_string();
    let cfg = config(opts, &[("PERMO_LISTEN_DATABASE_URL", &via_proxy)]);
    let b = start(&cfg, &w.client.http).await;
    proxy.cut();
    (b, proxy)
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
    w.trained_demo_site(
        &a,
        &[
            ("alice", "requester"),
            ("bob", "area-authority"),
            ("ivan", "issuer"),
        ],
    )
    .await;
    // Hot work and gas-line work in one room at one time are forbidden.
    // Gas-line work must name a system it needs isolated to be requested.
    let (status, body) = w
        .client
        .post_signed(
            &a,
            "root",
            "/api/sites/demo/systems",
            &json!({"system": common::gas_supply()}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");
    let room = boxed([22.0, 2.0, 4.0], [30.0, 10.0, 8.0]);
    let mut seq = 0;
    for (id, ty, systems) in [
        ("hot", "hot-work", json!([])),
        ("gas", "gas-line-work", common::gas_needs()),
    ] {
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
                    "systems": systems,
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
    // B opens the site now: its state is about to go stale.
    assert_eq!(site_seq(&w, &b, None).await, seq);
    // Tickets and statement hashes first, so the two approvals reach the
    // actors without delay.
    let mut approvals = Vec::new();
    for (server, id) in [(&a, "hot"), (&b, "gas")] {
        let path = format!("/api/sites/demo/permits/{id}/transitions");
        let (status, ticket) = w
            .client
            .post(
                server,
                "bob",
                "/api/auth/signing-ticket",
                &json!({"password": common::PASSWORD}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{ticket}");
        let (_, statements) = w
            .client
            .get(server, "bob", "/api/sites/demo/statements")
            .await;
        let body = json!({
            "transition": {"name": "approve"},
            "signing_ticket": ticket["ticket"],
            "statement_hash": common::statement_hash_for(&statements, &path, &json!({"transition": {"name": "approve"}})),
        });
        approvals.push((server, path, body));
    }
    // Something holds the site's write lock while both approvals arrive, so
    // both actors wait for it with state that does not have the other's
    // approval; released once both are waiting.
    let demo = SiteId::new("demo");
    let holder = Store::connect(opts.to_url_lossy().as_ref()).await.unwrap();
    let held = holder.begin_site_write(&demo).await.unwrap();
    let posts = approvals.iter().map(|(server, path, body)| {
        let w = &w;
        async move { w.client.post(server, "bob", path, body).await }
    });
    let release = async {
        let admin = PgPool::connect_with(opts.clone()).await.unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' AND NOT granted \
                 AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
            )
            .fetch_one(&admin)
            .await
            .unwrap();
            if waiting >= 2 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "only {waiting} writer(s) waiting"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // Both writers are parked at the lock with state that has neither
        // approval: the log still ends where it did, so each decides on
        // state the other's write is about to make stale.
        assert_eq!(w.store.head(&demo).await.unwrap().0, seq);
        drop(held);
    };
    let (results, ()) = tokio::join!(futures::future::join_all(posts), release);
    for (status, body) in &results {
        // Neither is a conflict: each caught up under the lock.
        assert_eq!(*status, StatusCode::CREATED, "{body}");
    }
    let outcomes: Vec<Value> = results
        .iter()
        .map(|(_, body)| body["event"]["outcome"].clone())
        .collect();
    let approved = json!({"result": "state", "state": "approved"});
    assert_eq!(
        outcomes.iter().filter(|o| **o == approved).count(),
        1,
        "exactly one approval wins: {outcomes:?}"
    );
    let loser = outcomes.iter().find(|o| **o != approved).unwrap();
    assert_eq!(loser["result"], "error", "{loser}");
    assert_eq!(loser["error"], "Blocked", "{loser}");
    let head = results
        .iter()
        .map(|(_, body)| body["seq"].as_i64().unwrap())
        .max()
        .unwrap();
    assert_eq!(head, seq + 2);
    // Both instances agree: one approved, one still requested.
    for server in [&a, &b] {
        let states = permit_states(&w, server, head).await;
        let mut got: Vec<&str> = states.values().map(String::as_str).collect();
        got.sort_unstable();
        assert_eq!(got, ["approved", "requested"], "{states:?}");
    }
    w.store.verify_chain(&demo).await.unwrap();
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
    let (b, _proxy) = blind_instance(&w, &opts).await;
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
    assert_eq!(body["error"], "beyond_head", "{body}");
    a.stop().await;
    b.stop().await;
}

/// A TCP forwarder in front of the database that a test can cut (open
/// connections die, new ones are dropped at once) and restore.
struct Proxy {
    addr: std::net::SocketAddr,
    cut: Arc<std::sync::atomic::AtomicBool>,
    conns: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>>,
    accept: tokio::task::JoinHandle<()>,
    /// While set, connections are held open but nothing is forwarded.
    frozen: Arc<std::sync::atomic::AtomicBool>,
    freeze_now: Arc<tokio::sync::Notify>,
}

impl Proxy {
    async fn start(target: std::net::SocketAddr) -> Proxy {
        use std::sync::atomic::Ordering;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let cut = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let conns = Arc::new(std::sync::Mutex::new(Vec::new()));
        let frozen = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let freeze_now = Arc::new(tokio::sync::Notify::new());
        let (cut2, conns2) = (cut.clone(), conns.clone());
        let (frozen2, freeze_now2) = (frozen.clone(), freeze_now.clone());
        let accept = tokio::spawn(async move {
            loop {
                let Ok((mut inbound, _)) = listener.accept().await else {
                    return;
                };
                if cut2.load(Ordering::SeqCst) {
                    continue; // dropped: the client sees a closed connection
                }
                let (frozen3, freeze_now3) = (frozen2.clone(), freeze_now2.clone());
                let conn = tokio::spawn(async move {
                    if frozen3.load(Ordering::SeqCst) {
                        // Held open, never answered (a half-open connection).
                        let _held = inbound;
                        std::future::pending::<()>().await;
                        return;
                    }
                    if let Ok(mut outbound) = tokio::net::TcpStream::connect(target).await {
                        let frozen_now = freeze_now3.notified();
                        tokio::select! {
                            _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound) => {}
                            () = frozen_now => {
                                let _held = (inbound, outbound);
                                std::future::pending::<()>().await;
                            }
                        }
                    }
                });
                conns2.lock().unwrap().push(conn);
            }
        });
        Proxy {
            addr,
            cut,
            conns,
            accept,
            frozen,
            freeze_now,
        }
    }

    /// Kills every open connection and refuses new ones.
    fn cut(&self) {
        self.cut.store(true, std::sync::atomic::Ordering::SeqCst);
        for conn in self.conns.lock().unwrap().drain(..) {
            conn.abort();
        }
    }

    fn restore(&self) {
        self.cut.store(false, std::sync::atomic::Ordering::SeqCst);
        if self.frozen.swap(false, std::sync::atomic::Ordering::SeqCst) {
            // Frozen connections are dropped (the peers see them close).
            for conn in self.conns.lock().unwrap().drain(..) {
                conn.abort();
            }
        }
    }

    /// Keeps every connection open (now and for new ones) but forwards
    /// nothing: the peers hang instead of failing.
    fn freeze(&self) {
        self.frozen.store(true, std::sync::atomic::Ordering::SeqCst);
        self.freeze_now.notify_waiters();
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.accept.abort();
        self.cut();
    }
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn listener_reconnect_catches_up(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let a = start(&w.cfg, &w.client.http).await;
    // B's `LISTEN` connection goes through a forwarder the test can cut.
    let proxy = Proxy::start(([127, 0, 0, 1], opts.get_port()).into()).await;
    let via_proxy = opts
        .clone()
        .host("127.0.0.1")
        .port(proxy.addr.port())
        .to_url_lossy()
        .to_string();
    let b_cfg = config(&opts, &[("PERMO_LISTEN_DATABASE_URL", &via_proxy)]);
    let b = start(&b_cfg, &w.client.http).await;
    w.demo_site(&a, &[("alice", "requester")]).await;
    let mut feed = w.client.stream(&b, "alice", "/api/sites/demo/stream").await;
    let head = site_seq(&w, &b, None).await;
    // The first notification still flows through the forwarder.
    let first = grant(&w, &a, "carol", "requester").await;
    assert_eq!(next_ids(&mut feed, 1).await, [first]);
    // Cut: B hears nothing of the next write...
    proxy.cut();
    let missed = grant(&w, &a, "carol", "issuer").await;
    assert_eq!(missed, first + 1);
    assert!(missed > head);
    assert_quiet(&mut feed).await;
    assert_eq!(
        site_seq(&w, &b, None).await,
        first,
        "B must still be behind"
    );
    // ...restored: the listener reconnects and every open site catches up,
    // so B's stream and its header-less reads see it.
    proxy.restore();
    assert_eq!(next_ids(&mut feed, 1).await, [missed]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while site_seq(&w, &b, None).await != missed {
        assert!(Instant::now() < deadline, "B never caught up");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // And notifications flow again.
    let next = grant(&w, &a, "carol", "fire-watch").await;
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
    // B has the site open (so only the lock wait is timed below).
    assert_eq!(site_seq(&w, &b, None).await, before);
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
        (Duration::from_secs(3)..Duration::from_secs(5)).contains(&started.elapsed()),
        "the 4 s lock timeout answers first: {:?}",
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

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn site_created_on_a_listed_on_b(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let (w, a, b) = two_instances(&opts).await;
    w.demo_site(&a, &[("alice", "requester")]).await;
    // B is never asked about the site: the creation notification makes it
    // open the site, and the list shows it.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (status, list) = get_at(&w, &b, "alice", "/api/sites", None).await;
        assert_eq!(status, StatusCode::OK, "{list}");
        if list.as_array().unwrap().iter().any(|s| s["site"] == "demo") {
            break;
        }
        assert!(Instant::now() < deadline, "B never listed the site: {list}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    a.stop().await;
    b.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn site_created_while_listener_down_is_reconciled(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let w = World::new(&opts, NAMES).await;
    let a = start(&w.cfg, &w.client.http).await;
    let proxy = Proxy::start(([127, 0, 0, 1], opts.get_port()).into()).await;
    let via_proxy = opts
        .clone()
        .host("127.0.0.1")
        .port(proxy.addr.port())
        .to_url_lossy()
        .to_string();
    let b = start(
        &config(&opts, &[("PERMO_LISTEN_DATABASE_URL", &via_proxy)]),
        &w.client.http,
    )
    .await;
    proxy.cut();
    w.demo_site(&a, &[("alice", "requester")]).await;
    let (_, list) = get_at(&w, &b, "alice", "/api/sites", None).await;
    assert_eq!(list, json!([]), "B heard nothing yet");
    // On reconnect the listener reconciles the site ids with the database.
    proxy.restore();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let (_, list) = get_at(&w, &b, "alice", "/api/sites", None).await;
        if list.as_array().unwrap().iter().any(|s| s["site"] == "demo") {
            break;
        }
        assert!(Instant::now() < deadline, "B never reconciled: {list}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    a.stop().await;
    b.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn role_granted_on_a_works_at_once_on_b(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let a = start(&w.cfg, &w.client.http).await;
    let (b, _proxy) = blind_instance(&w, &opts).await;
    w.demo_site(&a, &[("alice", "requester")]).await;
    // B opens the site; carol is nobody there yet.
    let (status, _) = get_at(&w, &b, "carol", "/api/sites/demo", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    grant(&w, &a, "carol", "requester").await;
    // B was told nothing, yet the gate re-checks against the log before it
    // answers "not found": reads and commands both work at once.
    let (status, body) = get_at(&w, &b, "carol", "/api/sites/demo", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["roles_of_caller"], json!(["requester"]), "{body}");
    // A non-member stays a 404 after the re-check.
    let (status, _) = get_at(&w, &b, "ivan", "/api/sites/demo", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    a.stop().await;
    b.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn command_by_new_member_works_at_once_on_b(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let a = start(&w.cfg, &w.client.http).await;
    let (b, _proxy) = blind_instance(&w, &opts).await;
    w.demo_site(&a, &[("alice", "requester")]).await;
    assert_eq!(site_seq(&w, &b, None).await, 2);
    grant(&w, &a, "carol", "requester").await;
    let (status, body) = w
        .client
        .post(
            &b,
            "carol",
            "/api/sites/demo/permits",
            &json!({
                "permit": "mine",
                "permit_type": "facility-maintenance/hot-work",
                "holder": w.actors["carol"],
                "volume": boxed([22.0, 2.0, 4.0], [30.0, 10.0, 8.0]),
                "window": window_from_now(60, 120),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");
    a.stop().await;
    b.stop().await;
}

/// Signed commands survive instance clocks that are a second off, and a
/// ticket issued by one instance is good on another: tickets are stamped
/// with the database clock, like the commands they sign.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn signed_commands_survive_clock_skew_between_instances(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let w = World::new(&opts, NAMES).await;
    let http = &w.client.http;
    let a = try_start(&w.cfg, Arc::new(Skewed(TimeDelta::seconds(1))), http)
        .await
        .unwrap();
    let b = try_start(&w.cfg, Arc::new(Skewed(TimeDelta::seconds(-1))), http)
        .await
        .unwrap();
    w.trained_demo_site(
        &a,
        &[
            ("alice", "requester"),
            ("bob", "area-authority"),
            ("ivan", "issuer"),
        ],
    )
    .await;
    let (status, body) = w
        .client
        .post(
            &a,
            "alice",
            "/api/sites/demo/permits",
            &json!({
                "permit": "hot",
                "permit_type": "facility-maintenance/hot-work",
                "holder": w.actors["alice"],
                "volume": boxed([22.0, 2.0, 4.0], [30.0, 10.0, 8.0]),
                "window": window_from_now(60, 300),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // Signed on the instance 1 s ahead...
    let (status, body) = w
        .client
        .post_signed(
            &a,
            "alice",
            "/api/sites/demo/permits/hot/transitions",
            &json!({"transition": {"name": "request"}}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(
        body["event"]["outcome"],
        json!({"result": "state", "state": "requested"}),
        "{body}"
    );
    // ...and on the one 1 s behind.
    let (status, body) = w
        .client
        .post_signed(
            &b,
            "bob",
            "/api/sites/demo/permits/hot/transitions",
            &json!({"transition": {"name": "approve"}}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(
        body["event"]["outcome"],
        json!({"result": "state", "state": "approved"}),
        "{body}"
    );
    // A ticket issued on A is used on B (and the other way round).
    for (issue_on, use_on, who, name, state) in [(&a, &b, "ivan", "issue", "active")] {
        let path = "/api/sites/demo/permits/hot/transitions";
        let (status, ticket) = w
            .client
            .post(
                issue_on,
                who,
                "/api/auth/signing-ticket",
                &json!({"password": common::PASSWORD}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{ticket}");
        let shown = json!({"transition": {"name": name}});
        let (_, statements) = w
            .client
            .get(use_on, who, "/api/sites/demo/statements")
            .await;
        let mut body = shown.clone();
        body["signing_ticket"] = ticket["ticket"].clone();
        body["statement_hash"] = json!(common::statement_hash_for(&statements, path, &shown));
        let (status, resp) = w.client.post(use_on, who, path, &body).await;
        assert_eq!(status, StatusCode::CREATED, "{resp}");
        assert_eq!(
            resp["event"]["outcome"],
            json!({"result": "state", "state": state}),
            "{resp}"
        );
    }
    a.stop().await;
    b.stop().await;
}

/// SR-SRV-003 with the production time source: the recorded time is the
/// database's (not the instance clock's, not the client's).
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_003_database_time_ignores_client_and_instance_clock(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let w = World::new(&opts, NAMES).await;
    // 20 s off: inside the 30 s limit, far from the database's time.
    let a = try_start(
        &w.cfg,
        Arc::new(Skewed(TimeDelta::seconds(20))),
        &w.client.http,
    )
    .await
    .unwrap();
    w.demo_site(&a, &[("alice", "requester")]).await;
    // A client-supplied time is refused.
    let (status, body) = w
        .client
        .post(
            &a,
            "root",
            "/api/sites/demo/roles",
            &json!({"actor": w.actors["carol"], "role": "issuer", "now": "2020-01-01T00:00:00Z"}),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let seq = grant(&w, &a, "carol", "issuer").await;
    let (status, events) = w
        .client
        .get(
            &a,
            "root",
            &format!("/api/sites/demo/events?from={seq}&limit=1"),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{events}");
    let recorded: Timestamp = events[0]["recorded_at"].as_str().unwrap().parse().unwrap();
    let in_event: Timestamp = events[0]["event"]["now"].as_str().unwrap().parse().unwrap();
    let database: Timestamp = sqlx::query_scalar("SELECT now()")
        .fetch_one(&PgPool::connect_with(opts.clone()).await.unwrap())
        .await
        .unwrap();
    for t in [recorded, in_event] {
        assert!(
            (database - t).num_seconds().abs() < 5,
            "{t} is not the database time {database}"
        );
    }
    a.stop().await;
}

/// An active permit expires on a tick of an instance with the production
/// time source (no clock moved by hand): the window really ends.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn database_time_expiry_is_recorded_by_the_tick(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let w = World::new(&opts, NAMES).await;
    let cfg = config(&opts, &[("PERMO_TICK_INTERVAL_SECS", "1")]);
    let a = start(&cfg, &w.client.http).await;
    w.trained_demo_site(
        &a,
        &[
            ("alice", "requester"),
            ("bob", "area-authority"),
            ("ivan", "issuer"),
        ],
    )
    .await;
    // The window is open now and ends a few seconds from now.
    let (status, body) = w
        .client
        .post(
            &a,
            "alice",
            "/api/sites/demo/permits",
            &json!({
                "permit": "hot",
                "permit_type": "facility-maintenance/hot-work",
                "holder": w.actors["alice"],
                "volume": boxed([22.0, 2.0, 4.0], [30.0, 10.0, 8.0]),
                "window": {
                    "start": chrono::Utc::now(),
                    "end": chrono::Utc::now() + TimeDelta::seconds(12),
                },
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    for (who, name) in [("alice", "request"), ("bob", "approve"), ("ivan", "issue")] {
        let (status, body) = w
            .client
            .post_signed(
                &a,
                who,
                "/api/sites/demo/permits/hot/transitions",
                &json!({"transition": {"name": name}}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (_, view) = w
        .client
        .get(&a, "alice", "/api/sites/demo/permits/hot")
        .await;
    assert_eq!(view["state"], "active", "{view}");
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        let (_, view) = w
            .client
            .get(&a, "alice", "/api/sites/demo/permits/hot")
            .await;
        if view["state"] == "expired" {
            break;
        }
        assert!(Instant::now() < deadline, "never expired: {view}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    a.stop().await;
}

/// A build that must refuse because a live peer runs another engine version
/// changes nothing: the version check comes before the migrations (when the
/// `instances` table exists to check against).
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn refusal_comes_before_any_migration(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let cfg = config(&opts, &[]);
    let http = reqwest::Client::new();
    let pool = PgPool::connect_with(opts.clone()).await.unwrap();
    let store = Store::from_pool(pool.clone());
    store
        .register_instance("peer-on-another-version", "0.0.0-other")
        .await
        .unwrap();
    // The newest migration looks pending: running migrations would try to
    // apply it again (and fail with something else than the refusal).
    sqlx::query(
        "DELETE FROM _sqlx_migrations WHERE version = (SELECT max(version) FROM _sqlx_migrations)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations")
        .fetch_one(&pool)
        .await
        .unwrap();
    let err = try_start(&cfg, Arc::new(SystemClock), &http)
        .await
        .err()
        .expect("a live peer on another engine version must refuse the start");
    let message = format!("{err:#}");
    assert!(message.contains("engine version"), "{message}");
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(before, after, "no migration was applied");
    // Only the peer is registered.
    assert_eq!(store.live_instances(30).await.unwrap().len(), 1);
}

async fn kill_lock_session(admin: &PgPool) {
    let pids: Vec<i32> = sqlx::query_scalar(
        "SELECT pid FROM pg_locks WHERE locktype = 'advisory' AND granted \
         AND mode = 'ShareLock' \
         AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
    )
    .fetch_all(admin)
    .await
    .unwrap();
    assert_eq!(pids.len(), 1, "{pids:?}");
    sqlx::query("SELECT pg_terminate_backend($1)")
        .bind(pids[0])
        .execute(admin)
        .await
        .unwrap();
    for _ in 0..100 {
        let left: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' AND granted \
             AND mode = 'ShareLock' AND pid = $1",
        )
        .bind(pids[0])
        .fetch_one(admin)
        .await
        .unwrap();
        if left == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the lock session did not end");
}

/// The upkeep's lock check: a lost session is replaced; when an old
/// single-instance server took the key meanwhile, the instance is fenced
/// (no writes) until the lock can be taken again.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn keep_lock_retakes_the_lock_or_fences(_pool: PgPoolOptions, opts: PgConnectOptions) {
    use std::sync::atomic::{AtomicBool, Ordering};
    let url = opts.to_url_lossy().to_string();
    let admin = PgPool::connect_with(opts.clone()).await.unwrap();
    let fence = AtomicBool::new(false);
    let mut lock = Store::acquire_instance_lock_at(url.clone()).await.unwrap();
    assert!(permo_server::instance::keep_lock(&mut lock, &url, &fence).await);
    // The session dies, the key is free: taken again, no fence.
    kill_lock_session(&admin).await;
    assert!(permo_server::instance::keep_lock(&mut lock, &url, &fence).await);
    assert!(!fence.load(Ordering::SeqCst));
    // The session dies and an old server takes the key first: fenced.
    kill_lock_session(&admin).await;
    let mut old = opts.connect().await.unwrap();
    let (got,): (bool,) = sqlx::query_as("SELECT pg_try_advisory_lock($1)")
        .bind(0x0050_4552_4D4F_i64)
        .fetch_one(&mut old)
        .await
        .unwrap();
    assert!(got);
    assert!(!permo_server::instance::keep_lock(&mut lock, &url, &fence).await);
    assert!(fence.load(Ordering::SeqCst));
    // The old server goes away: the next check takes the lock, unfences.
    old.close().await.unwrap();
    let mut held = false;
    for _ in 0..100 {
        if permo_server::instance::keep_lock(&mut lock, &url, &fence).await {
            held = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(held);
    assert!(!fence.load(Ordering::SeqCst));
}

/// A half-open lock connection (it accepts, never answers) is "lost" within
/// the bound, not hung on: the check and the re-take return, the instance is
/// fenced while the lock cannot be confirmed, and unfenced once it can.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn keep_lock_is_bounded_on_a_silent_connection(
    _pool_opts: PgPoolOptions,
    opts: PgConnectOptions,
) {
    use std::sync::atomic::{AtomicBool, Ordering};
    let proxy = Proxy::start(([127, 0, 0, 1], opts.get_port()).into()).await;
    let url = opts
        .clone()
        .host("127.0.0.1")
        .port(proxy.addr.port())
        .to_url_lossy()
        .to_string();
    let fence = AtomicBool::new(false);
    let mut lock = Store::acquire_instance_lock_at(url.clone()).await.unwrap();
    assert!(permo_server::instance::keep_lock(&mut lock, &url, &fence).await);
    proxy.freeze();
    // Check (5 s bound) and re-take (5 s bound) both give up.
    let started = Instant::now();
    assert!(!permo_server::instance::keep_lock(&mut lock, &url, &fence).await);
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "{:?}",
        started.elapsed()
    );
    assert!(
        fence.load(Ordering::SeqCst),
        "writes stop while unconfirmed"
    );
    // Back: the next check retakes the lock and unfences.
    proxy.restore();
    assert!(permo_server::instance::keep_lock(&mut lock, &url, &fence).await);
    assert!(!fence.load(Ordering::SeqCst));
}

/// The upkeep stops promptly even while its lock check hangs.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn upkeep_stops_while_the_lock_check_hangs(
    _pool_opts: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let proxy = Proxy::start(([127, 0, 0, 1], opts.get_port()).into()).await;
    let url = opts
        .clone()
        .host("127.0.0.1")
        .port(proxy.addr.port())
        .to_url_lossy()
        .to_string();
    let store = Store::connect(opts.to_url_lossy().as_ref()).await.unwrap();
    let lock = Store::acquire_instance_lock_at(url.clone()).await.unwrap();
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let upkeep = permo_server::instance::spawn_upkeep(
        store,
        Arc::new(SystemClock),
        permo_server::instance::Upkeep {
            instance: "x".into(),
            clock_check: false,
            lock,
            lock_url: url,
            fence: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        },
        stopped,
    );
    proxy.freeze();
    // The first check starts at the 10 s heartbeat and then hangs.
    tokio::time::sleep(permo_server::instance::HEARTBEAT_INTERVAL + Duration::from_secs(1)).await;
    stop.send_replace(true);
    tokio::time::timeout(Duration::from_secs(2), upkeep)
        .await
        .expect("the upkeep did not stop")
        .unwrap();
}
