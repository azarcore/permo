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

    let verified = store_cmd::events_verify(&store, "demo", false)
        .await
        .unwrap();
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
    let err = store_cmd::events_verify(&store, "demo", false)
        .await
        .unwrap_err();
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

#[sqlx::test]
async fn account_and_token_flow(pool: PgPool) {
    let store = Store::from_pool(pool);
    store_cmd::db_migrate(&store).await.unwrap();
    let actor = store_cmd::actor_create(&store, clock().as_ref(), Some("Ann"), None)
        .await
        .unwrap();

    // Weak password is refused.
    let err = store_cmd::account_create(
        &store,
        clock().as_ref(),
        &actor,
        "ann",
        &mut "short\n".as_bytes(),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("12 characters"), "{err}");

    let out = store_cmd::account_create(
        &store,
        clock().as_ref(),
        &actor,
        "ann",
        &mut "correct horse battery\n".as_bytes(),
    )
    .await
    .unwrap();
    assert!(out.starts_with("acc_"), "{out}");

    // Wrong password issues nothing.
    assert!(
        store_cmd::token_issue(
            &store,
            clock().as_ref(),
            "ann",
            "ci",
            &mut "wrong password!!\n".as_bytes(),
        )
        .await
        .is_err()
    );

    let out = store_cmd::token_issue(
        &store,
        clock().as_ref(),
        "ann",
        "ci",
        &mut "correct horse battery\r\n".as_bytes(),
    )
    .await
    .unwrap();
    let (token_id, token) = out.split_once(' ').unwrap();
    assert!(token_id.starts_with("tok_"), "{out}");
    assert!(token.starts_with("pm_"), "{out}");
    assert!(store.authenticate_token(token).await.unwrap().is_some());

    let revoked = store_cmd::token_revoke(&store, clock().as_ref(), token_id)
        .await
        .unwrap();
    assert_eq!(revoked, format!("revoked {token_id}"));
    assert!(store.authenticate_token(token).await.unwrap().is_none());
    assert!(
        store_cmd::token_revoke(&store, clock().as_ref(), "tok_missing")
            .await
            .is_err()
    );
}

/// `events replay` (the CLI's read-only open) of a site that an older exact
/// engine recorded replays it as it is: it never records an
/// `EngineUpgraded` (only a server's site actor does).
#[sqlx::test]
async fn events_replay_of_an_old_site_never_writes(pool: PgPool) {
    use permo_core::SiteId;
    use permo_events::EventBody;
    use permo_store::NewEvent;

    let store = Store::from_pool(pool);
    store_cmd::db_migrate(&store).await.unwrap();
    let published = store_cmd::pack_publish(
        &store,
        clock().as_ref(),
        &path("packs/facility-maintenance"),
    )
    .await
    .unwrap();
    let (id, version) = published
        .split(' ')
        .next()
        .unwrap()
        .split_once('@')
        .unwrap();
    let pin = store.pack_pin(id, version).await.unwrap();
    let admin = store_cmd::actor_create(&store, clock().as_ref(), Some("Root"), None)
        .await
        .unwrap();
    store
        .create_site(
            &SiteId::new("demo"),
            NewEvent {
                body: EventBody::SiteCreated {
                    site: "demo".into(),
                    engine_version: "0.2.0".into(),
                    site_model_toml: std::fs::read_to_string(path(
                        "scenarios/sites/demo-building.toml",
                    ))
                    .unwrap(),
                    vocabulary_toml: std::fs::read_to_string(path(
                        "packs/_vocabulary/hazards.toml",
                    ))
                    .unwrap(),
                    packs: vec![pin],
                    admins: vec![admin],
                },
                recorded_at: clock().now(),
            },
        )
        .await
        .unwrap();

    let replayed = store_cmd::events_replay(&store, clock(), "demo")
        .await
        .unwrap();
    assert_eq!(replayed, "ok: 1 events replayed, 0 permits");
    let verified = store_cmd::events_verify(&store, "demo", false)
        .await
        .unwrap();
    assert!(verified.starts_with("ok: 1 events, head 1 "), "{verified}");
    assert_eq!(
        store_cmd::events_show(&store, "demo", None)
            .await
            .unwrap()
            .lines()
            .count(),
        1
    );
}

