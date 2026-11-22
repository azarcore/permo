#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use chrono::{Duration, TimeZone, Utc};
use permo_core::Timestamp;
use permo_store::Store;
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Row};

fn now() -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 23, 6, 0, 0).unwrap()
}

const PW: &str = "correct horse battery";

async fn setup(pool: PgPool, names: &[&str]) -> (Store, Vec<permo_store::Principal>) {
    let store = Store::from_pool(pool);
    let mut principals = Vec::new();
    for name in names {
        let actor = store.create_actor(Some(name), None, now()).await.unwrap();
        store.create_account(&actor, name, PW, now()).await.unwrap();
        principals.push(store.verify_password(name, PW).await.unwrap().unwrap());
    }
    (store, principals)
}

#[sqlx::test]
async fn ticket_round_trip(pool: PgPool) {
    let (store, p) = setup(pool, &["ann"]).await;
    let (ticket, expires) = store
        .issue_signing_ticket(&p[0], PW, now())
        .await
        .unwrap()
        .unwrap();
    assert!(ticket.starts_with("pst_"));
    assert_eq!(expires, now() + Duration::seconds(120));
    let reauth = store
        .consume_signing_ticket(&p[0].actor, &ticket, now() + Duration::seconds(5))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reauth.at, now());

    // Wrong password and an unknown ticket give nothing.
    assert!(
        store
            .issue_signing_ticket(&p[0], "not the password", now())
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .consume_signing_ticket(&p[0].actor, "pst_nope", now())
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test]
async fn sr_sig_002_ticket_single_use_and_bound(pool: PgPool) {
    let (store, p) = setup(pool.clone(), &["ann", "bob"]).await;
    let issue = || async {
        store
            .issue_signing_ticket(&p[0], PW, now())
            .await
            .unwrap()
            .unwrap()
            .0
    };

    // Single use.
    let t = issue().await;
    assert!(
        store
            .consume_signing_ticket(&p[0].actor, &t, now())
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        store
            .consume_signing_ticket(&p[0].actor, &t, now())
            .await
            .unwrap()
            .is_none()
    );

    // Bound to its actor: another actor cannot use it, and the failed
    // attempt does not burn it for the owner.
    let t = issue().await;
    assert!(
        store
            .consume_signing_ticket(&p[1].actor, &t, now())
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .consume_signing_ticket(&p[0].actor, &t, now())
            .await
            .unwrap()
            .is_some()
    );

    // Expires after 120 s (the expiry instant itself is already too late).
    let t = issue().await;
    for late in [120, 121] {
        assert!(
            store
                .consume_signing_ticket(&p[0].actor, &t, now() + Duration::seconds(late))
                .await
                .unwrap()
                .is_none(),
            "{late}s"
        );
    }
    let t = issue().await;
    assert!(
        store
            .consume_signing_ticket(&p[0].actor, &t, now() + Duration::seconds(119))
            .await
            .unwrap()
            .is_some()
    );

    // Only the hash is stored.
    let t = issue().await;
    let stored: Vec<String> = sqlx::query("SELECT ticket_hash FROM signing_tickets")
        .fetch_all(&pool)
        .await
        .unwrap()
        .iter()
        .map(|r| r.get("ticket_hash"))
        .collect();
    assert!(!stored.iter().any(|h| *h == t || h.contains(&t)));
    assert!(stored.contains(&hex::encode(Sha256::digest(t.as_bytes()))));
}

#[sqlx::test]
async fn concurrent_double_consume_has_one_winner(pool: PgPool) {
    let (store, p) = setup(pool, &["ann"]).await;
    let (ticket, _) = store
        .issue_signing_ticket(&p[0], PW, now())
        .await
        .unwrap()
        .unwrap();
    let mut tasks = Vec::new();
    for _ in 0..8 {
        let (store, actor, ticket) = (store.clone(), p[0].actor.clone(), ticket.clone());
        tasks.push(tokio::spawn(async move {
            store
                .consume_signing_ticket(&actor, &ticket, now())
                .await
                .unwrap()
        }));
    }
    let mut wins = 0;
    for t in tasks {
        if t.await.unwrap().is_some() {
            wins += 1;
        }
    }
    assert_eq!(wins, 1);
}

#[sqlx::test]
async fn disabled_or_erased_gets_no_ticket(pool: PgPool) {
    let (store, p) = setup(pool, &["ann", "bob"]).await;
    store.disable_account(&p[0].account, now()).await.unwrap();
    assert!(
        store
            .issue_signing_ticket(&p[0], PW, now())
            .await
            .unwrap()
            .is_none()
    );
    store.erase_actor(&p[1].actor, now()).await.unwrap();
    assert!(
        store
            .issue_signing_ticket(&p[1], PW, now())
            .await
            .unwrap()
            .is_none()
    );
}
