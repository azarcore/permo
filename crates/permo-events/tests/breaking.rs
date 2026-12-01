//! Breaking upgrades, run against the test-only engine `0.3.1-test`
//! (`--features test-seams`), which declares 0.2.0 and 0.3.0 breaking and
//! refuses all gas-line work (see `permo_runtime::test_variant`).
#![cfg(feature = "test-seams")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;
use std::path::Path;

use chrono::{TimeZone, Utc};
use permo_core::{ActorId, PermitId, Timestamp, WorkTypeId};
use permo_events::*;
use permo_pack::{load_pack_from_sources, read_pack_sources};
use sha2::Digest;

const ZERO_TWO: &str = include_str!("golden/zero_two_log.jsonl");
const ZERO_THREE: &str = include_str!("golden/zero_three_log.jsonl");
const GOLDEN_PACK: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/golden/facility-maintenance"
);

fn resolver() -> MemoryResolver {
    let s = read_pack_sources(Path::new(GOLDEN_PACK)).unwrap();
    let pack = load_pack_from_sources(&s).unwrap();
    let pin = PackPin {
        id: pack.manifest.id.clone(),
        version: pack.manifest.version.to_string(),
        content_hash: content_hash(&s),
    };
    MemoryResolver(BTreeMap::from([(pin, s)]))
}

fn at(h: u32, m: u32) -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 23, h, m, 0).unwrap()
}

/// The 0.3.0 day recorded by engine 0.3.0 (`zero_three_day` in
/// `tests/replay.rs`, which checks this file against a fresh run).
fn zero_three() -> Vec<EventBody> {
    ZERO_THREE.lines().map(|l| decode(l).unwrap()).collect()
}

fn state_of(state: &SiteState, id: &str) -> String {
    dto::state_name(&state.runtime.permits.get(&PermitId::new(id)).unwrap().state).to_string()
}

/// One stored event: payload, kind and chained hash (as the store keeps it).
struct Stored {
    payload: String,
    kind: String,
    recorded_at: Timestamp,
    hash: String,
}

fn chain(site: &str, bodies: &[EventBody]) -> Vec<Stored> {
    let mut prev = GENESIS_HASH.to_string();
    let mut out = Vec::new();
    for (i, body) in bodies.iter().enumerate() {
        let payload = encode(body).unwrap();
        let recorded_at = body.now().unwrap_or(at(6, 0));
        let hash = chain_hash(
            &prev,
            site,
            i as i64 + 1,
            body.kind(),
            SCHEMA_VERSION,
            recorded_at,
            &payload,
        );
        prev = hash.clone();
        out.push(Stored {
            payload,
            kind: body.kind().into(),
            recorded_at,
            hash,
        });
    }
    out
}

/// The store's checks before replay: every link re-hashes, every payload
/// decodes canonically. `Err(seq)` names the first broken event.
fn verify(site: &str, stored: &[Stored]) -> Result<Vec<EventBody>, i64> {
    let mut prev = GENESIS_HASH.to_string();
    let mut bodies = Vec::new();
    for (i, s) in stored.iter().enumerate() {
        let seq = i as i64 + 1;
        let hash = chain_hash(
            &prev,
            site,
            seq,
            &s.kind,
            SCHEMA_VERSION,
            s.recorded_at,
            &s.payload,
        );
        if hash != s.hash {
            return Err(seq);
        }
        bodies.push(decode(&s.payload).map_err(|_| seq)?);
        prev = hash;
    }
    Ok(bodies)
}

fn site_of(bodies: &[EventBody]) -> String {
    let EventBody::SiteCreated { site, .. } = &bodies[0] else {
        panic!("site_created");
    };
    site.clone()
}

#[test]
fn variant_history_declares_older_engines_breaking() {
    assert_eq!(ENGINE_VERSION, "0.3.1-test");
    assert_eq!(engine_replay("0.3.0"), Some(Replay::Breaking));
    assert_eq!(engine_replay("0.2.0"), Some(Replay::Breaking));
    assert_eq!(engine_replay("0.3.1-test"), Some(Replay::Current));
    let digest = hex::encode(sha2::Sha256::digest(ZERO_THREE.as_bytes()));
    // Captured from engine 0.3.0 (`zero_three_day`); must never change.
    assert_eq!(
        digest,
        "300a57f57018dab152fa084cdb4488ffb9b393ad361167c042926817ef718a49"
    );
}

