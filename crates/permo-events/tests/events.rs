#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use permo_core::{Decision, HazardTag, Reason, ReasonCode, TimeWindow, Verdict};
use permo_events::*;
use permo_pack::PackSources;
use permo_spatial::Shape;
use sha2::{Digest, Sha256};

fn ts(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

fn shape() -> Shape {
    serde_json::from_str(
        r#"{"type":"box","min":{"x":0.0,"y":0.0,"z":0.0},"max":{"x":1.5,"y":2.0,"z":3.0}}"#,
    )
    .unwrap()
}

fn window() -> WindowDto {
    WindowDto {
        start: ts("2026-11-23T08:00:00Z"),
        end: Some(ts("2026-11-23T16:00:00Z")),
    }
}

fn decision_dto() -> DecisionDto {
    DecisionDto {
        verdict: "conditional".into(),
        controls: vec![ControlDto {
            kind: "fire-watch".into(),
            params: BTreeMap::from([("minutes".to_string(), "30".to_string())]),
        }],
        reasons: vec![ReasonDto {
            code: "hazard:sparks".into(),
            source: "engine".into(),
            message: "m".into(),
            related: vec!["permit:p1".into()],
        }],
        evaluated_at: ts("2026-11-23T08:00:00.5Z"),
        packs: vec![PinRef {
            id: "facility".into(),
            version: "1.0.0".into(),
        }],
    }
}

fn pin() -> PackPin {
    PackPin {
        id: "facility".into(),
        version: "1.0.0".into(),
        content_hash: "ab".repeat(32),
    }
}

fn signature() -> SignatureDto {
    SignatureDto {
        statement_id: "fm-approve".into(),
        statement_version: 2,
        statement_hash: "cd".repeat(32),
        reauthenticated_at: ts("2026-11-23T08:59:00.123456789Z"),
    }
}

fn recheck() -> RecheckDto {
    RecheckDto {
        activity: "permit:p1".into(),
        decision: decision_dto(),
    }
}

fn all_bodies() -> Vec<EventBody> {
    let now = ts("2026-11-23T09:00:00Z");
    let ok = || OutcomeDto::Ok;
    vec![
        EventBody::SiteCreated {
            site: "demo".into(),
            engine_version: "0.1.0".into(),
            site_model_toml: "a = 1\n".into(),
            vocabulary_toml: "b = \"x\"\n".into(),
            packs: vec![pin()],
            admins: vec!["root".into()],
        },
        EventBody::PacksActivated {
            by: "root".into(),
            packs: vec![pin()],
            now,
            outcome: ok(),
            rechecks: vec![recheck()],
            signature: Some(signature()),
            effects: None,
        },
        EventBody::RoleGranted {
            by: "root".into(),
            actor: "alice".into(),
            role: "area-authority".into(),
            now,
            outcome: OutcomeDto::Error {
                error: "Forbidden".into(),
            },
            effects: None,
        },
        EventBody::RoleRevoked {
            by: "root".into(),
            actor: "alice".into(),
            role: "area-authority".into(),
            now,
            outcome: ok(),
            effects: None,
        },
        EventBody::AreaClosed {
            by: "root".into(),
            area: "closure:1".into(),
            label: "Spill".into(),
            volume: shape(),
            window: window(),
            now,
            outcome: ok(),
            rechecks: vec![recheck()],
            effects: None,
        },
        EventBody::AreaReopened {
            by: "root".into(),
            area: "closure:1".into(),
            now,
            outcome: ok(),
            rechecks: vec![],
            effects: None,
        },
        EventBody::PermitCreated {
            by: "alice".into(),
            permit: "p1".into(),
            permit_type: "hot-work".into(),
            holder: "bob".into(),
            volume: shape(),
            window: WindowDto {
                start: ts("2026-11-23T08:00:00Z"),
                end: None,
            },
            systems: vec![],
            now,
            outcome: OutcomeDto::State {
                state: "draft".into(),
            },
            effects: None,
        },
        EventBody::PermitTransitioned {
            by: "alice".into(),
            permit: "p1".into(),
            transition: TransitionDto::Handover { to: "ivan".into() },
            now,
            outcome: ok(),
            decision: Some(decision_dto()),
            rechecks: vec![],
            signature: Some(signature()),
            left: vec![],
            effects: None,
        },
        EventBody::PermitTransitioned {
            by: "ivan".into(),
            permit: "p1".into(),
            transition: TransitionDto::AcceptHandover,
            now,
            outcome: ok(),
            decision: None,
            rechecks: vec![],
            signature: Some(signature()),
            left: vec![],
            effects: None,
        },
        EventBody::PermitTransitioned {
            by: "alice".into(),
            permit: "p1".into(),
            transition: TransitionDto::WithdrawHandover,
            now,
            outcome: ok(),
            decision: None,
            rechecks: vec![],
            signature: Some(signature()),
            left: vec![],
            effects: None,
        },
        EventBody::PermitTransitioned {
            by: "alice".into(),
            permit: "p1".into(),
            transition: TransitionDto::Suspend {
                reason: "gas".into(),
            },
            now,
            outcome: ok(),
            decision: None,
            rechecks: vec![],
            signature: None,
            left: vec![],
            effects: None,
        },
        EventBody::ControlConfirmed {
            by: "fran".into(),
            permit: "p1".into(),
            control: "fire-watch".into(),
            now,
            outcome: ok(),
            signature: Some(signature()),
            effects: None,
        },
        EventBody::Ticked {
            now,
            changed: vec!["p1".into()],
            outcome: ok(),
            rechecks: vec![recheck()],
            effects: None,
        },
        EventBody::CheckRecorded {
            by: "alice".into(),
            work_type: "facility/hot-work".into(),
            volume: shape(),
            window: window(),
            now,
            decision: decision_dto(),
        },
    ]
}

#[test]
fn encode_decode_encode_is_identical() {
    for b in all_bodies() {
        let text = encode(&b).unwrap();
        let back = decode(&text).unwrap();
        assert_eq!(back, b);
        assert_eq!(encode(&back).unwrap(), text);
    }
}

#[test]
fn kind_matches_tag() {
    let bodies = all_bodies();
    for b in &bodies {
        let text = encode(b).unwrap();
        assert!(
            text.starts_with(&format!("{{\"kind\":\"{}\"", b.kind())),
            "{text}"
        );
    }
    assert_eq!(bodies[0].now(), None);
    assert!(bodies[1..].iter().all(|b| b.now().is_some()));
}

#[test]
fn window_dto_rejects_inverted() {
    let w = WindowDto {
        start: ts("2026-11-23T10:00:00Z"),
        end: Some(ts("2026-11-23T09:00:00Z")),
    };
    assert!(TimeWindow::try_from(w).is_err());
    assert!(TimeWindow::try_from(window()).is_ok());
}

#[test]
fn chain_hash_known_vector() {
    let at = ts("2026-11-23T08:00:00.123456Z");
    let got = chain_hash(GENESIS_HASH, "demo", 1, "site_created", 1, at, "{}");
    let input = format!(
        "{}\ndemo\n1\nsite_created\n1\n2026-11-23T08:00:00.123456Z\n{{}}",
        "0".repeat(64)
    );
    assert_eq!(GENESIS_HASH, "0".repeat(64));
    assert_eq!(got, hex::encode(Sha256::digest(input.as_bytes())));
    assert_eq!(got.len(), 64);
    assert!(got.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')));
}

#[test]
fn chain_hash_changes_with_any_field() {
    let at = ts("2026-11-23T08:00:00.123456Z");
    let base = chain_hash("p", "demo", 1, "k", 1, at, "{}");
    assert_ne!(base, chain_hash("q", "demo", 1, "k", 1, at, "{}"));
    assert_ne!(base, chain_hash("p", "demo2", 1, "k", 1, at, "{}"));
    assert_ne!(base, chain_hash("p", "demo", 2, "k", 1, at, "{}"));
    assert_ne!(base, chain_hash("p", "demo", 1, "k2", 1, at, "{}"));
    assert_ne!(base, chain_hash("p", "demo", 1, "k", 2, at, "{}"));
    let at2 = ts("2026-11-23T08:00:00.123457Z");
    assert_ne!(base, chain_hash("p", "demo", 1, "k", 1, at2, "{}"));
    assert_ne!(base, chain_hash("p", "demo", 1, "k", 1, at, "{ }"));
}

#[test]
fn truncate_micros_drops_nanos() {
    let t = ts("2026-11-23T08:00:00.123456789Z");
    assert_eq!(truncate_micros(t), ts("2026-11-23T08:00:00.123456Z"));
}

#[test]
fn content_hash_order_and_boundaries() {
    let a: PackSources = BTreeMap::from([("a".to_string(), "bc".to_string())]);
    let b: PackSources = BTreeMap::from([("ab".to_string(), "c".to_string())]);
    assert_ne!(content_hash(&a), content_hash(&b));
    let mut x = PackSources::new();
    x.insert("p.toml".into(), "1".into());
    x.insert("a.toml".into(), "2".into());
    let mut y = PackSources::new();
    y.insert("a.toml".into(), "2".into());
    y.insert("p.toml".into(), "1".into());
    assert_eq!(content_hash(&x), content_hash(&y));
}

#[test]
fn decision_dto_short_codes() {
    let reason = |code| Reason {
        code,
        source: "engine".into(),
        message: "m".into(),
        related: vec![],
    };
    let d = Decision {
        verdict: Verdict::Red,
        reasons: vec![
            reason(ReasonCode::HazardConflict {
                tag: HazardTag::new("sparks"),
            }),
            reason(ReasonCode::MatrixForbidden),
        ],
        evaluated_at: ts("2026-11-23T08:00:00Z"),
        packs: vec![],
    };
    let dto = DecisionDto::from(&d);
    assert_eq!(dto.verdict, "red");
    let codes: Vec<&str> = dto.reasons.iter().map(|r| r.code.as_str()).collect();
    assert_eq!(codes, ["hazard:sparks", "matrix:forbidden"]);
}

#[test]
fn decode_rejects_non_canonical_payloads() {
    let now = "2026-11-23T09:00:00Z";
    let vol = r#"{"type":"box","min":{"x":0.0,"y":0.0,"z":0.0},"max":{"x":1.5,"y":2.0,"z":3.0}}"#;
    let good_transition = format!(
        r#"{{"kind":"permit_transitioned","by":"a","permit":"p","transition":{{"name":"approve"}},"now":"{now}","outcome":{{"result":"ok"}},"decision":null,"rechecks":[],"signature":null}}"#
    );
    assert!(decode(&good_transition).is_ok());
    let good_area = format!(
        r#"{{"kind":"area_closed","by":"a","area":"c","label":"l","volume":{vol},"window":{{"start":"{now}","end":null}},"now":"{now}","outcome":{{"result":"ok"}},"rechecks":[]}}"#
    );
    assert!(decode(&good_area).is_ok());

    let bad = [
        good_transition.replace(r#"{"result":"ok"}"#, r#"{"result":"ok","x":1}"#),
        good_transition.replace(r#"{"name":"approve"}"#, r#"{"name":"approve","x":1}"#),
        good_area.replace(r#""type":"box","#, r#""type":"box","x":1,"#),
        good_transition.replace(r#""decision":null,"#, ""),
        good_transition.replace(r#","signature":null"#, ""),
        good_transition.replace(r#""by":"a","permit":"p","#, r#""permit":"p","by":"a","#),
    ];
    for payload in bad {
        assert!(decode(&payload).is_err(), "{payload}");
    }
    for b in all_bodies() {
        assert!(decode(&encode(&b).unwrap()).is_ok());
    }
}

#[test]
fn engine_newer_than_running_is_semver_for_unknown_versions_only() {
    use permo_events::{ENGINE_VERSION, engine_newer_than_running};
    assert!(!engine_newer_than_running(ENGINE_VERSION));
    assert!(engine_newer_than_running("99.0.0-test"));
    assert!(engine_newer_than_running("99.0.0"));
    // Corrupt, unparseable, older or equal-but-unknown: never "newer".
    for v in [
        "",
        "garbage",
        "0.1.0",
        "0.2.0",
        "0.0.0-other",
        "0.3.0-unknown",
        "1",
    ] {
        assert!(!engine_newer_than_running(v), "{v:?}");
    }
}
