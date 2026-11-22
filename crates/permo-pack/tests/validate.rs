#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use std::path::PathBuf;

use permo_core::{Control, ControlKindId, HazardTag, WorkTypeId};
use permo_pack::{
    HazardDef, MatrixLookup, MatrixRule, MatrixVerdict, Pack, PackSet, Vocabulary, load_pack,
    load_vocabulary, validate,
};
use permo_spatial::Reach;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn vocab() -> Vocabulary {
    load_vocabulary(&fixture("vocabulary.toml")).unwrap()
}

fn wt(p: &str, l: &str) -> WorkTypeId {
    WorkTypeId::namespaced(p, l)
}

fn mini() -> Pack {
    load_pack(&fixture("mini")).unwrap()
}

fn other() -> Pack {
    load_pack(&fixture("other")).unwrap()
}

fn issues(p: &Pack) -> Vec<String> {
    validate(p, &vocab())
        .unwrap_err()
        .into_iter()
        .map(|i| format!("{}|{}", i.file, i.message))
        .collect()
}

fn hazard(tag: &str, horizontal: f64, floors_down: u32) -> HazardDef {
    HazardDef {
        tag: HazardTag::new(tag),
        reach: Reach {
            horizontal,
            floors_down,
            ..Reach::default()
        },
        verdict: MatrixVerdict::Allowed,
    }
}

#[test]
fn valid_packs_pass() {
    validate(&mini(), &vocab()).unwrap();
    validate(&other(), &vocab()).unwrap();
}

#[test]
fn matrix_lookup_symmetric_and_self() {
    let set = PackSet::new(vec![mini()], &vocab(), vec![]).unwrap();
    let (a, b) = (wt("mini", "a"), wt("mini", "b"));
    assert!(matches!(
        set.matrix(&b, &a),
        MatrixLookup::Rule(MatrixVerdict::Conditional { .. })
    ));
    assert_eq!(set.matrix(&a, &b), set.matrix(&b, &a));
    assert_eq!(
        set.matrix(&a, &a),
        MatrixLookup::Rule(&MatrixVerdict::Allowed)
    );
    assert_eq!(
        set.matrix(&b, &b),
        MatrixLookup::Rule(&MatrixVerdict::Forbidden)
    );
    assert_eq!(set.matrix(&a, &wt("mini", "zzz")), MatrixLookup::Unknown);
}

#[test]
fn incomplete_matrix_is_error() {
    let pack = load_pack(&fixture("mini_incomplete")).unwrap();
    let found = issues(&pack);
    assert!(
        found
            .iter()
            .any(|m| m.starts_with("matrix.toml|") && m.matches("mini/b").count() == 2)
    );
}

#[test]
fn duplicate_rule_is_error() {
    let mut p = mini();
    p.matrix.push(MatrixRule {
        a: wt("mini", "b"),
        b: wt("mini", "a"),
        verdict: MatrixVerdict::Forbidden,
    });
    assert!(issues(&p).iter().any(|m| m.contains("duplicate")));
}

#[test]
fn unknown_hazard_tag_is_error() {
    let mut p = mini();
    p.work_types[0].sensitive_to.insert(HazardTag::new("nope"));
    p.work_types[0].creates.insert(HazardTag::new("other:x"));
    let found = issues(&p);
    assert!(found.iter().any(|m| m.contains("\"nope\"")));
    // namespaced for a different pack is invalid
    assert!(found.iter().any(|m| m.contains("\"other:x\"")));
}

#[test]
fn own_namespaced_tag_is_valid() {
    let mut p = mini();
    p.hazards.push(hazard("mini:custom", 1.0, 0));
    p.work_types[0]
        .creates
        .insert(HazardTag::new("mini:custom"));
    validate(&p, &vocab()).unwrap();
}

#[test]
fn created_hazard_without_def_is_error() {
    let mut p = mini();
    p.hazards.retain(|h| h.tag.as_str() != "y-hazard");
    let found = issues(&p);
    assert!(
        found
            .iter()
            .any(|m| m.starts_with("work_types.toml|") && m.contains("y-hazard"))
    );
}

#[test]
fn bad_reach_is_error() {
    for bad in [-1.0, f64::NAN, f64::INFINITY] {
        let mut p = mini();
        p.hazards[1].reach.up = bad;
        let found = issues(&p);
        assert!(
            found
                .iter()
                .any(|m| m.starts_with("hazards.toml|") && m.contains("y-hazard"))
        );
    }
}

#[test]
fn unknown_references_and_zero_duration_are_errors() {
    let mut p = mini();
    p.permit_types[0].work_type = wt("mini", "ghost");
    p.permit_types[1].max_duration_hours = 0;
    p.roles.clear();
    p.controls.clear();
    let found = issues(&p).join("\n");
    assert!(found.contains("permit_types.toml|permit type \"permit-a\": unknown work type"));
    assert!(found.contains("max_duration_hours"));
    assert!(found.contains("unknown role"));
    assert!(found.contains("matrix.toml|rule (mini/a, mini/b): control kind \"fire-watch\""));
}

