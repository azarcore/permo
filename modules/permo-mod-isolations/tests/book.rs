#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use std::collections::{BTreeMap, BTreeSet};

use permo_core::{
    ActorId, CertificateId, Need, PermitId, PointId, SiteId, SpaceId, SystemId, SystemNeed,
    Timestamp,
};
use permo_mod_isolations::{
    CertificateState, IsolationBook, IsolationError, IsolationGateError, IsolationPoint, System,
};
use permo_mod_zones::{SiteModel, Space};
use permo_spatial::{Aabb, Shape, Vec3};

fn ts(h: i64) -> Timestamp {
    chrono::DateTime::from_timestamp(1_800_000_000 + h * 3600, 0).unwrap()
}

fn space(id: &str) -> Space {
    Space {
        id: SpaceId::new(id),
        name: id.to_string(),
        parent: None,
        shape: Shape::Box(Aabb {
            min: Vec3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Vec3 {
                x: 1.0,
                y: 1.0,
                z: 1.0,
            },
        }),
        level: false,
        tags: BTreeSet::new(),
    }
}

fn model() -> SiteModel {
    SiteModel {
        site: SiteId::new("s1"),
        name: "Site".into(),
        spaces: ["plant-room", "riser"]
            .into_iter()
            .map(|id| (SpaceId::new(id), space(id)))
            .collect(),
    }
}

fn point(id: &str, space: &str) -> IsolationPoint {
    IsolationPoint {
        id: PointId::new(id),
        name: id.to_string(),
        space: SpaceId::new(space),
        method: "Open breaker, lock and tag".into(),
    }
}

fn system(id: &str, points: &[&str]) -> System {
    System {
        id: SystemId::new(id),
        name: format!("System {id}"),
        kind: "electrical".into(),
        serves: vec![SpaceId::new("plant-room")],
        points: points.iter().map(|p| point(p, "riser")).collect(),
        retired: false,
    }
}

fn sid(id: &str) -> SystemId {
    SystemId::new(id)
}
fn cid(id: &str) -> CertificateId {
    CertificateId::new(id)
}
fn pid(id: &str) -> PointId {
    PointId::new(id)
}
fn permit(id: &str) -> PermitId {
    PermitId::new(id)
}
fn alice() -> ActorId {
    ActorId::new("alice")
}

/// A book with systems `hvac` (points p1, p2) and `pump` (point q1).
fn book() -> IsolationBook {
    let mut b = IsolationBook::default();
    b.define_system(system("hvac", &["p1", "p2"]), &model())
        .unwrap();
    b.define_system(system("pump", &["q1"]), &model()).unwrap();
    b
}

fn cert<'a>(b: &'a IsolationBook, id: &str) -> &'a permo_mod_isolations::Certificate {
    b.certificates().find(|c| c.id == cid(id)).unwrap()
}

/// Plans `c` over `hvac` and locks every point.
fn applied(b: &mut IsolationBook, c: &str) {
    b.plan(cid(c), vec![sid("hvac")]).unwrap();
    b.lock_point(&cid(c), &sid("hvac"), &pid("p1"), &alice(), ts(0))
        .unwrap();
    b.lock_point(&cid(c), &sid("hvac"), &pid("p2"), &alice(), ts(0))
        .unwrap();
}

fn verified(b: &mut IsolationBook, c: &str) {
    applied(b, c);
    b.verify(&cid(c), &alice(), ts(1)).unwrap();
}

fn isolated(id: &str) -> SystemNeed {
    SystemNeed {
        system: sid(id),
        need: Need::Isolated,
    }
}

