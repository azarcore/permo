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

#[path = "../../../permo-events/tests/support/mod.rs"]
pub mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use chrono::{TimeZone, Utc};
use futures::StreamExt;
use futures::stream::BoxStream;
use permo_core::{ActorId, Clock, CourseId, ManualClock, SiteId, Timestamp};
use permo_events::{Command, SiteState, truncate_micros};
use permo_server::{EventTime, ServerConfig, serve_on_with};
use permo_service::SiteService;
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
        let body = self.signed_body(server, who, path, body).await;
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

    /// `DELETE` with a JSON body.
    pub async fn delete_json(
        &self,
        server: &Server,
        who: &str,
        path: &str,
        body: &Value,
    ) -> (StatusCode, Value) {
        let resp = self
            .http
            .delete(format!("{}{path}", server.base))
            .bearer_auth(&self.tokens[who])
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .await
            .unwrap();
        json_of(resp).await
    }

    /// The signing fields (a fresh ticket of `who` and the hash of the
    /// statement for the request's action) added to `body`.
    pub async fn signed_body(&self, server: &Server, who: &str, path: &str, body: &Value) -> Value {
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
        body
    }

    /// A signed `DELETE` (leaving an isolation: the signature goes in the
    /// body).
    pub async fn delete_signed(
        &self,
        server: &Server,
        who: &str,
        path: &str,
        body: &Value,
    ) -> (StatusCode, Value) {
        let body = self.signed_body(server, who, path, body).await;
        self.delete_json(server, who, path, &body).await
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
    /// The competency assessor who records every test's training over the
    /// training API (its token is the client's `assessor`; it is not in
    /// `actors`), see [`World::train_staff`].
    pub assessor: ActorId,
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
                // Interval ticks never fire during a test: only the commands
                // (and each incarnation's startup tick) are recorded.
                ("PERMO_TICK_INTERVAL_SECS".to_string(), "3600".to_string()),
            ]),
        )
        .unwrap();
        let assessor = store
            .create_actor(Some(support::ASSESSOR), None, at(6, 0))
            .await
            .unwrap();
        let account = store
            .create_account(&assessor, support::ASSESSOR, PASSWORD, at(6, 0))
            .await
            .unwrap();
        let (_, token) = store.issue_token(&account, "test", at(6, 0)).await.unwrap();
        tokens.insert(support::ASSESSOR, token);
        World {
            store,
            actors,
            assessor,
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

    /// [`World::demo_site`], then the staff's training
    /// ([`World::train_staff`]); the site's seq after it.
    pub async fn trained_demo_site(
        &self,
        server: &Server,
        grants: &[(&'static str, &'static str)],
    ) -> i64 {
        self.demo_site(server, grants).await;
        self.train_staff(server, grants).await
    }

    /// Records the training of site `demo`'s staff, granted `grants`
    /// ([`staff_training`], `root` as admin), over the training API; the
    /// site's seq after it.
    pub async fn train_staff(
        &self,
        server: &Server,
        grants: &[(&'static str, &'static str)],
    ) -> i64 {
        let grants: Vec<(ActorId, &str)> = grants
            .iter()
            .map(|&(who, role)| (self.actors[who].clone(), role))
            .collect();
        for (who, courses) in staff_training(&self.actors["root"], &grants) {
            let requests = training_requests(
                &self.store,
                self.dyn_clock(),
                "demo",
                &self.actors["root"],
                &self.assessor,
                &who,
                courses,
            )
            .await;
            for request in requests {
                let (status, body) = if request.signed {
                    self.client
                        .post_signed(server, request.who, &request.path, &request.body)
                        .await
                } else {
                    self.client
                        .post(server, request.who, &request.path, &request.body)
                        .await
                };
                assert_eq!(status, StatusCode::CREATED, "{}: {body}", request.path);
                assert_eq!(
                    body["event"]["outcome"],
                    json!({"result": "ok"}),
                    "{}: {body}",
                    request.path
                );
            }
        }
        self.store.head(&SiteId::new("demo")).await.unwrap().0
    }
}

/// Which courses picks the training of one person from the site's state.
pub type Courses = Box<dyn FnOnce(&SiteState) -> BTreeSet<CourseId>>;

/// One request of [`training_requests`]: `who` (`root` or the assessor)
/// posts `body` to `path`, signed or not.
pub struct TrainingRequest {
    pub who: &'static str,
    pub path: String,
    pub body: Value,
    pub signed: bool,
}

/// The requests giving `who`, in site `site`, current training in the
/// courses `courses` picks from the site's state (read from the log):
/// passed 30 days before now, recorded by `assessor`, whom site admin
/// `admin` (`root`) makes competency assessor first (see
/// `support::training_by`). Now is `clock`'s, or the log's last command
/// time if later (a server stamping database time runs ahead of a test
/// clock). Post them in order, each after the last is recorded.
pub async fn training_requests(
    store: &Store,
    clock: Arc<dyn Clock>,
    site: &str,
    admin: &ActorId,
    assessor: &ActorId,
    who: &ActorId,
    courses: Courses,
) -> Vec<TrainingRequest> {
    let svc = SiteService::open(store.clone(), clock.clone(), SiteId::new(site))
        .await
        .unwrap();
    let now = truncate_micros(clock.now()).max(svc.state().last_now.unwrap_or_default());
    let wanted = courses(svc.state());
    support::training_by(svc.state(), admin, assessor, who, &wanted, now)
        .into_iter()
        .map(|(actor, command)| match command {
            Command::GrantRole {
                actor: grantee,
                role,
            } => {
                assert_eq!(&actor, admin);
                TrainingRequest {
                    who: "root",
                    path: format!("/api/sites/{site}/roles"),
                    body: json!({"actor": grantee, "role": role}),
                    signed: false,
                }
            }
            Command::RecordTraining {
                actor: person,
                course,
                passed_on,
                expires_on,
                ..
            } => {
                assert_eq!(&actor, assessor);
                TrainingRequest {
                    who: support::ASSESSOR,
                    path: format!("/api/sites/{site}/training"),
                    body: json!({
                        "actor": person,
                        "course": course,
                        "passed_on": passed_on,
                        "expires_on": expires_on,
                        "certificate": format!("{course}-{person}"),
                    }),
                    signed: true,
                }
            }
            other => panic!("not a training command: {other:?}"),
        })
        .collect()
}

