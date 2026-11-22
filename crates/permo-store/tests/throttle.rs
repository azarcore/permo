#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use chrono::{Duration, TimeZone, Utc};
use permo_core::Timestamp;
use permo_store::Store;
use permo_store::throttle::UNKNOWN_IP;
use sqlx::PgPool;

fn t0() -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 23, 6, 0, 0).unwrap()
}

async fn fail(store: &Store, user: &str, ip: &str, n: usize, now: Timestamp) {
    for _ in 0..n {
        store.record_login(user, ip, false, now).await.unwrap();
    }
}

#[sqlx::test]
async fn blocks_username_at_five_failures_for_fifteen_minutes(pool: PgPool) {
    let store = Store::from_pool(pool);
    fail(&store, "ann", "10.0.0.1", 4, t0()).await;
    assert!(
        store
            .login_allowed("ann", "10.0.0.9", t0())
            .await
            .unwrap()
            .is_ok()
    );
    fail(&store, "ann", "10.0.0.1", 1, t0()).await;
    // Another IP, same username: blocked; the retry is the remaining block.
    let at = t0() + Duration::minutes(5);
    let retry = store
        .login_allowed("ann", "10.0.0.9", at)
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(retry, Duration::minutes(10));
    // Another username from another IP is unaffected.
    assert!(
        store
            .login_allowed("bob", "10.0.0.9", at)
            .await
            .unwrap()
            .is_ok()
    );
    // The window is exclusive at 15 minutes.
    let almost = t0() + Duration::minutes(15) - Duration::seconds(1);
    assert_eq!(
        store
            .login_allowed("ann", "10.0.0.9", almost)
            .await
            .unwrap()
            .unwrap_err(),
        Duration::seconds(1)
    );
    let later = t0() + Duration::minutes(15);
    assert!(
        store
            .login_allowed("ann", "10.0.0.9", later)
            .await
            .unwrap()
            .is_ok()
    );
}

#[sqlx::test]
async fn blocks_ip_across_usernames_but_not_unknown_ip(pool: PgPool) {
    let store = Store::from_pool(pool);
    for (i, user) in ["a", "b", "c", "d", "e"].iter().enumerate() {
        fail(
            &store,
            user,
            "10.0.0.1",
            1,
            t0() + Duration::seconds(i as i64),
        )
        .await;
    }
    let now = t0() + Duration::minutes(1);
    assert!(
        store
            .login_allowed("zed", "10.0.0.1", now)
            .await
            .unwrap()
            .is_err()
    );
    assert!(
        store
            .login_allowed("zed", "10.0.0.2", now)
            .await
            .unwrap()
            .is_ok()
    );
    // Failures without a known peer address never block other usernames.
    fail(&store, "u1", UNKNOWN_IP, 3, t0()).await;
    fail(&store, "u2", UNKNOWN_IP, 3, t0()).await;
    assert!(
        store
            .login_allowed("u3", UNKNOWN_IP, now)
            .await
            .unwrap()
            .is_ok()
    );
    // …but still block the username.
    fail(&store, "u1", UNKNOWN_IP, 2, t0()).await;
    assert!(
        store
            .login_allowed("u1", UNKNOWN_IP, now)
            .await
            .unwrap()
            .is_err()
    );
}

#[sqlx::test]
async fn success_resets_only_the_username_counter(pool: PgPool) {
    let store = Store::from_pool(pool);
    // Frozen clock: the order of rows, not time, separates before/after.
    fail(&store, "ann", "10.0.0.1", 4, t0()).await;
    store
        .record_login("ann", "10.0.0.1", true, t0())
        .await
        .unwrap();
    fail(&store, "ann", "10.0.0.1", 4, t0()).await;
    // 4 failures after the success: allowed for that username from a fresh IP.
    assert!(
        store
            .login_allowed("ann", "10.0.0.2", t0())
            .await
            .unwrap()
            .is_ok()
    );
    fail(&store, "ann", "10.0.0.1", 1, t0()).await;
    assert!(
        store
            .login_allowed("ann", "10.0.0.2", t0())
            .await
            .unwrap()
            .is_err()
    );
    // The IP counter is not cleared by the success: 9 failures from that IP.
    assert!(
        store
            .login_allowed("bob", "10.0.0.1", t0())
            .await
            .unwrap()
            .is_err()
    );
}

#[sqlx::test]
async fn username_of_account(pool: PgPool) {
    let store = Store::from_pool(pool);
    let actor = store.create_actor(Some("Ann"), None, t0()).await.unwrap();
    let account = store
        .create_account(&actor, "ann", "correct horse battery", t0())
        .await
        .unwrap();
    assert_eq!(
        store.username_of(&account).await.unwrap().as_deref(),
        Some("ann")
    );
    assert_eq!(
        store
            .username_of(&permo_store::AccountId::new("acc_nope"))
            .await
            .unwrap(),
        None
    );
}
