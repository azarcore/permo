#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use std::collections::BTreeSet;
use std::path::PathBuf;

use permo_core::{CourseId, RoleId};
use permo_pack::{
    COMPETENCY_ASSESSOR, PackSet, PackSources, SignableAction, load_pack, load_pack_from_sources,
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

const COURSES: &str = r#"
[[course]]
id = "welding"
name = "Welding"
valid_for_months = 36

[[course]]
id = "induction"
name = "Induction"
"#;

fn with_courses(sources: &mut PackSources, courses: &str) {
    sources.insert("courses.toml".into(), courses.into());
}

fn with_training_statements(sources: &mut PackSources, skip: &[&str]) {
    let mut text = sources["statements.toml"].clone();
    for a in ["record_training", "withdraw_training"]
        .iter()
        .filter(|a| !skip.contains(a))
    {
        text.push_str(&format!(
            "\n[[statement]]\nid = \"{a}\"\naction = \"{a}\"\nversion = 1\ntext = \"I do {a}.\"\n"
        ));
    }
    sources.insert("statements.toml".into(), text);
}

#[test]
fn old_pack_has_no_courses() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../permo-events/tests/golden/facility-maintenance-v4");
    let pack = load_pack(&dir).unwrap();
    assert_eq!(pack.manifest.version.to_string(), "0.4.0");
    assert!(pack.courses.is_empty());
    assert!(pack.roles.iter().all(|r| r.requires.is_empty()));
    assert!(
        pack.permit_types
            .iter()
            .all(|p| p.holder_requires.is_empty())
    );
    assert!(!pack.gas_test.unwrap().mark_floor);
    let vocab = load_vocabulary(&packs_root().join("_vocabulary/hazards.toml")).unwrap();
    validate(&pack, &vocab).unwrap();
    let set = PackSet::new(vec![pack], &vocab, Vec::new()).unwrap();
    assert!(set.role_requires(&RoleId::new("gas-tester")).is_empty());
    assert!(set.course(&CourseId::new("gas-testing")).is_none());
}

#[test]
fn courses_file_is_optional_and_valid_when_complete() {
    let mut s = mini_sources();
    with_courses(&mut s, COURSES);
    with_training_statements(&mut s, &[]);
    let roles = format!("{}\nrequires = [\"welding\"]\n", s["roles.toml"].trim_end());
    // `requires` belongs to the last role, `requester`.
    s.insert("roles.toml".into(), roles);
    let pack = load_pack_from_sources(&s).unwrap();
    let vocab = load_vocabulary(&fixture("vocabulary.toml")).unwrap();
    validate(&pack, &vocab).unwrap();
    assert_eq!(pack.courses.len(), 2);
    assert_eq!(pack.courses[0].valid_for_months, Some(36));
    assert_eq!(pack.courses[1].valid_for_months, None);
    let set = PackSet::new(vec![pack], &vocab, Vec::new()).unwrap();
    assert_eq!(
        set.course(&CourseId::new("welding")).unwrap().name,
        "Welding"
    );
    assert_eq!(
        set.role_requires(&RoleId::new("requester")),
        BTreeSet::from([CourseId::new("welding")])
    );
    assert!(set.role_requires(&RoleId::new("supervisor")).is_empty());
}

#[test]
fn requires_must_name_a_course() {
    let mut s = mini_sources();
    with_courses(&mut s, COURSES);
    with_training_statements(&mut s, &[]);
    let roles = format!("{}\nrequires = [\"nope\"]\n", s["roles.toml"].trim_end());
    s.insert("roles.toml".into(), roles);
    let permits = s["permit_types.toml"].replacen(
        "max_duration_hours = 8",
        "max_duration_hours = 8\nholder_requires = [\"missing\"]",
        1,
    );
    s.insert("permit_types.toml".into(), permits);
    let found = issues_of(&s);
    assert!(
        found
            .iter()
            .any(|m| m.starts_with("roles.toml|") && m.contains("\"nope\"")),
        "{found:#?}"
    );
    assert!(
        found
            .iter()
            .any(|m| m.starts_with("permit_types.toml|") && m.contains("\"missing\"")),
        "{found:#?}"
    );
    assert_eq!(found.len(), 2, "{found:#?}");
}

#[test]
fn course_ids_unique() {
    let mut s = mini_sources();
    with_courses(
        &mut s,
        &format!("{COURSES}\n[[course]]\nid = \"welding\"\nname = \"Again\"\n"),
    );
    with_training_statements(&mut s, &[]);
    let found = issues_of(&s);
    assert_eq!(
        found,
        ["courses.toml|duplicate course id \"welding\"".to_string()]
    );
}

#[test]
fn course_validity_must_be_positive() {
    let mut s = mini_sources();
    with_courses(
        &mut s,
        "[[course]]\nid = \"a\"\nname = \"A\"\nvalid_for_months = 0\n",
    );
    with_training_statements(&mut s, &[]);
    let found = issues_of(&s);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].starts_with("courses.toml|"), "{found:#?}");
}

#[test]
fn training_actions_need_statements() {
    let mut s = mini_sources();
    with_courses(&mut s, COURSES);
    with_training_statements(&mut s, &["withdraw_training"]);
    let found = issues_of(&s);
    assert_eq!(
        found,
        ["statements.toml|action WithdrawTraining has no statement".to_string()]
    );

    let mut s = mini_sources();
    with_courses(&mut s, COURSES);
    with_training_statements(&mut s, &["record_training"]);
    let found = issues_of(&s);
    assert_eq!(
        found,
        ["statements.toml|action RecordTraining has no statement".to_string()]
    );
}

