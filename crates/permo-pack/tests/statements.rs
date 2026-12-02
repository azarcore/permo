#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use std::path::PathBuf;

use permo_pack::{
    OverrideRules, Pack, PackSet, PackSources, SignableAction, TransitionName, Vocabulary,
    load_pack, load_pack_from_sources, load_vocabulary, read_pack_sources, statement_hash,
    validate,
};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn packs_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs")
}

fn vocab() -> Vocabulary {
    load_vocabulary(&fixture("vocabulary.toml")).unwrap()
}

fn issues_of(sources: &PackSources) -> Vec<String> {
    let pack = load_pack_from_sources(sources).unwrap();
    validate(&pack, &vocab())
        .unwrap_err()
        .into_iter()
        .map(|i| format!("{}|{}", i.file, i.message))
        .collect()
}

fn mini_sources() -> PackSources {
    read_pack_sources(&fixture("mini")).unwrap()
}

/// Removes the `[[statement]]` block of `action` from a statements.toml text.
fn without_statement(text: &str, action: &str) -> String {
    text.split("[[statement]]")
        .filter(|b| !b.contains(&format!("action = \"{action}\"")))
        .collect::<Vec<_>>()
        .join("[[statement]]")
}

#[test]
fn statements_required_for_signable_actions() {
    // Statements missing altogether.
    let mut sources = mini_sources();
    sources.remove("statements.toml");
    let found = issues_of(&sources);
    for action in [
        "Approve",
        "ConfirmControl",
        "AcceptHandover",
        "WithdrawHandover",
        "ActivatePacks",
    ] {
        assert!(
            found
                .iter()
                .any(|m| m.starts_with("statements.toml|") && m.contains(action)),
            "{action}: {found:#?}"
        );
    }

    // One approvals action without a statement.
    let mut sources = mini_sources();
    let text = without_statement(&sources["statements.toml"], "approve");
    sources.insert("statements.toml".into(), text);
    let found = issues_of(&sources);
    assert!(found.iter().any(|m| m.contains("Approve")), "{found:#?}");

    // An action defined twice, a duplicate id, version 0, empty and long text.
    let base = mini_sources()["statements.toml"].clone();
    let extra = |id: &str, action: &str, version: u32, text: &str| {
        format!(
            "{base}\n[[statement]]\nid = \"{id}\"\naction = \"{action}\"\nversion = {version}\ntext = \"{text}\"\n"
        )
    };
    let mut sources = mini_sources();
    sources.insert(
        "statements.toml".into(),
        extra("dup-approve", "approve", 1, "Again."),
    );
    assert!(
        issues_of(&sources)
            .iter()
            .any(|m| m.contains("Approve") && m.contains("more than one")),
        "duplicate action"
    );
    let first_id = base
        .lines()
        .find_map(|l| l.strip_prefix("id = \""))
        .unwrap()
        .trim_end_matches('"')
        .to_string();
    sources.insert(
        "statements.toml".into(),
        extra(&first_id, "override", 1, "Dup id."),
    );
    assert!(
        issues_of(&sources)
            .iter()
            .any(|m| m.contains("duplicate statement id")),
        "duplicate id"
    );
    sources.insert(
        "statements.toml".into(),
        extra("zero", "override", 0, "Zero."),
    );
    assert!(
        issues_of(&sources).iter().any(|m| m.contains("version")),
        "version"
    );
    sources.insert("statements.toml".into(), extra("empty", "override", 1, ""));
    assert!(
        issues_of(&sources).iter().any(|m| m.contains("text")),
        "empty text"
    );
    let long = "x".repeat(2001);
    sources.insert(
        "statements.toml".into(),
        extra("long", "override", 1, &long),
    );
    assert!(
        issues_of(&sources).iter().any(|m| m.contains("text")),
        "long text"
    );
    let ok = "x".repeat(2000);
    sources.insert("statements.toml".into(), extra("ok", "override", 1, &ok));
    validate(&load_pack_from_sources(&sources).unwrap(), &vocab()).unwrap();
}

