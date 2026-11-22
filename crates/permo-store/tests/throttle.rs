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

/// `n` admitted attempts that fail.
async fn fail(store: &Store, user: &str, ip: &str, n: usize, now: Timestamp) {
    for _ in 0..n {
        let a = store.begin_login(user, ip, now).await.unwrap().unwrap();
        store.finish_login(a, false).await.unwrap();
    }
}

/// An admitted attempt that succeeds.
async fn succeed(store: &Store, user: &str, ip: &str, now: Timestamp) {
    let a = store.begin_login(user, ip, now).await.unwrap().unwrap();
    store.finish_login(a, true).await.unwrap();
}

/// Whether an attempt would be admitted. An admitted probe is deleted again
/// so it leaves no trace.
async fn allowed(store: &Store, user: &str, ip: &str, now: Timestamp) -> Result<(), Duration> {
    match store.begin_login(user, ip, now).await.unwrap() {
        Ok(_) => {
            sqlx::query(
                "DELETE FROM login_attempts WHERE id = (SELECT MAX(id) FROM login_attempts)",
            )
            .execute(&store.pool)
            .await
            .unwrap();
            Ok(())
        }
        Err(d) => Err(d),
    }
}

#[sqlx::test]
async fn blocks_username_at_five_failures_for_fifteen_minutes(pool: PgPool) {
    let store = Store::from_pool(pool);
    fail(&store, "ann", "10.0.0.1", 4, t0()).await;
    assert!(allowed(&store, "ann", "10.0.0.9", t0()).await.is_ok());
    fail(&store, "ann", "10.0.0.1", 1, t0()).await;
    // Another IP, same username: blocked; the retry is the remaining block.
    let at = t0() + Duration::minutes(5);
    assert_eq!(
        allowed(&store, "ann", "10.0.0.9", at).await.unwrap_err(),
        Duration::minutes(10)
    );
    // Another username from another IP is unaffected.
    assert!(allowed(&store, "bob", "10.0.0.9", at).await.is_ok());
    // The window is exclusive at 15 minutes.
    let almost = t0() + Duration::minutes(15) - Duration::seconds(1);
    assert_eq!(
        allowed(&store, "ann", "10.0.0.9", almost)
            .await
            .unwrap_err(),
        Duration::seconds(1)
    );
    let later = t0() + Duration::minutes(15);
    assert!(allowed(&store, "ann", "10.0.0.9", later).await.is_ok());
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
    assert!(allowed(&store, "zed", "10.0.0.1", now).await.is_err());
    assert!(allowed(&store, "zed", "10.0.0.2", now).await.is_ok());
    // Failures without a known peer address never block other usernames.
    fail(&store, "u1", UNKNOWN_IP, 3, t0()).await;
    fail(&store, "u2", UNKNOWN_IP, 3, t0()).await;
    assert!(allowed(&store, "u3", UNKNOWN_IP, now).await.is_ok());
    // …but still block the username.
    fail(&store, "u1", UNKNOWN_IP, 2, t0()).await;
    assert!(allowed(&store, "u1", UNKNOWN_IP, now).await.is_err());
}

#[sqlx::test]
async fn ipv6_is_bucketed_by_64_and_mapped_v4_is_v4(pool: PgPool) {
    let store = Store::from_pool(pool);
    for (i, user) in ["a", "b", "c", "d", "e"].iter().enumerate() {
        let ip = format!("2001:db8:1:2:{i}::{i}");
        fail(&store, user, &ip, 1, t0()).await;
    }
    // Same /64, other host part: blocked. Another /64: not.
    assert!(
        allowed(&store, "z", "2001:db8:1:2:ffff::1", t0())
            .await
            .is_err()
    );
    assert!(allowed(&store, "z", "2001:db8:1:3::1", t0()).await.is_ok());
    // IPv4-mapped IPv6 counts as the IPv4 address.
    fail(&store, "m", "::ffff:10.0.0.5", 5, t0()).await;
    assert!(allowed(&store, "z", "10.0.0.5", t0()).await.is_err());
}

#[sqlx::test]
async fn success_resets_only_the_username_counter(pool: PgPool) {
    let store = Store::from_pool(pool);
    // Frozen clock: the order of rows, not time, separates before/after.
    // Distinct IPs keep the IP counter out of the way.
    fail(&store, "ann", "10.0.0.1", 4, t0()).await;
    succeed(&store, "ann", "10.0.0.2", t0()).await;
    fail(&store, "ann", "10.0.0.3", 4, t0()).await;
    // 4 failures after the success: allowed for that username elsewhere.
    assert!(allowed(&store, "ann", "10.0.0.4", t0()).await.is_ok());
    fail(&store, "ann", "10.0.0.5", 1, t0()).await;
    assert!(allowed(&store, "ann", "10.0.0.4", t0()).await.is_err());
}

#[sqlx::test]
async fn ip_counter_not_reset_by_success(pool: PgPool) {
    let store = Store::from_pool(pool);
    // 4 failures for other names from the IP, then ann (from it) succeeds.
    for user in ["a", "b", "c", "d"] {
        fail(&store, user, "10.0.0.1", 1, t0()).await;
    }
    succeed(&store, "ann", "10.0.0.1", t0()).await;
    // The success did not clear the IP's 4 failures: one more blocks it.
    assert!(allowed(&store, "bob", "10.0.0.1", t0()).await.is_ok());
    fail(&store, "e", "10.0.0.1", 1, t0()).await;
    assert!(allowed(&store, "bob", "10.0.0.1", t0()).await.is_err());
    // Even a username that just succeeded is blocked by the IP.
    assert!(allowed(&store, "ann", "10.0.0.1", t0()).await.is_err());
}

#[sqlx::test]
async fn admission_purges_expired_rows_of_the_keys(pool: PgPool) {
    let store = Store::from_pool(pool);
    fail(&store, "ann", "10.0.0.1", 3, t0()).await;
    fail(&store, "other", "10.0.0.2", 1, t0()).await;
    let later = t0() + Duration::minutes(20);
    succeed(&store, "ann", "10.0.0.1", later).await;
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM login_attempts")
        .fetch_one(&store.pool)
        .await
        .unwrap();
    // ann's old rows are gone (name and IP); the unrelated key's row stays.
    assert_eq!(n, 2);
}

#[sqlx::test]
async fn concurrent_admission_is_bounded(pool: PgPool) {
    let store = Store::from_pool(pool);
    let mut tasks = Vec::new();
    for i in 0..40 {
        let store = store.clone();
        tasks.push(tokio::spawn(async move {
            store
                .begin_login("ann", &format!("10.0.1.{i}"), t0())
                .await
                .unwrap()
                .is_ok()
        }));
    }
    let mut admitted = 0;
    for t in tasks {
        admitted += usize::from(t.await.unwrap());
    }
    assert_eq!(admitted, 5);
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
