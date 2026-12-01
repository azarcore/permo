#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! Locked per-site writes, the shared instance guard and the instances table.

use std::time::{Duration, Instant};

use chrono::{TimeZone, Utc};
use permo_core::{SiteId, Timestamp};
use permo_events::{EventBody, OutcomeDto};
use permo_store::{EVENTS_CHANNEL, NewEvent, Store, StoreError, StoreOptions, parse_notification};
use sqlx::postgres::{PgConnectOptions, PgListener, PgPoolOptions};
use sqlx::{ConnectOptions, Connection, PgConnection, PgPool};

fn at(h: u32, m: u32) -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 24, h, m, 0).unwrap()
}

fn tick(h: u32, m: u32) -> NewEvent {
    NewEvent {
        body: EventBody::Ticked {
            now: at(h, m),
            changed: vec![],
            outcome: OutcomeDto::Ok,
            rechecks: vec![],
            effects: None,
        },
        recorded_at: at(h, m),
    }
}

async fn make_site(store: &Store, id: &str) -> SiteId {
    let site = SiteId::new(id);
    store
        .create_site(
            &site,
            NewEvent {
                body: EventBody::SiteCreated {
                    site: id.into(),
                    engine_version: permo_events::ENGINE_VERSION.into(),
                    site_model_toml: format!("[site]\nid = \"{id}\"\n"),
                    vocabulary_toml: "# vocab\n".into(),
                    packs: vec![],
                    admins: vec!["root".into()],
                },
                recorded_at: at(8, 0),
            },
        )
        .await
        .unwrap();
    site
}

#[sqlx::test(migrations = "./migrations")]
async fn site_write_serialises_per_site(pool: PgPool) {
    let store = Store::from_pool(pool);
    let a = make_site(&store, "a").await;
    let b = make_site(&store, "b").await;

    let first = store.begin_site_write(&a).await.unwrap();
    assert_eq!(first.head(), 1);

    // A different site does not wait.
    let other = tokio::time::timeout(Duration::from_secs(2), store.begin_site_write(&b))
        .await
        .expect("a different site must not wait")
        .unwrap();
    drop(other);

    // The same site waits until the first commits.
    let s2 = store.clone();
    let a2 = a.clone();
    let second = tokio::spawn(async move { s2.begin_site_write(&a2).await.map(|w| w.head()) });
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(
        !second.is_finished(),
        "second write must wait for the first"
    );

    let mut first = first;
    first.append(1, &[tick(9, 0)]).await.unwrap();
    first.commit().await.unwrap();
    // It saw the committed head once it got the lock.
    assert_eq!(second.await.unwrap().unwrap(), 2);
}