#[test]
fn cross_pack_lookup() {
    let (a, c) = (wt("mini", "a"), wt("other", "c"));
    let set = PackSet::new(vec![mini(), other()], &vocab(), vec![]).unwrap();
    assert_eq!(set.matrix(&a, &c), MatrixLookup::CrossPackUnspecified);

    let rule = MatrixRule {
        a: a.clone(),
        b: c.clone(),
        verdict: MatrixVerdict::Forbidden,
    };
    let set = PackSet::new(vec![mini(), other()], &vocab(), vec![rule]).unwrap();
    assert_eq!(
        set.matrix(&c, &a),
        MatrixLookup::Rule(&MatrixVerdict::Forbidden)
    );
}

#[test]
fn set_rejects_bad_cross_rules_and_duplicate_packs() {
    let same = MatrixRule {
        a: wt("mini", "a"),
        b: wt("mini", "b"),
        verdict: MatrixVerdict::Allowed,
    };
    assert!(PackSet::new(vec![mini()], &vocab(), vec![same]).is_err());
    let unknown = MatrixRule {
        a: wt("mini", "a"),
        b: wt("other", "zz"),
        verdict: MatrixVerdict::Allowed,
    };
    assert!(PackSet::new(vec![mini(), other()], &vocab(), vec![unknown]).is_err());
    assert!(PackSet::new(vec![mini(), mini()], &vocab(), vec![]).is_err());
    assert!(
        PackSet::new(
            vec![load_pack(&fixture("mini_incomplete")).unwrap()],
            &vocab(),
            vec![]
        )
        .is_err()
    );
}

#[test]
fn hazard_merge_takes_max_reach() {
    let mut v = vocab();
    v.tags.insert(HazardTag::new("sparks"));
    let mut p1 = mini();
    p1.hazards.push(hazard("sparks", 11.0, 0));
    let mut p2 = other();
    p2.hazards.push(hazard("sparks", 15.0, 1));
    let set = PackSet::new(vec![p1, p2], &v, vec![]).unwrap();
    let h = set.hazard(&HazardTag::new("sparks")).unwrap();
    assert_eq!(h.reach.horizontal, 15.0);
    assert_eq!(h.reach.floors_down, 1);
    assert!(set.hazard(&HazardTag::new("absent")).is_none());
}

#[test]
fn hazard_merge_takes_most_restrictive_verdict() {
    let fw = || Control {
        kind: ControlKindId::new("fire-watch"),
        params: Default::default(),
    };
    let mut p2 = other();
    // x-hazard: mini = Conditional{fire-watch}; other = Allowed -> Conditional.
    p2.hazards.push(hazard("x-hazard", 0.0, 0));
    let set = PackSet::new(vec![mini(), p2.clone()], &vocab(), vec![]).unwrap();
    let h = set.hazard(&HazardTag::new("x-hazard")).unwrap();
    assert_eq!(
        h.verdict,
        MatrixVerdict::Conditional {
            controls: [fw()].into()
        }
    );
    assert_eq!(h.reach.horizontal, 5.0);
    assert_eq!(h.reach.floors_up, 1);
    // y-hazard: other Forbidden beats mini Forbidden/Allowed; set one Forbidden.
    p2.hazards[0].verdict = MatrixVerdict::Forbidden;
    let set = PackSet::new(vec![mini(), p2], &vocab(), vec![]).unwrap();
    assert_eq!(
        set.hazard(&HazardTag::new("x-hazard")).unwrap().verdict,
        MatrixVerdict::Conditional {
            controls: [fw()].into()
        }
    );
    assert_eq!(
        set.hazard(&HazardTag::new("y-hazard")).unwrap().verdict,
        MatrixVerdict::Forbidden
    );
}

#[test]
fn lookups_work_type_control_permit_refs() {
    let set = PackSet::new(vec![mini(), other()], &vocab(), vec![]).unwrap();
    assert!(set.work_type(&wt("other", "c")).is_some());
    assert!(set.work_type(&wt("other", "a")).is_none());
    assert!(set.control(&ControlKindId::new("fire-watch")).is_some());
    let (r, pt) = set.permit_type("other/permit-c").unwrap();
    assert_eq!(r.id, "other");
    assert_eq!(pt.id, "permit-c");
    assert!(set.permit_type("permit-c").is_none());
    assert!(set.permit_type("mini/permit-c").is_none());
    let ids: Vec<_> = set.refs().into_iter().map(|r| r.id).collect();
    assert_eq!(ids, ["mini", "other"]);
}

