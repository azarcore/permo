#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use std::path::PathBuf;

use permo_pack::{
    ISOLATION_AUTHORITY, IsolationRule, PackSources, SignableAction, load_pack,
    load_pack_from_sources, load_vocabulary, read_pack_sources, validate,
};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn mini_sources() -> PackSources {
    read_pack_sources(&fixture("mini")).unwrap()
}

fn issues_of(sources: &PackSources) -> Vec<String> {
    let pack = load_pack_from_sources(sources).unwrap();
    let vocab = load_vocabulary(&fixture("vocabulary.toml")).unwrap();
    validate(&pack, &vocab)
        .unwrap_err()
        .into_iter()
        .map(|i| format!("{}|{}", i.file, i.message))
        .collect()
}

const ACTIONS: [&str; 9] = [
    "define_system",
    "retire_system",
    "plan_isolation",
    "lock_point",
    "verify_isolation",
    "join_isolation",
    "leave_isolation",
    "remove_isolation",
    "report_isolation_lost",
];

fn with_statements(mut text: String, skip: &[&str]) -> String {
    for a in ACTIONS.iter().filter(|a| !skip.contains(a)) {
        text.push_str(&format!(
            "\n[[statement]]\nid = \"{a}\"\naction = \"{a}\"\nversion = 1\ntext = \"I do {a}.\"\n"
        ));
    }
    text
}

#[test]
fn isolation_rule_defaults_to_none() {
    let pack = load_pack_from_sources(&mini_sources()).unwrap();
    assert!(
        pack.permit_types
            .iter()
            .all(|p| p.isolation == IsolationRule::None)
    );
}

#[test]
fn unknown_isolation_value_rejected() {
    let mut sources = mini_sources();
    let text = sources["permit_types.toml"].replacen(
        "max_duration_hours = 8",
        "max_duration_hours = 8\nisolation = \"maybe\"",
        1,
    );
    sources.insert("permit_types.toml".into(), text);
    assert!(load_pack_from_sources(&sources).is_err());
}

#[test]
fn isolation_actions_need_statements() {
    let mut sources = mini_sources();
    let roles = format!(
        "{}\n[[role]]\nid = \"{ISOLATION_AUTHORITY}\"\nname = \"Isolation authority\"\n",
        sources["roles.toml"]
    );
    sources.insert("roles.toml".into(), roles);
    let text = with_statements(sources["statements.toml"].clone(), &["lock_point"]);
    sources.insert("statements.toml".into(), text);
    let found = issues_of(&sources);
    assert!(
        found
            .iter()
            .any(|m| m.contains("action LockPoint has no statement")),
        "{found:#?}"
    );
    assert_eq!(found.len(), 1, "{found:#?}");
}

#[test]
fn required_isolation_needs_the_role() {
    let mut sources = mini_sources();
    let text = sources["permit_types.toml"].replacen(
        "max_duration_hours = 8",
        "max_duration_hours = 8\nisolation = \"required\"",
        1,
    );
    sources.insert("permit_types.toml".into(), text);
    let text = with_statements(sources["statements.toml"].clone(), &[]);
    sources.insert("statements.toml".into(), text);
    let found = issues_of(&sources);
    assert!(
        found
            .iter()
            .any(|m| m.starts_with("permit_types.toml|") && m.contains(ISOLATION_AUTHORITY)),
        "{found:#?}"
    );
}

#[test]
fn shipped_pack_validates() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let vocab = load_vocabulary(&root.join("_vocabulary/hazards.toml")).unwrap();
    let pack = load_pack(&root.join("facility-maintenance")).unwrap();
    validate(&pack, &vocab).unwrap();
    assert_eq!(pack.manifest.version.to_string(), "0.4.0");
    for p in &pack.permit_types {
        let want = if p.id == "electrical-work" || p.id == "gas-line-work" {
            IsolationRule::Required
        } else {
            IsolationRule::None
        };
        assert_eq!(p.isolation, want, "{}", p.id);
    }
    assert!(
        pack.roles
            .iter()
            .any(|r| r.id.as_str() == ISOLATION_AUTHORITY)
    );
    for a in [
        SignableAction::DefineSystem,
        SignableAction::ReportIsolationLost,
    ] {
        assert!(pack.statements.iter().any(|s| s.action == a));
    }
}
