#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::path::Path;

use chrono::{TimeZone, Utc};
use permo_core::{SiteId, Timestamp};
use permo_events::{
    EventBody, GENESIS_HASH, OutcomeDto, PackPin, SCHEMA_VERSION, WindowDto, chain_hash,
    content_hash, encode, truncate_micros,
};
use permo_pack::{PackSources, read_pack_sources};
use permo_spatial::{Aabb, Shape, Vec3};
use permo_store::{NewEvent, Store, StoreError};
use sqlx::PgPool;

const FACILITY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packs/facility-maintenance"
);

fn facility() -> PackSources {
    read_pack_sources(Path::new(FACILITY)).unwrap()
}

fn site() -> SiteId {
    SiteId::new("demo")
}

/// A time with nanosecond precision, so truncation to micros is exercised.
fn at(h: u32, m: u32) -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 23, h, m, 0).unwrap()
        + chrono::Duration::nanoseconds(123_456_789)
}

fn site_created(pin: Option<PackPin>) -> EventBody {
    EventBody::SiteCreated {
        site: "demo".into(),
        engine_version: permo_events::ENGINE_VERSION.into(),
        site_model_toml: "[site]\nid = \"demo\"\n".into(),
        vocabulary_toml: "# vocab\n".into(),
        packs: pin.into_iter().collect(),
        admins: vec!["root".into()],
    }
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

async fn created(store: &Store) {
    store
        .create_site(
            &site(),
            NewEvent {
                body: site_created(None),
                recorded_at: at(8, 0),
            },
        )
        .await
        .unwrap();
}

#[sqlx::test(migrations = "./migrations")]
async fn append_links_hashes(pool: PgPool) {
    let store = Store::from_pool(pool);
    created(&store).await;
    let appended = store
        .append(&site(), 1, &[tick(9, 0), tick(9, 1), tick(9, 2)])
        .await
        .unwrap();
    assert_eq!(appended.len(), 3);

    let events = store.read_events(&site()).await.unwrap();
    assert_eq!(
        events.iter().map(|e| e.seq).collect::<Vec<_>>(),
        vec![1, 2, 3, 4]
    );
    assert_eq!(events[0].prev_hash, GENESIS_HASH);
    for (i, e) in events.iter().enumerate() {
        if i > 0 {
            assert_eq!(e.prev_hash, events[i - 1].hash);
        }
        assert_eq!(e.schema_version, SCHEMA_VERSION);
        assert_eq!(e.recorded_at, truncate_micros(e.recorded_at));
        let expected = chain_hash(
            &e.prev_hash,
            "demo",
            e.seq,
            &e.kind,
            e.schema_version,
            e.recorded_at,
            &e.payload,
        );
        assert_eq!(e.hash, expected);
    }
    assert_eq!(events[1].recorded_at, truncate_micros(at(9, 0)));
    assert_eq!(&events[1..], &appended[..]);
    assert_eq!(
        store.head(&site()).await.unwrap(),
        (4, events[3].hash.clone())
    );
    assert_eq!(store.list_sites().await.unwrap(), vec![site()]);
}

#[sqlx::test(migrations = "./migrations")]
async fn create_site_rejects_wrong_first_body_and_duplicates(pool: PgPool) {
    let store = Store::from_pool(pool);
    let wrong_kind = store.create_site(&site(), tick(8, 0)).await;
    assert!(matches!(wrong_kind, Err(StoreError::NotSiteCreated)));
    let wrong_site = store
        .create_site(
            &SiteId::new("other"),
            NewEvent {
                body: site_created(None),
                recorded_at: at(8, 0),
            },
        )
        .await;
    assert!(matches!(wrong_site, Err(StoreError::NotSiteCreated)));
    created(&store).await;
    let again = store
        .create_site(
            &site(),
            NewEvent {
                body: site_created(None),
                recorded_at: at(8, 0),
            },
        )
        .await;
    assert!(matches!(again, Err(StoreError::SiteExists)));
}

#[sqlx::test(migrations = "./migrations")]
async fn payload_text_round_trips_byte_identical(pool: PgPool) {
    let store = Store::from_pool(pool);
    created(&store).await;
    let body = EventBody::AreaClosed {
        by: "root".into(),
        area: "zone-α".into(),
        label: "Gefahr — Gasleck 🔥 \"quoted\" \\ back\nslash".into(),
        volume: Shape::Union {
            parts: vec![
                Shape::Prism {
                    polygon: vec![[0.1, 0.2], [1e-7, 3.0000000000000004], [123456.789, -0.5]],
                    z_min: -2.5e-3,
                    z_max: 1.7976931348623157e308,
                },
                Shape::Box(Aabb {
                    min: Vec3 {
                        x: 0.3,
                        y: 1.0 / 3.0,
                        z: -0.0,
                    },
                    max: Vec3 {
                        x: 10.0,
                        y: 2.0f64.sqrt(),
                        z: 5e-324,
                    },
                }),
            ],
        },
        window: WindowDto {
            start: at(9, 0),
            end: Some(at(11, 0)),
        },
        now: at(9, 0),
        outcome: OutcomeDto::Ok,
        rechecks: vec![],
        effects: None,
    };
    let encoded = encode(&body).unwrap();
    store
        .append(
            &site(),
            1,
            &[NewEvent {
                body,
                recorded_at: at(9, 0),
            }],
        )
        .await
        .unwrap();
    let events = store.read_events(&site()).await.unwrap();
    assert_eq!(events[1].payload, encoded);
    assert_eq!(events[1].kind, "area_closed");
}

#[sqlx::test(migrations = "./migrations")]
async fn stale_expected_head_conflicts(pool: PgPool) {
    let store = Store::from_pool(pool);
    created(&store).await;
    let r = store.append(&site(), 0, &[tick(9, 0)]).await;
    assert!(matches!(
        r,
        Err(StoreError::SeqConflict {
            expected: 0,
            actual: 1
        })
    ));
    assert_eq!(store.read_events(&site()).await.unwrap().len(), 1);
    assert_eq!(store.head(&site()).await.unwrap().0, 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn append_to_unknown_site_fails(pool: PgPool) {
    let store = Store::from_pool(pool);
    let r = store.append(&site(), 0, &[tick(9, 0)]).await;
    assert!(matches!(r, Err(StoreError::SiteNotFound)));
}

#[sqlx::test(migrations = "./migrations")]
async fn concurrent_appends_one_wins(pool: PgPool) {
    let store = Store::from_pool(pool);
    created(&store).await;
    let (a, b) = (store.clone(), store.clone());
    let ta = tokio::spawn(async move { a.append(&site(), 1, &[tick(9, 0), tick(9, 1)]).await });
    let tb = tokio::spawn(async move { b.append(&site(), 1, &[tick(9, 2)]).await });
    let (ra, rb) = (ta.await.unwrap(), tb.await.unwrap());
    let oks = [&ra, &rb].iter().filter(|r| r.is_ok()).count();
    let conflicts = [&ra, &rb]
        .iter()
        .filter(|r| matches!(r, Err(StoreError::SeqConflict { expected: 1, .. })))
        .count();
    assert_eq!((oks, conflicts), (1, 1), "{ra:?} / {rb:?}");

    let events = store.read_events(&site()).await.unwrap();
    for w in events.windows(2) {
        assert_eq!(w[1].prev_hash, w[0].hash);
        assert_eq!(w[1].seq, w[0].seq + 1);
    }
    let winner_len = if ra.is_ok() { 2 } else { 1 };
    assert_eq!(store.head(&site()).await.unwrap().0, 1 + winner_len);
    assert_eq!(events.len() as i64, 1 + winner_len);
}

#[sqlx::test(migrations = "./migrations")]
async fn events_are_append_only(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    created(&store).await;
    let upd = sqlx::query("UPDATE events SET payload = 'x'")
        .execute(&pool)
        .await
        .unwrap_err();
    assert!(upd.to_string().contains("append-only"), "{upd}");
    let del = sqlx::query("DELETE FROM events")
        .execute(&pool)
        .await
        .unwrap_err();
    assert!(del.to_string().contains("append-only"), "{del}");
    assert_eq!(store.read_events(&site()).await.unwrap().len(), 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn publish_pack_idempotent_and_immutable(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    let sources = facility();
    let pin = store.publish_pack(&sources, at(8, 0)).await.unwrap();
    assert_eq!(pin.id, "facility-maintenance");
    assert_eq!(pin.content_hash, content_hash(&sources));
    assert_eq!(store.publish_pack(&sources, at(8, 0)).await.unwrap(), pin);
    assert_eq!(store.pack_sources(&pin).await.unwrap(), sources);

    let mut modified = sources.clone();
    let pack_toml = modified.get_mut("pack.toml").unwrap();
    pack_toml.push_str("\n# changed\n");
    assert!(matches!(
        store.publish_pack(&modified, at(8, 0)).await,
        Err(StoreError::PackImmutable { .. })
    ));

    let upd = sqlx::query("UPDATE pack_files SET content = 'x'")
        .execute(&pool)
        .await
        .unwrap_err();
    assert!(upd.to_string().contains("append-only"), "{upd}");
    let del = sqlx::query("DELETE FROM pack_versions")
        .execute(&pool)
        .await
        .unwrap_err();
    assert!(del.to_string().contains("append-only"), "{del}");
}

#[sqlx::test(migrations = "./migrations")]
async fn altered_pack_files_refused(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    let pin = store.publish_pack(&facility(), at(8, 0)).await.unwrap();
    sqlx::query("ALTER TABLE pack_files DISABLE TRIGGER ALL")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE pack_files SET content = content || ' ' WHERE file_name = 'pack.toml'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE pack_files ENABLE TRIGGER ALL")
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        store.pack_sources(&pin).await,
        Err(StoreError::PackHashMismatch { .. })
    ));
}

#[sqlx::test(migrations = "./migrations")]
async fn wrong_pin_hash_is_not_tamper(pool: PgPool) {
    let store = Store::from_pool(pool);
    let pin = store.publish_pack(&facility(), at(8, 0)).await.unwrap();
    let forged = PackPin {
        content_hash: "f".repeat(64),
        ..pin.clone()
    };
    // A pin naming content that was never published under this id@version
    // is a wrong pin, not altered storage.
    assert!(matches!(
        store.pack_sources(&forged).await,
        Err(StoreError::PackNotFound { .. })
    ));
    assert_eq!(store.pack_sources(&pin).await.unwrap(), facility());
}

#[sqlx::test(migrations = "./migrations")]
async fn resolver_for_loads_referenced_packs(pool: PgPool) {
    use permo_events::SourceResolver;
    let store = Store::from_pool(pool);
    let sources = facility();
    let pin = store.publish_pack(&sources, at(8, 0)).await.unwrap();
    let resolver = store
        .resolver_for(&[site_created(Some(pin.clone()))])
        .await
        .unwrap();
    assert_eq!(resolver.pack_sources(&pin).unwrap(), sources);
    assert_eq!(resolver.0.len(), 1);

    let missing = PackPin {
        id: "nope".into(),
        version: "1.0.0".into(),
        content_hash: "0".repeat(64),
    };
    assert!(matches!(
        store.resolver_for(&[site_created(Some(missing))]).await,
        Err(StoreError::PackNotFound { .. })
    ));
}

#[sqlx::test(migrations = "./migrations")]
async fn actor_names_batch(pool: PgPool) {
    use permo_core::ActorId;
    let store = Store::from_pool(pool);
    let alice = store
        .create_actor(Some("Alice Example"), None, at(8, 0))
        .await
        .unwrap();
    let nameless = store.create_actor(None, None, at(8, 0)).await.unwrap();
    let erased = store
        .create_actor(Some("Erased Person"), None, at(8, 0))
        .await
        .unwrap();
    store.erase_actor(&erased, at(9, 0)).await.unwrap();
    let unknown = ActorId::new("act_unknown");
    let names = store
        .actor_names(&[
            alice.clone(),
            nameless.clone(),
            erased.clone(),
            unknown.clone(),
        ])
        .await
        .unwrap();
    assert_eq!(
        names,
        std::collections::BTreeMap::from([
            (alice, Some("Alice Example".to_string())),
            (nameless, None),
            (erased, None),
            (unknown, None),
        ])
    );
    assert!(store.actor_names(&[]).await.unwrap().is_empty());
}

#[sqlx::test(migrations = "./migrations")]
async fn erase_actor_clears_pii(pool: PgPool) {
    let store = Store::from_pool(pool);
    let id = store
        .create_actor(Some("Alice Example"), Some("alice@example.org"), at(8, 0))
        .await
        .unwrap();
    assert!(id.as_str().starts_with("act_"));
    assert_eq!(id.as_str().len(), 4 + 32);
    let rec = store.actor(&id).await.unwrap().unwrap();
    assert_eq!(rec.display_name.as_deref(), Some("Alice Example"));
    assert_eq!(rec.contact.as_deref(), Some("alice@example.org"));
    assert_eq!(rec.erased_at, None);
    assert_eq!(rec.created_at, truncate_micros(at(8, 0)));

    store.erase_actor(&id, at(10, 0)).await.unwrap();
    let rec = store.actor(&id).await.unwrap().unwrap();
    assert_eq!(rec.id, id);
    assert_eq!(rec.display_name, None);
    assert_eq!(rec.contact, None);
    assert_eq!(rec.erased_at, Some(truncate_micros(at(10, 0))));

    assert!(
        store
            .actor(&permo_core::ActorId::new("act_missing"))
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn truncate_is_refused(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    created(&store).await;
    store.publish_pack(&facility(), at(8, 0)).await.unwrap();
    for table in ["events", "pack_files", "pack_versions"] {
        let err = sqlx::query(&format!("TRUNCATE {table} CASCADE"))
            .execute(&pool)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("append-only"), "{table}: {err}");
    }
    assert_eq!(store.read_events(&site()).await.unwrap().len(), 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn publish_pack_uses_injected_clock(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    store.publish_pack(&facility(), at(8, 0)).await.unwrap();
    let published: Timestamp = sqlx::query_scalar("SELECT published_at FROM pack_versions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(published, truncate_micros(at(8, 0)));
}

#[sqlx::test(migrations = "./migrations")]
async fn pack_pin_looks_up_published_hash(pool: PgPool) {
    let store = Store::from_pool(pool);
    let pin = store.publish_pack(&facility(), at(8, 0)).await.unwrap();
    assert_eq!(store.pack_pin(&pin.id, &pin.version).await.unwrap(), pin);
    assert!(matches!(
        store.pack_pin(&pin.id, "99.0.0").await,
        Err(StoreError::PackNotFound { .. })
    ));
}

#[sqlx::test(migrations = "./migrations")]
async fn sr_aud_008_resolver_skips_forbidden_activation_pins(pool: PgPool) {
    let store = Store::from_pool(pool);
    let pin = store.publish_pack(&facility(), at(8, 0)).await.unwrap();
    let bogus = PackPin {
        id: "nope".into(),
        version: "9.9.9".into(),
        content_hash: "0".repeat(64),
    };
    let activation = |packs: Vec<PackPin>, outcome: OutcomeDto| EventBody::PacksActivated {
        by: "bob".into(),
        packs,
        now: at(9, 0),
        outcome,
        rechecks: vec![],
        signature: None,
        effects: None,
    };
    let forbidden = OutcomeDto::Error {
        error: "Forbidden".into(),
    };
    // A forbidden activation's pins are never loaded (they decide nothing).
    let resolver = store
        .resolver_for(&[
            site_created(None),
            activation(vec![bogus.clone()], forbidden),
        ])
        .await
        .unwrap();
    assert!(resolver.0.is_empty());
    // Successful (and other failed) activations' pins are.
    for outcome in [
        OutcomeDto::Ok,
        OutcomeDto::Error {
            error: "InvalidPack".into(),
        },
    ] {
        let resolver = store
            .resolver_for(&[site_created(None), activation(vec![pin.clone()], outcome)])
            .await
            .unwrap();
        assert_eq!(resolver.0.len(), 1);
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn view_log_is_outside_the_chain(pool: PgPool) {
    let store = Store::from_pool(pool);
    store
        .create_site(
            &site(),
            NewEvent {
                body: site_created(None),
                recorded_at: at(8, 0),
            },
        )
        .await
        .unwrap();
    let head = store.head(&site()).await.unwrap();
    let id = store
        .log_view(
            &site(),
            &permo_core::ActorId::new("alice"),
            &permo_core::WorkTypeId::new("facility-maintenance/hot-work"),
            at(9, 0),
            Some(at(11, 0)),
            at(8, 30),
        )
        .await
        .unwrap();
    let again = store
        .log_view(
            &site(),
            &permo_core::ActorId::new("alice"),
            &permo_core::WorkTypeId::new("facility-maintenance/hot-work"),
            at(9, 0),
            None,
            at(8, 31),
        )
        .await
        .unwrap();
    assert!(again > id);
    let (rows, open_ended): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE window_end IS NULL) FROM view_log WHERE site_id = 'demo'",
    )
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!((rows, open_ended), (2, 1));
    assert_eq!(store.head(&site()).await.unwrap(), head);
    assert_eq!(store.read_events(&site()).await.unwrap().len(), 1);
    // Unknown site: refused by the foreign key.
    assert!(
        store
            .log_view(
                &SiteId::new("nope"),
                &permo_core::ActorId::new("alice"),
                &permo_core::WorkTypeId::new("w"),
                at(9, 0),
                None,
                at(9, 0),
            )
            .await
            .is_err()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn read_events_page_pages_by_seq(pool: PgPool) {
    let store = Store::from_pool(pool);
    store
        .create_site(
            &site(),
            NewEvent {
                body: site_created(None),
                recorded_at: at(8, 0),
            },
        )
        .await
        .unwrap();
    store
        .append(&site(), 1, &[tick(9, 0), tick(9, 1), tick(9, 2)])
        .await
        .unwrap();
    let seqs = |v: Vec<permo_store::StoredEvent>| v.iter().map(|e| e.seq).collect::<Vec<_>>();
    let all = store.read_events(&site()).await.unwrap();
    assert_eq!(
        seqs(store.read_events_page(&site(), 0, 10).await.unwrap()),
        [1, 2, 3, 4]
    );
    assert_eq!(
        seqs(store.read_events_page(&site(), 2, 2).await.unwrap()),
        [2, 3]
    );
    assert_eq!(
        seqs(store.read_events_page(&site(), 4, 5).await.unwrap()),
        [4]
    );
    assert!(
        store
            .read_events_page(&site(), 5, 5)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .read_events_page(&SiteId::new("nope"), 0, 5)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store.read_events_page(&site(), 3, 1).await.unwrap(),
        all[2..3]
    );
}