#[test]
fn cross_rule_with_undefined_control_kind_is_error() {
    let ghost = Control {
        kind: ControlKindId::new("ghost-control"),
        params: Default::default(),
    };
    let rule = MatrixRule {
        a: wt("mini", "a"),
        b: wt("other", "c"),
        verdict: MatrixVerdict::Conditional {
            controls: [ghost].into(),
        },
    };
    let errs = PackSet::new(vec![mini(), other()], &vocab(), vec![rule]).unwrap_err();
    assert!(errs.iter().any(|i| i.file == "cross-matrix"
        && i.message.contains("ghost-control")
        && i.message.contains("mini/a")
        && i.message.contains("other/c")));
}

fn issue_list(r: Result<(), Vec<permo_pack::PackIssue>>) -> Vec<String> {
    r.unwrap_err()
        .into_iter()
        .map(|i| format!("{}|{}", i.file, i.message))
        .collect()
}

#[test]
fn sr_pck_001_duplicate_ids_within_a_pack_are_errors() {
    let pack = load_pack(&fixture("mini_duplicates")).unwrap();
    let found = issues(&pack);
    let has = |file: &str, id: &str| {
        found.iter().any(|m| {
            m.starts_with(&format!("{file}|")) && m.contains("duplicate") && m.contains(id)
        })
    };
    assert!(has("work_types.toml", "\"mini/a\""), "{found:#?}");
    assert!(has("hazards.toml", "\"x-hazard\""), "{found:#?}");
    assert!(has("controls.toml", "\"fire-watch\""), "{found:#?}");
    assert!(has("roles.toml", "\"supervisor\""), "{found:#?}");
    assert!(has("permit_types.toml", "\"permit-a\""), "{found:#?}");
    assert!(PackSet::new(vec![pack], &vocab(), vec![]).is_err());
}

#[test]
fn identical_shared_control_kind_accepted() {
    let mut p2 = other();
    p2.controls = mini().controls;
    let set = PackSet::new(vec![mini(), p2], &vocab(), vec![]).unwrap();
    let def = set.control(&ControlKindId::new("fire-watch")).unwrap();
    assert_eq!(def, &mini().controls[0]);
}

#[test]
fn sr_pck_001_differing_shared_control_kind_rejected() {
    let mut p2 = other();
    p2.controls = mini().controls;
    p2.controls[0].valid_for_minutes = Some(120);
    let errs = PackSet::new(vec![mini(), p2], &vocab(), vec![]).unwrap_err();
    assert!(
        errs.iter().any(|i| i.message.contains("\"fire-watch\"")
            && i.message.contains("\"mini\"")
            && i.message.contains("\"other\"")
            && i.message.contains("valid_for_minutes")),
        "{errs:#?}"
    );
}

#[test]
fn sr_pck_002_conditional_without_controls_is_error() {
    let pack = load_pack(&fixture("mini_empty_conditional")).unwrap();
    let found = issues(&pack);
    assert!(
        found.iter().any(|m| m.starts_with("matrix.toml|")
            && m.contains("rule (mini/a, mini/b)")
            && m.contains("no controls")),
        "{found:#?}"
    );
    assert!(
        found.iter().any(|m| m.starts_with("hazards.toml|")
            && m.contains("\"x-hazard\"")
            && m.contains("no controls")),
        "{found:#?}"
    );

    let empty = MatrixRule {
        a: wt("mini", "a"),
        b: wt("other", "c"),
        verdict: MatrixVerdict::Conditional {
            controls: Default::default(),
        },
    };
    let errs = PackSet::new(vec![mini(), other()], &vocab(), vec![empty]).unwrap_err();
    assert!(
        errs.iter()
            .any(|i| i.file == "cross-matrix" && i.message.contains("no controls")),
        "{errs:#?}"
    );
}

#[test]
fn sr_pck_003_area_closed_hazard_must_be_forbidden() {
    let fw = Control {
        kind: ControlKindId::new("fire-watch"),
        params: Default::default(),
    };
    for verdict in [
        MatrixVerdict::Allowed,
        MatrixVerdict::Conditional {
            controls: [fw].into(),
        },
    ] {
        let mut p = mini();
        let mut h = hazard("area-closed", 0.0, 0);
        h.verdict = verdict;
        p.hazards.push(h);
        let found = issue_list(validate(&p, &vocab()));
        assert!(
            found.iter().any(|m| m.starts_with("hazards.toml|")
                && m.contains("area-closed")
                && m.contains("forbidden")),
            "{found:#?}"
        );
    }
    let mut p = mini();
    let mut h = hazard("area-closed", 0.0, 0);
    h.verdict = MatrixVerdict::Forbidden;
    p.hazards.push(h);
    validate(&p, &vocab()).unwrap();
}
