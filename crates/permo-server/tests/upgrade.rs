#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! Engine upgrades in the server: a site recorded by an older engine is
//! upgraded right after an unfenced instance opens it (once, however many
//! instances race for it); an instance that meets an upgrade past its own
//! engine drains; read-only openers never write; and the revised peer rule
//! (SR-SRV-017).
//!
//! Draining assumes the newer build's `EngineUpgraded` still decodes under
//! this build's event schema (an event with fields this build does not know
//! is a chain error, not a drain).
//!
//! The "newer instance" of the drain test is simulated by recording the
//! `EngineUpgraded` a newer build would record (to an engine this build does
//! not know): an older instance only ever looks at `to`, and two engine
//! builds cannot live in one test binary (the `test-engine-variant` feature
//! would switch every instance in the process).

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::body::Body;
use axum::http::Request;
use common::{ROOT, Server, World};
use permo_core::{Clock, SiteId, SystemClock};
use permo_events::{ENGINE_HISTORY, ENGINE_VERSION, EventBody, MIN_ROLLING_VERSION, decode};
use permo_server::{
    ActorConfig, ActorError, AppState, HandleError, ServerConfig, SiteRegistry, router, serve_on,
    spawn_site_actor,
};
use permo_service::{ServiceError, SiteService};
use permo_store::{NewEvent, Store, StoreError};
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{ConnectOptions, PgPool};
use tokio::sync::{broadcast, oneshot};
use tower::ServiceExt;

const NAMES: &[&str] = &["root", "alice"];
const GOLDEN_LOG: &str = include_str!("../../permo-events/tests/golden/zero_two_log.jsonl");
const GOLDEN_PACK: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../permo-events/tests/golden/facility-maintenance"
);

fn site() -> SiteId {
    SiteId::new("demo")
}

/// An instance's configuration: the test database, ticks that never fire
/// during a test.
fn config(opts: &PgConnectOptions) -> ServerConfig {
    ServerConfig::from_toml(
        "request_timeout_secs = 30",
        &BTreeMap::from([
            (
                "PERMO_DATABASE_URL".to_string(),
                opts.to_url_lossy().to_string(),
            ),
            ("PERMO_TICK_INTERVAL_SECS".to_string(), "3600".to_string()),
        ]),
    )
    .unwrap()
}

/// Starts an instance with database event times and waits until it is
/// healthy; the error `serve_on` ended with when it refused to start.
async fn try_start(cfg: &ServerConfig, http: &reqwest::Client) -> Result<Server, anyhow::Error> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (stop, stopped) = oneshot::channel::<()>();
    let mut task = tokio::spawn(serve_on(
        listener,
        cfg.clone(),
        Arc::new(SystemClock),
        async {
            let _ = stopped.await;
        },
    ));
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

async fn ready(http: &reqwest::Client, server: &Server) -> (StatusCode, Value) {
    let resp = http
        .get(format!("{}/api/ready", server.base))
        .send()
        .await
        .unwrap();
    common::json_of(resp).await
}

fn clock() -> Arc<dyn Clock> {
    Arc::new(SystemClock)
}

async fn kinds(store: &Store) -> Vec<String> {
    store
        .read_events(&site())
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect()
}

