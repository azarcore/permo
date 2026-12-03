//! Helpers shared by the real-server end-to-end tests: a `serve_on`
//! incarnation on an ephemeral port, an HTTP client acting as named actors
//! (with signing tickets), an SSE reader, and the common world set-up.

#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use chrono::{TimeZone, Utc};
use futures::StreamExt;
use futures::stream::BoxStream;
use permo_core::{ActorId, Clock, ManualClock, Timestamp};
use permo_server::{EventTime, ServerConfig, serve_on_with};
use permo_store::Store;
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, PgPool};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

pub const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
pub const PASSWORD: &str = "correct horse battery";

pub fn at(h: u32, m: u32) -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 23, h, m, 0).unwrap()
}

/// One running `serve_on` incarnation.
pub struct Server {
    pub base: String,
    pub stop: oneshot::Sender<()>,
    pub task: JoinHandle<anyhow::Result<()>>,
}

impl Server {
    /// Starts the server on a fresh ephemeral port and waits until it
    /// answers `/api/health`.
    pub async fn start(
        cfg: &ServerConfig,
        clock: Arc<dyn Clock>,
        http: &reqwest::Client,
    ) -> Server {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr: SocketAddr = listener.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(serve_on_with(
            listener,
            cfg.clone(),
            clock,
            EventTime::Injected,
            async {
                let _ = stopped.await;
            },
        ));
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
    pub async fn stop(self) {
        self.stop.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(10), self.task)
            .await
            .expect("server did not stop")
            .unwrap()
            .unwrap();
    }
}

/// An HTTP client acting as the named actors.
pub struct Client {
    pub http: reqwest::Client,
    pub tokens: BTreeMap<&'static str, String>,
}