#[test]
fn lock_all_points_applies() {
    let mut b = book();
    b.plan(cid("c1"), vec![sid("hvac")]).unwrap();
    assert_eq!(cert(&b, "c1").state, CertificateState::Draft);
    assert_eq!(cert(&b, "c1").points.len(), 2);
    b.lock_point(&cid("c1"), &sid("hvac"), &pid("p1"), &alice(), ts(0))
        .unwrap();
    assert_eq!(cert(&b, "c1").state, CertificateState::Draft);
    // Locking the same point twice is refused.
    assert!(matches!(
        b.lock_point(&cid("c1"), &sid("hvac"), &pid("p1"), &alice(), ts(0)),
        Err(IsolationError::CertificateState { .. })
    ));
    // A point that is not on the certificate.
    assert!(matches!(
        b.lock_point(&cid("c1"), &sid("pump"), &pid("q1"), &alice(), ts(0)),
        Err(IsolationError::UnknownPoint { .. })
    ));
    assert!(matches!(
        b.lock_point(&cid("c1"), &sid("hvac"), &pid("nope"), &alice(), ts(0)),
        Err(IsolationError::UnknownPoint { .. })
    ));
    b.lock_point(&cid("c1"), &sid("hvac"), &pid("p2"), &alice(), ts(2))
        .unwrap();
    let c = cert(&b, "c1");
    assert_eq!(c.state, CertificateState::Applied);
    let p2 = c.points.iter().find(|p| p.point == pid("p2")).unwrap();
    assert_eq!(p2.locked_by, Some(alice()));
    assert_eq!(p2.locked_at, Some(ts(2)));
    // No more locking once Applied.
    assert!(matches!(
        b.lock_point(&cid("c1"), &sid("hvac"), &pid("p1"), &alice(), ts(0)),
        Err(IsolationError::CertificateState { .. })
    ));
    assert!(matches!(
        b.lock_point(&cid("zz"), &sid("hvac"), &pid("p1"), &alice(), ts(0)),
        Err(IsolationError::UnknownCertificate(_))
    ));
}

#[test]
fn plan_validates_input() {
    let mut b = book();
    assert!(matches!(
        b.plan(cid("c1"), vec![]),
        Err(IsolationError::NoSystems(_))
    ));
    assert!(matches!(
        b.plan(cid("c1"), vec![sid("ghost")]),
        Err(IsolationError::UnknownSystem(_))
    ));
    assert!(matches!(
        b.plan(cid("c1"), vec![sid("hvac"), sid("hvac")]),
        Err(IsolationError::DuplicateSystem(_))
    ));
    assert!(matches!(
        b.plan(cid("c:1"), vec![sid("hvac")]),
        Err(IsolationError::InvalidId(_))
    ));
    b.plan(cid("c1"), vec![sid("hvac")]).unwrap();
    assert!(matches!(
        b.plan(cid("c1"), vec![sid("pump")]),
        Err(IsolationError::DuplicateCertificate(_))
    ));
    b.retire_system(&sid("pump")).unwrap();
    assert!(matches!(
        b.plan(cid("c2"), vec![sid("pump")]),
        Err(IsolationError::SystemRetired(_))
    ));
    assert_eq!(b.certificates().count(), 1);
}

#[test]
fn verify_requires_applied() {
    let mut b = book();
    b.plan(cid("c1"), vec![sid("hvac")]).unwrap();
    assert!(matches!(
        b.verify(&cid("c1"), &alice(), ts(1)),
        Err(IsolationError::CertificateState { .. })
    ));
    applied(&mut b, "c2");
    b.verify(&cid("c2"), &alice(), ts(3)).unwrap();
    let c = cert(&b, "c2");
    assert_eq!(c.state, CertificateState::Verified);
    assert_eq!(c.verified_by, Some(alice()));
    assert_eq!(c.verified_at, Some(ts(3)));
    assert!(matches!(
        b.verify(&cid("c2"), &alice(), ts(3)),
        Err(IsolationError::CertificateState { .. })
    ));
}

#[test]
fn join_requires_verified_and_cover() {
    let mut b = book();
    applied(&mut b, "c1");
    assert!(matches!(
        b.join(&cid("c1"), &permit("w1"), &[sid("hvac")]),
        Err(IsolationError::CertificateState { .. })
    ));
    b.verify(&cid("c1"), &alice(), ts(1)).unwrap();
    assert!(matches!(
        b.join(&cid("c1"), &permit("w1"), &[sid("pump")]),
        Err(IsolationError::NotCovered { .. })
    ));
    assert!(matches!(
        b.join(&cid("c1"), &permit("w1"), &[]),
        Err(IsolationError::NotCovered { .. })
    ));
    b.join(&cid("c1"), &permit("w1"), &[sid("pump"), sid("hvac")])
        .unwrap();
    assert!(cert(&b, "c1").joined.contains(&permit("w1")));
    b.leave(&cid("c1"), &permit("w1")).unwrap();
    assert!(cert(&b, "c1").joined.is_empty());
    assert!(matches!(
        b.leave(&cid("c1"), &permit("w1")),
        Err(IsolationError::NotJoined { .. })
    ));
}

