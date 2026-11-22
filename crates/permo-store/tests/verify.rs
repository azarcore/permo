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
