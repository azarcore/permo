#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! `GET /api/sites/{site}/stream`: the resumable live event stream (SSE).
//! The response body is driven in memory, so "not reading" really means
//! nobody polls the stream.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, BodyDataStream};
use axum::http::{Request, StatusCode, header};
use chrono::{TimeZone, Utc};
use futures::StreamExt;
use permo_core::{ActorId, Clock, ManualClock, SiteId, Timestamp};
use permo_events::EventBody;
use permo_server::{
    ActorConfig, AppState, EventTime, ServerConfig, SiteRegistry, router, serve_on_with,
};
use permo_store::{NewEvent, Store};
use serde_json::{Value, json};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{ConnectOptions, PgPool};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const PASSWORD: &str = "correct horse battery";

fn at(h: u32, m: u32) -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 23, h, m, 0).unwrap()
}

struct World {
    app: Router,
    store: Store,
    registry: SiteRegistry,
    actors: BTreeMap<&'static str, ActorId>,
    tokens: BTreeMap<&'static str, String>,
}

impl World {
    fn auth(&self, name: &str) -> String {
        format!("Bearer {}", self.tokens[name])
    }

    async fn post(&self, who: &str, uri: &str, body: &Value) -> (StatusCode, Value) {
        let req = Request::post(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, self.auth(who))
            .body(Body::from(body.to_string()))
            .unwrap();
        json_of(self.app.clone().oneshot(req).await.unwrap()).await
    }

    async fn delete(&self, who: &str, uri: &str) -> StatusCode {
        let req = Request::delete(uri)
            .header(header::AUTHORIZATION, self.auth(who))
            .body(Body::empty())
            .unwrap();
        self.app.clone().oneshot(req).await.unwrap().status()
    }

