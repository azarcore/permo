#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use std::path::PathBuf;

use permo_core::{HazardTag, Reading};
use permo_pack::{
    EvidenceKind, GasTestRule, PackSources, SignableAction, load_pack, load_pack_from_sources,
    load_vocabulary, read_pack_sources, validate,
};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn packs_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs")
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

const GASES: &str = r#"
[gas_test]
valid_for_minutes = 120

[[gas]]
id = "o2"
name = "Oxygen"
unit = "% vol"
low = { value = "19.5", inclusive = true, raises = "x-hazard" }
high = { value = "23.5", inclusive = true, raises = "y-hazard" }
"#;

fn with_gases(sources: &mut PackSources, gases: &str) {
    sources.insert("gases.toml".into(), gases.into());
}

fn with_evidence(sources: &mut PackSources) {
    let text = format!("{}evidence = \"gas-test\"\n", sources["controls.toml"]);
    sources.insert("controls.toml".into(), text);
}

fn with_gas_statements(sources: &mut PackSources, skip: &[&str]) {
    let mut text = sources["statements.toml"].clone();
    for a in ["record_gas_test", "report_gas"]
        .iter()
        .filter(|a| !skip.contains(a))
    {
        text.push_str(&format!(
            "\n[[statement]]\nid = \"{a}\"\naction = \"{a}\"\nversion = 1\ntext = \"I do {a}.\"\n"
        ));
    }
    sources.insert("statements.toml".into(), text);
}

fn require_gas_test(sources: &mut PackSources) {
    let text = sources["permit_types.toml"].replacen(
        "max_duration_hours = 8",
        "max_duration_hours = 8\ngas_test = \"required\"",
        1,
    );
    sources.insert("permit_types.toml".into(), text);
}

fn shipped_gas(id: &str) -> permo_pack::GasDef {
    let pack = load_pack(&packs_root().join("facility-maintenance")).unwrap();
    pack.gases
        .into_iter()
        .find(|g| g.id.as_str() == id)
        .unwrap()
}

fn r(s: &str) -> Reading {
    s.parse().unwrap()
}

#[test]
fn old_pack_has_no_gases() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../permo-events/tests/golden/facility-maintenance-v3");
    let pack = load_pack(&dir).unwrap();
    assert_eq!(pack.manifest.version.to_string(), "0.3.0");
    assert!(pack.gases.is_empty());
    assert!(pack.gas_test.is_none());
    assert!(pack.gas_test_control().is_none());
    let control = pack
        .controls
        .iter()
        .find(|c| c.kind.as_str() == "gas-test")
        .unwrap();
    assert_eq!(control.evidence, None);
    assert!(
        pack.permit_types
            .iter()
            .all(|p| p.gas_test == GasTestRule::None)
    );
    let vocab = load_vocabulary(&packs_root().join("_vocabulary/hazards.toml")).unwrap();
    validate(&pack, &vocab).unwrap();
}

#[test]
fn gas_limits_evaluate() {
    let o2 = shipped_gas("o2");
    let low = o2.evaluate(r("19.499")).unwrap();
    let high = o2.evaluate(r("23.501")).unwrap();
    assert_eq!(low.as_str(), "oxygen-deficiency");
    assert_eq!(high.as_str(), "oxygen-enrichment");
    assert_ne!(low, high);
    assert!(o2.evaluate(r("19.5")).is_none());
    assert!(o2.evaluate(r("23.5")).is_none());
    assert!(o2.evaluate(r("20.9")).is_none());

    let lel = shipped_gas("lel");
    assert_eq!(
        lel.evaluate(r("10")),
        Some(&HazardTag::new("flammable-atmosphere"))
    );
    assert!(lel.evaluate(r("9.999")).is_none());
    assert!(lel.evaluate(r("0")).is_none());
    assert_eq!(
        shipped_gas("h2s").evaluate(r("5")),
        Some(&HazardTag::new("toxic-atmosphere"))
    );
    assert_eq!(
        shipped_gas("co").evaluate(r("20")),
        Some(&HazardTag::new("toxic-atmosphere"))
    );
}