/// `events verify` prints the chain result, then one line per segment: the
/// 0.2.0 golden log upgraded to 0.3.0 has two exact segments, both
/// re-executed. Verification writes nothing.
#[sqlx::test]
async fn verify_reports_segments(pool: PgPool) {
    use permo_core::SiteId;
    use permo_events::{EventBody, decode};
    use permo_store::NewEvent;

    let store = Store::from_pool(pool);
    store_cmd::db_migrate(&store).await.unwrap();
    store
        .publish_pack(
            &permo_pack::read_pack_sources(Path::new(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../permo-events/tests/golden/facility-maintenance"
            )))
            .unwrap(),
            clock().now(),
        )
        .await
        .unwrap();
    let bodies: Vec<EventBody> =
        include_str!("../../permo-events/tests/golden/zero_two_upgraded_log.jsonl")
            .lines()
            .map(|l| decode(l).unwrap())
            .collect();
    let recorded_at = store.db_now().await.unwrap();
    let mut events = bodies
        .iter()
        .cloned()
        .map(|body| NewEvent { body, recorded_at });
    let site = SiteId::new("demo");
    store
        .create_site(&site, events.next().unwrap())
        .await
        .unwrap();
    let rest: Vec<NewEvent> = events.collect();
    store.append(&site, 1, &rest).await.unwrap();

    let out = store_cmd::events_verify(&store, "demo", false)
        .await
        .unwrap();
    let lines: Vec<&str> = out.lines().collect();
    assert!(
        lines[0].starts_with(&format!(
            "ok: {} events, head {} ",
            bodies.len(),
            bodies.len()
        )),
        "{out}"
    );
    assert_eq!(
        &lines[1..],
        [
            "segment engine 0.2.0 seq 1..9: re-executed",
            &format!("segment engine 0.3.0 seq 10..{}: re-executed", bodies.len()),
        ],
        "{out}"
    );
    // --recheck on exact segments: nothing decides differently.
    let rechecked = store_cmd::events_verify(&store, "demo", true)
        .await
        .unwrap();
    assert!(rechecked.starts_with(&out), "{rechecked}");
    assert!(
        rechecked.contains("no older event decides differently"),
        "{rechecked}"
    );
    assert_eq!(store.read_events(&site).await.unwrap().len(), bodies.len());
}

/// The upgraded 0.2.0 golden log as decoded bodies.
fn golden_bodies() -> Vec<permo_events::EventBody> {
    include_str!("../../permo-events/tests/golden/zero_two_upgraded_log.jsonl")
        .lines()
        .map(|l| permo_events::decode(l).unwrap())
        .collect()
}

/// Stores `bodies` as site `demo` (the golden pack published only when
/// `with_pack`).
async fn seed_bodies(store: &Store, bodies: &[permo_events::EventBody], with_pack: bool) {
    use permo_core::SiteId;
    use permo_store::NewEvent;

    store_cmd::db_migrate(store).await.unwrap();
    if with_pack {
        store
            .publish_pack(
                &permo_pack::read_pack_sources(Path::new(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../permo-events/tests/golden/facility-maintenance"
                )))
                .unwrap(),
                clock().now(),
            )
            .await
            .unwrap();
    }
    let recorded_at = store.db_now().await.unwrap();
    let mut events = bodies
        .iter()
        .cloned()
        .map(|body| NewEvent { body, recorded_at });
    let site = SiteId::new("demo");
    store
        .create_site(&site, events.next().unwrap())
        .await
        .unwrap();
    let rest: Vec<NewEvent> = events.collect();
    store.append(&site, 1, &rest).await.unwrap();
}

