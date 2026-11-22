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
