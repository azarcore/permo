#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! End to end over a real server: HTTP on an ephemeral port, the live
//! stream, and a restart of the whole server against the same database.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use chrono::{TimeZone, Utc};
use futures::StreamExt;
use futures::stream::BoxStream;
use permo_core::{ActorId, Clock, ManualClock, Timestamp};
use permo_server::{ServerConfig, serve_on};
use permo_store::Store;
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{ConnectOptions, PgPool};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const PASSWORD: &str = "correct horse battery";

fn at(h: u32, m: u32) -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 23, h, m, 0).unwrap()
}

/// One running `serve_on` incarnation.
struct Server {
    base: String,
    stop: oneshot::Sender<()>,
    task: JoinHandle<anyhow::Result<()>>,
}

impl Server {
    /// Starts the server on a fresh ephemeral port and waits until it
    /// answers `/api/health`.
    async fn start(cfg: &ServerConfig, clock: Arc<dyn Clock>, http: &reqwest::Client) -> Server {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr: SocketAddr = listener.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(serve_on(listener, cfg.clone(), clock, async {
            let _ = stopped.await;
        }));
        let base = format!("http://{addr}");
        for _ in 0..250 {
            if let Ok(resp) = http.get(format!("{base}/api/health")).send().await
                && resp.status() == StatusCode::OK
            {
                return Server { base, stop, task };
            }
            assert!(!task.is_finished(), "server exited during startup");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("server did not become healthy");
    }

    /// Triggers the graceful shutdown and waits for `serve_on` to return
    /// (it releases the single-instance lock).
    async fn stop(self) {
        self.stop.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(10), self.task)
            .await
            .expect("server did not stop")
            .unwrap()
            .unwrap();
    }
}

/// An HTTP client acting as the named actors.
struct Client {
    http: reqwest::Client,
    tokens: BTreeMap<&'static str, String>,
}

impl Client {
    async fn post(
        &self,
        server: &Server,
        who: &str,
        path: &str,
        body: &Value,
    ) -> (StatusCode, Value) {
        let resp = self
            .http
            .post(format!("{}{path}", server.base))
            .bearer_auth(&self.tokens[who])
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .await
            .unwrap();
        json_of(resp).await
    }

