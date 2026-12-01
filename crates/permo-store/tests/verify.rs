#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::path::Path;

use chrono::{TimeZone, Utc};
use permo_core::{ActorId, RoleId, SiteId, TimeWindow, Timestamp};
use permo_events::{
    Command, CommandEnvelope, EventBody, OutcomeDto, PackPin, SiteState, chain_hash, decode, replay,
};
use permo_pack::read_pack_sources;
use permo_spatial::{Aabb, Shape, Vec3};
use permo_store::{ChainError, NewEvent, Store};
use sqlx::PgPool;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn site() -> SiteId {
    SiteId::new("demo")
}

fn at(h: u32, m: u32) -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 23, h, m, 0).unwrap()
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

/// A site with 4 events: site_created + 3 ticks.
async fn chain(store: &Store) {
    store
        .create_site(
            &site(),
            NewEvent {
                body: EventBody::SiteCreated {
                    site: "demo".into(),
                    engine_version: permo_events::ENGINE_VERSION.into(),
                    site_model_toml: "[site]\nid = \"demo\"\n".into(),
                    vocabulary_toml: "# vocab\n".into(),
                    packs: vec![],
                    admins: vec!["root".into()],
                },
                recorded_at: at(8, 0),
            },
        )
        .await
        .unwrap();
    store
        .append(&site(), 1, &[tick(9, 0), tick(9, 1), tick(9, 2)])
        .await
        .unwrap();
}

async fn tamper(pool: &PgPool, sql: &str) {
    sqlx::query("ALTER TABLE events DISABLE TRIGGER ALL")
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(sql).execute(pool).await.unwrap();
    sqlx::query("ALTER TABLE events ENABLE TRIGGER ALL")
        .execute(pool)
        .await
        .unwrap();
}

#[sqlx::test(migrations = "./migrations")]
async fn intact_chain_verifies(pool: PgPool) {
    let store = Store::from_pool(pool);
    chain(&store).await;
    let report = store.verify_chain(&site()).await.unwrap();
    let (head_seq, head_hash) = store.head(&site()).await.unwrap();
    assert_eq!(report.events, 4);
    assert_eq!(report.head_seq, head_seq);
    assert_eq!(report.head_hash, head_hash);
}

#[sqlx::test(migrations = "./migrations")]
async fn unknown_site_is_empty(pool: PgPool) {
    let store = Store::from_pool(pool);
    assert!(matches!(
        store.verify_chain(&site()).await,
        Err(ChainError::Empty)
    ));
}

#[sqlx::test(migrations = "./migrations")]
async fn sr_aud_003_tampered_payload_detected(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    chain(&store).await;
    tamper(
        &pool,
        "UPDATE events SET payload = payload || ' ' WHERE seq = 3",
    )
    .await;
    assert!(matches!(
        store.verify_chain(&site()).await,
        Err(ChainError::HashMismatch { seq: 3 })
    ));
}

#[sqlx::test(migrations = "./migrations")]
async fn relinked_chain_detected(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    chain(&store).await;
    // Alter event 2's payload and recompute its own hash, leaving event 3's
    // prev_hash pointing at the old hash.
    let e = store.read_events(&site()).await.unwrap()[1].clone();
    let payload = format!("{} ", e.payload);
    let hash = chain_hash(
        &e.prev_hash,
        "demo",
        e.seq,
        &e.kind,
        e.schema_version,
        e.recorded_at,
        &payload,
    );
    sqlx::query("ALTER TABLE events DISABLE TRIGGER ALL")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE events SET payload = $1, hash = $2 WHERE seq = 2")
        .bind(&payload)
        .bind(&hash)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE events ENABLE TRIGGER ALL")
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        store.verify_chain(&site()).await,
        Err(ChainError::BrokenLink { seq: 3 })
    ));
}

#[sqlx::test(migrations = "./migrations")]
async fn deleted_event_detected(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    chain(&store).await;
    tamper(&pool, "DELETE FROM events WHERE seq = 3").await;
    assert!(matches!(
        store.verify_chain(&site()).await,
        Err(ChainError::Gap {
            expected_seq: 3,
            found_seq: 4
        })
    ));
}

#[sqlx::test(migrations = "./migrations")]
async fn head_mismatch_detected(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    chain(&store).await;
    sqlx::query("UPDATE sites SET head_seq = head_seq + 1")
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        store.verify_chain(&site()).await,
        Err(ChainError::HeadMismatch {
            head_seq: 5,
            last_seq: 4
        })
    ));
}

#[sqlx::test(migrations = "./migrations")]
async fn truncated_tail_detected_by_head(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    chain(&store).await;
    tamper(&pool, "DELETE FROM events WHERE seq = 4").await;
    assert!(matches!(
        store.verify_chain(&site()).await,
        Err(ChainError::HeadMismatch {
            head_seq: 4,
            last_seq: 3
        })
    ));
}

