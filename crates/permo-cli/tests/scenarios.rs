#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::path::{Path, PathBuf};

use permo_cli::scenario::run_scenario;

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
        8,
        "expected eight passing scenarios: {files:?}"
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