#[test]
fn breaking_upgrade_applies_recorded_segment() {
    let bodies = zero_three();
    let state = replay(&bodies, &resolver()).unwrap();
    assert_eq!(state.effective_engine(), "0.3.0");
    assert!(state.needs_upgrade());
    assert_eq!(state.seq, bodies.len() as i64);
    assert_eq!(state.last_now, Some(at(11, 10)));
    // The state the 0.3.0 engine produced, rebuilt from effects only: the
    // gas permit 0.3.0 approved is still Active (no 0.3.1-test rule ran).
    assert_eq!(state_of(&state, "gas"), "active");
    assert_eq!(state_of(&state, "hot"), "requested");
    assert!(state.roles.has(&ActorId::new("ivan"), "issuer"));
    assert!(!state.roles.has(&ActorId::new("zed"), "requester"));
    assert!(
        state
            .runtime
            .site
            .activity(&permo_core::ActivityId::new("permit:gas"))
            .is_some()
    );
    assert!(state.runtime.closed_areas().is_empty());
    assert_eq!(
        state.packs,
        resolver().0.keys().cloned().collect::<Vec<_>>()
    );
    // Apply-as-recorded equals the same calls made one by one.
    let mut one_by_one = SiteState::create(&bodies[0], &resolver()).unwrap();
    for body in &bodies[1..] {
        let seq = one_by_one.seq + 1;
        one_by_one.apply_recorded(body, seq, &resolver()).unwrap();
    }
    assert!(one_by_one.same_state(&state));
    // Commands wait for the upgrade.
    let mut waiting = state.clone();
    let env = CommandEnvelope {
        actor: None,
        now: at(11, 20),
        command: Command::Tick,
    };
    assert!(matches!(
        waiting.execute(env, &resolver()),
        Err(CommandRejected::InvalidInput { .. })
    ));
}

#[test]
fn breaking_upgrade_suspends_refused_permit() {
    let resolver = resolver();
    let mut bodies = zero_three();
    let mut state = replay(&bodies, &resolver).unwrap();
    assert_eq!(state_of(&state, "gas"), "active");

    let up = state.upgrade(at(11, 15)).unwrap();
    let EventBody::EngineUpgraded {
        from, to, rechecks, ..
    } = &up
    else {
        panic!("{up:?}");
    };
    assert_eq!((from.as_str(), to.as_str()), ("0.3.0", "0.3.1-test"));
    let gas = rechecks
        .iter()
        .find(|r| r.activity == "permit:gas")
        .unwrap();
    assert_eq!(gas.decision.verdict, "red");
    assert!(
        gas.decision
            .reasons
            .iter()
            .any(|r| r.code == "constraint-failure:test-variant.no-gas-line-work"),
        "{gas:?}"
    );
    assert_eq!(state_of(&state, "gas"), "suspended_system");
    assert!(!state.needs_upgrade());
    bodies.push(up);

    // The site carries on under 0.3.1-test, recording effects.
    let env = CommandEnvelope {
        actor: Some(ActorId::new("alice")),
        now: at(11, 20),
        command: Command::Check {
            work_type: WorkTypeId::new("facility-maintenance/gas-line-work"),
            volume: permo_spatial::Shape::Box(permo_spatial::Aabb {
                min: permo_spatial::Vec3 {
                    x: 90.0,
                    y: 90.0,
                    z: 0.0,
                },
                max: permo_spatial::Vec3 {
                    x: 91.0,
                    y: 91.0,
                    z: 1.0,
                },
            }),
            window: permo_core::TimeWindow::new(at(12, 0), Some(at(13, 0))).unwrap(),
        },
    };
    let check = state.execute(env, &resolver).unwrap();
    let EventBody::CheckRecorded { decision, .. } = &check else {
        panic!("{check:?}");
    };
    assert_eq!(decision.verdict, "red");
    bodies.push(check);
    let tick = state
        .execute(
            CommandEnvelope {
                actor: None,
                now: at(11, 30),
                command: Command::Tick,
            },
            &resolver,
        )
        .unwrap();
    assert!(tick.effects().is_some());
    bodies.push(tick);

    // The whole log opens: 0.3.0 segment as recorded, the upgrade and the
    // 0.3.1-test segment re-executed.
    let reopened = replay(&bodies, &resolver).unwrap();
    assert!(reopened.same_state(&state));
    assert_eq!(state_of(&reopened, "gas"), "suspended_system");
    // Altered re-check results of the upgrade diverge.
    let up_at = bodies
        .iter()
        .position(|b| matches!(b, EventBody::EngineUpgraded { .. }))
        .unwrap();
    let mut tampered = bodies.clone();
    if let EventBody::EngineUpgraded { rechecks, .. } = &mut tampered[up_at] {
        rechecks.clear();
    }
    assert!(matches!(
        replay(&tampered, &resolver),
        Err(ReplayError::Divergence { .. })
    ));
}

fn inconsistent_at(result: Result<SiteState, ReplayError>) -> (i64, String) {
    match result {
        Err(ReplayError::Inconsistent { seq, reason }) => (seq, reason),
        Err(other) => panic!("expected Inconsistent, got {other:?}"),
        Ok(_) => panic!("expected Inconsistent, got a state"),
    }
}