#[test]
fn remove_refused_while_joined() {
    let mut b = book();
    verified(&mut b, "c1");
    b.join(&cid("c1"), &permit("w1"), &[sid("hvac")]).unwrap();
    match b.remove(&cid("c1")) {
        Err(IsolationError::PermitsJoined { permits, .. }) => {
            assert_eq!(permits, vec![permit("w1")]);
        }
        other => panic!("expected PermitsJoined, got {other:?}"),
    }
    assert_eq!(b.leave_all(&permit("w1")), vec![cid("c1")]);
    b.remove(&cid("c1")).unwrap();
    assert_eq!(cert(&b, "c1").state, CertificateState::Removed);
    assert!(b.held().is_empty());
    assert!(matches!(
        b.remove(&cid("c1")),
        Err(IsolationError::CertificateState { .. })
    ));
}

#[test]
fn lost_returns_joined_and_still_holds() {
    let mut b = book();
    verified(&mut b, "c1");
    b.join(&cid("c1"), &permit("w1"), &[sid("hvac")]).unwrap();
    b.join(&cid("c1"), &permit("w2"), &[sid("hvac")]).unwrap();
    let joined = b
        .report_lost(&cid("c1"), "breaker found closed".into(), &alice(), ts(5))
        .unwrap();
    assert_eq!(joined, BTreeSet::from([permit("w1"), permit("w2")]));
    let c = cert(&b, "c1");
    assert_eq!(
        c.state,
        CertificateState::Lost {
            reason: "breaker found closed".into(),
            by: alice(),
            at: ts(5),
        }
    );
    assert_eq!(c.joined.len(), 2);
    assert_eq!(b.held(), BTreeMap::from([(sid("hvac"), vec![cid("c1")])]));
    // Already Lost: a no-op that keeps the first report and returns the
    // joined permits again.
    assert_eq!(
        b.report_lost(&cid("c1"), "again".into(), &ActorId::new("bob"), ts(6))
            .unwrap(),
        BTreeSet::from([permit("w1"), permit("w2")])
    );
    assert_eq!(
        cert(&b, "c1").state,
        CertificateState::Lost {
            reason: "breaker found closed".into(),
            by: alice(),
            at: ts(5),
        }
    );
    // Leaving and removing a Lost certificate.
    b.leave_all(&permit("w1"));
    b.leave_all(&permit("w2"));
    b.remove(&cid("c1")).unwrap();
    assert_eq!(
        b.report_lost(&cid("c1"), "x".into(), &alice(), ts(6)),
        Ok(BTreeSet::new())
    );
    assert_eq!(cert(&b, "c1").state, CertificateState::Removed);
    // A Draft with no lock holds nothing: an accepted no-op, still Draft.
    b.plan(cid("c2"), vec![sid("hvac")]).unwrap();
    assert_eq!(
        b.report_lost(&cid("c2"), "x".into(), &alice(), ts(6)),
        Ok(BTreeSet::new())
    );
    assert_eq!(cert(&b, "c2").state, CertificateState::Draft);
    // A partly locked Draft holds, so it can be lost.
    b.lock_point(&cid("c2"), &sid("hvac"), &pid("p1"), &alice(), ts(6))
        .unwrap();
    assert!(
        b.report_lost(&cid("c2"), "x".into(), &alice(), ts(7))
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        b.report_lost(&cid("zz"), "x".into(), &alice(), ts(7)),
        Err(IsolationError::UnknownCertificate(_))
    ));
}