    /// `post` of a signable request, with a signing ticket of `who` obtained
    /// over HTTP (re-entering the password) just before.
    async fn post_signed(
        &self,
        server: &Server,
        who: &str,
        path: &str,
        body: &Value,
    ) -> (StatusCode, Value) {
        let (status, ticket) = self
            .post(
                server,
                who,
                "/api/auth/signing-ticket",
                &json!({"password": PASSWORD}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{ticket}");
        let mut body = body.clone();
        body["signing_ticket"] = ticket["ticket"].clone();
        self.post(server, who, path, &body).await
    }

    async fn get(&self, server: &Server, who: &str, path: &str) -> (StatusCode, Value) {
        let resp = self
            .http
            .get(format!("{}{path}", server.base))
            .bearer_auth(&self.tokens[who])
            .send()
            .await
            .unwrap();
        json_of(resp).await
    }

    async fn stream(&self, server: &Server, who: &str, path: &str) -> Sse {
        let resp = self
            .http
            .get(format!("{}{path}", server.base))
            .bearer_auth(&self.tokens[who])
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let content_type = resp.headers()[reqwest::header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .to_string();
        assert!(
            content_type.starts_with("text/event-stream"),
            "{content_type}"
        );
        Sse {
            body: resp.bytes_stream().map(|c| c.map(|b| b.to_vec())).boxed(),
            buf: String::new(),
        }
    }
}

async fn json_of(resp: reqwest::Response) -> (StatusCode, Value) {
    let status = resp.status();
    let bytes = resp.bytes().await.unwrap();
    let body = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| panic!("not JSON: {}", String::from_utf8_lossy(&bytes)));
    (status, body)
}

/// One parsed SSE frame (comments are skipped).
#[derive(Debug)]
struct Frame {
    id: Option<i64>,
    event: Option<String>,
    data: Value,
}

struct Sse {
    body: BoxStream<'static, reqwest::Result<Vec<u8>>>,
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

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_001_end_to_end_suspension_reaches_live_feed(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    // Accounts, tokens and the pack go in through the store; everything
    // else goes through HTTP.
    let store = Store::from_pool(PgPool::connect_with(opts.clone()).await.unwrap());
    let mut actors: BTreeMap<&'static str, ActorId> = BTreeMap::new();
    let mut tokens = BTreeMap::new();
    for name in ["root", "alice", "bob", "ivan"] {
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

    let cfg = ServerConfig::from_toml(
        "request_timeout_secs = 30",
        &BTreeMap::from([
            (
                "PERMO_DATABASE_URL".to_string(),
                opts.to_url_lossy().to_string(),
            ),
            // No ticks during the test: only the commands below are recorded.
            ("PERMO_TICK_INTERVAL_SECS".to_string(), "3600".to_string()),
        ]),
    )
    .unwrap();
    // One clock shared by both incarnations; command times never run more
    // than the 5-minute lead ahead of it, because they are taken from it.
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let dyn_clock: Arc<dyn Clock> = clock.clone();
    let http = reqwest::Client::new();
    let client = Client {
        http: http.clone(),
        tokens,
    };

    let server = Server::start(&cfg, dyn_clock.clone(), &http).await;

    // The site, created over HTTP, with its staff.
    let (status, body) = client
        .post(
            &server,
            "root",
            "/api/sites",
            &json!({
                "site": "demo",
                "site_model_toml": std::fs::read_to_string(format!("{ROOT}/scenarios/sites/demo-building.toml")).unwrap(),
                "vocabulary_toml": std::fs::read_to_string(format!("{ROOT}/packs/_vocabulary/hazards.toml")).unwrap(),
                "packs": [pin],
                "admins": [actors["root"]],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    for (who, role) in [
        ("alice", "requester"),
        ("bob", "area-authority"),
        ("ivan", "issuer"),
    ] {
        let (status, body) = client
            .post(
                &server,
                "root",
                "/api/sites/demo/roles",
                &json!({"actor": actors[who], "role": role}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");
    }

    // The hot-work holder subscribes to the live feed (seq 1..=4 so far).
    let mut feed = client
        .stream(&server, "alice", "/api/sites/demo/stream")
        .await;

    // Hot work in the level 2 office, taken to Active.
    let office = boxed([22.0, 2.0, 4.0], [30.0, 10.0, 8.0]);
    let (status, body) = client
        .post(
            &server,
            "alice",
            "/api/sites/demo/permits",
            &json!({
                "permit": "hot",
                "permit_type": "facility-maintenance/hot-work",
                "holder": actors["alice"],
                "volume": office,
                "window": window(8, 16),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");
    let transition = |who: &'static str, name: &'static str| {
        let (client, server) = (&client, &server);
        async move {
            client
                .post_signed(
                    server,
                    who,
                    "/api/sites/demo/permits/hot/transitions",
                    &json!({"transition": {"name": name}}),
                )
                .await
        }
    };
    for (who, name, state) in [
        ("alice", "request", "requested"),
        ("bob", "approve", "approved"),
    ] {
        let (status, body) = transition(who, name).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(
            body["event"]["outcome"],
            json!({"result": "state", "state": state}),
            "{body}"
        );
    }
    clock.set(at(8, 0));
    let (status, body) = transition("ivan", "issue").await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(
        body["event"]["outcome"],
        json!({"result": "state", "state": "active"}),
        "{body}"
    );
    let (status, view) = client
        .get(&server, "alice", "/api/sites/demo/permits/hot")
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["state"], "active", "{view}");

    // The live feed carried each of those, in order.
    for (seq, kind) in [
        (5, "permit_created"),
        (6, "permit_transitioned"),
        (7, "permit_transitioned"),
        (8, "permit_transitioned"),
    ] {
        let frame = feed.next().await;
        assert_eq!(
            (frame.id, frame.event.as_deref()),
            (Some(seq), Some(kind)),
            "{frame:?}"
        );
    }

    // The area authority closes an area over the active hot work.
    clock.set(at(9, 0));
    let (status, body) = client
        .post(
            &server,
            "bob",
            "/api/sites/demo/areas",
            &json!({
                "area": "office-closure",
                "label": "spill",
                "volume": boxed([20.0, 0.0, 4.0], [40.0, 15.0, 8.0]),
                "window": window(9, 12),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["seq"], 9, "{body}");
    assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");

    // The subscriber receives the closure with the hot work re-checked red.
    let frame = feed.next().await;
    assert_eq!(frame.id, Some(9), "{frame:?}");
    assert_eq!(frame.event.as_deref(), Some("area_closed"), "{frame:?}");
    assert_eq!(frame.data["kind"], "area_closed");
    assert_eq!(frame.data["by"], json!(actors["bob"]));
    let rechecks = frame.data["rechecks"].as_array().unwrap();
    let hot = rechecks
        .iter()
        .find(|r| r["activity"] == "permit:hot")
        .unwrap_or_else(|| panic!("no recheck of permit:hot: {}", frame.data));
    assert_eq!(hot["decision"]["verdict"], "red", "{hot}");

    // The state endpoint shows the system suspension.
    let (status, view) = client
        .get(&server, "alice", "/api/sites/demo/permits/hot")
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["state"], "suspended_system", "{view}");

    // Stop the whole server: the live feed ends, `serve_on` returns.
    server.stop().await;
    let end = feed.next_within(Duration::from_secs(5)).await;
    assert!(matches!(end, Ok(None)), "feed must end: {end:?}");

    // A new incarnation on a new port against the same database: the site
    // is reopened from the log and the permit is still suspended.
    let server = Server::start(&cfg, dyn_clock, &http).await;
    let (status, view) = client
        .get(&server, "alice", "/api/sites/demo/permits/hot")
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["state"], "suspended_system", "{view}");
    assert_eq!(view["holder"], json!(actors["alice"]), "{view}");
    let (status, site) = client.get(&server, "alice", "/api/sites/demo").await;
    assert_eq!(status, StatusCode::OK, "{site}");
    assert_eq!(site["seq"], 9, "{site}");
    server.stop().await;
}

/// An active permit's window ends while the whole server is down: when the
/// server starts again, the site is opened at startup and its first tick
/// records the expiry within a second — no client request involved — and a
/// subscriber resuming from the last seq it saw receives it.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_007_startup_tick_applies_expiries(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let store = Store::from_pool(PgPool::connect_with(opts.clone()).await.unwrap());
    let mut actors: BTreeMap<&'static str, ActorId> = BTreeMap::new();
    let mut tokens = BTreeMap::new();
    for name in ["root", "alice", "bob", "ivan"] {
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
    let cfg = ServerConfig::from_toml(
        "request_timeout_secs = 30",
        &BTreeMap::from([
            (
                "PERMO_DATABASE_URL".to_string(),
                opts.to_url_lossy().to_string(),
            ),
            // Interval ticks never fire during the test.
            ("PERMO_TICK_INTERVAL_SECS".to_string(), "3600".to_string()),
        ]),
    )
    .unwrap();
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let dyn_clock: Arc<dyn Clock> = clock.clone();
    let http = reqwest::Client::new();
    let client = Client {
        http: http.clone(),
        tokens,
    };

    let server = Server::start(&cfg, dyn_clock.clone(), &http).await;
    let (status, body) = client
        .post(
            &server,
            "root",
            "/api/sites",
            &json!({
                "site": "demo",
                "site_model_toml": std::fs::read_to_string(format!("{ROOT}/scenarios/sites/demo-building.toml")).unwrap(),
                "vocabulary_toml": std::fs::read_to_string(format!("{ROOT}/packs/_vocabulary/hazards.toml")).unwrap(),
                "packs": [pin],
                "admins": [actors["root"]],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    for (who, role) in [
        ("alice", "requester"),
        ("bob", "area-authority"),
        ("ivan", "issuer"),
    ] {
        let (status, body) = client
            .post(
                &server,
                "root",
                "/api/sites/demo/roles",
                &json!({"actor": actors[who], "role": role}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (status, body) = client
        .post(
            &server,
            "alice",
            "/api/sites/demo/permits",
            &json!({
                "permit": "hot",
                "permit_type": "facility-maintenance/hot-work",
                "holder": actors["alice"],
                "volume": boxed([22.0, 2.0, 4.0], [30.0, 10.0, 8.0]),
                "window": window(8, 10),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    for (who, name, at_time) in [
        ("alice", "request", at(7, 0)),
        ("bob", "approve", at(7, 0)),
        ("ivan", "issue", at(8, 0)),
    ] {
        clock.set(at_time);
        let (status, body) = client
            .post_signed(
                &server,
                who,
                "/api/sites/demo/permits/hot/transitions",
                &json!({"transition": {"name": name}}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (_, view) = client
        .get(&server, "alice", "/api/sites/demo/permits/hot")
        .await;
    assert_eq!(view["state"], "active", "{view}");
    server.stop().await;
    let demo = permo_core::SiteId::new("demo");
    let before = store.head(&demo).await.unwrap().0;

    // The permit window ends while the server is down.
    clock.set(at(10, 0));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (stop, stopped) = oneshot::channel::<()>();
    let started = tokio::time::Instant::now();
    let task = tokio::spawn(serve_on(listener, cfg.clone(), dyn_clock, async {
        let _ = stopped.await;
    }));
    // No request reaches the server: the log alone shows the expiry.
    loop {
        if store.head(&demo).await.unwrap().0 > before {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "no startup tick within 1 s"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let events = store.read_events_page(&demo, before + 1, 10).await.unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, "ticked");
    let server = Server { base, stop, task };
    let mut feed = client
        .stream(
            &server,
            "alice",
            &format!("/api/sites/demo/stream?from={before}"),
        )
        .await;
    let frame = feed.next().await;
    assert_eq!(frame.id, Some(before + 1), "{frame:?}");
    assert_eq!(frame.event.as_deref(), Some("ticked"), "{frame:?}");
    assert_eq!(frame.data["changed"], json!(["hot"]), "{frame:?}");
    let (_, view) = client
        .get(&server, "alice", "/api/sites/demo/permits/hot")
        .await;
    assert_eq!(view["state"], "expired", "{view}");
    server.stop().await;
}
