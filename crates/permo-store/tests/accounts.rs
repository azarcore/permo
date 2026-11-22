#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use chrono::{TimeZone, Utc};
use permo_core::Timestamp;
use permo_store::{Store, StoreError};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Row};

fn now() -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 23, 6, 0, 0).unwrap()
}

const PW: &str = "correct horse battery";

#[sqlx::test]
async fn token_round_trip(pool: PgPool) {
    let store = Store::from_pool(pool);
    let actor = store.create_actor(Some("Ann"), None, now()).await.unwrap();
    let account = store
        .create_account(&actor, "ann", PW, now())
        .await
        .unwrap();
    assert!(account.as_str().starts_with("acc_"));

    let p = store.verify_password("ann", PW).await.unwrap().unwrap();
    assert_eq!(p.account, account);
    assert_eq!(p.actor, actor);

    let (token_id, plaintext) = store.issue_token(&account, "ci", now()).await.unwrap();
    assert!(!token_id.as_str().is_empty());
    let p = store.authenticate_token(&plaintext).await.unwrap().unwrap();
    assert_eq!(p.account, account);
    assert_eq!(p.actor, actor);
    assert!(store.authenticate_token("pm_nope").await.unwrap().is_none());
}

#[sqlx::test]
async fn stored_token_is_hash_only(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    let actor = store.create_actor(None, None, now()).await.unwrap();
    let account = store
        .create_account(&actor, "bob", PW, now())
        .await
        .unwrap();
    let (token_id, plaintext) = store.issue_token(&account, "x", now()).await.unwrap();
    assert!(plaintext.starts_with("pm_"));
    let stored: String = sqlx::query("SELECT token_hash FROM api_tokens WHERE token_id = $1")
        .bind(token_id.as_str())
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("token_hash");
    assert_ne!(stored, plaintext);
    assert_eq!(stored, hex::encode(Sha256::digest(plaintext.as_bytes())));
    let pw: String = sqlx::query("SELECT password_hash FROM accounts WHERE username = 'bob'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("password_hash");
    assert!(pw.starts_with("$argon2id$"), "{pw}");
}

#[sqlx::test]
async fn wrong_password_none(pool: PgPool) {
    let store = Store::from_pool(pool);
    let actor = store.create_actor(None, None, now()).await.unwrap();
    store.create_account(&actor, "cy", PW, now()).await.unwrap();
    assert!(
        store
            .verify_password("cy", "wrong password!!")
            .await
            .unwrap()
            .is_none()
    );
    assert!(store.verify_password("nobody", PW).await.unwrap().is_none());
}

#[sqlx::test]
async fn weak_password_rejected(pool: PgPool) {
    let store = Store::from_pool(pool);
    let actor = store.create_actor(None, None, now()).await.unwrap();
    let err = store
        .create_account(&actor, "di", "short", now())
        .await
        .unwrap_err();
    assert!(matches!(err, StoreError::WeakPassword), "{err:?}");
    // 12 chars is accepted.
    store
        .create_account(&actor, "di", "123456789012", now())
        .await
        .unwrap();
}

#[sqlx::test]
async fn revoked_token_rejected(pool: PgPool) {
    let store = Store::from_pool(pool);
    let actor = store.create_actor(None, None, now()).await.unwrap();
    let account = store.create_account(&actor, "ed", PW, now()).await.unwrap();
    let (id, plaintext) = store.issue_token(&account, "x", now()).await.unwrap();
    assert!(
        store
            .authenticate_token(&plaintext)
            .await
            .unwrap()
            .is_some()
    );
    store.revoke_token(&id, now()).await.unwrap();
    assert!(
        store
            .authenticate_token(&plaintext)
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test]
async fn sr_srv_004_disabled_or_erased_account_tokens_rejected(pool: PgPool) {
    let store = Store::from_pool(pool.clone());

    // Disabled account: old token and password both stop working.
    let a1 = store.create_actor(Some("Fay"), None, now()).await.unwrap();
    let acc1 = store.create_account(&a1, "fay", PW, now()).await.unwrap();
    let (_, tok1) = store.issue_token(&acc1, "x", now()).await.unwrap();
    assert!(store.authenticate_token(&tok1).await.unwrap().is_some());
    store.disable_account(&acc1, now()).await.unwrap();
    assert!(store.authenticate_token(&tok1).await.unwrap().is_none());
    assert!(store.verify_password("fay", PW).await.unwrap().is_none());

    // Erased person: tokens rejected, account disabled, tokens revoked.
    let a2 = store.create_actor(Some("Gus"), None, now()).await.unwrap();
    let acc2 = store.create_account(&a2, "gus", PW, now()).await.unwrap();
    let (_, tok2) = store.issue_token(&acc2, "x", now()).await.unwrap();
    let (_, tok3) = store.issue_token(&acc2, "y", now()).await.unwrap();
    assert!(store.authenticate_token(&tok2).await.unwrap().is_some());
    store.erase_actor(&a2, now()).await.unwrap();
    assert!(store.authenticate_token(&tok2).await.unwrap().is_none());
    assert!(store.authenticate_token(&tok3).await.unwrap().is_none());
    assert!(store.verify_password("gus", PW).await.unwrap().is_none());
    let disabled: bool =
        sqlx::query("SELECT disabled_at IS NOT NULL AS d FROM accounts WHERE account_id = $1")
            .bind(acc2.as_str())
            .fetch_one(&pool)
            .await
            .unwrap()
            .get("d");
    assert!(disabled);
    let unrevoked: i64 = sqlx::query(
        "SELECT count(*) AS n FROM api_tokens WHERE account_id = $1 AND revoked_at IS NULL",
    )
    .bind(acc2.as_str())
    .fetch_one(&pool)
    .await
    .unwrap()
    .get("n");
    assert_eq!(unrevoked, 0);

    // Erased actors cannot get new accounts; unknown actors neither.
    assert!(matches!(
        store.create_account(&a2, "gus2", PW, now()).await,
        Err(StoreError::ActorNotFound)
    ));
}

#[sqlx::test]
async fn password_hashing_is_bounded(pool: PgPool) {
    let store = Store::from_pool(pool);
    let actor = store.create_actor(None, None, now()).await.unwrap();
    store
        .create_account(&actor, "hal", PW, now())
        .await
        .unwrap();
    let (permits, _) = store.hashing_stats();
    let n = 3 * permits;
    let mut tasks = Vec::new();
    for _ in 0..n {
        let s = store.clone();
        tasks.push(tokio::spawn(async move {
            s.verify_password("hal", PW).await.unwrap()
        }));
    }
    for t in tasks {
        assert!(t.await.unwrap().is_some());
    }
    let (_, peak) = store.hashing_stats();
    assert!(peak >= 1, "peak {peak}");
    assert!(peak <= permits, "peak {peak} exceeded permits {permits}");
}

#[sqlx::test]
async fn async_workers_not_blocked(pool: PgPool) {
    let store = Store::from_pool(pool);
    let actor = store.create_actor(None, None, now()).await.unwrap();
    store
        .create_account(&actor, "ivy", PW, now())
        .await
        .unwrap();
    // A separate 2-worker runtime, driven from a blocking thread.
    let elapsed = tokio::task::spawn_blocking(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let mut logins = Vec::new();
            for _ in 0..8 {
                let s = store.clone();
                logins.push(tokio::spawn(async move {
                    s.verify_password("ivy", PW).await.unwrap()
                }));
            }
            // Let the logins reach their argon2 work.
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
            let started = std::time::Instant::now();
            tokio::spawn(async {}).await.unwrap();
            tokio::task::yield_now().await;
            let elapsed = started.elapsed();
            for l in logins {
                assert!(l.await.unwrap().is_some());
            }
            elapsed
        })
    })
    .await
    .unwrap();
    assert!(
        elapsed < std::time::Duration::from_millis(50),
        "{elapsed:?}"
    );
}