#[test]
fn two_certificates_may_hold_one_system() {
    let mut b = book();
    verified(&mut b, "c2");
    b.report_lost(&cid("c2"), "lost".into(), &alice(), ts(2))
        .unwrap();
    verified(&mut b, "c1");
    b.plan(cid("c3"), vec![sid("hvac"), sid("pump")]).unwrap();
    b.lock_point(&cid("c3"), &sid("pump"), &pid("q1"), &alice(), ts(2))
        .unwrap();
    assert_eq!(
        b.held(),
        BTreeMap::from([
            (sid("hvac"), vec![cid("c1"), cid("c2"), cid("c3")]),
            (sid("pump"), vec![cid("c3")]),
        ])
    );
}

#[test]
fn define_system_refused_while_held() {
    let mut b = book();
    // A Draft certificate covering the system already blocks a redefinition:
    // it snapshotted the points.
    b.plan(cid("c1"), vec![sid("hvac")]).unwrap();
    assert!(matches!(
        b.define_system(system("hvac", &["p9"]), &model()),
        Err(IsolationError::SystemHeld(_))
    ));
    // Retiring is refused the same way, before any lock.
    assert!(matches!(
        b.retire_system(&sid("hvac")),
        Err(IsolationError::SystemHeld(_))
    ));
    b.lock_point(&cid("c1"), &sid("hvac"), &pid("p1"), &alice(), ts(0))
        .unwrap();
    assert!(matches!(
        b.define_system(system("hvac", &["p9"]), &model()),
        Err(IsolationError::SystemHeld(_))
    ));
    assert!(matches!(
        b.retire_system(&sid("hvac")),
        Err(IsolationError::SystemHeld(_))
    ));
    b.remove(&cid("c1")).unwrap();
    b.define_system(system("hvac", &["p9"]), &model()).unwrap();
    let hvac = b.systems().find(|s| s.id == sid("hvac")).unwrap();
    assert_eq!(hvac.points[0].id, pid("p9"));
    b.retire_system(&sid("hvac")).unwrap();
    assert!(b.systems().find(|s| s.id == sid("hvac")).unwrap().retired);
    assert!(matches!(
        b.retire_system(&sid("hvac")),
        Err(IsolationError::SystemRetired(_))
    ));
    assert!(matches!(
        b.retire_system(&sid("ghost")),
        Err(IsolationError::UnknownSystem(_))
    ));
}

#[test]
fn remove_partial_draft_releases_hold() {
    let mut b = book();
    b.plan(cid("c1"), vec![sid("hvac")]).unwrap();
    assert!(b.held().is_empty(), "a Draft with no lock does not hold");
    b.lock_point(&cid("c1"), &sid("hvac"), &pid("p1"), &alice(), ts(0))
        .unwrap();
    assert_eq!(b.held(), BTreeMap::from([(sid("hvac"), vec![cid("c1")])]));
    b.remove(&cid("c1")).unwrap();
    assert!(b.held().is_empty());
    let c = cert(&b, "c1");
    assert_eq!(c.state, CertificateState::Removed);
    assert!(
        c.points
            .iter()
            .all(|p| p.locked_by.is_none() && p.locked_at.is_none())
    );
}

#[test]
fn system_points_must_be_in_site() {
    let mut b = IsolationBook::default();
    let mut s = system("hvac", &["p1"]);
    s.points[0].space = SpaceId::new("moon");
    assert!(matches!(
        b.define_system(s, &model()),
        Err(IsolationError::UnknownSpace { .. })
    ));
    let mut s = system("hvac", &["p1"]);
    s.serves = vec![SpaceId::new("moon")];
    assert!(matches!(
        b.define_system(s, &model()),
        Err(IsolationError::UnknownSpace { .. })
    ));
    assert!(matches!(
        b.define_system(system("hvac", &[]), &model()),
        Err(IsolationError::InvalidSystem { .. })
    ));
    let mut s = system("hvac", &["p1"]);
    s.serves.clear();
    assert!(matches!(
        b.define_system(s, &model()),
        Err(IsolationError::InvalidSystem { .. })
    ));
    assert!(matches!(
        b.define_system(system("hvac", &["p1", "p1"]), &model()),
        Err(IsolationError::InvalidSystem { .. })
    ));
    assert_eq!(b.systems().count(), 0);
}