impl Client {
    pub async fn post(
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
    pub async fn post_signed(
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
        if body.get("statement_hash").is_none() {
            // The hash of the statement shown, as a client gets it.
            let site = path.split('/').nth(3).unwrap_or_default();
            let (_, statements) = self
                .get(server, who, &format!("/api/sites/{site}/statements"))
                .await;
            body["statement_hash"] = json!(statement_hash_for(&statements, path, &body));
        }
        self.post(server, who, path, &body).await
    }

    pub async fn get(&self, server: &Server, who: &str, path: &str) -> (StatusCode, Value) {
        let resp = self
            .http
            .get(format!("{}{path}", server.base))
            .bearer_auth(&self.tokens[who])
            .send()
            .await
            .unwrap();
        json_of(resp).await
    }

    pub async fn delete(&self, server: &Server, who: &str, path: &str) -> (StatusCode, Value) {
        let resp = self
            .http
            .delete(format!("{}{path}", server.base))
            .bearer_auth(&self.tokens[who])
            .send()
            .await
            .unwrap();
        json_of(resp).await
    }

    pub async fn stream(&self, server: &Server, who: &str, path: &str) -> Sse {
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

pub async fn json_of(resp: reqwest::Response) -> (StatusCode, Value) {
    let status = resp.status();
    let bytes = resp.bytes().await.unwrap();
    let body = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| panic!("not JSON: {}", String::from_utf8_lossy(&bytes)));
    (status, body)
}

/// One parsed SSE frame (comments are skipped).
#[derive(Debug)]
pub struct Frame {
    pub id: Option<i64>,
    pub event: Option<String>,
    pub data: Value,
}

pub struct Sse {
    body: BoxStream<'static, reqwest::Result<Vec<u8>>>,
    buf: String,
}

impl Sse {
    /// The next event frame, `None` at the end of the stream, `Err` when
    /// nothing arrives within `wait`.
    pub async fn next_within(&mut self, wait: Duration) -> Result<Option<Frame>, ()> {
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

    pub async fn next(&mut self) -> Frame {
        self.next_within(Duration::from_secs(5))
            .await
            .expect("no frame within 5 s")
            .expect("stream ended")
    }
}

pub fn boxed(min: [f64; 3], max: [f64; 3]) -> Value {
    json!({
        "type": "box",
        "min": {"x": min[0], "y": min[1], "z": min[2]},
        "max": {"x": max[0], "y": max[1], "z": max[2]},
    })
}

pub fn window(from: u32, to: u32) -> Value {
    json!({"start": at(from, 0), "end": at(to, 0)})
}

/// What every end-to-end test starts from: the named actors (each with an
/// account using `PASSWORD` and a token), the facility pack published, a
/// server configuration on the test database whose interval ticks never
/// fire during a test, a manual clock at 07:00 and a client.
pub struct World {
    pub store: Store,
    pub actors: BTreeMap<&'static str, ActorId>,
    pub pin: Value,
    pub cfg: ServerConfig,
    pub clock: Arc<ManualClock>,
    pub client: Client,
}

impl World {
    pub async fn new(opts: &PgConnectOptions, names: &[&'static str]) -> World {
        let store = Store::from_pool(PgPool::connect_with(opts.clone()).await.unwrap());
        let mut actors: BTreeMap<&'static str, ActorId> = BTreeMap::new();
        let mut tokens = BTreeMap::new();
        for &name in names {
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
            .publish_pack(&facility_without_isolation(), at(6, 0))
            .await
            .unwrap();
        let cfg = ServerConfig::from_toml(
            "request_timeout_secs = 30",
            &BTreeMap::from([
                (
                    "PERMO_DATABASE_URL".to_string(),
                    opts.to_url_lossy().to_string(),
                ),
                // Interval ticks never fire during a test: only the commands
                // (and each incarnation's startup tick) are recorded.
                ("PERMO_TICK_INTERVAL_SECS".to_string(), "3600".to_string()),
            ]),
        )
        .unwrap();
        World {
            store,
            actors,
            pin: serde_json::to_value(pin).unwrap(),
            cfg,
            // One clock shared by every incarnation; command times never run
            // more than the 5-minute lead ahead of it (they are taken from it).
            clock: Arc::new(ManualClock::new(at(7, 0))),
            client: Client {
                http: reqwest::Client::new(),
                tokens,
            },
        }
    }

    pub fn dyn_clock(&self) -> Arc<dyn Clock> {
        self.clock.clone()
    }

    pub async fn start(&self) -> Server {
        Server::start(&self.cfg, self.dyn_clock(), &self.client.http).await
    }

    /// Creates site `demo` (demo building, facility pack, `root` as admin)
    /// over HTTP and grants each `(actor, role)`.
    pub async fn demo_site(&self, server: &Server, grants: &[(&'static str, &'static str)]) {
        let (status, body) = self
            .client
            .post(
                server,
                "root",
                "/api/sites",
                &json!({
                    "site": "demo",
                    "site_model_toml": std::fs::read_to_string(format!("{ROOT}/scenarios/sites/demo-building.toml")).unwrap(),
                    "vocabulary_toml": std::fs::read_to_string(format!("{ROOT}/packs/_vocabulary/hazards.toml")).unwrap(),
                    "packs": [self.pin],
                    "admins": [self.actors["root"]],
                }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        for &(who, role) in grants {
            let (status, body) = self
                .client
                .post(
                    server,
                    "root",
                    "/api/sites/demo/roles",
                    &json!({"actor": self.actors[who], "role": role}),
                )
                .await;
            assert_eq!(status, StatusCode::CREATED, "{body}");
            assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");
        }
    }
}

/// The action a signed request to `path` with `body` signs.
pub fn signed_action(path: &str, body: &Value) -> String {
    if path.ends_with("/transitions") {
        body["transition"]["name"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    } else if path.ends_with("/controls") {
        "confirm_control".into()
    } else if path.ends_with("/override") {
        "override".into()
    } else {
        "activate_packs".into()
    }
}

/// The `hash` of the statement for the action of a signed request, from a
/// `GET /statements` answer; 64 zeros when there is none (non-member, no
/// statement for the action).
pub fn statement_hash_for(statements: &Value, path: &str, body: &Value) -> String {
    let action = signed_action(path, body);
    statements
        .as_array()
        .and_then(|a| a.iter().find(|s| s["action"] == action.as_str()))
        .and_then(|s| s["hash"].as_str())
        .map_or_else(|| "0".repeat(64), str::to_string)
}

/// The facility pack with no permit type requiring isolation, for HTTP
/// tests that are not about isolation: until the server's isolation routes
/// exist (isolations Task 5), a permit created over HTTP cannot name
/// systems or join a certificate, so gas-line work under the shipped pack
/// (`isolation = "required"`) could never be requested over HTTP. The rule
/// itself is unchanged and proven by the isolation tests.
pub fn facility_without_isolation() -> permo_pack::PackSources {
    let mut sources = permo_pack::read_pack_sources(std::path::Path::new(&format!(
        "{ROOT}/packs/facility-maintenance"
    )))
    .unwrap();
    let types = sources.get_mut("permit_types.toml").unwrap();
    *types = types.replace("isolation = \"required\"\n", "");
    sources
}