#[sqlx::test(migrations = "./migrations")]
async fn site_write_lock_timeout(pool: PgPool) {
    let store = Store::from_pool(pool);
    let a = make_site(&store, "a").await;
    let held = store.begin_site_write(&a).await.unwrap();

    let started = Instant::now();
    let err = store.begin_site_write(&a).await.unwrap_err();
    let waited = started.elapsed();
    assert!(matches!(err, StoreError::LockTimeout), "{err:?}");
    assert!(
        waited >= Duration::from_secs(3) && waited < Duration::from_secs(8),
        "{waited:?}"
    );
    drop(held);
    assert_eq!(store.head(&a).await.unwrap().0, 1);
    assert_eq!(store.read_events(&a).await.unwrap().len(), 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn site_write_unknown_site(pool: PgPool) {
    let store = Store::from_pool(pool);
    let err = store
        .begin_site_write(&SiteId::new("nope"))
        .await
        .unwrap_err();
    assert!(matches!(err, StoreError::SiteNotFound), "{err:?}");
}

#[sqlx::test(migrations = "./migrations")]
async fn site_write_append_notifies(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    let a = make_site(&store, "a").await;
    let mut listener = PgListener::connect_with(&pool).await.unwrap();
    listener.listen(EVENTS_CHANNEL).await.unwrap();

    // Rollback: nothing is delivered.
    let mut w = store.begin_site_write(&a).await.unwrap();
    w.append(1, &[tick(9, 0)]).await.unwrap();
    drop(w);
    let none = tokio::time::timeout(Duration::from_millis(500), listener.recv()).await;
    assert!(none.is_err(), "a rolled-back write must not notify");
    assert_eq!(store.head(&a).await.unwrap().0, 1);

    // Commit: `<site> <new head>`.
    let mut w = store.begin_site_write(&a).await.unwrap();
    let out = w.append(1, &[tick(9, 0), tick(9, 1)]).await.unwrap();
    assert_eq!(out.len(), 2);
    assert_eq!(w.head(), 3);
    w.commit().await.unwrap();
    let n = tokio::time::timeout(Duration::from_secs(5), listener.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(n.channel(), EVENTS_CHANNEL);
    assert_eq!(n.payload(), "a 3");
    assert_eq!(parse_notification(n.payload()), Some((a.clone(), 3)));

    // Same chain as Store::append would produce.
    let events = store.read_events(&a).await.unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[1].prev_hash, events[0].hash);
    assert_eq!(events[2].prev_hash, events[1].hash);
    assert_eq!(store.head(&a).await.unwrap(), (3, events[2].hash.clone()));
}

#[sqlx::test(migrations = "./migrations")]
async fn site_write_seq_conflict_still_detected(pool: PgPool) {
    let store = Store::from_pool(pool);
    let a = make_site(&store, "a").await;
    let mut w = store.begin_site_write(&a).await.unwrap();
    let err = w.append(0, &[tick(9, 0)]).await.unwrap_err();
    assert!(
        matches!(
            err,
            StoreError::SeqConflict {
                expected: 0,
                actual: 1
            }
        ),
        "{err:?}"
    );
    drop(w);
    assert_eq!(store.read_events(&a).await.unwrap().len(), 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn site_write_reads_in_transaction(pool: PgPool) {
    let store = Store::from_pool(pool);
    let a = make_site(&store, "a").await;
    store.append(&a, 1, &[tick(9, 0)]).await.unwrap();
    let mut w = store.begin_site_write(&a).await.unwrap();
    assert_eq!(w.head(), 2);
    let after = w.events_after(1).await.unwrap();
    assert_eq!(after.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![2]);
    assert_eq!(
        store.events_after(&a, 0).await.unwrap().len(),
        2,
        "Store::events_after"
    );
    assert!(w.events_after(2).await.unwrap().is_empty());
    let skew = (w.now().await.unwrap() - store.db_now().await.unwrap()).abs();
    assert!(skew < chrono::Duration::seconds(5));
    assert!(
        w.actor(&permo_core::ActorId::new("act_missing"))
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn db_now_is_database_time(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    let (db,): (Timestamp,) = sqlx::query_as("SELECT clock_timestamp()")
        .fetch_one(&pool)
        .await
        .unwrap();
    let now = store.db_now().await.unwrap();
    assert!((now - db).abs() < chrono::Duration::seconds(2));
    use chrono::Timelike;
    assert_eq!(now.nanosecond() % 1000, 0, "truncated to microseconds");
}

#[sqlx::test(migrations = "./migrations")]
async fn instance_lock_is_shared_between_new_instances(pool: PgPool) {
    let store = Store::from_pool(pool);
    let first = store.acquire_instance_lock().await.unwrap();
    let second = store.acquire_instance_lock().await.unwrap();
    drop((first, second));
}

async fn exclusive_probe(opts: &PgConnectOptions) -> (PgConnection, bool) {
    let mut conn = PgConnection::connect_with(opts).await.unwrap();
    let (got,): (bool,) = sqlx::query_as("SELECT pg_try_advisory_lock($1)")
        .bind(0x0050_4552_4D4F_i64)
        .fetch_one(&mut conn)
        .await
        .unwrap();
    (conn, got)
}

#[sqlx::test(migrations = "./migrations")]
async fn instance_lock_refused_while_exclusive_holder(
    pool_opts: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let store = Store::from_pool(pool_opts.connect_with(opts.clone()).await.unwrap());
    // An old binary: exclusive session lock.
    let (_old, got) = exclusive_probe(&opts).await;
    assert!(got);
    let refused = store.acquire_instance_lock().await;
    assert!(
        matches!(refused, Err(StoreError::InstanceLocked)),
        "{refused:?}"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn old_style_exclusive_lock_refused_while_new_instance_runs(
    pool_opts: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let store = Store::from_pool(pool_opts.connect_with(opts.clone()).await.unwrap());
    let _new = store.acquire_instance_lock().await.unwrap();
    let (_old, got) = exclusive_probe(&opts).await;
    assert!(!got, "an exclusive holder must be refused");
}

#[sqlx::test(migrations = "./migrations")]
async fn instances_heartbeat_and_liveness(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    store.register_instance("i1", "engine-1").await.unwrap();
    store.register_instance("i2", "engine-2").await.unwrap();
    let live = store.live_instances(30).await.unwrap();
    assert_eq!(
        live.iter()
            .map(|r| (r.instance.as_str(), r.engine_version.as_str()))
            .collect::<Vec<_>>(),
        vec![("i1", "engine-1"), ("i2", "engine-2")]
    );

    // i2 goes quiet.
    sqlx::query(
        "UPDATE instances SET last_seen = now() - interval '60 seconds' WHERE instance = 'i2'",
    )
    .execute(&pool)
    .await
    .unwrap();
    let live = store.live_instances(30).await.unwrap();
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].instance, "i1");

    // A heartbeat revives it; re-registering updates the version.
    store.heartbeat_instance("i2").await.unwrap();
    assert_eq!(store.live_instances(30).await.unwrap().len(), 2);
    store.register_instance("i2", "engine-3").await.unwrap();
    let live = store.live_instances(30).await.unwrap();
    assert_eq!(live[1].engine_version, "engine-3");

    store.deregister_instance("i1").await.unwrap();
    let live = store.live_instances(30).await.unwrap();
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].instance, "i2");
    // Deregistering or heartbeating an unknown instance is not an error.
    store.deregister_instance("i1").await.unwrap();
    store.heartbeat_instance("i1").await.unwrap();
}

#[test]
fn parse_notification_round_trip() {
    assert_eq!(
        parse_notification("demo 42"),
        Some((SiteId::new("demo"), 42))
    );
    assert_eq!(
        parse_notification("with space 7"),
        Some((SiteId::new("with space"), 7))
    );
    assert_eq!(parse_notification("demo"), None);
    assert_eq!(parse_notification("demo x"), None);
    assert_eq!(parse_notification(" 3"), None);
    assert_eq!(parse_notification(""), None);
}

#[sqlx::test(migrations = "./migrations")]
async fn connect_with_makes_a_separate_writer_pool(
    _pool_opts: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let url = opts.to_url_lossy().to_string();
    let store = Store::connect_with(
        &url,
        StoreOptions {
            max_connections: 3,
            writer_max_connections: 2,
        },
    )
    .await
    .unwrap();
    let a = make_site(&store, "a").await;
    let w = store.begin_site_write(&a).await.unwrap();
    // The main pool is untouched by the open write.
    assert_eq!(store.head(&a).await.unwrap().0, 1);
    drop(w);
    assert_eq!(StoreOptions::default().writer_max_connections, 8);
}

/// A write whose connection sits idle in its transaction (a frozen or
/// partitioned instance) is ended by the server after the idle bound, which
/// releases the site lock: another writer gets the site afterwards.
#[sqlx::test(migrations = "./migrations")]
async fn idle_write_transaction_is_ended_and_releases_the_lock(
    _pool_opts: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let url = opts.to_url_lossy().to_string();
    let frozen = Store::connect(&url).await.unwrap();
    let other = Store::connect(&url).await.unwrap();
    let a = make_site(&frozen, "a").await;
    let held = frozen.begin_site_write(&a).await.unwrap();
    // The holder does nothing (frozen); the other writer retries.
    let started = Instant::now();
    let write = loop {
        match other.begin_site_write(&a).await {
            Ok(write) => break write,
            Err(StoreError::LockTimeout) => {
                assert!(
                    started.elapsed() < Duration::from_secs(30),
                    "the lock was never released"
                );
            }
            Err(e) => panic!("{e:?}"),
        }
    };
    assert!(
        started.elapsed() >= Duration::from_secs(9),
        "released before the idle bound: {:?}",
        started.elapsed()
    );
    drop(write);
    // The frozen writer finds its transaction gone: nothing was recorded.
    let mut held = held;
    let appended = held.append(1, &[tick(8, 0)]).await;
    assert!(appended.is_err(), "{appended:?}");
    drop(held);
    assert_eq!(other.head(&a).await.unwrap().0, 1);
}

/// Saturated writers (every writer connection busy) answer `LockTimeout`
/// after the pool's acquire timeout, not after sqlx's 30 s default.
#[sqlx::test(migrations = "./migrations")]
async fn saturated_writer_pool_answers_lock_timeout(
    _pool_opts: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let store = Store::connect_with(
        opts.to_url_lossy().as_ref(),
        StoreOptions {
            max_connections: 3,
            writer_max_connections: 1,
        },
    )
    .await
    .unwrap();
    let a = make_site(&store, "a").await;
    let b = make_site(&store, "b").await;
    let held = store.begin_site_write(&a).await.unwrap();
    let started = Instant::now();
    let err = store.begin_site_write(&b).await.unwrap_err();
    assert!(matches!(err, StoreError::LockTimeout), "{err:?}");
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "{:?}",
        started.elapsed()
    );
    drop(held);
}

/// The instance lock's session can be checked, and taken again when it died.
#[sqlx::test(migrations = "./migrations")]
async fn instance_lock_survives_a_lost_session_when_free(
    _pool_opts: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let url = opts.to_url_lossy().to_string();
    let admin = PgPool::connect_with(opts.clone()).await.unwrap();
    let mut lock = Store::acquire_instance_lock_at(url.clone()).await.unwrap();
    assert!(lock.is_alive().await);
    kill_lock_session(&admin).await;
    assert!(!lock.is_alive().await);
    lock.reacquire(url.clone()).await.unwrap();
    assert!(lock.is_alive().await);
    // Still shared: another instance coexists, an old binary is excluded.
    let second = Store::acquire_instance_lock_at(url.clone()).await.unwrap();
    drop(second);
    let (_old, got) = exclusive_probe(&opts).await;
    assert!(!got);
    // Lost again, and an old server takes the key before it is taken again.
    kill_lock_session(&admin).await;
    assert!(!lock.is_alive().await);
    let (_old, got) = exclusive_probe(&opts).await;
    assert!(got, "the key must be free once the session is gone");
    let err = lock.reacquire(url.clone()).await.unwrap_err();
    assert!(matches!(err, StoreError::InstanceLocked), "{err:?}");
}

async fn kill_lock_session(admin: &PgPool) {
    let pids: Vec<i32> = sqlx::query_scalar(
        "SELECT pid FROM pg_locks WHERE locktype = 'advisory' AND granted \
         AND mode = 'ShareLock' AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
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
    // The session is gone once the server has processed the signal.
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

/// SR-SRV-017 (revised): a starting instance is refused by a live peer whose
/// engine version it does not know, or that is older than the rolling
/// minimum; known versions from the minimum on are fine.
#[sqlx::test(migrations = "./migrations")]
async fn peer_rule_follows_the_engine_history(pool: PgPool) {
    use permo_events::{ENGINE_HISTORY, ENGINE_VERSION, MIN_ROLLING_VERSION, engine_order};
    let store = Store::from_pool(pool.clone());
    for (peer, allowed) in [("0.2.0", false), ("9.9.9", false), ("", false)] {
        store.register_instance("peer", peer).await.unwrap();
        let refused = store
            .register_instance_if_compatible("me", ENGINE_VERSION, 30)
            .await
            .unwrap();
        assert_eq!(refused.is_none(), allowed, "peer on {peer:?}");
        assert_eq!(refused.map(|p| p.engine_version), Some(peer.to_string()));
    }
    for (version, _) in ENGINE_HISTORY {
        let allowed = engine_order(version, MIN_ROLLING_VERSION) != Some(std::cmp::Ordering::Less);
        store.register_instance("peer", version).await.unwrap();
        let refused = store
            .register_instance_if_compatible("me", ENGINE_VERSION, 30)
            .await
            .unwrap();
        assert_eq!(refused.is_none(), allowed, "peer on {version}");
        assert!(permo_store::peer_may_run(version) == allowed);
    }
    // Only live peers count, and an instance never refuses itself.
    sqlx::query("UPDATE instances SET last_seen = now() - interval '60 seconds'")
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        store
            .register_instance_if_compatible("me", ENGINE_VERSION, 30)
            .await
            .unwrap()
            .is_none()
    );
}
