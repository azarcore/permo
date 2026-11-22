#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use chrono::{TimeZone, Utc};
use permo_core::{ActorId, ManualClock, RoleId, SiteId, Timestamp};
use permo_events::{Command, EventBody, PackPin, decode};
use permo_pack::read_pack_sources;
use permo_server::{
    ActorConfig, ActorError, HandleError, HookAction, RegistryError, SiteHandle, SiteRegistry,
};
use permo_store::{Store, StoreError};
use sqlx::PgPool;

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

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn second_instance_refused(pool: PgPool) {
    let store = Store::from_pool(pool);
    let first = store.acquire_instance_lock().await.unwrap();
    let second = store.acquire_instance_lock().await;
    assert!(
        matches!(second, Err(StoreError::InstanceLocked)),
        "{second:?}"
    );
    // Released on drop (the server notices the closed session).
    drop(first);
    let mut reacquired = None;
    for _ in 0..100 {
        match store.acquire_instance_lock().await {
            Ok(lock) => {
                reacquired = Some(lock);
                break;
            }
            Err(StoreError::InstanceLocked) => tokio::time::sleep(Duration::from_millis(50)).await,
            Err(e) => panic!("{e:?}"),
        }
    }
    assert!(reacquired.is_some());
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