#[test]
fn gases_file_is_optional_and_valid_when_complete() {
    let mut sources = mini_sources();
    with_gases(&mut sources, GASES);
    with_evidence(&mut sources);
    require_gas_test(&mut sources);
    with_gas_statements(&mut sources, &[]);
    let pack = load_pack_from_sources(&sources).unwrap();
    let vocab = load_vocabulary(&fixture("vocabulary.toml")).unwrap();
    validate(&pack, &vocab).unwrap();
    assert_eq!(pack.gas_test_control().unwrap().as_str(), "fire-watch");
    assert_eq!(pack.controls[0].evidence, Some(EvidenceKind::GasTest));
}

#[test]
fn evidence_control_needs_gases() {
    let mut sources = mini_sources();
    with_evidence(&mut sources);
    let found = issues_of(&sources);
    assert!(
        found
            .iter()
            .any(|m| m.starts_with("controls.toml|") && m.contains("no gases")),
        "{found:#?}"
    );
    assert_eq!(found.len(), 1, "{found:#?}");
}

#[test]
fn evidence_control_needs_gas_test_settings() {
    let mut sources = mini_sources();
    with_gases(
        &mut sources,
        GASES
            .replace("[gas_test]\nvalid_for_minutes = 120\n", "")
            .as_str(),
    );
    with_evidence(&mut sources);
    with_gas_statements(&mut sources, &[]);
    let found = issues_of(&sources);
    assert!(
        found
            .iter()
            .any(|m| m.contains("[gas_test] settings are missing")),
        "{found:#?}"
    );
}

#[test]
fn required_gas_test_needs_evidence_control() {
    let mut sources = mini_sources();
    require_gas_test(&mut sources);
    let found = issues_of(&sources);
    assert!(
        found
            .iter()
            .any(|m| m.starts_with("permit_types.toml|") && m.contains("exactly one")),
        "{found:#?}"
    );
    assert_eq!(found.len(), 1, "{found:#?}");

    // Two evidence controls are as wrong as none.
    let mut sources = mini_sources();
    with_gases(&mut sources, GASES);
    with_gas_statements(&mut sources, &[]);
    let text = format!(
        "{}evidence = \"gas-test\"\n\n[[control]]\nkind = \"second\"\nconfirm_role = \"supervisor\"\nevidence = \"gas-test\"\n",
        sources["controls.toml"]
    );
    sources.insert("controls.toml".into(), text);
    require_gas_test(&mut sources);
    let found = issues_of(&sources);
    assert!(
        found.iter().any(|m| m.contains("more than one control")),
        "{found:#?}"
    );
}

#[test]
fn gas_needs_a_limit_and_known_tags() {
    let mut sources = mini_sources();
    with_gases(
        &mut sources,
        "[gas_test]\nvalid_for_minutes = 60\n\n[[gas]]\nid = \"co\"\nname = \"CO\"\nunit = \"ppm\"\n\n[[gas]]\nid = \"h2s\"\nname = \"H2S\"\nunit = \"ppm\"\nhigh = { value = \"5\", inclusive = false, raises = \"not-a-tag\" }\n",
    );
    with_gas_statements(&mut sources, &[]);
    let found = issues_of(&sources);
    assert!(
        found
            .iter()
            .any(|m| m.contains("gas \"co\"") && m.contains("needs a low or a high limit")),
        "{found:#?}"
    );
    assert!(
        found
            .iter()
            .any(|m| m.contains("gas \"h2s\"") && m.contains("not-a-tag")),
        "{found:#?}"
    );
    assert_eq!(found.len(), 2, "{found:#?}");

    let mut sources = mini_sources();
    with_gases(
        &mut sources,
        &format!(
            "{GASES}\n{}",
            GASES.replace("[gas_test]\nvalid_for_minutes = 120\n", "")
        ),
    );
    with_gas_statements(&mut sources, &[]);
    let found = issues_of(&sources);
    assert!(
        found.iter().any(|m| m.contains("duplicate gas id")),
        "{found:#?}"
    );
}