    /// One recorded event (`bob` closes area `area`); returns its seq.
    async fn append(&self, area: &str) -> i64 {
        let (status, body) = self
            .post(
                "bob",
                "/api/sites/demo/areas",
                &json!({
                    "area": area,
                    "label": "spill",
                    "volume": {
                        "type": "box",
                        "min": {"x": 0.0, "y": 0.0, "z": 0.0},
                        "max": {"x": 1.0, "y": 1.0, "z": 1.0},
                    },
                    "window": {"start": at(7, 0), "end": at(9, 0)},
                }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["seq"].as_i64().unwrap()
    }

    /// Opens the stream as `who` (`query` is appended verbatim).
    async fn open(&self, who: &str, query: &str) -> axum::response::Response {
        let req = Request::get(format!("/api/sites/demo/stream{query}"))
            .header(header::AUTHORIZATION, self.auth(who))
            .body(Body::empty())
            .unwrap();
        self.app.clone().oneshot(req).await.unwrap()
    }

    async fn stream(&self, who: &str, query: &str) -> Sse {
        let resp = self.open(who, query).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(
            resp.headers()[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/event-stream")
        );
        Sse {
            body: resp.into_body().into_data_stream(),
            buf: String::new(),
        }
    }
}

async fn json_of(resp: axum::response::Response) -> (StatusCode, Value) {
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let body = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| panic!("not JSON: {}", String::from_utf8_lossy(&bytes)));
    (status, body)
}

/// `root` (site admin), `alice` (requester), `bob` (area authority) and
/// `mallory` (no role); site `demo` is created, seq 1..=3.
async fn world(pool: PgPool, broadcast_capacity: usize) -> World {
    world_with(
        pool,
        ActorConfig {
            broadcast_capacity,
            ..ActorConfig::with_injected_time()
        },
    )
    .await
}

/// [`world`] with the given actor configuration (ticks hourly).
async fn world_with(pool: PgPool, cfg: ActorConfig) -> World {
    let store = Store::from_pool(pool);
    let mut actors = BTreeMap::new();
    let mut tokens = BTreeMap::new();
    for name in ["root", "alice", "bob", "mallory"] {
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
    let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(at(7, 0)));
    let cfg = ActorConfig {
        tick_interval: Duration::from_secs(3600),
        ..cfg
    };
    let registry = SiteRegistry::new(store.clone(), clock.clone(), cfg);
    let config = ServerConfig::from_toml(
        "database_url = \"postgres://unused\"\nrequest_timeout_secs = 30\n\
         stream_reauth_secs = 1",
        &BTreeMap::new(),
    )
    .unwrap();
    let app = router(AppState {
        store: store.clone(),
        registry: registry.clone(),
        clock,
        config,
    });
    let w = World {
        app,
        store,
        registry,
        actors,
        tokens,
    };
    let (status, body) = w
        .post(
            "root",
            "/api/sites",
            &json!({
                "site": "demo",
                "site_model_toml": std::fs::read_to_string(format!("{ROOT}/scenarios/sites/demo-building.toml")).unwrap(),
                "vocabulary_toml": std::fs::read_to_string(format!("{ROOT}/packs/_vocabulary/hazards.toml")).unwrap(),
                "packs": [pin],
                "admins": [w.actors["root"]],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    for (who, role) in [("alice", "requester"), ("bob", "area-authority")] {
        let (status, body) = w
            .post(
                "root",
                "/api/sites/demo/roles",
                &json!({"actor": w.actors[who], "role": role}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    w
}

/// One parsed SSE frame (comments are skipped).
#[derive(Debug)]
struct Frame {
    id: Option<i64>,
    event: Option<String>,
    data: Value,
}

struct Sse {
    body: BodyDataStream,
    buf: String,
}

impl Sse {
    /// The next event frame, `None` at the end of the stream, `Err` when
    /// nothing arrives within `wait`.
    async fn next_within(&mut self, wait: Duration) -> Result<Option<Frame>, ()> {
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                let raw: String = self.buf.drain(..end + 2).collect();
                let mut frame = Frame {
                    id: None,
                    event: None,
                    data: Value::Null,
                };
                let mut data = String::new();
                for line in raw.lines() {
                    if let Some(v) = line.strip_prefix("id:") {
                        frame.id = Some(v.trim().parse().unwrap());
                    } else if let Some(v) = line.strip_prefix("event:") {
                        frame.event = Some(v.trim().to_string());
                    } else if let Some(v) = line.strip_prefix("data:") {
                        data.push_str(v.strip_prefix(' ').unwrap_or(v));
                    }
                }
                if frame.id.is_none() && frame.event.is_none() && data.is_empty() {
                    continue; // a comment (keep-alive)
                }
                frame.data = serde_json::from_str(&data).unwrap();
                return Ok(Some(frame));
            }
            match tokio::time::timeout(wait, self.body.next()).await {
                Err(_) => return Err(()),
                Ok(None) => return Ok(None),
                Ok(Some(chunk)) => {
                    self.buf
                        .push_str(std::str::from_utf8(&chunk.unwrap()).unwrap());
                }
            }
        }
    }

    async fn next(&mut self) -> Frame {
        self.next_within(Duration::from_secs(5))
            .await
            .expect("no frame within 5 s")
            .expect("stream ended")
    }

    /// The seqs of the next `n` frames.
    async fn seqs(&mut self, n: usize) -> Vec<i64> {
        let mut out = Vec::new();
        for _ in 0..n {
            out.push(self.next().await.id.unwrap());
        }
        out
    }

    /// Nothing more arrives within a short while.
    async fn assert_quiet(&mut self) {
        let next = self.next_within(Duration::from_millis(300)).await;
        assert!(next.is_err(), "unexpected frame: {next:?}");
    }
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn stream_delivers_new_events(pool: PgPool) {
    let w = world(pool, 1024).await;
    // Without `from`: live only, nothing replayed.
    let mut sse = w.stream("alice", "").await;
    let seq = w.append("A1").await;
    assert_eq!(seq, 4);
    let frame = sse.next().await;
    assert_eq!(frame.id, Some(4));
    assert_eq!(frame.event.as_deref(), Some("area_closed"));
    assert_eq!(frame.data["kind"], "area_closed");
    assert_eq!(frame.data["area"], "A1");
    assert_eq!(frame.data["by"], w.actors["bob"].as_str());
    let body: EventBody = serde_json::from_value(frame.data).unwrap();
    assert_eq!(body.kind(), "area_closed");
    let frame = {
        w.append("A2").await;
        sse.next().await
    };
    assert_eq!(frame.id, Some(5));
    sse.assert_quiet().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn reconnect_with_from_misses_nothing(pool: PgPool) {
    let w = world(pool, 1024).await;
    // `from` replays what is stored after it.
    let mut sse = w.stream("alice", "?from=1").await;
    assert_eq!(sse.seqs(2).await, [2, 3]);
    w.append("A1").await;
    assert_eq!(sse.seqs(1).await, [4]);
    drop(sse);

    // Events 5..=8 are recorded while the client is away.
    for area in ["A2", "A3", "A4", "A5"] {
        w.append(area).await;
    }
    let mut sse = w.stream("alice", "?from=4").await;
    assert_eq!(sse.seqs(4).await, [5, 6, 7, 8]);
    // Then it carries on live.
    w.append("A6").await;
    assert_eq!(sse.seqs(1).await, [9]);
    sse.assert_quiet().await;

    // `from` at the head: nothing replayed, live continues.
    let mut sse = w.stream("alice", "?from=9").await;
    sse.assert_quiet().await;
    w.append("A7").await;
    assert_eq!(sse.seqs(1).await, [10]);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn seam_has_no_duplicates(pool: PgPool) {
    let w = world(pool, 1024).await;
    // The handler subscribed before answering; nothing polls the body yet,
    // so these events are both in the store (replayed) and in the broadcast
    // buffer (live). Each must be delivered exactly once.
    let mut sse = w.stream("alice", "?from=0").await;
    for area in ["A1", "A2", "A3"] {
        w.append(area).await;
    }
    assert_eq!(sse.seqs(6).await, [1, 2, 3, 4, 5, 6]);
    sse.assert_quiet().await;
    w.append("A4").await;
    assert_eq!(sse.seqs(1).await, [7]);
    sse.assert_quiet().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn live_gap_is_filled_from_the_store(pool: PgPool) {
    let w = world(pool, 1024).await;
    let mut sse = w.stream("alice", "").await;
    // An event recorded but never broadcast (as after an actor crash between
    // commit and publish): appended behind the actor's back.
    // A genuine tick (with the effects engine 0.3.0 records), produced
    // from the stored log.
    let site = SiteId::new("demo");
    let stored = w.store.read_events(&site).await.unwrap();
    let bodies: Vec<EventBody> = stored
        .iter()
        .map(|e| permo_events::decode(&e.payload).unwrap())
        .collect();
    let resolver = w.store.resolver_for(&bodies).await.unwrap();
    let mut state = permo_events::replay(&bodies, &resolver).unwrap();
    let tick = state
        .execute(
            permo_events::CommandEnvelope {
                actor: None,
                now: at(7, 0),
                command: permo_events::Command::Tick,
            },
            &resolver,
        )
        .unwrap();
    w.store
        .append(
            &site,
            3,
            &[NewEvent {
                body: tick,
                recorded_at: at(7, 0),
            }],
        )
        .await
        .unwrap();
    // The actor reloads on the conflict and records seq 5, which is live.
    assert_eq!(w.append("A1").await, 5);
    let gap = sse.next().await;
    assert_eq!((gap.id, gap.event.as_deref()), (Some(4), Some("ticked")));
    let live = sse.next().await;
    assert_eq!(
        (live.id, live.event.as_deref()),
        (Some(5), Some("area_closed"))
    );
    sse.assert_quiet().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_005_lagging_subscriber_gets_resync(pool: PgPool) {
    let w = world(pool, 4).await;
    let mut sse = w.stream("alice", "").await;
    // Ten events while the subscriber reads nothing: the 4-slot broadcast
    // buffer overflows.
    for i in 0..10 {
        w.append(&format!("A{i}")).await;
    }
    // Never silently skipped forward: an explicit resync naming the last
    // seq delivered (the head when it connected), then the end.
    let frame = sse.next().await;
    assert_eq!(frame.event.as_deref(), Some("resync"));
    assert_eq!(frame.id, None);
    assert_eq!(frame.data, json!({"missed": 6, "last_seq": 3}));
    let end = sse.next_within(Duration::from_secs(5)).await;
    assert!(matches!(end, Ok(None)), "stream must close: {end:?}");

    // Reconnecting with `from` recovers everything.
    let mut sse = w.stream("alice", "?from=3").await;
    assert_eq!(sse.seqs(10).await, (4..=13).collect::<Vec<_>>());
    sse.assert_quiet().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn stream_requires_role(pool: PgPool) {
    let w = world(pool, 1024).await;
    let unknown = {
        let req = Request::get("/api/sites/nowhere/stream")
            .header(header::AUTHORIZATION, w.auth("mallory"))
            .body(Body::empty())
            .unwrap();
        json_of(w.app.clone().oneshot(req).await.unwrap()).await
    };
    assert_eq!(unknown.0, StatusCode::NOT_FOUND);
    assert_eq!(unknown.1["error"], "not_found");
    // No role at the site: the same 404 as an unknown site.
    assert_eq!(json_of(w.open("mallory", "").await).await, unknown);
    assert_eq!(json_of(w.open("mallory", "?from=0").await).await, unknown);

    // Unauthenticated, or a token in the query string: 401.
    for uri in [
        "/api/sites/demo/stream".to_string(),
        format!("/api/sites/demo/stream?token={}", w.tokens["alice"]),
    ] {
        let req = Request::get(&uri).body(Body::empty()).unwrap();
        let (status, body) = json_of(w.app.clone().oneshot(req).await.unwrap()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
        assert_eq!(body["error"], "unauthorized");
    }
    // Bad `from`: 422.
    for bad in ["?from=-1", "?from=x", "?from=99", "?bogus=1"] {
        let (status, body) = json_of(w.open("alice", bad).await).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {body}");
        // A `from` beyond the log is its own code (clients drop the seq).
        let code = if bad == "?from=99" {
            "beyond_head"
        } else {
            "invalid_input"
        };
        assert_eq!(body["error"], code, "{bad}");
    }

    // Any role is enough; revoking it closes the door on reconnect.
    let _ = w.stream("bob", "").await;
    let status = w
        .delete(
            "root",
            &format!("/api/sites/demo/roles/{}/area-authority", w.actors["bob"]),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(json_of(w.open("bob", "").await).await, unknown);
}

/// An open stream does not hold up a graceful shutdown: it ends when the
/// shutdown begins, and the server stops.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn open_stream_ends_on_shutdown(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let pool = PgPool::connect_with(opts.clone()).await.unwrap();
    let w = world(pool, 1024).await;
    let cfg = ServerConfig::from_toml(
        "request_timeout_secs = 30",
        &BTreeMap::from([(
            "PERMO_DATABASE_URL".to_string(),
            opts.to_url_lossy().to_string(),
        )]),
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

    let request = format!(
        "GET /api/sites/demo/stream HTTP/1.1\r\nHost: x\r\nAuthorization: {}\r\n\r\n",
        w.auth("alice")
    );
    let mut conn = None;
    for _ in 0..100 {
        if let Ok(c) = tokio::net::TcpStream::connect(addr).await {
            conn = Some(c);
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let mut conn = conn.unwrap();
    conn.write_all(request.as_bytes()).await.unwrap();
    let mut head = Vec::new();
    let mut buf = [0u8; 1024];
    while !String::from_utf8_lossy(&head).contains("\r\n\r\n") {
        let n = tokio::time::timeout(Duration::from_secs(5), conn.read(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert!(n > 0, "connection closed early");
        head.extend_from_slice(&buf[..n]);
    }
    let head = String::from_utf8_lossy(&head).to_string();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("text/event-stream"), "{head}");

    stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .expect("shutdown held up by an open stream")
        .unwrap()
        .unwrap();
    // The stream itself was closed.
    let mut rest = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), conn.read_to_end(&mut rest))
        .await
        .unwrap()
        .unwrap();
}

/// A site quarantined after repeated actor failures: an open stream gets
/// `event: unavailable` with the last seq it delivered and closes; new
/// streams are refused with 503; a site admin's release brings it back.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn quarantine_ends_open_streams(pool: PgPool) {
    // Every grant of `fire-watch` panics inside the site actor.
    let w = world_with(
        pool,
        ActorConfig {
            hook: Some(Arc::new(|c: &permo_events::Command| match c {
                permo_events::Command::GrantRole { role, .. } if role.as_str() == "fire-watch" => {
                    permo_server::HookAction::Panic
                }
                _ => permo_server::HookAction::Proceed,
            })),
            ..ActorConfig::with_injected_time()
        },
    )
    .await;
    let mut feed = w.stream("alice", "").await;
    let grant = json!({"actor": w.actors["mallory"], "role": "fire-watch"});
    for k in 0..5 {
        let (status, body) = w.post("root", "/api/sites/demo/roles", &grant).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "crash {k}: {body}");
    }
    let frame = feed.next().await;
    assert_eq!(frame.event.as_deref(), Some("unavailable"), "{frame:?}");
    assert_eq!(frame.data, json!({"reason": "quarantined", "last_seq": 3}));
    let end = feed.next_within(Duration::from_secs(5)).await;
    assert!(matches!(end, Ok(None)), "the stream must close: {end:?}");
    let (status, body) = json_of(w.open("alice", "").await).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["error"], "quarantined");

    // A site admin releases it: streams open again from the log.
    let req = Request::post("/api/sites/demo/release")
        .header(header::AUTHORIZATION, w.auth("root"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        w.app.clone().oneshot(req).await.unwrap().status(),
        StatusCode::NO_CONTENT
    );
    let mut feed = w.stream("alice", "?from=2").await;
    assert_eq!(feed.next().await.id, Some(3));
    let running: Vec<SiteId> = w
        .registry
        .running_sites()
        .await
        .into_iter()
        .map(|h| h.site)
        .collect();
    assert_eq!(running, [SiteId::new("demo")]);
}

/// SR-SRV-012: live streams cannot starve commands. Streams take a slot of
/// their own (`max_streams`), never one of the general request slots; when
/// every stream slot is taken the next stream is refused at once with
/// `503 too_many_streams`, and commands and reads still go through.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_012_streams_cannot_starve_commands(pool: PgPool) {
    let w = world(pool, 1024).await;
    let app = router(AppState {
        store: w.store.clone(),
        registry: w.registry.clone(),
        clock: Arc::new(ManualClock::new(at(7, 0))),
        config: ServerConfig::from_toml(
            "database_url = \"postgres://unused\"\nrequest_timeout_secs = 5\n\
             max_concurrent_requests = 3\nmax_streams = 2",
            &BTreeMap::new(),
        )
        .unwrap(),
    });
    let open = || {
        let req = Request::get("/api/sites/demo/stream")
            .header(header::AUTHORIZATION, w.auth("alice"))
            .body(Body::empty())
            .unwrap();
        app.clone().oneshot(req)
    };
    let first = open().await.unwrap();
    let second = open().await.unwrap();
    assert_eq!(
        (first.status(), second.status()),
        (StatusCode::OK, StatusCode::OK)
    );

    // Every stream slot is taken: refused immediately, not queued.
    let started = std::time::Instant::now();
    let refused = tokio::time::timeout(Duration::from_secs(1), open())
        .await
        .expect("the extra stream waited for a slot")
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(1));
    let (status, body) = json_of(refused).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["error"], "too_many_streams", "{body}");

    // Commands still get every general slot: three at once all succeed.
    let close = |area: &'static str| {
        let req = Request::post("/api/sites/demo/areas")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, w.auth("bob"))
            .body(Body::from(
                json!({
                    "area": area,
                    "label": "spill",
                    "volume": {
                        "type": "box",
                        "min": {"x": 0.0, "y": 0.0, "z": 0.0},
                        "max": {"x": 1.0, "y": 1.0, "z": 1.0},
                    },
                    "window": {"start": at(7, 0), "end": at(9, 0)},
                })
                .to_string(),
            ))
            .unwrap();
        let app = app.clone();
        async move { json_of(app.oneshot(req).await.unwrap()).await }
    };
    let (a, b, c) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(close("s1"), close("s2"), close("s3"))
    })
    .await
    .expect("commands starved by open streams");
    for (status, body) in [a, b, c] {
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }

    // A stream that ends frees its slot.
    drop(first);
    let again = open().await.unwrap();
    assert_eq!(again.status(), StatusCode::OK);
    drop((second, again));
}

/// How long a stream may take to close after losing access: three
/// re-authentication intervals (1 s each here) and a margin, so a loaded
/// machine does not fail the test.
const REAUTH_DEADLINE: Duration = Duration::from_millis(4000);

/// SR-SRV-010: a live stream closes when its subscriber loses access.
/// Revoking the subscriber's last role at the site delivers the revocation,
/// then `event: revoked` naming the last seq sent, then the end. Disabling
/// the account closes the stream at the next re-authentication (every 1 s
/// here; the test allows [`REAUTH_DEADLINE`]).
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_010_stream_closes_on_access_loss(pool: PgPool) {
    let w = world(pool, 1024).await;
    let mut bob = w.stream("bob", "").await;
    let status = w
        .delete(
            "root",
            &format!("/api/sites/demo/roles/{}/area-authority", w.actors["bob"]),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let frame = bob.next().await;
    assert_eq!(
        (frame.id, frame.event.as_deref()),
        (Some(4), Some("role_revoked"))
    );
    let frame = bob.next().await;
    assert_eq!(frame.event.as_deref(), Some("revoked"), "{frame:?}");
    assert_eq!(frame.id, None);
    assert_eq!(frame.data, json!({"last_seq": 4}));
    let end = bob.next_within(Duration::from_secs(5)).await;
    assert!(matches!(end, Ok(None)), "the stream must close: {end:?}");

    // The account is disabled: the token no longer authenticates.
    let mut alice = w.stream("alice", "").await;
    alice.assert_quiet().await;
    let principal = w
        .store
        .authenticate_token(&w.tokens["alice"])
        .await
        .unwrap()
        .unwrap();
    w.store
        .disable_account(&principal.account, at(7, 0))
        .await
        .unwrap();
    let frame = alice
        .next_within(REAUTH_DEADLINE)
        .await
        .expect("not closed within the re-authentication deadline")
        .expect("closed without a revoked frame");
    assert_eq!(frame.event.as_deref(), Some("revoked"), "{frame:?}");
    assert_eq!(frame.data, json!({"last_seq": 4}));
    let end = alice.next_within(Duration::from_secs(5)).await;
    assert!(matches!(end, Ok(None)), "the stream must close: {end:?}");
}

/// Revoking one of two roles leaves read access: the stream stays open
/// (across re-authentication) and keeps delivering.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn partial_revocation_keeps_stream(pool: PgPool) {
    let w = world(pool, 1024).await;
    let (status, body) = w
        .post(
            "root",
            "/api/sites/demo/roles",
            &json!({"actor": w.actors["bob"], "role": "requester"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let mut bob = w.stream("bob", "").await;
    let status = w
        .delete(
            "root",
            &format!("/api/sites/demo/roles/{}/requester", w.actors["bob"]),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let frame = bob.next().await;
    assert_eq!(
        (frame.id, frame.event.as_deref()),
        (Some(5), Some("role_revoked"))
    );
    // Two re-authentication intervals and more: still open, nothing sent.
    let next = bob.next_within(Duration::from_millis(2500)).await;
    assert!(next.is_err(), "unexpected frame or end: {next:?}");
    w.append("A1").await;
    assert_eq!(bob.seqs(1).await, [6]);
    bob.assert_quiet().await;
}

/// A revocation recorded before a resumed stream reaches it (the stream
/// was admitted, then the role was revoked before the replay delivered
/// it) still closes the stream once the revocation is delivered.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn revocation_during_disconnect_closes_on_resume(pool: PgPool) {
    let w = world(pool, 1024).await;
    // Admitted (bob holds a role); nothing polls the body yet.
    let mut bob = w.stream("bob", "?from=2").await;
    let status = w
        .delete(
            "root",
            &format!("/api/sites/demo/roles/{}/area-authority", w.actors["bob"]),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(bob.seqs(1).await, [3]);
    let frame = bob.next().await;
    assert_eq!(
        (frame.id, frame.event.as_deref()),
        (Some(4), Some("role_revoked"))
    );
    let frame = bob.next().await;
    assert_eq!(frame.event.as_deref(), Some("revoked"), "{frame:?}");
    assert_eq!(frame.data, json!({"last_seq": 4}));
    let end = bob.next_within(Duration::from_secs(5)).await;
    assert!(matches!(end, Ok(None)), "the stream must close: {end:?}");
}

/// Re-authentication fails closed: when the store cannot answer, the
/// stream gets `event: unavailable` (`auth_check_failed`) and closes.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn reauth_store_failure_closes_stream(pool: PgPool) {
    let w = world(pool.clone(), 1024).await;
    let mut alice = w.stream("alice", "").await;
    alice.assert_quiet().await;
    pool.close().await;
    let frame = alice
        .next_within(REAUTH_DEADLINE)
        .await
        .expect("not closed within the re-authentication deadline")
        .expect("closed without an unavailable frame");
    assert_eq!(frame.event.as_deref(), Some("unavailable"), "{frame:?}");
    assert_eq!(
        frame.data,
        json!({"reason": "auth_check_failed", "last_seq": 3})
    );
    let end = alice.next_within(Duration::from_secs(5)).await;
    assert!(matches!(end, Ok(None)), "the stream must close: {end:?}");
}