#[test]
fn override_role_requires_rules() {
    // Role without overrides.toml.
    let mut sources = mini_sources();
    let roles = format!(
        "{}\n[[role]]\nid = \"override-authority\"\nname = \"Override authority\"\n",
        sources["roles.toml"]
    );
    sources.insert("roles.toml".into(), roles);
    let found = issues_of(&sources);
    assert!(
        found
            .iter()
            .any(|m| m.starts_with("overrides.toml|") && m.contains("override-authority")),
        "{found:#?}"
    );

    // Both present: valid once an override statement exists.
    let st = format!(
        "{}\n[[statement]]\nid = \"override\"\naction = \"override\"\nversion = 1\ntext = \"I override.\"\n",
        sources["statements.toml"]
    );
    sources.insert("statements.toml".into(), st);
    sources.insert(
        "overrides.toml".into(),
        "max_override_minutes = 30\ncategories = [\"life-safety\"]\n".into(),
    );
    validate(&load_pack_from_sources(&sources).unwrap(), &vocab()).unwrap();

    // overrides.toml without the role.
    let mut sources = mini_sources();
    sources.insert(
        "overrides.toml".into(),
        "max_override_minutes = 30\ncategories = [\"life-safety\"]\n".into(),
    );
    let found = issues_of(&sources);
    assert!(
        found
            .iter()
            .any(|m| m.starts_with("overrides.toml|") && m.contains("override-authority")),
        "{found:#?}"
    );

    // Rules must be sane: positive minutes, non-empty categories.
    let mut sources = mini_sources();
    let roles = format!(
        "{}\n[[role]]\nid = \"override-authority\"\nname = \"Override authority\"\n",
        sources["roles.toml"]
    );
    sources.insert("roles.toml".into(), roles);
    sources.insert(
        "overrides.toml".into(),
        "max_override_minutes = 0\ncategories = []\n".into(),
    );
    let found = issues_of(&sources);
    assert!(
        found.iter().any(|m| m.contains("max_override_minutes")),
        "{found:#?}"
    );
    assert!(found.iter().any(|m| m.contains("categories")), "{found:#?}");
}