/// The training a test's staff needs under packs with requirements, as
/// `(person, courses)` for [`training_requests`]: the site admin `admin`
/// in every pack role's courses (it acts in any pack role), each grantee
/// in its role's, and each requester (who holds the permits) as a holder
/// of every permit type.
pub fn staff_training(admin: &ActorId, grants: &[(ActorId, &str)]) -> Vec<(ActorId, Courses)> {
    let every_role: Courses = Box::new(|state: &SiteState| -> BTreeSet<CourseId> {
        let packs = state.runtime.site.packs();
        packs
            .role_ids()
            .iter()
            .flat_map(|r| packs.role_requires(r))
            .collect()
    });
    let mut out = vec![(admin.clone(), every_role)];
    for (who, role) in grants {
        let role = role.to_string();
        let courses: Courses = Box::new(move |state: &SiteState| {
            let mut courses = support::role_courses(state, &role);
            if role == "requester" {
                courses.extend(
                    state
                        .runtime
                        .site
                        .packs()
                        .permit_types()
                        .into_iter()
                        .flat_map(|(_, pt)| pt.holder_requires.iter().cloned()),
                );
            }
            courses
        });
        out.push((who.clone(), courses));
    }
    out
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
        isolation_action(path).unwrap_or("activate_packs").into()
    }
}

/// The action of a signed isolation request to `path` (POST, or the
/// `DELETE` that leaves an isolation), if it is one.
pub fn isolation_action(path: &str) -> Option<&'static str> {
    let segments: Vec<&str> = path.split('/').collect();
    // ["", "api", "sites", site, ...rest]
    Some(match segments.get(4..).unwrap_or_default() {
        ["systems"] => "define_system",
        ["systems", _, "retire"] => "retire_system",
        ["certificates"] => "plan_isolation",
        ["certificates", _, "locks"] => "lock_point",
        ["certificates", _, "verify"] => "verify_isolation",
        ["certificates", _, "remove"] => "remove_isolation",
        ["certificates", _, "lost"] => "report_isolation_lost",
        ["permits", _, "isolations"] => "join_isolation",
        ["permits", _, "isolations", _] => "leave_isolation",
        ["gas-tests"] => "record_gas_test",
        ["gas-reports"] => "report_gas",
        ["training"] => "record_training",
        ["training", _, "withdraw"] => "withdraw_training",
        _ => return None,
    })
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

/// The system `gas-supply` (serving the L2 plant room, one valve) as a
/// define request names it.
pub fn gas_supply() -> Value {
    json!({
        "id": "gas-supply",
        "name": "Gas supply",
        "kind": "process",
        "serves": ["L2-plant-room"],
        "points": [{
            "id": "v1",
            "name": "Gas valve 1",
            "space": "L2-plant-room",
            "method": "Close valve, lock and tag",
        }],
    })
}

/// The signed requests (path, body without signing fields) defining
/// `gas-supply` and taking certificate `c-gas` over it to Verified on site
/// `demo`, in order.
pub fn gas_isolation_requests() -> [(&'static str, Value); 4] {
    [
        ("/api/sites/demo/systems", json!({"system": gas_supply()})),
        (
            "/api/sites/demo/certificates",
            json!({"certificate": "c-gas", "systems": ["gas-supply"]}),
        ),
        (
            "/api/sites/demo/certificates/c-gas/locks",
            json!({"system": "gas-supply", "point": "v1"}),
        ),
        ("/api/sites/demo/certificates/c-gas/verify", json!({})),
    ]
}

/// The `systems` of a gas-line permit: `gas-supply` isolated.
pub fn gas_needs() -> Value {
    json!([{"system": "gas-supply", "need": "isolated"}])
}

impl World {
    /// `who` (an isolation authority or site admin) defines `gas-supply`
    /// and takes certificate `c-gas` over it to Verified, over HTTP.
    pub async fn verified_gas_isolation(&self, server: &Server, who: &str) {
        for (path, body) in gas_isolation_requests() {
            let (status, body) = self.client.post_signed(server, who, path, &body).await;
            assert_eq!(status, StatusCode::CREATED, "{path}: {body}");
            assert_eq!(
                body["event"]["outcome"],
                json!({"result": "ok"}),
                "{path}: {body}"
            );
        }
    }

    /// The holder `who` joins `permit` to `c-gas`.
    pub async fn join_gas(&self, server: &Server, who: &str, permit: &str) {
        let path = format!("/api/sites/demo/permits/{permit}/isolations");
        let (status, body) = self
            .client
            .post_signed(server, who, &path, &json!({"certificate": "c-gas"}))
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");
    }
}
