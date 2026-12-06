#![cfg(feature = "engine-variant-tests")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! A server built on the test engine variant `0.6.1-test` (feature
//! `engine-variant-tests`, run on its own by `scripts/check.sh`): the newer
//! build of a rolling upgrade. Its peers may be the older known engines, and
//! it upgrades a site that the running engine 0.3.0 recorded (a breaking
//! upgrade, opened from the recorded effects). Not part of the default
//! workspace tests: with the feature on, every instance in the process runs
//! the variant.

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::Server;
use permo_core::{Clock, SiteId, SystemClock};
use permo_events::{ENGINE_VERSION, EventBody, decode};
use permo_server::{ServerConfig, serve_on};
use permo_service::SiteService;
use permo_store::{NewEvent, Store};
use reqwest::StatusCode;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{ConnectOptions, PgPool};
use tokio::sync::oneshot;

const GOLDEN_LOG: &str = include_str!("../../permo-events/tests/golden/zero_three_log.jsonl");
const GOLDEN_PACK: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../permo-events/tests/golden/facility-maintenance"
);

fn site() -> SiteId {
    SiteId::new("demo")
}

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

/// The recorded 0.3.0 golden log as a site; returns its event count.
async fn seed_zero_three(store: &Store) -> usize {
    store
        .publish_pack(
            &permo_pack::read_pack_sources(Path::new(GOLDEN_PACK)).unwrap(),
            common::at(6, 0),
        )
        .await
        .unwrap();
    let recorded_at = store.db_now().await.unwrap();
    let bodies: Vec<EventBody> = GOLDEN_LOG.lines().map(|l| decode(l).unwrap()).collect();
    let mut events = bodies
        .iter()
        .cloned()
        .map(|body| NewEvent { body, recorded_at });
    store
        .create_site(&site(), events.next().unwrap())
        .await
        .unwrap();
    let rest: Vec<NewEvent> = events.collect();
    store.append(&site(), 1, &rest).await.unwrap();
    bodies.len()
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn newer_known_peer_allowed(_pool: PgPoolOptions, opts: PgConnectOptions) {
    assert_eq!(ENGINE_VERSION, "0.6.1-test");
    let cfg = config(&opts);
    let http = reqwest::Client::new();
    let store = Store::from_pool(PgPool::connect_with(opts.clone()).await.unwrap());
    store.migrate().await.unwrap();
    // This build is the newer one: the older known engines from the rolling
    // minimum on may run beside it (they drain from what it upgrades)...
    for peer in [
        "0.3.0",
        "0.3.1-exact-test",
        "0.4.0",
        "0.5.0",
        "0.6.0",
        "0.6.1-test",
    ] {
        store.register_instance("peer", peer).await.unwrap();
        let server = try_start(&cfg, &http)
            .await
            .unwrap_or_else(|e| panic!("a live peer on {peer} must be allowed: {e:#}"));
        server.stop().await;
    }
    // ... and the 0.2.0 build, which cannot, may not.
    store.register_instance("peer", "0.2.0").await.unwrap();
    let err = try_start(&cfg, &http).await.err().expect("0.2.0 refused");
    assert!(format!("{err:#}").contains("0.2.0"), "{err:#}");
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn breaking_upgrade_records_once_from_the_recorded_segment(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let store = Store::from_pool(PgPool::connect_with(opts.clone()).await.unwrap());
    let seeded = seed_zero_three(&store).await;
    let cfg = config(&opts);
    let http = reqwest::Client::new();
    let (a, b) = tokio::join!(try_start(&cfg, &http), try_start(&cfg, &http));
    let (a, b) = (a.unwrap(), b.unwrap());
    for _ in 0..500 {
        if kinds(&store).await.iter().any(|k| k == "engine_upgraded") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(600)).await;

    let events = store.read_events(&site()).await.unwrap();
    let upgrades: Vec<_> = events
        .iter()
        .filter(|e| e.kind == "engine_upgraded")
        .collect();
    assert_eq!(upgrades.len(), 1, "{:?}", kinds(&store).await);
    assert_eq!(upgrades[0].seq, i64::try_from(seeded).unwrap() + 1);
    let EventBody::EngineUpgraded {
        from, to, rechecks, ..
    } = decode(&upgrades[0].payload).unwrap()
    else {
        panic!("not an upgrade");
    };
    assert_eq!((from.as_str(), to.as_str()), ("0.3.0", ENGINE_VERSION));
    store.verify_chain(&site()).await.unwrap();
    // The upgrade's re-check decided the active gas-line permit differently
    // (the variant's extra constraint answers red for that work type).
    let gas = rechecks
        .iter()
        .find(|r| r.activity == "permit:gas")
        .expect("the gas permit was re-checked");
    assert_eq!(
        serde_json::to_value(&gas.decision).unwrap()["verdict"],
        "red"
    );
    // The site reopens read-only on the running engine.
    let svc = SiteService::open(store.clone(), clock(), site())
        .await
        .unwrap();
    assert_eq!(svc.state().effective_engine(), ENGINE_VERSION);
    assert!(!svc.state().needs_upgrade());
    a.stop().await;
    b.stop().await;
}