async fn wait_for_upgrade(store: &Store) {
    for _ in 0..500 {
        if kinds(store).await.iter().any(|k| k == "engine_upgraded") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the site was never upgraded");
}

/// The recorded 0.2.0 golden log as a site (pack pinned from the vendored
/// copy); returns its event count.
async fn seed_golden(store: &Store) -> usize {
    store
        .publish_pack(
            &permo_pack::read_pack_sources(Path::new(GOLDEN_PACK)).unwrap(),
            common::at(6, 0),
        )
        .await
        .unwrap();
    let recorded_at = store.db_now().await.unwrap();
    let bodies: Vec<EventBody> = GOLDEN_LOG.lines().map(|l| decode(l).unwrap()).collect();
    let mut rest = bodies
        .iter()
        .cloned()
        .map(|body| NewEvent { body, recorded_at });
    store
        .create_site(&site(), rest.next().unwrap())
        .await
        .unwrap();
    let rest: Vec<NewEvent> = rest.collect();
    store.append(&site(), 1, &rest).await.unwrap();
    bodies.len()
}

/// A 0.2.0 site with only its `SiteCreated` (the world's `root` its admin),
/// which is all an old engine needs to make the upgrade observable over
/// HTTP.
async fn seed_minimal(w: &World) {
    let body = EventBody::SiteCreated {
        site: "demo".into(),
        engine_version: "0.2.0".into(),
        site_model_toml: std::fs::read_to_string(format!(
            "{ROOT}/scenarios/sites/demo-building.toml"
        ))
        .unwrap(),
        vocabulary_toml: std::fs::read_to_string(format!("{ROOT}/packs/_vocabulary/hazards.toml"))
            .unwrap(),
        packs: vec![serde_json::from_value(w.pin.clone()).unwrap()],
        admins: vec![w.actors["root"].as_str().to_string()],
    };
    let recorded_at = w.store.db_now().await.unwrap();
    w.store
        .create_site(&site(), NewEvent { body, recorded_at })
        .await
        .unwrap();
}

/// Records what a newer build would record: an `EngineUpgraded` to an
/// engine this build does not know, appended under the site lock.
async fn record_newer_upgrade(store: &Store) -> i64 {
    let svc = SiteService::open(store.clone(), clock(), site())
        .await
        .unwrap();
    let mut write = store.begin_site_write(&site()).await.unwrap();
    let now = write.now().await.unwrap();
    let head = write.head();
    let mut checkpoint = svc.state().checkpoint();
    checkpoint.engine = "99.0.0-test".into();
    checkpoint.seq = head + 1;
    checkpoint.last_now = Some(now);
    let body = EventBody::EngineUpgraded {
        from: ENGINE_VERSION.into(),
        to: "99.0.0-test".into(),
        now,
        rechecks: vec![],
        checkpoint,
    };
    write
        .append(
            head,
            &[NewEvent {
                body,
                recorded_at: now,
            }],
        )
        .await
        .unwrap();
    write.commit().await.unwrap();
    head + 1
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn exact_upgrade_replays_and_records_once(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let store = Store::from_pool(PgPool::connect_with(opts.clone()).await.unwrap());
    let seeded = seed_golden(&store).await;
    let cfg = config(&opts);
    let http = reqwest::Client::new();
    // Two instances open the 0.2.0 site together (both open every site at
    // startup, and both would upgrade it).
    let (a, b) = tokio::join!(try_start(&cfg, &http), try_start(&cfg, &http));
    let (a, b) = (a.unwrap(), b.unwrap());
    wait_for_upgrade(&store).await;
    // Let the startup ticks and any late second upgrade land.
    tokio::time::sleep(Duration::from_millis(600)).await;

    let events = store.read_events(&site()).await.unwrap();
    let upgrades: Vec<_> = events
        .iter()
        .filter(|e| e.kind == "engine_upgraded")
        .collect();
    assert_eq!(upgrades.len(), 1, "{:?}", kinds(&store).await);
    assert_eq!(upgrades[0].seq, i64::try_from(seeded).unwrap() + 1);
    let EventBody::EngineUpgraded { from, to, .. } = decode(&upgrades[0].payload).unwrap() else {
        panic!("not an upgrade");
    };
    assert_eq!((from.as_str(), to.as_str()), ("0.2.0", ENGINE_VERSION));
    store.verify_chain(&site()).await.unwrap();

    // A read-only open of the whole log: the old segment re-executed, the
    // upgrade proven, the site on the running engine with its permits.
    let svc = SiteService::open(store.clone(), clock(), site())
        .await
        .unwrap();
    assert_eq!(svc.state().effective_engine(), ENGINE_VERSION);
    assert!(!svc.state().needs_upgrade());
    assert!(svc.state().runtime.permits.permits().count() >= 2);
    for server in [&a, &b] {
        assert_eq!(ready(&http, server).await.0, StatusCode::OK);
    }
    a.stop().await;
    b.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn fenced_instance_does_not_upgrade(pool: PgPool) {
    let w = {
        let store = Store::from_pool(pool.clone());
        // An old site without a world: one actor row for the admin.
        sqlx::query(
            "INSERT INTO actors (actor_id, display_name, created_at) VALUES ('root', 'root', now())",
        )
        .execute(&pool)
        .await
        .unwrap();
        store
    };
    let pin = w
        .publish_pack(
            &permo_pack::read_pack_sources(Path::new(&format!(
                "{ROOT}/packs/facility-maintenance"
            )))
            .unwrap(),
            common::at(6, 0),
        )
        .await
        .unwrap();
    let recorded_at = w.db_now().await.unwrap();
    w.create_site(
        &site(),
        NewEvent {
            body: EventBody::SiteCreated {
                site: "demo".into(),
                engine_version: "0.2.0".into(),
                site_model_toml: std::fs::read_to_string(format!(
                    "{ROOT}/scenarios/sites/demo-building.toml"
                ))
                .unwrap(),
                vocabulary_toml: std::fs::read_to_string(format!(
                    "{ROOT}/packs/_vocabulary/hazards.toml"
                ))
                .unwrap(),
                packs: vec![pin],
                admins: vec!["root".into()],
            },
            recorded_at,
        },
    )
    .await
    .unwrap();

    let fence = Arc::new(AtomicBool::new(true));
    let svc = SiteService::open(w.clone(), clock(), site()).await.unwrap();
    let (live, _) = broadcast::channel(16);
    let (handle, _join) = spawn_site_actor(
        svc,
        clock(),
        ActorConfig {
            tick_interval: Duration::from_millis(50),
            fence: Some(fence.clone()),
            ..ActorConfig::default()
        },
        live,
    );
    // Fenced: reads are served from the old site, writes are refused, and
    // nothing is recorded however many ticks pass.
    tokio::time::sleep(Duration::from_millis(400)).await;
    let snapshot = handle.snapshot().await.unwrap();
    assert!(snapshot.state.needs_upgrade());
    let refused = handle
        .execute(
            Some(permo_core::ActorId::new("root")),
            permo_events::Command::GrantRole {
                actor: permo_core::ActorId::new("alice"),
                role: permo_core::RoleId::new("requester"),
            },
        )
        .await;
    assert!(
        matches!(
            &refused,
            Err(HandleError::Actor(ActorError::Service(
                ServiceError::Store(StoreError::InstanceLocked)
            )))
        ),
        "{refused:?}"
    );
    assert_eq!(kinds(&w).await, ["site_created"]);

    // Unfenced, the next tick upgrades the site (and publishes it).
    fence.store(false, Ordering::SeqCst);
    wait_for_upgrade(&w).await;
    assert_eq!(kinds(&w).await.len(), 2);
    assert!(!handle.snapshot().await.unwrap().state.needs_upgrade());
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn read_only_openers_never_write(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    seed_minimal(&w).await;
    // `replayed_roles` (behind the release route, for a site with no
    // running actor): the registry never opened the site.
    let registry = SiteRegistry::new(w.store.clone(), clock(), ActorConfig::default());
    let app = router(AppState {
        store: w.store.clone(),
        registry,
        clock: clock(),
        config: w.cfg.clone(),
    });
    let release = app
        .clone()
        .oneshot(
            Request::post("/api/sites/demo/release")
                .header(
                    "authorization",
                    format!("Bearer {}", w.client.tokens["root"]),
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(release.status(), StatusCode::NO_CONTENT);
    // A service reload / plain open is read-only too.
    let svc = SiteService::open(w.store.clone(), clock(), site())
        .await
        .unwrap();
    assert!(svc.state().needs_upgrade());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(kinds(&w.store).await, ["site_created"]);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn older_instance_drains_upgraded_site(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let cfg = config(&opts);
    let a = try_start(&cfg, &w.client.http).await.unwrap();
    w.demo_site(&a, &[("alice", "requester")]).await;
    assert_eq!(
        ready(&w.client.http, &a).await,
        (StatusCode::OK, json!({"ready": true}))
    );
    let mut stream = w.client.stream(&a, "root", "/api/sites/demo/stream").await;
    let before = kinds(&w.store).await.len();

    // A newer instance upgrades the site past this one.
    let upgrade_seq = record_newer_upgrade(&w.store).await;
    assert_eq!(upgrade_seq, i64::try_from(before).unwrap() + 1);

    // The open stream ends with `unavailable` / `upgraded`.
    let frame = stream
        .next_within(Duration::from_secs(10))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(frame.event.as_deref(), Some("unavailable"), "{frame:?}");
    assert_eq!(
        frame.data,
        json!({"reason": "upgraded", "last_seq": before}),
        "{frame:?}"
    );
    assert!(
        stream
            .next_within(Duration::from_secs(5))
            .await
            .unwrap()
            .is_none(),
        "the stream must end"
    );

    // Readiness says draining; liveness is unchanged.
    assert_eq!(
        ready(&w.client.http, &a).await,
        (
            StatusCode::SERVICE_UNAVAILABLE,
            json!({"ready": false, "reason": "draining"})
        )
    );
    let health = w
        .client
        .http
        .get(format!("{}/api/health", a.base))
        .send()
        .await
        .unwrap();
    assert_eq!(health.status(), StatusCode::OK);

    // Reads and writes answer `503 upgraded`, again and again: never
    // quarantined, never restarted into something else.
    for _ in 0..3 {
        for path in [
            "/api/sites/demo/permits",
            "/api/sites/demo/events",
            "/api/sites/demo/stream",
            "/api/sites/demo",
        ] {
            let (status, body) = w.client.get(&a, "root", path).await;
            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{path}: {body}");
            assert_eq!(body["error"], "upgraded", "{path}: {body}");
        }
        let (status, body) = w
            .client
            .post(
                &a,
                "root",
                "/api/sites/demo/roles",
                &json!({"actor": w.actors["alice"], "role": "issuer"}),
            )
            .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert_eq!(body["error"], "upgraded", "{body}");
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    // Nothing was written after the newer instance's event.
    assert_eq!(kinds(&w.store).await.len(), before + 1);
    a.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn peer_older_than_rolling_minimum_refused(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let cfg = config(&opts);
    let http = reqwest::Client::new();
    let store = Store::from_pool(PgPool::connect_with(opts.clone()).await.unwrap());
    store.migrate().await.unwrap();
    // 0.2.0 is known, but cannot decode `engine_upgraded` and has no drain
    // logic; an engine this build does not know is refused as before.
    for peer in ["0.2.0", "9.9.9"] {
        store.register_instance("peer", peer).await.unwrap();
        let err = try_start(&cfg, &http)
            .await
            .err()
            .unwrap_or_else(|| panic!("a live peer on {peer} must refuse the start"));
        let message = format!("{err:#}");
        assert!(message.contains("engine version"), "{message}");
        assert!(message.contains(peer), "{message}");
    }
    assert!(
        permo_events::engine_order("0.2.0", MIN_ROLLING_VERSION) == Some(std::cmp::Ordering::Less)
    );
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn newer_known_peer_allowed(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let cfg = config(&opts);
    let http = reqwest::Client::new();
    let store = Store::from_pool(PgPool::connect_with(opts.clone()).await.unwrap());
    store.migrate().await.unwrap();
    // Every known version from the rolling minimum on may run beside this
    // build (the current one included).
    let allowed: Vec<&str> = ENGINE_HISTORY
        .iter()
        .map(|(v, _)| *v)
        .filter(|v| {
            permo_events::engine_order(v, MIN_ROLLING_VERSION) != Some(std::cmp::Ordering::Less)
        })
        .collect();
    assert!(allowed.contains(&ENGINE_VERSION));
    for peer in allowed {
        store.register_instance("peer", peer).await.unwrap();
        let server = try_start(&cfg, &http)
            .await
            .unwrap_or_else(|e| panic!("a live peer on {peer} must be allowed: {e:#}"));
        server.stop().await;
    }
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn engine_upgraded_is_summarised_never_sent_with_its_checkpoint(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let w = World::new(&opts, NAMES).await;
    seed_minimal(&w).await;
    let a = try_start(&config(&opts), &w.client.http).await.unwrap();
    wait_for_upgrade(&w.store).await;

    // The stored event does carry the checkpoint.
    let stored = w.store.read_events(&site()).await.unwrap();
    assert!(stored[1].payload.contains("\"checkpoint\""));

    let (status, events) = w
        .client
        .get(&a, "root", "/api/sites/demo/events?from=2")
        .await;
    assert_eq!(status, StatusCode::OK, "{events}");
    let upgraded = &events[0];
    assert_eq!(upgraded["kind"], "engine_upgraded");
    let body = &upgraded["event"];
    assert_eq!(body["kind"], "engine_upgraded");
    assert_eq!(body["from"], "0.2.0");
    assert_eq!(body["to"], ENGINE_VERSION);
    assert!(body["now"].is_string());
    assert!(body["rechecks"].is_array(), "{body}");
    assert!(body.get("checkpoint").is_none(), "{body}");

    let mut stream = w
        .client
        .stream(&a, "root", "/api/sites/demo/stream?from=1")
        .await;
    let frame = stream.next().await;
    assert_eq!(frame.event.as_deref(), Some("engine_upgraded"));
    assert_eq!(frame.id, Some(2));
    assert_eq!(frame.data["from"], "0.2.0");
    assert!(frame.data["rechecks"].is_array());
    assert!(frame.data.get("checkpoint").is_none(), "{}", frame.data);
    a.stop().await;
}

/// `/verify` lists the log's segments: the 0.2.0 segment and the 0.3.0 one
/// after the upgrade, both re-executed (exact engines), in the documented
/// JSON shape.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn verify_route_lists_segments(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    seed_minimal(&w).await;
    let a = try_start(&config(&opts), &w.client.http).await.unwrap();
    wait_for_upgrade(&w.store).await;
    let (status, report) = w.client.get(&a, "root", "/api/sites/demo/verify").await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["events"], 2);
    assert_eq!(
        report["segments"],
        json!([
            {"engine": "0.2.0", "first_seq": 1, "last_seq": 1, "mode": "re_executed"},
            {"engine": ENGINE_VERSION, "first_seq": 2, "last_seq": 2, "mode": "re_executed"},
        ])
    );
    a.stop().await;
}

/// A registry on `store` whose actors panic on a `GrantRole` command.
fn registry_with_panic_hook(store: &Store) -> SiteRegistry {
    let hook: permo_server::Hook = Arc::new(|command| {
        if matches!(command, permo_events::Command::GrantRole { .. }) {
            permo_server::HookAction::Panic
        } else {
            permo_server::HookAction::Proceed
        }
    });
    SiteRegistry::new(
        store.clone(),
        clock(),
        ActorConfig {
            hook: Some(hook),
            ..ActorConfig::default()
        },
    )
}

/// A site upgraded past this build whose actor then dies (a failure, here a
/// panic) is reopened from a log this build cannot read: that is a drain,
/// not a failure. Every later `get` answers `Upgraded`, it never
/// quarantines, readiness says draining, and a release does not undo it.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn upgraded_past_site_stays_drained_after_the_actor_dies(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let w = World::new(&opts, NAMES).await;
    let a = try_start(&config(&opts), &w.client.http).await.unwrap();
    w.demo_site(&a, &[]).await;
    a.stop().await;

    let registry = registry_with_panic_hook(&w.store);
    let handle = registry.get(&site()).await.unwrap();
    // Past the actor's startup tick (it would notice the upgrade itself).
    handle.snapshot().await.unwrap();
    assert!(!registry.draining().await);
    // A newer build upgrades the site; this actor has not noticed yet (no
    // listener here) and dies on its next command, before it can.
    record_newer_upgrade(&w.store).await;
    let died = handle
        .execute(
            Some(w.actors["root"].clone()),
            permo_events::Command::GrantRole {
                actor: w.actors["alice"].clone(),
                role: permo_core::RoleId::new("requester"),
            },
        )
        .await;
    assert!(died.is_err(), "{died:?}");
    // Restarted from the log: past this engine, so drained.
    for attempt in 0..8 {
        let got = tokio::time::timeout(Duration::from_secs(10), registry.get(&site()))
            .await
            .unwrap();
        match got {
            Err(permo_server::RegistryError::Upgraded) => {}
            other => panic!("attempt {attempt}: {:?}", other.map(|_| ())),
        }
    }
    assert!(registry.draining().await);
    assert!(!registry.release(&site()).await);
    assert!(matches!(
        registry.get(&site()).await.map(|_| ()),
        Err(permo_server::RegistryError::Upgraded)
    ));
    assert!(registry.draining().await);
    registry.shutdown().await;
}

/// A site created by a newer engine, asked for on this (old) instance, is
/// `503 upgraded` and makes the instance drain.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn site_created_by_a_newer_engine_is_upgraded_past(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let w = World::new(&opts, NAMES).await;
    let a = try_start(&config(&opts), &w.client.http).await.unwrap();
    let body = EventBody::SiteCreated {
        site: "newer".into(),
        engine_version: "99.0.0-test".into(),
        site_model_toml: std::fs::read_to_string(format!(
            "{ROOT}/scenarios/sites/demo-building.toml"
        ))
        .unwrap(),
        vocabulary_toml: std::fs::read_to_string(format!("{ROOT}/packs/_vocabulary/hazards.toml"))
            .unwrap(),
        packs: vec![serde_json::from_value(w.pin.clone()).unwrap()],
        admins: vec![w.actors["root"].as_str().to_string()],
    };
    let recorded_at = w.store.db_now().await.unwrap();
    w.store
        .create_site(&SiteId::new("newer"), NewEvent { body, recorded_at })
        .await
        .unwrap();
    // The instance hears of the new site and cannot open it: draining.
    for _ in 0..500 {
        if ready(&w.client.http, &a).await.0 == StatusCode::SERVICE_UNAVAILABLE {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        ready(&w.client.http, &a).await,
        (
            StatusCode::SERVICE_UNAVAILABLE,
            json!({"ready": false, "reason": "draining"})
        )
    );
    let (status, body) = w.client.get(&a, "root", "/api/sites/newer").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["error"], "upgraded", "{body}");
    a.stop().await;
}

/// A log naming a corrupt, made-up or too-old engine is a loud open error,
/// never a drain: one bad site does not take the instance out of rotation.
/// A newer semantic version (pre-release suffix allowed) does drain.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn only_a_newer_engine_drains_a_bad_version_fails_loud(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let w = World::new(&opts, NAMES).await;
    let a = try_start(&config(&opts), &w.client.http).await.unwrap();
    let created = |site: &str, engine: &str| EventBody::SiteCreated {
        site: site.into(),
        engine_version: engine.into(),
        site_model_toml: std::fs::read_to_string(format!(
            "{ROOT}/scenarios/sites/demo-building.toml"
        ))
        .unwrap()
        .replace("id = \"demo\"", &format!("id = \"{site}\"")),
        vocabulary_toml: std::fs::read_to_string(format!("{ROOT}/packs/_vocabulary/hazards.toml"))
            .unwrap(),
        packs: vec![serde_json::from_value(w.pin.clone()).unwrap()],
        admins: vec![w.actors["root"].as_str().to_string()],
    };
    let registry = SiteRegistry::new(w.store.clone(), clock(), ActorConfig::default());
    for (site, engine) in [
        ("garbage", "garbage"),
        ("ancient", "0.1.0"),
        ("odd", "0.3.0-unknown"),
    ] {
        let recorded_at = w.store.db_now().await.unwrap();
        w.store
            .create_site(
                &SiteId::new(site),
                NewEvent {
                    body: created(site, engine),
                    recorded_at,
                },
            )
            .await
            .unwrap();
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    for _ in 0..3 {
        for site in ["garbage", "ancient", "odd"] {
            let got = registry.get(&SiteId::new(site)).await.map(|_| ());
            assert!(
                matches!(got, Err(permo_server::RegistryError::Open(_))),
                "{site}: {got:?}"
            );
            let (status, body) = w
                .client
                .get(&a, "root", &format!("/api/sites/{site}"))
                .await;
            assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{site}: {body}");
        }
    }
    assert!(!registry.draining().await);
    assert_eq!(
        ready(&w.client.http, &a).await,
        (StatusCode::OK, json!({"ready": true}))
    );
    // A newer version, suffix and all, drains.
    let recorded_at = w.store.db_now().await.unwrap();
    w.store
        .create_site(
            &SiteId::new("newer"),
            NewEvent {
                body: created("newer", "99.0.0-test"),
                recorded_at,
            },
        )
        .await
        .unwrap();
    assert!(matches!(
        registry.get(&SiteId::new("newer")).await.map(|_| ()),
        Err(permo_server::RegistryError::Upgraded)
    ));
    assert!(registry.draining().await);
    a.stop().await;
}
