#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use chrono::{TimeZone, Utc};
use permo_core::{ActorId, ManualClock, RoleId, SiteId, Timestamp};
use permo_events::{Command, EventBody, PackPin, decode};
use permo_pack::read_pack_sources;
use permo_server::{
    ActorConfig, ActorError, EventTime, HandleError, HookAction, RegistryError, ServerConfig,
    SiteHandle, SiteRegistry, serve_on_with,
};
use permo_store::Store;
use serde_json::{Value, json};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{ConnectOptions, PgPool};

const VOCAB: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packs/_vocabulary/hazards.toml"
);
const FACILITY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packs/facility-maintenance"
);
const BUILDING: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scenarios/sites/demo-building.toml"
);

fn at(h: u32, m: u32) -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 23, h, m, 0).unwrap()
}

fn demo() -> SiteId {
    SiteId::new("demo")
}

fn other() -> SiteId {
    SiteId::new("other")
}

const ACTORS: [&str; 4] = ["root", "alice", "bob", "ivan"];

async fn store_of(pool: PgPool) -> Store {
    for id in ACTORS {
        sqlx::query("INSERT INTO actors (actor_id, display_name, created_at) VALUES ($1, $1, $2)")
            .bind(id)
            .bind(at(6, 0))
            .execute(&pool)
            .await
            .unwrap();
    }
    Store::from_pool(pool)
}

async fn pin(store: &Store) -> PackPin {
    store
        .publish_pack(&read_pack_sources(Path::new(FACILITY)).unwrap(), at(6, 0))
        .await
        .unwrap()
}

async fn create(registry: &SiteRegistry, store: &Store, site: SiteId) -> SiteHandle {
    let pin = pin(store).await;
    registry
        .create_site(
            site.clone(),
            // The model names its site.
            std::fs::read_to_string(BUILDING).unwrap().replacen(
                "id = \"demo\"",
                &format!("id = \"{site}\""),
                1,
            ),
            std::fs::read_to_string(VOCAB).unwrap(),
            vec![pin],
            vec![ActorId::new("root")],
        )
        .await
        .unwrap()
}

fn cfg() -> ActorConfig {
    ActorConfig {
        channel_capacity: 256,
        broadcast_capacity: 1024,
        tick_interval: Duration::from_secs(30),
        hook: None,
        event_time: permo_server::EventTime::Injected,
        write_bound: Duration::from_secs(3600),
        fence: None,
    }
}

/// A hook that panics on every `GrantRole` for `target`.
fn panic_on_grant_to(target: &'static str) -> ActorConfig {
    ActorConfig {
        hook: Some(Arc::new(move |c: &Command| match c {
            Command::GrantRole { actor, .. } if actor.as_str() == target => HookAction::Panic,
            _ => HookAction::Proceed,
        })),
        ..cfg()
    }
}

fn grant(actor: &str, role: &str) -> Command {
    Command::GrantRole {
        actor: ActorId::new(actor),
        role: RoleId::new(role),
    }
}

fn root() -> Option<ActorId> {
    Some(ActorId::new("root"))
}

