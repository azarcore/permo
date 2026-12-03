#![cfg(feature = "engine-variant-tests")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! `events verify` on the test engine variant `0.4.1-test` (feature
//! `engine-variant-tests`, run on its own by `scripts/check.sh`): the variant
//! declares 0.2.0 and 0.3.0 breaking and refuses gas-line work, so older
//! segments are applied as recorded (or chain only) and `--recheck` finds
//! decisions the running engine would make differently.

use std::path::Path;
use std::sync::Arc;

use chrono::{TimeZone, Utc};
use permo_cli::store_cmd;
use permo_core::{Clock, ManualClock, SiteId};
use permo_events::{ENGINE_VERSION, EventBody, decode};
use permo_store::{NewEvent, Store};
use sqlx::PgPool;

const GOLDEN_PACK: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../permo-events/tests/golden/facility-maintenance"
);
const ZERO_THREE: &str = include_str!("../../permo-events/tests/golden/zero_three_log.jsonl");
const ZERO_TWO_UPGRADED: &str =
    include_str!("../../permo-events/tests/golden/zero_two_upgraded_log.jsonl");

fn clock() -> Arc<dyn Clock> {
    Arc::new(ManualClock::new(
        Utc.with_ymd_and_hms(2026, 11, 23, 6, 0, 0).unwrap(),
    ))
}

/// A golden log as site `demo`; returns its event count.
async fn seed(store: &Store, log: &str) -> usize {
    store_cmd::db_migrate(store).await.unwrap();
    store
        .publish_pack(
            &permo_pack::read_pack_sources(Path::new(GOLDEN_PACK)).unwrap(),
            clock().now(),
        )
        .await
        .unwrap();
    let bodies: Vec<EventBody> = log.lines().map(|l| decode(l).unwrap()).collect();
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
    bodies.len()
}

#[sqlx::test]
async fn recheck_reports_changed_decisions_without_failing(pool: PgPool) {
    assert_eq!(ENGINE_VERSION, "0.4.1-test");
    let store = Store::from_pool(pool);
    let n = seed(&store, ZERO_THREE).await;

    // The 0.3.0 segment is breaking under the variant: applied as recorded.
    let plain = store_cmd::events_verify(&store, "demo", false)
        .await
        .unwrap();
    assert!(
        plain.contains(&format!(
            "segment engine 0.3.0 seq 1..{n}: applied as recorded"
        )),
        "{plain}"
    );
    assert!(!plain.contains("differs"), "{plain}");

    // --recheck re-executes it under the variant, which refuses gas-line
    // work: differences are printed, the result is still Ok (exit code 0).
    let out = store_cmd::events_verify(&store, "demo", true)
        .await
        .unwrap();
    assert!(out.starts_with(&plain), "{out}");
    assert!(out.contains("would decide differently"), "{out}");
    let diff_lines: Vec<&str> = out.lines().filter(|l| l.starts_with("  seq ")).collect();
    assert!(!diff_lines.is_empty(), "{out}");
    assert!(out.contains("decision.verdict"), "{out}");
    // Effects are counted on one line, never listed path by path.
    assert!(out.contains("effects differ ("), "{out}");
    assert!(!out.contains("effects."), "{out}");
    // Never written.
    assert_eq!(
        store.read_events(&SiteId::new("demo")).await.unwrap().len(),
        n
    );
}

/// The 0.2.0 segment of an upgraded log cannot be applied as recorded (no
/// effects), so the plan starts at the upgrade's checkpoint: "prefix to seq
/// N: chain only".
#[sqlx::test]
async fn verify_reports_chain_only_prefix(pool: PgPool) {
    let store = Store::from_pool(pool);
    let n = seed(&store, ZERO_TWO_UPGRADED).await;
    let out = store_cmd::events_verify(&store, "demo", false)
        .await
        .unwrap();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        &lines[1..],
        [
            "prefix to seq 9: chain only",
            "segment engine 0.2.0 seq 1..9: chain only",
            &format!("segment engine 0.3.0 seq 10..{n}: applied as recorded"),
        ],
        "{out}"
    );
    // --recheck cannot re-run the effect-less prefix: it says so, and still
    // exits cleanly.
    let rechecked = store_cmd::events_verify(&store, "demo", true)
        .await
        .unwrap();
    assert!(rechecked.starts_with(&out), "{rechecked}");
    assert!(
        rechecked.contains("recheck note: seq 2: the chain-only prefix cannot be re-executed"),
        "{rechecked}"
    );
    assert!(rechecked.contains("unchecked by recheck"), "{rechecked}");
}

/// A variant build never serves: `permo serve` refuses at once (before it
/// reads any configuration or opens any database), so a debug variant build
/// can never upgrade a real database.
#[test]
fn variant_build_refuses_to_serve() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_permo"))
        .args(["serve", "--config", "/nonexistent/permo.toml"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("test-only engine variant"), "{stderr}");
    assert!(!stderr.contains("loading configuration"), "{stderr}");
}