#[test]
fn ids_must_be_plain() {
    let mut b = IsolationBook::default();
    for bad in ["", "a:b", "a,b"] {
        assert!(
            matches!(
                b.define_system(system(bad, &["p1"]), &model()),
                Err(IsolationError::InvalidId(_))
            ),
            "system id {bad:?}"
        );
        assert!(
            matches!(
                b.define_system(system("hvac", &[bad]), &model()),
                Err(IsolationError::InvalidId(_))
            ),
            "point id {bad:?}"
        );
    }
    let mut b = book();
    for bad in ["", "c:1", "c,1"] {
        assert!(matches!(
            b.plan(cid(bad), vec![sid("hvac")]),
            Err(IsolationError::InvalidId(_))
        ));
    }
    assert_eq!(b.systems().count(), 2);
}

#[test]
fn gate_passes_with_verified_joined() {
    let mut b = book();
    verified(&mut b, "c1");
    b.join(&cid("c1"), &permit("w1"), &[sid("hvac")]).unwrap();
    let live = SystemNeed {
        system: sid("pump"),
        need: Need::Live,
    };
    assert_eq!(b.gate(&permit("w1"), &[isolated("hvac"), live]), Ok(()));
    assert_eq!(b.gate(&permit("w9"), &[]), Ok(()));
}

#[test]
fn gate_names_missing_systems() {
    let mut b = book();
    verified(&mut b, "c1");
    // Verified but not joined, and pump not covered at all.
    assert_eq!(
        b.gate(&permit("w1"), &[isolated("pump"), isolated("hvac")]),
        Err(IsolationGateError::IsolationNotVerified {
            systems: vec![sid("hvac"), sid("pump")],
        })
    );
    b.join(&cid("c1"), &permit("w1"), &[sid("hvac")]).unwrap();
    assert_eq!(
        b.gate(&permit("w1"), &[isolated("pump"), isolated("hvac")]),
        Err(IsolationGateError::IsolationNotVerified {
            systems: vec![sid("pump")],
        })
    );
}

#[test]
fn gate_refuses_joined_lost() {
    let mut b = book();
    verified(&mut b, "c1");
    verified(&mut b, "c2");
    b.join(&cid("c1"), &permit("w1"), &[sid("hvac")]).unwrap();
    b.join(&cid("c2"), &permit("w1"), &[sid("hvac")]).unwrap();
    b.report_lost(&cid("c1"), "lost".into(), &alice(), ts(3))
        .unwrap();
    // c2 still covers hvac, but the permit is joined to a Lost certificate.
    assert_eq!(
        b.gate(&permit("w1"), &[isolated("hvac")]),
        Err(IsolationGateError::JoinedToLostIsolation {
            certificates: vec![cid("c1")],
        })
    );
    b.leave(&cid("c1"), &permit("w1")).unwrap();
    assert_eq!(b.gate(&permit("w1"), &[isolated("hvac")]), Ok(()));
}

#[test]
fn redefining_retired_system_revives_it() {
    let mut b = book();
    b.retire_system(&sid("pump")).unwrap();
    // The caller's `retired` flag is ignored: a defined system is active.
    let mut s = system("pump", &["q2"]);
    s.retired = true;
    b.define_system(s, &model()).unwrap();
    let pump = b.systems().find(|s| s.id == sid("pump")).unwrap();
    assert!(!pump.retired);
    assert_eq!(pump.points[0].id, pid("q2"));
    b.plan(cid("c1"), vec![sid("pump")]).unwrap();
}

/// Spec §5.2: a loss report is never refused for a known certificate. One
/// that holds nothing (Removed, or an unlocked Draft) is an accepted no-op.
#[test]
fn sr_iso_005_report_lost_on_certificate_holding_nothing_is_a_no_op() {
    let mut b = book();
    verified(&mut b, "c1");
    b.remove(&cid("c1")).unwrap();
    let before = b.clone();
    assert_eq!(
        b.report_lost(&cid("c1"), "x".into(), &alice(), ts(6)),
        Ok(BTreeSet::new())
    );
    assert_eq!(b, before);
    b.plan(cid("c2"), vec![sid("hvac")]).unwrap();
    let before = b.clone();
    assert_eq!(
        b.report_lost(&cid("c2"), "x".into(), &alice(), ts(7)),
        Ok(BTreeSet::new())
    );
    assert_eq!(b, before);
    assert!(b.held().is_empty());
}