#[sqlx::test(migrations = "./migrations")]
async fn sr_aud_004_erasure_keeps_chain_and_replay(pool: PgPool) {
    let store = Store::from_pool(pool);
    let sources = read_pack_sources(Path::new(&format!(
        "{ROOT}/../../packs/facility-maintenance"
    )))
    .unwrap();
    let pin: PackPin = store.publish_pack(&sources, at(7, 0)).await.unwrap();
    let actor = store
        .create_actor(Some("Alice Example"), Some("alice@example.org"), at(7, 0))
        .await
        .unwrap();

    let model = std::fs::read_to_string(format!("{ROOT}/../../scenarios/sites/demo-building.toml"))
        .unwrap();
    let vocab =
        std::fs::read_to_string(format!("{ROOT}/../../packs/_vocabulary/hazards.toml")).unwrap();
    let created = EventBody::SiteCreated {
        site: "demo".into(),
        engine_version: permo_events::ENGINE_VERSION.into(),
        site_model_toml: model,
        vocabulary_toml: vocab,
        packs: vec![pin],
        admins: vec![actor.as_str().to_string()],
    };
    store
        .create_site(
            &site(),
            NewEvent {
                body: created.clone(),
                recorded_at: at(8, 0),
            },
        )
        .await
        .unwrap();

    // Build commands against the live state, recording their event bodies.
    let resolver = store
        .resolver_for(std::slice::from_ref(&created))
        .await
        .unwrap();
    let mut state = SiteState::create(&created, &resolver).unwrap();
    let mut run = |now: Timestamp, command: Command| {
        let body = state
            .execute(
                CommandEnvelope {
                    actor: Some(actor.clone()),
                    now,
                    command,
                },
                &resolver,
            )
            .unwrap();
        NewEvent {
            body,
            recorded_at: now,
        }
    };
    let grant = run(
        at(9, 0),
        Command::GrantRole {
            actor: ActorId::new("bob"),
            role: RoleId::new("site-admin"),
        },
    );
    let close = run(
        at(9, 5),
        Command::CloseArea {
            area: permo_core::ActivityId::new("closure-1"),
            label: "Spill".into(),
            volume: Shape::Box(Aabb {
                min: Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                max: Vec3 {
                    x: 2.0,
                    y: 2.0,
                    z: 2.0,
                },
            }),
            window: TimeWindow::new(at(9, 5), Some(at(11, 0))).unwrap(),
        },
    );
    store.append(&site(), 1, &[grant, close]).await.unwrap();

    let events = store.read_events(&site()).await.unwrap();
    assert!(
        events[1..]
            .iter()
            .all(|e| e.payload.contains(actor.as_str())),
        "events must reference the actor id"
    );
    let before = store.verify_chain(&site()).await.unwrap();

    store.erase_actor(&actor, at(12, 0)).await.unwrap();

    assert_eq!(store.verify_chain(&site()).await.unwrap(), before);
    let events = store.read_events(&site()).await.unwrap();
    let bodies: Vec<EventBody> = events.iter().map(|e| decode(&e.payload).unwrap()).collect();
    let resolver = store.resolver_for(&bodies).await.unwrap();
    let replayed = replay(&bodies, &resolver).unwrap();
    assert_eq!(replayed.seq, 3);
}

#[sqlx::test(migrations = "./migrations")]
async fn verify_never_fails_under_concurrent_appends(pool: PgPool) {
    let store = Store::from_pool(pool);
    chain(&store).await;
    let writer = store.clone();
    let appends = tokio::spawn(async move {
        for i in 0..50_u32 {
            let head = 4 + i64::from(i);
            writer
                .append(&site(), head, &[tick(10 + i / 60, i % 60)])
                .await
                .unwrap();
        }
    });
    let mut runs = 0;
    while !appends.is_finished() {
        if let Err(e) = store.verify_chain(&site()).await {
            panic!("verify failed during appends after {runs} runs: {e}");
        }
        runs += 1;
    }
    appends.await.unwrap();
    assert_eq!(store.verify_chain(&site()).await.unwrap().events, 54);
}

#[sqlx::test(migrations = "./migrations")]
async fn verify_reads_one_snapshot(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    chain(&store).await;
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let first = permo_store::verify::verify_chain_in(&mut tx, &site())
        .await
        .unwrap();
    // Another writer appends; the transaction keeps seeing one consistent
    // snapshot of both the events and the head.
    store.append(&site(), 4, &[tick(10, 0)]).await.unwrap();
    let second = permo_store::verify::verify_chain_in(&mut tx, &site())
        .await
        .unwrap();
    assert_eq!(first, second);
    assert_eq!(second.events, 4);
    tx.rollback().await.unwrap();
    assert_eq!(store.verify_chain(&site()).await.unwrap().events, 5);
}

