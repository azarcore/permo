#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::path::Path;
use std::sync::Arc;

use chrono::{TimeZone, Utc};
use permo_cli::store_cmd::{self, UsageError};
use permo_core::{Clock, ManualClock};
use permo_store::Store;
use sqlx::PgPool;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn clock() -> Arc<dyn Clock> {
    Arc::new(ManualClock::new(
        Utc.with_ymd_and_hms(2026, 11, 23, 6, 0, 0).unwrap(),
    ))
}

fn path(rel: &str) -> std::path::PathBuf {
    Path::new(ROOT).join("../..").join(rel)
}

/// Migrates and runs publish + site create; returns the publish output.
async fn setup(store: &Store) -> String {
    store_cmd::db_migrate(store).await.unwrap();
    let published =
        store_cmd::pack_publish(store, clock().as_ref(), &path("packs/facility-maintenance"))
            .await
            .unwrap();
    let spec = published.split(' ').next().unwrap().to_string();
    let admin = store_cmd::actor_create(store, clock().as_ref(), Some("Root"), None)
        .await
        .unwrap();
    store_cmd::site_create(
        store,
        clock(),
        "demo",
        &path("scenarios/sites/demo-building.toml"),
        &path("packs/_vocabulary/hazards.toml"),
        &[spec],
        &[admin],
    )
    .await
    .unwrap();
    published
}

#[sqlx::test]
async fn publish_create_verify_replay_flow(pool: PgPool) {
    let store = Store::from_pool(pool);
    let published = setup(&store).await;
    assert!(
        published.starts_with("facility-maintenance@"),
        "{published}"
    );

    let verified = store_cmd::events_verify(&store, "demo").await.unwrap();
    assert!(verified.starts_with("ok: 1 events, head 1 "), "{verified}");
    let replayed = store_cmd::events_replay(&store, clock(), "demo")
        .await
        .unwrap();
    assert_eq!(replayed, "ok: 1 events replayed, 0 permits");
    let shown = store_cmd::events_show(&store, "demo", None).await.unwrap();
    assert_eq!(shown.lines().count(), 1);
    assert!(shown.starts_with("1 site_created "), "{shown}");
    assert_eq!(
        store_cmd::events_show(&store, "demo", Some(2))
            .await
            .unwrap(),
        ""
    );

    let id = store_cmd::actor_create(&store, clock().as_ref(), None, Some("x@y"))
        .await
        .unwrap();
    assert!(id.starts_with("act_"));
    store_cmd::actor_erase(&store, clock().as_ref(), &id)
        .await
        .unwrap();
    assert!(
        store_cmd::actor_erase(&store, clock().as_ref(), "act_missing")
            .await
            .is_err()
    );
    // Unknown pack pin is an error.
    assert!(
        store_cmd::site_create(
            &store,
            clock(),
            "other",
            &path("scenarios/sites/demo-building.toml"),
            &path("packs/_vocabulary/hazards.toml"),
            &["nope@1.0.0".to_string()],
            &[],
        )
        .await
        .is_err()
    );
}

#[sqlx::test]
async fn verify_reports_tamper(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    setup(&store).await;
    sqlx::query("ALTER TABLE events DISABLE TRIGGER ALL")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE events SET payload = payload || ' ' WHERE seq = 1")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE events ENABLE TRIGGER ALL")
        .execute(&pool)
        .await
        .unwrap();
    let err = store_cmd::events_verify(&store, "demo").await.unwrap_err();
    assert!(err.to_string().contains("HashMismatch"), "{err}");
    let err = store_cmd::events_replay(&store, clock(), "demo")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("HashMismatch"), "{err}");
}

#[test]
fn missing_database_url_exit_code() {
    let err = store_cmd::database_url(None, None).unwrap_err();
    assert!(matches!(err, UsageError::MissingDatabaseUrl));
    assert_eq!(err.exit_code(), 2);
    assert_eq!(
        store_cmd::database_url(None, Some(""))
            .unwrap_err()
            .exit_code(),
        2
    );
    assert_eq!(store_cmd::database_url(Some("a"), Some("b")).unwrap(), "a");
    assert_eq!(store_cmd::database_url(None, Some("b")).unwrap(), "b");
}