#[test]
fn packs_defining_one_course_differently_are_refused() {
    let vocab = load_vocabulary(&fixture("vocabulary.toml")).unwrap();
    let make = |id: &str, months: u32| {
        let mut s = mini_sources();
        s.insert(
            "pack.toml".into(),
            format!("id = \"{id}\"\nversion = \"0.1.0\"\nname = \"X\"\n"),
        );
        with_courses(
            &mut s,
            &format!("[[course]]\nid = \"w\"\nname = \"W\"\nvalid_for_months = {months}\n"),
        );
        with_training_statements(&mut s, &[]);
        let mut p = load_pack_from_sources(&s).unwrap();
        for wt in &mut p.work_types {
            wt.id = permo_core::WorkTypeId::namespaced(
                id,
                wt.id.as_str().split('/').next_back().unwrap(),
            );
        }
        p
    };
    let ok = PackSet::new(vec![make("one", 12), make("two", 12)], &vocab, Vec::new());
    let issues: Vec<String> = match ok {
        Ok(_) => Vec::new(),
        Err(i) => i.into_iter().map(|i| i.message).collect(),
    };
    assert!(!issues.iter().any(|m| m.contains("course")), "{issues:#?}");
    let bad = PackSet::new(vec![make("one", 12), make("two", 24)], &vocab, Vec::new()).unwrap_err();
    assert!(
        bad.iter()
            .any(|i| i.file == "courses.toml" && i.message.contains("\"w\"")),
        "{bad:#?}"
    );
}

#[test]
fn shipped_pack_validates() {
    let root = packs_root();
    let vocab = load_vocabulary(&root.join("_vocabulary/hazards.toml")).unwrap();
    let pack = load_pack(&root.join("facility-maintenance")).unwrap();
    validate(&pack, &vocab).unwrap();
    assert_eq!(pack.manifest.version.to_string(), "0.5.0");
    assert!(pack.gas_test.unwrap().mark_floor);

    let courses: Vec<(&str, &str, Option<u32>)> = pack
        .courses
        .iter()
        .map(|c| (c.id.as_str(), c.name.as_str(), c.valid_for_months))
        .collect();
    assert_eq!(
        courses,
        [
            ("gas-testing", "Gas testing", Some(36)),
            (
                "isolation-authorisation",
                "Isolation authorisation",
                Some(36)
            ),
            ("permit-issuer", "Permit issuer authorisation", Some(24)),
            ("fire-watch", "Fire watch", Some(36)),
            ("confined-space-entry", "Confined space entry", Some(36)),
            ("hot-work", "Hot work", Some(36)),
        ]
    );

    // Ruling C4: the live pack carries no requirements until training can
    // be recorded through the log; the course fixture carries them.
    assert!(pack.roles.iter().all(|r| r.requires.is_empty()));
    assert!(
        pack.permit_types
            .iter()
            .all(|p| p.holder_requires.is_empty())
    );
    let assessor = pack
        .roles
        .iter()
        .find(|r| r.id.as_str() == COMPETENCY_ASSESSOR)
        .unwrap();
    assert_eq!(assessor.name, "Competency assessor");
    for a in [
        SignableAction::RecordTraining,
        SignableAction::WithdrawTraining,
    ] {
        assert_eq!(pack.statements.iter().filter(|s| s.action == a).count(), 1);
    }
}

/// The course fixture (`scenarios/packs/facility-maintenance-courses`): the
/// live pack with the requirements of the competency plan's table.
#[test]
fn course_fixture_carries_the_requirements() {
    let root = packs_root();
    let vocab = load_vocabulary(&root.join("_vocabulary/hazards.toml")).unwrap();
    let pack = load_pack(&root.join("../scenarios/packs/facility-maintenance-courses")).unwrap();
    validate(&pack, &vocab).unwrap();
    assert_eq!(pack.manifest.version.to_string(), "0.5.0");
    assert_eq!(pack.courses.len(), 6);
    for r in &pack.roles {
        let want: Vec<&str> = match r.id.as_str() {
            "gas-tester" => vec!["gas-testing"],
            "isolation-authority" => vec!["isolation-authorisation"],
            "issuer" => vec!["permit-issuer"],
            "fire-watch" => vec!["fire-watch"],
            _ => vec![],
        };
        let got: Vec<&str> = r.requires.iter().map(CourseId::as_str).collect();
        assert_eq!(got, want, "{}", r.id);
    }
    let assessor = pack
        .roles
        .iter()
        .find(|r| r.id.as_str() == COMPETENCY_ASSESSOR)
        .unwrap();
    assert_eq!(assessor.name, "Competency assessor");
    assert!(assessor.requires.is_empty());

    for p in &pack.permit_types {
        let want: Vec<&str> = match p.id.as_str() {
            "confined-space-entry" => vec!["confined-space-entry"],
            "hot-work" => vec!["hot-work"],
            _ => vec![],
        };
        let got: Vec<&str> = p.holder_requires.iter().map(CourseId::as_str).collect();
        assert_eq!(got, want, "{}", p.id);
    }
    let set = PackSet::new(vec![pack], &vocab, Vec::new()).unwrap();
    assert_eq!(
        set.role_requires(&RoleId::new("issuer")),
        BTreeSet::from([CourseId::new("permit-issuer")])
    );
}