#[sqlx::test]
async fn overlong_password_rejected_without_hashing(pool: PgPool) {
    let store = Store::from_pool(pool);
    let actor = store.create_actor(None, None, now()).await.unwrap();
    let long = "x".repeat(1025);
    assert!(matches!(
        store.create_account(&actor, "jo", &long, now()).await,
        Err(StoreError::WeakPassword)
    ));
    store
        .create_account(&actor, "jo", &"y".repeat(1024), now())
        .await
        .unwrap();
    let (_, peak_before) = store.hashing_stats();
    assert!(store.verify_password("jo", &long).await.unwrap().is_none());
    assert!(
        store
            .verify_password("nobody", &long)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(store.hashing_stats().1, peak_before);
    // No hashing at all happened for the rejected create either: only the
    // accepted create counted.
    assert_eq!(peak_before, 1);
}

#[sqlx::test]
async fn duplicate_username_typed_error(pool: PgPool) {
    let store = Store::from_pool(pool);
    let a = store.create_actor(None, None, now()).await.unwrap();
    let b = store.create_actor(None, None, now()).await.unwrap();
    store.create_account(&a, "kim", PW, now()).await.unwrap();
    assert!(matches!(
        store.create_account(&b, "kim", PW, now()).await,
        Err(StoreError::UsernameTaken)
    ));
}

#[sqlx::test]
async fn second_account_for_actor_typed_error(pool: PgPool) {
    let store = Store::from_pool(pool);
    let a = store.create_actor(None, None, now()).await.unwrap();
    store.create_account(&a, "lee", PW, now()).await.unwrap();
    assert!(matches!(
        store.create_account(&a, "lee2", PW, now()).await,
        Err(StoreError::AccountExists)
    ));
}

#[sqlx::test]
async fn cancelled_login_keeps_permit_until_hash_finishes(pool: PgPool) {
    let store = Store::from_pool(pool);
    let actor = store.create_actor(None, None, now()).await.unwrap();
    store
        .create_account(&actor, "max", PW, now())
        .await
        .unwrap();
    let (permits, _) = store.hashing_stats();
    // Start `permits` verifies and cancel each shortly after (while the
    // blocking hash is running).
    let mut cancelled = Vec::new();
    for _ in 0..permits {
        let s = store.clone();
        cancelled.push(tokio::spawn(async move {
            tokio::time::timeout(
                std::time::Duration::from_millis(15),
                s.verify_password("max", PW),
            )
            .await
            .is_err()
        }));
    }
    for c in cancelled {
        c.await.unwrap();
    }
    // Immediately start more; the cancelled jobs may still be hashing.
    let mut more = Vec::new();
    for _ in 0..2 * permits {
        let s = store.clone();
        more.push(tokio::spawn(async move {
            s.verify_password("max", PW).await.unwrap()
        }));
    }
    for m in more {
        assert!(m.await.unwrap().is_some());
    }
    let (_, peak) = store.hashing_stats();
    assert!(peak <= permits, "peak {peak} exceeded permits {permits}");
}
