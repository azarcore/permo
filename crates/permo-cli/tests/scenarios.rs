#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::path::{Path, PathBuf};

use permo_cli::scenario::run_scenario;
use permo_events::{EventBody, decode};

fn scenarios_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios")
}

#[test]
fn all_shipped_scenarios_pass() {
    let mut files: Vec<PathBuf> = std::fs::read_dir(scenarios_dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n != "missing-matrix-entry.toml")
        })
        .collect();
    files.sort();
    assert_eq!(
        files.len(),
        25,
        "expected twenty-five passing scenarios: {files:?}"
    );
    for f in files {
        let report = run_scenario(&f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        let failures: Vec<_> = report.steps.iter().filter(|s| !s.ok).collect();
        assert!(report.passed(), "{}: {failures:?}", f.display());
        assert!(!report.steps.is_empty());
    }
}

#[test]
fn broken_matrix_scenario_errors() {
    let err = run_scenario(&scenarios_dir().join("missing-matrix-entry.toml")).unwrap_err();
    assert!(err.to_string().contains("matrix.toml"), "{err}");
}

#[test]
fn scenario_step_failure_is_reported() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("inline-scenario");
    std::fs::create_dir_all(&dir).unwrap();
    let root = scenarios_dir().canonicalize().unwrap();
    let text = format!(
        r#"
[scenario]
name = "wrong expectation"
site = "{root}/sites/demo-building.toml"
packs = ["{root}/../packs/facility-maintenance"]
vocabulary = "{root}/../packs/_vocabulary/hazards.toml"
start = "2026-11-23T08:00:00Z"

[[actor]]
id = "bob"
roles = ["area-authority"]

[[step]]
action = "close_area"
area = "closed"
space = "L2-office"
from = "2026-11-23T08:00:00Z"
to = "2026-11-23T12:00:00Z"
expect = "ok"

[[step]]
action = "check"
work_type = "facility-maintenance/general-maintenance"
space = "L2-office"
from = "2026-11-23T09:00:00Z"
to = "2026-11-23T10:00:00Z"
expect = "green"
"#,
        root = root.display()
    );
    let file = dir.join("wrong.toml");
    std::fs::write(&file, text).unwrap();
    let report = run_scenario(&file).unwrap();
    assert!(!report.passed());
    assert!(report.steps[0].ok, "{:?}", report.steps[0]);
    let failing = &report.steps[1];
    assert!(!failing.ok);
    assert!(
        failing.detail.contains("expected green, got red"),
        "{}",
        failing.detail
    );
}

fn passing_scenarios() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(scenarios_dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n != "missing-matrix-entry.toml")
        })
        .collect();
    files.sort();
    files
}

/// The gas scenarios (recorded from engine 0.5.0 like every other).
const GAS_SCENARIOS: [&str; 7] = [
    "floor-report-marks-corridors.toml",
    "gas-fail-blocks-beyond-one-permit.toml",
    "gas-fail-suspends-hot-work.toml",
    "gas-only-pass-clears.toml",
    "gas-report-never-refused.toml",
    "gas-test-required.toml",
    "override-needs-gas-test.toml",
];

/// The competency scenarios (recorded from engine 0.6.0 like every other).
const TRAINING_SCENARIOS: [&str; 4] = [
    "holder-training.toml",
    "lapse-never-stops-stopping-work.toml",
    "lapsed-signer-refused.toml",
    "training-required.toml",
];

#[test]
fn training_scenarios_are_shipped() {
    let names: Vec<String> = passing_scenarios()
        .iter()
        .filter_map(|p| p.file_name()?.to_str().map(str::to_string))
        .collect();
    for t in TRAINING_SCENARIOS {
        assert!(names.iter().any(|n| n == t), "{t} missing: {names:?}");
    }
}

#[test]
fn gas_scenarios_are_shipped() {
    let names: Vec<String> = passing_scenarios()
        .iter()
        .filter_map(|p| p.file_name()?.to_str().map(str::to_string))
        .collect();
    for g in GAS_SCENARIOS {
        assert!(names.iter().any(|n| n == g), "{g} missing: {names:?}");
    }
}

/// Whether scenario `p` is a competency scenario.
fn is_training(p: &Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| TRAINING_SCENARIOS.contains(&n))
}