#[test]
fn recorded_apply_refuses_tampering() {
    let resolver = resolver();
    let bodies = zero_three();
    let site = site_of(&bodies);
    let stored = chain(&site, &bodies);
    assert!(verify(&site, &stored).is_ok());

    let request = bodies
        .iter()
        .position(|b| {
            matches!(b, EventBody::PermitTransitioned { permit, transition: TransitionDto::Request, .. } if permit == "gas")
        })
        .unwrap();
    let seq = request as i64 + 1;
    let illegal = |body: &mut EventBody| {
        let effects = body.effects_mut().unwrap();
        let gas = effects.permits.iter_mut().find(|p| p.id == "gas").unwrap();
        // Draft -> Active is no lifecycle transition.
        gas.state = PermitStateRecord::Active;
    };

    // 1. A payload altered without re-hashing breaks the chain at that
    //    event, before any replay.
    let mut forged = bodies.clone();
    illegal(&mut forged[request]);
    let mut stored_forged = chain(&site, &bodies);
    stored_forged[request].payload = encode(&forged[request]).unwrap();
    assert_eq!(verify(&site, &stored_forged).err(), Some(seq));
    // Also a legal-looking edit (the decision recorded for the issue).
    let issue = bodies
        .iter()
        .position(|b| {
            matches!(b, EventBody::PermitTransitioned { permit, transition: TransitionDto::Issue, .. } if permit == "gas")
        })
        .unwrap();
    let mut edited = bodies[issue].clone();
    if let Some(e) = edited.effects_mut() {
        e.permits[0].decision = None;
    }
    let mut stored_edited = chain(&site, &bodies);
    stored_edited[issue].payload = encode(&edited).unwrap();
    assert_eq!(verify(&site, &stored_edited).err(), Some(issue as i64 + 1));

    // 2. Re-hashed throughout, the chain verifies, but the effects describe
    //    a transition illegal from the recorded state: Inconsistent.
    let rehashed = chain(&site, &forged);
    let reread = verify(&site, &rehashed).unwrap();
    let (at_seq, reason) = inconsistent_at(replay(&reread, &resolver));
    assert_eq!(at_seq, seq, "{reason}");
    assert_eq!(
        reason,
        "permit gas: requested -> active is not a lifecycle change"
    );

    // Other internally inconsistent forgeries are refused the same way.
    type Forge = Box<dyn Fn(&mut Vec<EventBody>)>;
    let forgeries: Vec<(&str, Forge)> = vec![
        (
            "unknown permit",
            Box::new(move |b: &mut Vec<EventBody>| {
                let e = b[request].effects_mut().unwrap();
                e.permits[0].id = "ghost".into();
            }),
        ),
        (
            "time backwards",
            Box::new(move |b: &mut Vec<EventBody>| {
                if let EventBody::PermitTransitioned { now, .. } = &mut b[request] {
                    *now = at(6, 0);
                }
            }),
        ),
        (
            "role not held",
            Box::new(move |b: &mut Vec<EventBody>| {
                let e = b[issue].effects_mut().unwrap();
                e.signer_role = Some("site-admin".into());
            }),
        ),
        (
            "revoke a role nobody holds",
            Box::new(|b: &mut Vec<EventBody>| {
                let i = b
                    .iter()
                    .position(|x| matches!(x, EventBody::RoleRevoked { .. }))
                    .unwrap();
                let e = b[i].effects_mut().unwrap();
                e.roles_revoked[0].actor = "nobody".into();
            }),
        ),
        (
            "packs changed without an activation",
            Box::new(move |b: &mut Vec<EventBody>| {
                let e = b[request].effects_mut().unwrap();
                e.packs.clear();
            }),
        ),
    ];
    for (what, forge) in forgeries {
        let mut forged = bodies.clone();
        forge(&mut forged);
        let reread = verify(&site, &chain(&site, &forged)).unwrap();
        let (_, reason) = inconsistent_at(replay(&reread, &resolver));
        let expected = match what {
            "unknown permit" => "permit ghost does not exist",
            "time backwards" => "is before the previous",
            "role not held" => "actor ivan does not hold role site-admin",
            "revoke a role nobody holds" => "revoked from nobody not as recorded",
            _ => "packs changed without an activation",
        };
        assert!(reason.contains(expected), "{what}: {reason}");
    }
}

#[test]
fn breaking_upgrade_over_log_without_effects_refused() {
    let bodies: Vec<EventBody> = ZERO_TWO.lines().map(|l| decode(l).unwrap()).collect();
    let (seq, reason) = inconsistent_at(replay(&bodies, &resolver()));
    assert_eq!(seq, 2);
    assert_eq!(reason, "breaking upgrade over a log without effects");
    // A 0.3.0 event stripped of its effects is refused the same way.
    let mut stripped = zero_three();
    if let EventBody::RoleGranted { effects, .. } = &mut stripped[3] {
        *effects = None;
    }
    let (seq, reason) = inconsistent_at(replay(&stripped, &resolver()));
    assert_eq!(seq, 4);
    assert_eq!(reason, "breaking upgrade over a log without effects");
}
