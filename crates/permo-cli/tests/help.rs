#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

/// The recorded scenario runner warns that it fabricates signatures (it
/// signs without re-authentication).
#[test]
fn scenario_run_help_warns_of_fabricated_signatures() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_permo"))
        .args(["scenario", "run", "--help"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let help = String::from_utf8(out.stdout).unwrap();
    assert!(help.contains("WITHOUT re-authenticating"), "{help}");
    assert!(help.contains("fabricated"), "{help}");
    assert!(help.contains("testing only"), "{help}");
}