#[test]
fn bad_reading_in_limit_is_a_load_error() {
    let mut sources = mini_sources();
    with_gases(&mut sources, &GASES.replace("19.5", "-1"));
    assert!(load_pack_from_sources(&sources).is_err());
}

#[test]
fn gas_actions_need_statements() {
    let mut sources = mini_sources();
    with_gases(&mut sources, GASES);
    with_gas_statements(&mut sources, &["report_gas"]);
    let found = issues_of(&sources);
    assert!(
        found
            .iter()
            .any(|m| m.contains("action report_gas has no statement")
                || m.contains("action ReportGas has no statement")),
        "{found:#?}"
    );
    assert_eq!(found.len(), 1, "{found:#?}");
}

#[test]
fn shipped_pack_validates() {
    let root = packs_root();
    let vocab = load_vocabulary(&root.join("_vocabulary/hazards.toml")).unwrap();
    let pack = load_pack(&root.join("facility-maintenance")).unwrap();
    validate(&pack, &vocab).unwrap();
    assert_eq!(pack.manifest.version.to_string(), "0.4.0");
    assert_eq!(pack.gas_test.unwrap().valid_for_minutes, 120);
    assert_eq!(pack.gas_test_control().unwrap().as_str(), "gas-test");

    let ids: Vec<&str> = pack.gases.iter().map(|g| g.id.as_str()).collect();
    assert_eq!(ids, ["o2", "lel", "h2s", "co"]);
    let lim = |g: &permo_pack::GasDef, high: bool| {
        let l = if high { &g.high } else { &g.low };
        l.as_ref()
            .map(|l| (l.value.to_string(), l.inclusive, l.raises.to_string()))
    };
    let o2 = &pack.gases[0];
    assert_eq!((o2.name.as_str(), o2.unit.as_str()), ("Oxygen", "% vol"));
    assert_eq!(
        lim(o2, false),
        Some(("19.5".into(), true, "oxygen-deficiency".into()))
    );
    assert_eq!(
        lim(o2, true),
        Some(("23.5".into(), true, "oxygen-enrichment".into()))
    );
    for (i, name, unit, value, tag) in [
        (1, "Flammable gas", "% LEL", "10", "flammable-atmosphere"),
        (2, "Hydrogen sulphide", "ppm", "5", "toxic-atmosphere"),
        (3, "Carbon monoxide", "ppm", "20", "toxic-atmosphere"),
    ] {
        let g = &pack.gases[i];
        assert_eq!((g.name.as_str(), g.unit.as_str()), (name, unit));
        assert_eq!(lim(g, false), None);
        assert_eq!(lim(g, true), Some((value.into(), false, tag.into())));
    }

    for p in &pack.permit_types {
        let want = if p.id == "confined-space-entry" {
            GasTestRule::Required
        } else {
            GasTestRule::None
        };
        assert_eq!(p.gas_test, want, "{}", p.id);
    }

    for wt in &pack.work_types {
        let has = |t: &str| wt.sensitive_to.contains(&HazardTag::new(t));
        assert!(has("toxic-atmosphere"), "{:?}", wt.id);
        assert!(has("oxygen-deficiency"), "{:?}", wt.id);
        let rich =
            wt.id.as_str().ends_with("/hot-work") || wt.id.as_str().ends_with("/electrical-work");
        assert_eq!(has("oxygen-enrichment"), rich, "{:?}", wt.id);
    }
    for tag in ["oxygen-deficiency", "oxygen-enrichment"] {
        let h = pack.hazards.iter().find(|h| h.tag.as_str() == tag).unwrap();
        assert_eq!(h.reach, permo_spatial::Reach::default());
        assert_eq!(h.verdict, permo_pack::MatrixVerdict::Forbidden);
    }
    for a in [SignableAction::RecordGasTest, SignableAction::ReportGas] {
        assert_eq!(pack.statements.iter().filter(|s| s.action == a).count(), 1);
    }
}