/// No pack sources: the chain verdict is still printed, the segments are
/// "not checked", and the command succeeds.
#[sqlx::test]
async fn verify_without_pack_sources_keeps_its_chain_verdict(pool: PgPool) {
    let store = Store::from_pool(pool);
    let bodies = golden_bodies();
    seed_bodies(&store, &bodies, false).await;
    for recheck in [false, true] {
        let out = store_cmd::events_verify(&store, "demo", recheck)
            .await
            .unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert!(lines[0].starts_with("ok: 13 events, head 13 "), "{out}");
        assert!(lines[1].starts_with("segments: not checked ("), "{out}");
        assert!(lines[1].contains("PackNotFound"), "{out}");
        assert!(!out.contains("segment engine"), "{out}");
    }
}

/// A log naming an engine this build does not know: same.
#[sqlx::test]
async fn verify_of_an_unknown_engine_log_is_not_checked(pool: PgPool) {
    let store = Store::from_pool(pool);
    let mut bodies = golden_bodies();
    let permo_events::EventBody::SiteCreated { engine_version, .. } = &mut bodies[0] else {
        panic!("not site_created");
    };
    *engine_version = "9.9.9".into();
    seed_bodies(&store, &bodies, true).await;
    let out = store_cmd::events_verify(&store, "demo", true)
        .await
        .unwrap();
    assert!(out.starts_with("ok: 13 events, head 13 "), "{out}");
    assert!(out.contains("segments: not checked ("), "{out}");
    assert!(out.contains("9.9.9"), "{out}");
}

/// A log naming an engine that is corrupt, unparseable or older than this
/// build's history is a failure (as the server refuses to open it), not
/// "not checked"; only a semver-newer engine is an inability.
async fn verify_of_engine_fails(pool: PgPool, version: &str) {
    let store = Store::from_pool(pool);
    let mut bodies = golden_bodies();
    let permo_events::EventBody::SiteCreated { engine_version, .. } = &mut bodies[0] else {
        panic!("not site_created");
    };
    *engine_version = version.into();
    seed_bodies(&store, &bodies, true).await;
    let err = store_cmd::events_verify(&store, "demo", true)
        .await
        .unwrap_err();
    let msg = format!("{err}");
    assert!(msg.contains("UnknownEngine"), "{version}: {msg}");
    assert!(
        msg.contains("hash chain itself verified"),
        "{version}: {msg}"
    );
}

#[sqlx::test]
async fn verify_of_an_older_unknown_engine_log_fails(pool: PgPool) {
    verify_of_engine_fails(pool, "0.1.0").await;
}

#[sqlx::test]
async fn verify_of_an_unparseable_engine_log_fails(pool: PgPool) {
    verify_of_engine_fails(pool, "not-a-version").await;
}

/// A recorded outcome the engine no longer reproduces, in a segment that is
/// re-executed, fails: the chain is intact but the replay diverges.
#[sqlx::test]
async fn verify_fails_on_a_divergence_in_a_re_executed_segment(pool: PgPool) {
    let store = Store::from_pool(pool);
    let mut bodies = golden_bodies();
    let mut v = serde_json::to_value(&bodies[12]).unwrap();
    assert_eq!(v["kind"], "ticked");
    v["outcome"] = serde_json::json!({"result": "error", "error": "Blocked"});
    bodies[12] = serde_json::from_value(v).unwrap();
    seed_bodies(&store, &bodies, true).await;
    let err = store_cmd::events_verify(&store, "demo", false)
        .await
        .unwrap_err();
    let msg = format!("{err}");
    assert!(msg.contains("Divergence"), "{msg}");
    assert!(msg.contains("hash chain itself verified"), "{msg}");
}

/// Tampered pack files are an integrity failure, not an inability: verify
/// fails (naming the variant) and the chain verdict is still in the message.
#[sqlx::test]
async fn verify_fails_on_tampered_pack_files(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    seed_bodies(&store, &golden_bodies(), true).await;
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
    for recheck in [false, true] {
        let err = store_cmd::events_verify(&store, "demo", recheck)
            .await
            .unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("PackHashMismatch"), "{msg}");
        assert!(msg.contains("ok: 13 events, head 13 "), "{msg}");
    }
}