/// Every shipped scenario records and replays. The competency scenarios
/// pin the course fixture pack, facility-maintenance 0.5.0 with role and
/// holder requirements, whose content differs from the live 0.5.0 until
/// the live pack carries them; a store holds one content per pack version,
/// so they record in a store of their own
/// (`sr_aud_005_training_scenarios_record_and_replay`).
#[sqlx::test]
async fn sr_aud_005_all_scenarios_record_and_replay(pool: sqlx::PgPool) {
    let store = permo_store::Store::from_pool(pool);
    store.migrate().await.unwrap();
    let files = passing_scenarios();
    assert_eq!(files.len(), 25, "{files:?}");
    let (training, others): (Vec<PathBuf>, Vec<PathBuf>) =
        files.into_iter().partition(|p| is_training(p));
    assert_eq!(training.len(), TRAINING_SCENARIOS.len());
    record_and_replay(&store, others).await;
    let err = permo_cli::scenario::run_scenario_recorded(
        &scenarios_dir().join("missing-matrix-entry.toml"),
        &store,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("matrix.toml"), "{err}");
    assert!(
        store
            .verify_chain(&permo_core::SiteId::new("missing-matrix-entry"))
            .await
            .is_err(),
        "no site may be created for a pack that does not load"
    );
    assert!(
        store.pack_pin("broken-matrix", "0.1.0").await.is_err(),
        "a pack that does not load is never published"
    );
}

/// The competency scenarios record and replay (training recorded in the
/// event log from engine 0.6.0), in a store of their own (see
/// `sr_aud_005_all_scenarios_record_and_replay`).
#[sqlx::test]
async fn sr_aud_005_training_scenarios_record_and_replay(pool: sqlx::PgPool) {
    let store = permo_store::Store::from_pool(pool);
    store.migrate().await.unwrap();
    let files: Vec<PathBuf> = passing_scenarios()
        .into_iter()
        .filter(|p| is_training(p))
        .collect();
    assert_eq!(files.len(), TRAINING_SCENARIOS.len());
    record_and_replay(&store, files).await;
}

/// Records each scenario of `files` in `store` (one site per scenario),
/// replays it, and checks its log: chained, opaque actor ids, every
/// signable command signed with the active statement.
async fn record_and_replay(store: &permo_store::Store, files: Vec<PathBuf>) {
    for f in files {
        let report = permo_cli::scenario::run_scenario_recorded(&f, store)
            .await
            .unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        let failures: Vec<_> = report.steps.iter().filter(|s| !s.ok).collect();
        assert!(report.passed(), "{}: {failures:?}", f.display());
        let last = report.steps.last().unwrap();
        assert!(
            last.detail.starts_with("replay"),
            "{}: {last:?}",
            f.display()
        );
        // Every in-memory step plus the final replay step.
        let in_memory = run_scenario(&f).unwrap();
        assert_eq!(report.steps.len(), in_memory.steps.len() + 1);
        let stem = f.file_stem().unwrap().to_str().unwrap();
        let chain = store
            .verify_chain(&permo_core::SiteId::new(stem))
            .await
            .unwrap_or_else(|e| panic!("{stem}: {e}"));
        assert!(chain.events > 1, "{stem}: {chain:?}");
        // Events reference registered actor ids, never scenario names.
        let events = store
            .read_events(&permo_core::SiteId::new(stem))
            .await
            .unwrap();
        for e in &events[1..] {
            for name in [
                "alice",
                "bob",
                "cara",
                "carol",
                "ivan",
                "fran",
                "gus",
                "ian",
                "iris",
                "lars",
                "oscar",
                "scenario-admin",
            ] {
                for field in ["by", "holder", "actor", "to"] {
                    let named = format!("\"{field}\":\"{name}\"");
                    assert!(!e.payload.contains(&named), "{stem}: {}", e.payload);
                }
            }
        }
        // Every signable command was signed with the active statement, so
        // none was recorded as `SignatureRequired`/`StatementMismatch`.
        let mut signed = 0;
        for e in &events[1..] {
            let signature = match decode(&e.payload).unwrap() {
                EventBody::PermitTransitioned { signature, .. }
                | EventBody::ControlConfirmed { signature, .. }
                | EventBody::PacksActivated { signature, .. }
                | EventBody::GasTestRecorded { signature, .. }
                | EventBody::GasReported { signature, .. }
                | EventBody::TrainingRecorded { signature, .. }
                | EventBody::TrainingWithdrawn { signature, .. } => signature,
                _ => continue,
            };
            let sig = signature.unwrap_or_else(|| panic!("{stem}: unsigned {}", e.payload));
            assert_eq!(sig.statement_hash.len(), 64, "{stem}: {sig:?}");
            assert!(!e.payload.contains("SignatureRequired"), "{stem}");
            assert!(!e.payload.contains("StatementMismatch"), "{stem}");
            signed += 1;
        }
        assert!(signed > 0, "{stem}: no signed events");
        let EventBody::SiteCreated { admins, .. } = decode(&events[0].payload).unwrap() else {
            panic!("{stem}: first event");
        };
        assert!(admins.iter().all(|a| a.starts_with("act_")), "{admins:?}");
    }
}