/// Rewrites event `seq`'s columns and recomputes its hash (and the head if
/// it is the last event), so only the decode/schema checks can catch it.
async fn rewrite(pool: &PgPool, store: &Store, seq: i64, payload: &str, schema: i32) {
    let e = store.read_events(&site()).await.unwrap()[usize::try_from(seq - 1).unwrap()].clone();
    let hash = chain_hash(
        &e.prev_hash,
        "demo",
        e.seq,
        &e.kind,
        schema,
        e.recorded_at,
        payload,
    );
    sqlx::query("ALTER TABLE events DISABLE TRIGGER ALL")
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("UPDATE events SET payload = $1, schema_version = $2, hash = $3 WHERE seq = $4")
        .bind(payload)
        .bind(schema)
        .bind(&hash)
        .bind(seq)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE events ENABLE TRIGGER ALL")
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("UPDATE sites SET head_hash = $1 WHERE head_seq = $2")
        .bind(&hash)
        .bind(seq)
        .execute(pool)
        .await
        .unwrap();
}

#[sqlx::test(migrations = "./migrations")]
async fn undecodable_payload_detected(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    chain(&store).await;
    let e = store.read_events(&site()).await.unwrap()[3].clone();
    let payload = e.payload.replace("\"now\"", "\"now\" ");
    assert_ne!(payload, e.payload);
    rewrite(&pool, &store, 4, &payload, e.schema_version).await;
    assert!(
        matches!(
            store.verify_chain(&site()).await,
            Err(ChainError::Undecodable { seq: 4 })
        ),
        "{:?}",
        store.verify_chain(&site()).await
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn unsupported_schema_detected(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    chain(&store).await;
    let e = store.read_events(&site()).await.unwrap()[3].clone();
    rewrite(&pool, &store, 4, &e.payload, e.schema_version + 1).await;
    assert!(
        matches!(
            store.verify_chain(&site()).await,
            Err(ChainError::UnsupportedSchema { seq: 4 })
        ),
        "{:?}",
        store.verify_chain(&site()).await
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn kind_column_mismatch_detected(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    chain(&store).await;
    // Relabel event 2 (a tick) and recompute the hash chain from it on, so
    // every link and the head are consistent again.
    let events = store.read_events(&site()).await.unwrap();
    sqlx::query("ALTER TABLE events DISABLE TRIGGER ALL")
        .execute(&pool)
        .await
        .unwrap();
    let mut prev = events[0].hash.clone();
    for e in &events[1..] {
        let kind = if e.seq == 2 {
            "check_recorded".to_string()
        } else {
            e.kind.clone()
        };
        let hash = chain_hash(
            &prev,
            "demo",
            e.seq,
            &kind,
            e.schema_version,
            e.recorded_at,
            &e.payload,
        );
        sqlx::query("UPDATE events SET kind = $1, prev_hash = $2, hash = $3 WHERE seq = $4")
            .bind(&kind)
            .bind(&prev)
            .bind(&hash)
            .bind(e.seq)
            .execute(&pool)
            .await
            .unwrap();
        prev = hash;
    }
    sqlx::query("ALTER TABLE events ENABLE TRIGGER ALL")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE sites SET head_hash = $1")
        .bind(&prev)
        .execute(&pool)
        .await
        .unwrap();
    let r = store.verify_chain(&site()).await;
    assert!(
        matches!(r, Err(ChainError::KindMismatch { seq: 2 })),
        "{r:?}"
    );
}

/// A site with an old (0.2.0) segment, its `EngineUpgraded` and a segment
/// after it: the recorded golden log (13 events, the upgrade at seq 10).
async fn upgraded_chain(store: &Store) {
    const LOG: &str = include_str!("../../permo-events/tests/golden/zero_two_upgraded_log.jsonl");
    let mut events = LOG.lines().map(|line| NewEvent {
        body: decode(line).unwrap(),
        recorded_at: at(9, 0),
    });
    store
        .create_site(&site(), events.next().unwrap())
        .await
        .unwrap();
    let rest: Vec<NewEvent> = events.collect();
    store.append(&site(), 1, &rest).await.unwrap();
}

/// The real `verify` path catches a payload of an old segment that was
/// changed without re-hashing (a legal-looking change, a state the permit
/// never had): the chain breaks at that very event, before the upgrade that
/// follows it, whatever engine replays the log later.
#[sqlx::test(migrations = "./migrations")]
async fn old_segment_tamper_without_rehash_is_detected(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    upgraded_chain(&store).await;
    let report = store.verify_chain(&site()).await.unwrap();
    assert_eq!(report.events, 13);
    let before: String =
        sqlx::query_scalar("SELECT payload FROM events WHERE site_id = 'demo' AND seq = 8")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(before.contains("\"state\":\"approved\""), "{before}");

    tamper(
        &pool,
        "UPDATE events SET payload = replace(payload, '\"state\":\"approved\"', \
         '\"state\":\"active\"') WHERE site_id = 'demo' AND seq = 8",
    )
    .await;
    let after: String =
        sqlx::query_scalar("SELECT payload FROM events WHERE site_id = 'demo' AND seq = 8")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_ne!(before, after);
    assert!(matches!(
        store.verify_chain(&site()).await,
        Err(ChainError::HashMismatch { seq: 8 })
    ));
}