#[test]
fn statement_hash_known_vector() {
    assert_eq!(
        statement_hash("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        statement_hash(""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn shipped_pack_0_3_0_validates() {
    let vocab = load_vocabulary(&packs_dir().join("_vocabulary/hazards.toml")).unwrap();
    let pack: Pack = load_pack(&packs_dir().join("facility-maintenance")).unwrap();
    assert_eq!(pack.manifest.version.to_string(), "0.3.0");
    assert!(
        pack.roles
            .iter()
            .any(|r| r.id.as_str() == "override-authority")
    );
    let set = PackSet::new(vec![pack], &vocab, vec![]).unwrap();

    use SignableAction as A;
    use TransitionName as T;
    let all = [
        A::from(T::Request),
        A::from(T::Approve),
        A::from(T::Reject),
        A::from(T::Issue),
        A::from(T::Suspend),
        A::from(T::Resume),
        A::from(T::Complete),
        A::from(T::Close),
        A::from(T::Cancel),
        A::from(T::Handover),
        A::from(T::AcceptHandover),
        A::from(T::WithdrawHandover),
        A::ConfirmControl,
        A::Override,
        A::ActivatePacks,
        A::DefineSystem,
        A::RetireSystem,
        A::PlanIsolation,
        A::LockPoint,
        A::VerifyIsolation,
        A::JoinIsolation,
        A::LeaveIsolation,
        A::RemoveIsolation,
        A::ReportIsolationLost,
    ];
    let mut ids = std::collections::BTreeSet::new();
    for action in all {
        let (pack_ref, st) = set
            .statement(action)
            .unwrap_or_else(|| panic!("{action:?}"));
        assert_eq!(pack_ref.id, "facility-maintenance");
        assert_eq!(st.action, action);
        assert!(st.version >= 1);
        assert!(!st.text.is_empty() && st.text.chars().count() <= 2000);
        assert!(ids.insert(st.id.clone()), "duplicate id {}", st.id);
    }
    assert_eq!(
        set.statement(A::Approve).unwrap().1.text,
        "I have assessed the work area and approve this permit for the stated time and place."
    );
    let rules = set.override_rules().unwrap();
    assert_eq!(rules.max_override_minutes, 120);
    assert_eq!(
        rules
            .categories
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["asset-protection", "environmental-release", "life-safety"]
    );
    // Both handover actions are approved by the requester on every permit type.
    let (_, pt) = set.permit_type("facility-maintenance/hot-work").unwrap();
    for t in [T::AcceptHandover, T::WithdrawHandover] {
        assert_eq!(
            pt.approvals[&t].iter().next().unwrap().as_str(),
            "requester"
        );
    }
}

fn statements_with_approve_text(text: &str) -> String {
    let base = mini_sources()["statements.toml"].clone();
    let old = without_statement(&base, "approve");
    format!(
        "{old}\n[[statement]]\nid = \"approve\"\naction = \"approve\"\nversion = 1\ntext = \"{text}\"\n"
    )
}

#[test]
fn differing_shared_statements_rejected() {
    let vocab = vocab();
    let mini = load_pack(&fixture("mini")).unwrap();

    // Identical statements in two packs merge.
    let other = load_pack(&fixture("other")).unwrap();
    let set = PackSet::new(vec![mini.clone(), other], &vocab, vec![]).unwrap();
    assert!(set.statement(SignableAction::Approve).is_some());

    // A differing text for the same action is an issue.
    let mut sources = read_pack_sources(&fixture("other")).unwrap();
    sources.insert(
        "statements.toml".into(),
        statements_with_approve_text("A different approve statement."),
    );
    let other = load_pack_from_sources(&sources).unwrap();
    let issues = PackSet::new(vec![mini, other], &vocab, vec![]).unwrap_err();
    assert!(
        issues
            .iter()
            .any(|i| i.file == "statements.toml" && i.message.contains("Approve")),
        "{issues:#?}"
    );
}

#[test]
fn override_rules_merge_minimum_and_union() {
    let vocab = vocab();
    let with_rules = |dir: &str, minutes: u32, cats: &str| {
        let mut s = read_pack_sources(&fixture(dir)).unwrap();
        let roles = format!(
            "{}\n[[role]]\nid = \"override-authority\"\nname = \"O\"\n",
            s["roles.toml"]
        );
        s.insert("roles.toml".into(), roles);
        let st = format!(
            "{}\n[[statement]]\nid = \"override\"\naction = \"override\"\nversion = 1\ntext = \"I override.\"\n",
            s["statements.toml"]
        );
        s.insert("statements.toml".into(), st);
        s.insert(
            "overrides.toml".into(),
            format!("max_override_minutes = {minutes}\ncategories = [{cats}]\n"),
        );
        load_pack_from_sources(&s).unwrap()
    };
    let a = with_rules("mini", 90, "\"life-safety\"");
    let b = with_rules("other", 45, "\"asset-protection\", \"life-safety\"");
    let set = PackSet::new(vec![a, b], &vocab, vec![]).unwrap();
    let rules: OverrideRules = set.override_rules().unwrap();
    assert_eq!(rules.max_override_minutes, 45);
    assert_eq!(rules.categories.len(), 2);

    let none = PackSet::new(vec![load_pack(&fixture("mini")).unwrap()], &vocab, vec![]).unwrap();
    assert!(none.override_rules().is_none());
}

#[test]
fn override_statement_required_with_rules() {
    let mut sources = mini_sources();
    sources.insert(
        "overrides.toml".into(),
        "max_override_minutes = 30\ncategories = [\"life-safety\"]\n".into(),
    );
    let found = issues_of(&sources);
    assert!(
        found
            .iter()
            .any(|m| m.starts_with("statements.toml|") && m.contains("Override")),
        "{found:#?}"
    );

    // Also without permit types: the role alone requires it.
    let mut sources = mini_sources();
    sources.insert("permit_types.toml".into(), String::new());
    sources.insert(
        "roles.toml".into(),
        format!(
            "{}\n[[role]]\nid = \"override-authority\"\nname = \"O\"\n",
            sources["roles.toml"]
        ),
    );
    sources.insert("statements.toml".into(), String::new());
    sources.insert(
        "overrides.toml".into(),
        "max_override_minutes = 30\ncategories = [\"life-safety\"]\n".into(),
    );
    let found = issues_of(&sources);
    assert!(found.iter().any(|m| m.contains("Override")), "{found:#?}");
}

#[test]
fn blank_statement_text_rejected() {
    let base = mini_sources()["statements.toml"].clone();
    let mut sources = mini_sources();
    let blank = base.replace(
        "text = \"I approve this permit for the stated work.\"",
        "text = \"  \\n\\t \"",
    );
    assert_ne!(blank, base);
    sources.insert("statements.toml".into(), blank);
    assert!(issues_of(&sources).iter().any(|m| m.contains("not blank")));
}

#[test]
fn statement_id_must_map_to_one_action_across_packs() {
    let vocab = vocab();
    let mini = load_pack(&fixture("mini")).unwrap();
    let mut sources = read_pack_sources(&fixture("other")).unwrap();
    // Same id "approve" now names the request action in the other pack.
    let t = sources["statements.toml"]
        .replace("id = \"request\"", "id = \"tmp\"")
        .replace("id = \"approve\"", "id = \"request\"")
        .replace("id = \"tmp\"", "id = \"approve\"");
    sources.insert("statements.toml".into(), t);
    let other = load_pack_from_sources(&sources).unwrap();
    let issues = PackSet::new(vec![mini, other], &vocab, vec![]).unwrap_err();
    assert!(
        issues
            .iter()
            .any(|i| i.message.contains("different actions")),
        "{issues:#?}"
    );
}

/// Every pack needs an `activate_packs` statement, also one without permit
/// types (ruling S22): otherwise a site whose active packs define none
/// records every later activation as `StatementMismatch`.
#[test]
fn pack_without_activate_statement_rejected() {
    let mut sources = mini_sources();
    sources.insert("permit_types.toml".into(), String::new());
    // Without permit types the pack is valid with its activate statement …
    validate(&load_pack_from_sources(&sources).unwrap(), &vocab()).unwrap();
    // … and invalid without it.
    let text = without_statement(&sources["statements.toml"], "activate_packs");
    sources.insert("statements.toml".into(), text);
    let found = issues_of(&sources);
    assert_eq!(
        found,
        vec!["statements.toml|action ActivatePacks has no statement".to_string()],
        "{found:#?}"
    );
}

#[test]
fn listings_in_pack_order_first_definition() {
    let vocab = vocab();
    let mini = load_pack(&fixture("mini")).unwrap();
    // `other` defines the same fire watch (identically) and one of its own.
    let mut s = read_pack_sources(&fixture("other")).unwrap();
    s.insert(
        "controls.toml".into(),
        "[[control]]\nkind = \"gas-test\"\nconfirm_role = \"supervisor\"\n\n\
         [[control]]\nkind = \"fire-watch\"\nconfirm_role = \"supervisor\"\nvalid_for_minutes = 60\n"
            .into(),
    );
    let other = load_pack_from_sources(&s).unwrap();
    let set = PackSet::new(vec![mini, other], &vocab, vec![]).unwrap();

    let work_types: Vec<&str> = set.work_types().iter().map(|w| w.id.as_str()).collect();
    assert_eq!(work_types, ["mini/a", "mini/b", "other/c"]);
    let permit_types: Vec<String> = set
        .permit_types()
        .iter()
        .map(|(r, pt)| format!("{}/{}", r.id, pt.id))
        .collect();
    assert_eq!(
        permit_types,
        ["mini/permit-a", "mini/permit-b", "other/permit-c"]
    );
    for (r, pt) in set.permit_types() {
        assert_eq!(
            set.permit_type(&format!("{}/{}", r.id, pt.id)),
            Some((r, pt))
        );
    }
    let controls: Vec<&str> = set.controls().iter().map(|c| c.kind.as_str()).collect();
    assert_eq!(controls, ["fire-watch", "gas-test"]);
    for c in set.controls() {
        assert_eq!(set.control(&c.kind), Some(c));
    }
}