fn registry(store: &Store, cfg: ActorConfig) -> SiteRegistry {
    SiteRegistry::new(store.clone(), Arc::new(ManualClock::new(at(7, 0))), cfg)
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn one_actor_per_site_under_concurrent_get(pool: PgPool) {
    let store = store_of(pool).await;
    // Created by one registry, opened by a fresh one (from the log).
    let first = registry(&store, cfg());
    create(&first, &store, demo()).await;
    first.shutdown().await;

    let registry = registry(&store, cfg());
    let site = demo();
    let gets = (0..32).map(|_| registry.get(&site));
    let handles: Vec<SiteHandle> = futures::future::join_all(gets)
        .await
        .into_iter()
        .map(|h| h.unwrap())
        .collect();
    for h in &handles {
        assert!(h.tx.same_channel(&handles[0].tx), "two actors for one site");
    }
    assert_eq!(handles[0].snapshot().await.unwrap().seq, 1);
    assert!(matches!(
        registry.get(&SiteId::new("nowhere")).await,
        Err(RegistryError::UnknownSite)
    ));
    registry.shutdown().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_002_actor_crash_restarts_from_log(pool: PgPool) {
    let store = store_of(pool).await;
    // The third command panics inside the actor, once.
    let calls = Arc::new(AtomicUsize::new(0));
    let hook_calls = calls.clone();
    let cfg = ActorConfig {
        hook: Some(Arc::new(move |_: &Command| {
            if hook_calls.fetch_add(1, Ordering::SeqCst) == 2 {
                HookAction::Panic
            } else {
                HookAction::Proceed
            }
        })),
        ..cfg()
    };
    let registry = registry(&store, cfg);
    let handle = create(&registry, &store, demo()).await;
    handle
        .execute(root(), grant("alice", "requester"))
        .await
        .unwrap();
    handle
        .execute(root(), grant("bob", "area-authority"))
        .await
        .unwrap();
    let crashed = handle.execute(root(), grant("ivan", "issuer")).await;
    assert!(
        matches!(crashed, Err(HandleError::Actor(ActorError::Stopped))),
        "{crashed:?}"
    );

    // The supervisor reopens the site from the log; the next command works.
    let handle = registry.get(&demo()).await.unwrap();
    let r = handle
        .execute(root(), grant("ivan", "issuer"))
        .await
        .unwrap();
    assert_eq!(r.seq, 4);
    let snap = handle.snapshot().await.unwrap();
    assert!(snap.state.roles.has(&ActorId::new("alice"), "requester"));
    assert!(snap.state.roles.has(&ActorId::new("bob"), "area-authority"));
    assert!(snap.state.roles.has(&ActorId::new("ivan"), "issuer"));

    // Events = successful commands (+ SiteCreated): none lost, none doubled.
    let stored: Vec<EventBody> = store
        .read_events(&demo())
        .await
        .unwrap()
        .iter()
        .map(|e| decode(&e.payload).unwrap())
        .collect();
    assert_eq!(stored.len(), 4);
    let ivan_grants = stored
        .iter()
        .filter(|b| matches!(b, EventBody::RoleGranted { actor, .. } if actor == "ivan"))
        .count();
    assert_eq!(ivan_grants, 1, "{stored:?}");
    let report = store.verify_chain(&demo()).await.unwrap();
    assert_eq!(report.head_seq, 4);
    registry.shutdown().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn existing_subscriber_survives_restart(pool: PgPool) {
    let store = store_of(pool).await;
    let registry = registry(&store, panic_on_grant_to("ivan"));
    let handle = create(&registry, &store, demo()).await;
    let mut live = handle.subscribe();
    let crashed = handle.execute(root(), grant("ivan", "issuer")).await;
    assert!(crashed.is_err());

    let handle = registry.get(&demo()).await.unwrap();
    let r = handle
        .execute(root(), grant("alice", "requester"))
        .await
        .unwrap();
    let event = tokio::time::timeout(Duration::from_secs(5), live.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(event.site, demo());
    assert_eq!(event.seq, r.seq);
    assert_eq!(event.body, r.body);
    registry.shutdown().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn repeated_crashes_quarantine_site(pool: PgPool) {
    let store = store_of(pool).await;
    let registry = registry(&store, panic_on_grant_to("ivan"));
    create(&registry, &store, demo()).await;
    // Five failures within 60 s (the clock does not move): back-off 100,
    // 200, 400, 800 ms between restarts, then quarantine.
    for k in 0..5 {
        let handle = registry.get(&demo()).await.unwrap();
        let r = handle.execute(root(), grant("ivan", "issuer")).await;
        assert!(
            matches!(r, Err(HandleError::Actor(ActorError::Stopped))),
            "crash {k}: {r:?}"
        );
    }
    let mut quarantined = false;
    for _ in 0..100 {
        match registry.get(&demo()).await {
            Err(RegistryError::Quarantined) => {
                quarantined = true;
                break;
            }
            // The fifth failure may not be recorded yet.
            Ok(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            Err(e) => panic!("{e:?}"),
        }
    }
    assert!(quarantined);
    assert_eq!(store.head(&demo()).await.unwrap().0, 1);

    // An admin releases it: the site opens again from the log.
    registry.release(&demo()).await;
    let handle = registry.get(&demo()).await.unwrap();
    assert_eq!(handle.snapshot().await.unwrap().seq, 1);
    handle
        .execute(root(), grant("alice", "requester"))
        .await
        .unwrap();
    registry.shutdown().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn other_sites_unaffected_by_crash(pool: PgPool) {
    let store = store_of(pool).await;
    let registry = registry(&store, panic_on_grant_to("ivan"));
    create(&registry, &store, demo()).await;
    let other_handle = create(&registry, &store, other()).await;
    let mut other_live = other_handle.subscribe();

    let demo_handle = registry.get(&demo()).await.unwrap();
    let crashed = demo_handle.execute(root(), grant("ivan", "issuer")).await;
    assert!(crashed.is_err());

    // While demo restarts, other keeps serving with the same actor.
    let r = other_handle
        .execute(root(), grant("alice", "requester"))
        .await
        .unwrap();
    assert_eq!(r.seq, 2);
    assert_eq!(other_live.recv().await.unwrap().seq, 2);
    let again = registry.get(&other()).await.unwrap();
    assert!(again.tx.same_channel(&other_handle.tx));
    assert_eq!(store.head(&other()).await.unwrap().0, 2);

    let demo_handle = registry.get(&demo()).await.unwrap();
    assert_eq!(demo_handle.snapshot().await.unwrap().seq, 1);
    registry.shutdown().await;
}

/// Whether a new session can take the instance key exclusively, as an old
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
async fn instances_share_the_lock_and_exclude_old_binaries(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    let first = store.acquire_instance_lock().await.unwrap();
    let second = store.acquire_instance_lock().await.unwrap();
    assert!(!exclusive_available(&pool).await);
    drop(first);
    assert!(!exclusive_available(&pool).await, "second still holds it");
    // Released on drop (the server notices the closed session).
    drop(second);
    let mut free = false;
    for _ in 0..100 {
        if exclusive_available(&pool).await {
            free = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(free);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn no_new_actor_after_shutdown(pool: PgPool) {
    let store = store_of(pool).await;
    let started = Arc::new(tokio::sync::Notify::new());
    let hook_started = started.clone();
    let cfg = ActorConfig {
        hook: Some(Arc::new(move |_: &Command| {
            hook_started.notify_one();
            HookAction::Delay(Duration::from_millis(500))
        })),
        ..cfg()
    };
    let registry = registry(&store, cfg);
    let handle = create(&registry, &store, demo()).await;
    // A slow command is draining while shutdown starts.
    let slow = tokio::spawn({
        let handle = handle.clone();
        async move { handle.execute(root(), grant("alice", "requester")).await }
    });
    started.notified().await;
    let shutdown = tokio::spawn({
        let registry = registry.clone();
        async move { registry.shutdown().await }
    });
    let mut closed = false;
    for _ in 0..200 {
        match registry.get(&demo()).await {
            Err(RegistryError::Closed) => {
                closed = true;
                break;
            }
            // Shutdown has not begun yet: the running actor.
            Ok(h) => {
                assert!(h.tx.same_channel(&handle.tx), "a second actor");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            Err(e) => panic!("{e:?}"),
        }
    }
    assert!(closed);
    let created = registry
        .create_site(
            other(),
            std::fs::read_to_string(BUILDING).unwrap(),
            std::fs::read_to_string(VOCAB).unwrap(),
            vec![],
            vec![ActorId::new("root")],
        )
        .await;
    assert!(matches!(created, Err(RegistryError::Closed)), "{created:?}");

    // The queued command drains; only the one actor ever appended.
    assert_eq!(slow.await.unwrap().unwrap().seq, 2);
    shutdown.await.unwrap();
    assert_eq!(store.verify_chain(&demo()).await.unwrap().head_seq, 2);
    assert!(store.read_events(&other()).await.unwrap().is_empty());
    let r = handle.snapshot().await.err();
    assert!(matches!(r, Some(HandleError::Stopped)), "{r:?}");
}

// ---------------------------------------------------------------------------
// Plan 3a residuals: startup panic isolation, lock kept on abandon
// ---------------------------------------------------------------------------

const PASSWORD: &str = "correct horse battery";

/// A login and token for `actor` (one of [`ACTORS`]).
async fn token_of(store: &Store, actor: &str) -> String {
    let account = store
        .create_account(&ActorId::new(actor), actor, PASSWORD, at(6, 0))
        .await
        .unwrap();
    store
        .issue_token(&account, "test", at(6, 0))
        .await
        .unwrap()
        .1
}

/// A `serve_on` incarnation against the test database on an ephemeral
/// port, once it answers `/api/health`: (base URL, stop, server task).
async fn serve(
    opts: &PgConnectOptions,
    file: &str,
) -> (
    String,
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<anyhow::Result<()>>,
) {
    let cfg = ServerConfig::from_toml(
        file,
        &BTreeMap::from([(
            "PERMO_DATABASE_URL".to_string(),
            opts.to_url_lossy().to_string(),
        )]),
    )
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(serve_on_with(
        listener,
        cfg,
        Arc::new(ManualClock::new(at(7, 0))),
        EventTime::Injected,
        async {
            let _ = stopped.await;
        },
    ));
    let http = reqwest::Client::new();
    for _ in 0..250 {
        if let Ok(resp) = http.get(format!("{base}/api/health")).send().await
            && resp.status() == reqwest::StatusCode::OK
        {
            return (base, stop, server);
        }
        if server.is_finished() {
            panic!("server exited during startup: {:?}", server.await);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("server did not become healthy");
}

async fn http_get(base: &str, token: &str, path: &str) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .get(format!("{base}{path}"))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

/// A site whose replay panics does not take the server down at startup:
/// the other sites are served, and the panicking site counts its failures
/// toward quarantine like any other.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn replay_panic_does_not_abort_startup(pool_opts: PgPoolOptions, opts: PgConnectOptions) {
    let store = store_of(pool_opts.connect_with(opts.clone()).await.unwrap()).await;
    let token = token_of(&store, "root").await;
    let doomed = SiteId::new("replay-panics-at-startup");
    let setup = registry(&store, cfg());
    create(&setup, &store, SiteId::new("fine")).await;
    create(&setup, &store, doomed.clone()).await;
    setup.shutdown().await;
    Store::panic_reading_events_of(&doomed);

    let (base, stop, server) = serve(&opts, "request_timeout_secs = 30").await;
    let (status, body) = http_get(&base, &token, "/api/sites/fine").await;
    assert_eq!(status, 200, "{body}");
    // Every attempt to open the doomed site fails (500, the panic is not
    // shown) until it is quarantined (503).
    let mut seen = Vec::new();
    for _ in 0..10 {
        let (status, body) = http_get(&base, &token, &format!("/api/sites/{doomed}")).await;
        seen.push((status, body["error"].clone()));
        if status == 503 {
            break;
        }
        assert_eq!(
            (status, &body["error"]),
            (500, &json!("internal")),
            "{body}"
        );
    }
    assert_eq!(
        seen.last(),
        Some(&(503, json!("quarantined"))),
        "never quarantined: {seen:?}"
    );
    // Startup counted as one failure: quarantined on the 4th request.
    assert_eq!(seen.len(), 4, "{seen:?}");
    let (status, body) = http_get(&base, &token, "/api/sites/fine").await;
    assert_eq!(status, 200, "{body}");
    stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(15), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

/// When a site actor does not stop in time at shutdown it is abandoned
/// (it may still write); the server keeps the single-instance lock until
/// the process exits, so no second instance can start a writer for the
/// same site meanwhile.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn abandoned_actor_keeps_instance_lock(pool_opts: PgPoolOptions, opts: PgConnectOptions) {
    let pool = pool_opts.connect_with(opts.clone()).await.unwrap();
    let store = store_of(pool.clone()).await;
    let token = token_of(&store, "root").await;
    let stuck = SiteId::new("append-hangs-at-shutdown");
    let setup = registry(&store, cfg());
    create(&setup, &store, stuck.clone()).await;
    setup.shutdown().await;
    Store::hang_appends_to(&stuck);

    let (base, stop, server) =
        serve(&opts, "request_timeout_secs = 1\nshutdown_grace_secs = 1").await;
    // The actor is stuck in an append that never completes.
    let resp = reqwest::Client::new()
        .post(format!("{base}/api/sites/{stuck}/roles"))
        .bearer_auth(&token)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(json!({"actor": "alice", "role": "requester"}).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 503);
    stop.send(()).unwrap();
    // Connections drain (1 s), the actor is abandoned after 10 s.
    tokio::time::timeout(Duration::from_secs(30), server)
        .await
        .expect("server did not stop")
        .unwrap()
        .unwrap();

    assert!(
        !exclusive_available(&pool).await,
        "the lock was released with an abandoned actor"
    );
    // Cleanup: end the session that holds the kept lock (as process exit
    // would); then the lock is free again.
    sqlx::query(
        "SELECT pg_terminate_backend(pid) FROM pg_locks \
         WHERE locktype = 'advisory' AND pid <> pg_backend_pid() \
         AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
    )
    .execute(&pool)
    .await
    .unwrap();
    let mut reacquired = false;
    for _ in 0..100 {
        if Store::from_pool(pool.clone())
            .acquire_instance_lock()
            .await
            .is_ok()
        {
            reacquired = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(reacquired);
}

/// A second registry on the same database is another server instance: the
/// listener asks this one to catch up, which publishes what the other
/// recorded; a site that is not open here is never opened by it.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn catch_up_follows_other_registries_and_opens_only_sites_that_exist(pool: PgPool) {
    let store = store_of(pool).await;
    let a = registry(&store, cfg());
    let a_handle = create(&a, &store, demo()).await;
    let b = registry(&store, cfg());
    let b_handle = b.get(&demo()).await.unwrap();
    // Opened (and its startup tick over) before the write.
    assert_eq!(b_handle.snapshot().await.unwrap().seq, 1);
    let mut live = b_handle.subscribe();
    let written = a_handle
        .execute(root(), grant("alice", "requester"))
        .await
        .unwrap();
    // Not open here and not in the database: nothing to open.
    b.catch_up(&other()).await;
    assert!(b.running(&other()).await.is_none());
    // Open here: the actor catches up and publishes the event once.
    b.catch_up(&demo()).await;
    let event = tokio::time::timeout(Duration::from_secs(5), live.recv())
        .await
        .expect("no catch-up event")
        .unwrap();
    assert_eq!((event.seq, event.body), (written.seq, written.body));
    assert_eq!(b_handle.snapshot().await.unwrap().seq, written.seq);
    // `catch_up_all` after a lost connection: the same, for every open site.
    let again = a_handle
        .execute(root(), grant("bob", "area-authority"))
        .await
        .unwrap();
    b.catch_up_all().await;
    let event = tokio::time::timeout(Duration::from_secs(5), live.recv())
        .await
        .expect("no catch-up event")
        .unwrap();
    assert_eq!(event.seq, again.seq);
    assert!(live.try_recv().is_err(), "one event, published once");
    a.shutdown().await;
    b.shutdown().await;
}
