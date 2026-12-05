#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use std::collections::BTreeSet;
use std::path::Path;

use permo_core::{
    ActivityId, HazardTag, ModuleId, Reason, ReasonCode, SiteId, SpaceId, TimeWindow, Timestamp,
    Verdict, WorkTypeId,
};
use permo_engine::{
    Activity, CheckRequest, Constraint, ConstraintError, ConstraintResult, Engine, EngineError,
    EvalContext, Site, SiteError,
};
use permo_pack::{PackSet, load_pack, load_vocabulary};
use permo_spatial::{Aabb, Level, LevelTable, Shape, Vec3};
use proptest::prelude::*;

const MINI: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../permo-pack/tests/fixtures/mini"
);
const VOCAB: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../permo-pack/tests/fixtures/vocabulary.toml"
);

fn packs() -> PackSet {
    let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
    let pack = load_pack(Path::new(MINI)).unwrap();
    PackSet::new(vec![pack], &vocab, vec![]).unwrap()
}

fn levels() -> LevelTable {
    LevelTable::new(
        (0..3)
            .map(|i| Level {
                space: SpaceId::new(format!("L{i}")),
                z_min: f64::from(i) * 4.0,
                z_max: f64::from(i + 1) * 4.0,
            })
            .collect(),
    )
    .unwrap()
}

fn site() -> Site {
    Site::new(SiteId::new("s1"), packs(), levels())
}

fn ts(h: i64) -> Timestamp {
    chrono::DateTime::from_timestamp(1_800_000_000 + h * 3600, 0).unwrap()
}

fn window(from_h: i64, to_h: i64) -> TimeWindow {
    TimeWindow::new(ts(from_h), Some(ts(to_h))).unwrap()
}

/// A 1 m box on level 0 starting at `x`.
fn cube(x: f64) -> Shape {
    Shape::Box(Aabb {
        min: Vec3 { x, y: 0.0, z: 0.0 },
        max: Vec3 {
            x: x + 1.0,
            y: 1.0,
            z: 1.0,
        },
    })
}

fn tags(ts: &[&str]) -> BTreeSet<HazardTag> {
    ts.iter().map(|t| HazardTag::new(*t)).collect()
}

fn activity(id: &str, x: f64, w: TimeWindow, creates: &[&str]) -> Activity {
    Activity {
        id: ActivityId::new(id),
        label: id.to_string(),
        work_type: None,
        volume: cube(x),
        window: w,
        creates: tags(creates),
        sensitive_to: tags(&[]),
        source: ModuleId::new("test"),
        gated: false,
        live_systems: Vec::new(),
    }
}

fn request(work_type: &str, x: f64) -> CheckRequest {
    CheckRequest {
        work_type: WorkTypeId::new(work_type),
        volume: cube(x),
        window: window(0, 4),
        exclude: None,
        live_systems: Vec::new(),
    }
}

struct Fixed {
    id: String,
    verdict: Verdict,
}

impl Constraint for Fixed {
    fn id(&self) -> &str {
        &self.id
    }
    fn evaluate(&self, _ctx: &EvalContext<'_>) -> Result<ConstraintResult, ConstraintError> {
        Ok(ConstraintResult {
            verdict: self.verdict.clone(),
            reasons: vec![Reason {
                code: ReasonCode::MatrixConditional,
                source: self.id.clone(),
                message: "fixed".into(),
                related: vec![],
            }],
        })
    }
}

fn fixed(id: &str, verdict: Verdict) -> Box<dyn Constraint> {
    Box::new(Fixed {
        id: id.into(),
        verdict,
    })
}

struct Failing;
impl Constraint for Failing {
    fn id(&self) -> &str {
        "failing"
    }
    fn evaluate(&self, _ctx: &EvalContext<'_>) -> Result<ConstraintResult, ConstraintError> {
        Err(ConstraintError {
            message: "boom".into(),
        })
    }
}

struct Panicking;
impl Constraint for Panicking {
    fn id(&self) -> &str {
        "panicking"
    }
    fn evaluate(&self, _ctx: &EvalContext<'_>) -> Result<ConstraintResult, ConstraintError> {
        panic!("intentional test panic")
    }
}

/// Reports the candidate ids it was given in a single reason.
struct Echo;
impl Constraint for Echo {
    fn id(&self) -> &str {
        "echo"
    }
    fn evaluate(&self, ctx: &EvalContext<'_>) -> Result<ConstraintResult, ConstraintError> {
        Ok(ConstraintResult {
            verdict: Verdict::Green,
            reasons: vec![Reason {
                code: ReasonCode::InvalidInput,
                source: "echo".into(),
                message: "candidates".into(),
                related: ctx
                    .candidates
                    .iter()
                    .map(|c| c.activity.id.clone())
                    .collect(),
            }],
        })
    }
}

fn echo_candidates(site: &Site, req: &CheckRequest) -> Vec<ActivityId> {
    let engine = Engine::new(vec![Box::new(Echo)]).unwrap();
    let d = engine.check(site, req, ts(0));
    assert_eq!(d.verdict, Verdict::Green, "{d:?}");
    d.reasons[0].related.clone()
}

fn green_engine() -> Engine {
    Engine::new(vec![fixed("ok", Verdict::Green)]).unwrap()
}

#[test]
fn sr_eng_004_unknown_work_type_is_red() {
    let d = green_engine().check(&site(), &request("mini/nope", 0.0), ts(0));
    assert!(d.verdict.is_red());
    assert_eq!(d.reasons.len(), 1);
    assert_eq!(d.reasons[0].code, ReasonCode::UnknownWorkType);
    assert_eq!(d.packs, packs().refs());
    assert_eq!(d.evaluated_at, ts(0));
}

#[test]
fn sr_eng_005_invalid_geometry_is_red() {
    let engine = green_engine();
    let s = site();
    let mut req = request("mini/a", 0.0);
    req.volume = Shape::Box(Aabb {
        min: Vec3 {
            x: 1.0,
            y: 0.0,
            z: 0.0,
        },
        max: Vec3 {
            x: 0.0,
            y: 1.0,
            z: 1.0,
        },
    });
    let d = engine.check(&s, &req, ts(0));
    assert!(d.verdict.is_red());
    assert_eq!(d.reasons[0].code, ReasonCode::InvalidInput);

    let mut req = request("mini/a", 0.0);
    req.volume = Shape::Sphere {
        center: Vec3 {
            x: f64::NAN,
            y: 0.0,
            z: 0.0,
        },
        radius: 1.0,
    };
    let d = engine.check(&s, &req, ts(0));
    assert!(d.verdict.is_red());
    assert_eq!(d.reasons[0].code, ReasonCode::InvalidInput);
}

#[test]
fn invalid_window_is_red() {
    let mut req = request("mini/a", 0.0);
    // Built without TimeWindow::new: end before start.
    req.window = TimeWindow {
        start: ts(4),
        end: Some(ts(0)),
    };
    let d = green_engine().check(&site(), &req, ts(0));
    assert!(d.verdict.is_red());
    assert_eq!(d.reasons[0].code, ReasonCode::InvalidInput);
}

#[test]
fn sr_eng_006_constraint_error_is_red() {
    let engine = Engine::new(vec![fixed("ok", Verdict::Green), Box::new(Failing)]).unwrap();
    let d = engine.check(&site(), &request("mini/a", 0.0), ts(0));
    assert!(d.verdict.is_red());
    assert!(d.reasons.iter().any(|r| r.code
        == ReasonCode::ConstraintFailure {
            constraint: "failing".into()
        }));
}

#[test]
fn sr_eng_007_constraint_panic_is_red() {
    let engine = Engine::new(vec![Box::new(Panicking), fixed("ok", Verdict::Green)]).unwrap();
    let d = engine.check(&site(), &request("mini/a", 0.0), ts(0));
    assert!(d.verdict.is_red());
    assert!(d.reasons.iter().any(|r| r.code
        == ReasonCode::ConstraintFailure {
            constraint: "panicking".into()
        }));
}

#[test]
fn sr_eng_008_engine_requires_a_constraint() {
    assert!(matches!(
        Engine::new(vec![]),
        Err(EngineError::NoConstraints)
    ));
}

#[test]
fn candidates_respect_time_and_space() {
    let mut s = site();
    // Overlaps the request in space and time.
    s.add_activity(activity("near", 0.5, window(1, 2), &[]))
        .unwrap();
    // Far away, no hazards.
    s.add_activity(activity("far", 50.0, window(0, 4), &[]))
        .unwrap();
    // Same place, earlier window (half-open: ends exactly at request start).
    s.add_activity(activity("earlier", 0.0, window(-2, 0), &[]))
        .unwrap();
    // Volume 4 m away from the request, but its x-hazard effect (reach 5 m)
    // covers the request volume; the request's own effects do not reach it.
    s.add_activity(activity("effect", 5.0, window(0, 4), &["x-hazard"]))
        .unwrap();
    // Request is mini/b: creates y-hazard with 2 m reach.
    let ids = echo_candidates(&s, &request("mini/b", 0.0));
    assert_eq!(
        ids,
        vec![ActivityId::new("effect"), ActivityId::new("near")]
    );
}

#[test]
fn request_effect_reaching_activity_makes_candidate() {
    let mut s = site();
    // mini/b's y-hazard reaches 2 m: the 1.5 m gap is covered, the 3 m gap is not.
    s.add_activity(activity("reached", 2.5, window(0, 4), &[]))
        .unwrap();
    s.add_activity(activity("unreached", 4.0, window(0, 4), &[]))
        .unwrap();
    let ids = echo_candidates(&s, &request("mini/b", 0.0));
    assert_eq!(ids, vec![ActivityId::new("reached")]);
}

#[test]
fn exclude_removes_self() {
    let mut s = site();
    s.add_activity(activity("self", 0.0, window(0, 4), &[]))
        .unwrap();
    s.add_activity(activity("other", 0.0, window(0, 4), &[]))
        .unwrap();
    let mut req = request("mini/a", 0.0);
    assert_eq!(
        echo_candidates(&s, &req),
        vec![ActivityId::new("other"), ActivityId::new("self")]
    );
    req.exclude = Some(ActivityId::new("self"));
    assert_eq!(echo_candidates(&s, &req), vec![ActivityId::new("other")]);
}

#[test]
fn verdicts_join_and_reasons_are_sorted() {
    let fw = permo_core::Control {
        kind: permo_core::ControlKindId::new("fire-watch"),
        params: Default::default(),
    };
    let engine = Engine::new(vec![
        fixed("zeta", Verdict::Conditional([fw.clone()].into())),
        fixed("alpha", Verdict::Green),
        Box::new(Echo),
    ])
    .unwrap();
    let d = engine.check(&site(), &request("mini/a", 0.0), ts(0));
    assert_eq!(d.verdict, Verdict::Conditional([fw].into()));
    let order: Vec<(&ReasonCode, &str)> = d
        .reasons
        .iter()
        .map(|r| (&r.code, r.source.as_str()))
        .collect();
    assert_eq!(
        order,
        vec![
            (&ReasonCode::InvalidInput, "echo"),
            (&ReasonCode::MatrixConditional, "alpha"),
            (&ReasonCode::MatrixConditional, "zeta"),
        ]
    );
    assert_eq!(d.packs, packs().refs());
}

#[test]
fn site_add_computes_effects_and_reach_bounds() {
    let mut s = site();
    s.add_activity(activity("a", 0.0, window(0, 4), &["x-hazard", "y-hazard"]))
        .unwrap();
    let ia = s.activity(&ActivityId::new("a")).unwrap();
    let effect_tags: Vec<&str> = ia.effects.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(effect_tags, ["x-hazard", "y-hazard"]);
    // x-hazard: 5 m horizontal, one floor up (level 0 top at 4 -> level 1 top at 8).
    assert_eq!(
        ia.reach_bounds,
        Aabb {
            min: Vec3 {
                x: -5.0,
                y: -5.0,
                z: 0.0
            },
            max: Vec3 {
                x: 6.0,
                y: 6.0,
                z: 8.0
            },
        }
    );
}

#[test]
fn site_rejects_bad_activities() {
    let mut s = site();
    s.add_activity(activity("a", 0.0, window(0, 4), &[]))
        .unwrap();
    assert!(matches!(
        s.add_activity(activity("a", 3.0, window(0, 4), &[])),
        Err(SiteError::DuplicateActivity(id)) if id == ActivityId::new("a")
    ));

    let mut bad_shape = activity("b", 0.0, window(0, 4), &[]);
    bad_shape.volume = Shape::Sphere {
        center: Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        radius: -1.0,
    };
    assert!(matches!(
        s.add_activity(bad_shape),
        Err(SiteError::InvalidGeometry(_))
    ));

    let mut bad_window = activity("c", 0.0, window(0, 4), &[]);
    bad_window.window = TimeWindow {
        start: ts(2),
        end: Some(ts(2)),
    };
    assert!(matches!(
        s.add_activity(bad_window),
        Err(SiteError::InvalidWindow)
    ));

    // `area-closed` is in the vocabulary but the mini pack has no def for it.
    assert!(matches!(
        s.add_activity(activity("d", 0.0, window(0, 4), &["area-closed"])),
        Err(SiteError::UnknownHazard(t)) if t == HazardTag::new("area-closed")
    ));

    for id in ["b", "c", "d"] {
        assert!(s.activity(&ActivityId::new(id)).is_none());
    }
}

#[test]
fn site_remove_drops_from_index() {
    let mut s = site();
    s.add_activity(activity("a", 0.0, window(0, 4), &[]))
        .unwrap();
    assert_eq!(
        echo_candidates(&s, &request("mini/a", 0.0)),
        vec![ActivityId::new("a")]
    );
    let removed = s.remove_activity(&ActivityId::new("a")).unwrap();
    assert_eq!(removed.id, ActivityId::new("a"));
    assert!(s.remove_activity(&ActivityId::new("a")).is_none());
    assert!(echo_candidates(&s, &request("mini/a", 0.0)).is_empty());
}

fn arb_verdict() -> impl Strategy<Value = Verdict> {
    let kinds = prop::sample::select(vec!["fire-watch", "gas-test", "barrier"]);
    prop_oneof![
        Just(Verdict::Green),
        prop::collection::btree_set(kinds, 0..=2).prop_map(|s| Verdict::Conditional(
            s.into_iter()
                .map(|k| permo_core::Control {
                    kind: permo_core::ControlKindId::new(k),
                    params: Default::default(),
                })
                .collect()
        )),
        Just(Verdict::Red),
    ]
}

fn engine_of(vs: &[Verdict]) -> Engine {
    Engine::new(
        vs.iter()
            .enumerate()
            .map(|(i, v)| fixed(&format!("c{i}"), v.clone()))
            .collect(),
    )
    .unwrap()
}

proptest! {
    #[test]
    fn sr_eng_009_adding_constraint_never_relaxes(
        base in prop::collection::vec(arb_verdict(), 1..5),
        extra in arb_verdict(),
    ) {
        let s = site();
        let req = request("mini/a", 0.0);
        let before = engine_of(&base).check(&s, &req, ts(0));
        let mut more = base.clone();
        more.push(extra);
        let after = engine_of(&more).check(&s, &req, ts(0));
        prop_assert!(after.verdict.rank() >= before.verdict.rank());
    }
}

/// Red whenever it sees any candidate.
struct RedOnCandidate;
impl Constraint for RedOnCandidate {
    fn id(&self) -> &str {
        "red-on-candidate"
    }
    fn evaluate(&self, ctx: &EvalContext<'_>) -> Result<ConstraintResult, ConstraintError> {
        Ok(ConstraintResult {
            verdict: if ctx.candidates.is_empty() {
                Verdict::Green
            } else {
                Verdict::Red
            },
            reasons: vec![],
        })
    }
}

fn gated(id: &str, x: f64) -> Activity {
    Activity {
        work_type: Some(WorkTypeId::new("mini/a")),
        gated: true,
        live_systems: Vec::new(),
        ..activity(id, x, window(0, 4), &[])
    }
}

fn aabb_at(x: f64) -> Aabb {
    Aabb {
        min: Vec3 { x, y: 0.0, z: 0.0 },
        max: Vec3 {
            x: x + 1.0,
            y: 1.0,
            z: 1.0,
        },
    }
}

#[test]
fn recheck_hits_only_affected_gated() {
    let mut s = site();
    s.add_activity(gated("g3", 200.0)).unwrap();
    s.add_activity(gated("g1", 0.0)).unwrap();
    s.add_activity(gated("g2", 100.0)).unwrap();
    // Not gated, same place as the change: must be ignored.
    s.add_activity(activity("plain", 0.0, window(0, 4), &[]))
        .unwrap();
    let out = green_engine().recheck_affected(&s, &aabb_at(0.5), ts(0));
    let ids: Vec<_> = out.iter().map(|o| o.activity.clone()).collect();
    assert_eq!(ids, vec![ActivityId::new("g1")]);
    assert_eq!(out[0].decision.verdict, Verdict::Green);
}

#[test]
fn recheck_excludes_self() {
    let mut s = site();
    s.add_activity(gated("g1", 0.0)).unwrap();
    let engine = Engine::new(vec![Box::new(RedOnCandidate)]).unwrap();
    let out = engine.recheck_all(&s, ts(0));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].decision.verdict, Verdict::Green, "{:?}", out[0]);
}

#[test]
fn recheck_all_covers_every_gated_sorted_and_sees_neighbours() {
    let mut s = site();
    s.add_activity(gated("g2", 100.0)).unwrap();
    s.add_activity(gated("g1", 0.0)).unwrap();
    s.add_activity(gated("g1b", 0.5)).unwrap();
    s.add_activity(activity("plain", 100.0, window(0, 4), &[]))
        .unwrap();
    let mut no_type = gated("g0", 300.0);
    no_type.work_type = None;
    s.add_activity(no_type).unwrap();
    let engine = Engine::new(vec![Box::new(RedOnCandidate)]).unwrap();
    let out = engine.recheck_all(&s, ts(0));
    let got: Vec<_> = out
        .iter()
        .map(|o| (o.activity.to_string(), o.decision.verdict.clone()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("g0".to_string(), Verdict::Red),
            ("g1".to_string(), Verdict::Red),
            ("g1b".to_string(), Verdict::Red),
            ("g2".to_string(), Verdict::Red),
        ]
    );
    // A gated activity without a work type cannot be checked: Red, not skipped.
    assert_eq!(out[0].decision.reasons.len(), 1);
    assert_eq!(out[0].decision.reasons[0].code, ReasonCode::InvalidInput);
}

fn at_min(h: i64, m: i64) -> Timestamp {
    ts(h) + chrono::Duration::minutes(m)
}

#[test]
fn sr_eng_010_ended_gated_activity_blocks_until_removed() {
    let mut s = site();
    // A gated (permit) activity over [0h, 2h); nobody has run an expiry tick.
    let mut g = gated("permit", 0.0);
    g.window = window(0, 2);
    s.add_activity(g).unwrap();
    // A plain (non-gated) activity that ended is not extended.
    let mut plain = activity("plain", 50.0, window(0, 2), &[]);
    plain.window = window(0, 2);
    s.add_activity(plain).unwrap();

    let engine = Engine::new(vec![Box::new(RedOnCandidate)]).unwrap();
    let later = TimeWindow::new(at_min(2, 5), Some(ts(3))).unwrap();
    let req = |x: f64| CheckRequest {
        work_type: WorkTypeId::new("mini/a"),
        volume: cube(x),
        window: later,
        exclude: None,
        live_systems: Vec::new(),
    };
    // Before the window ends the future request does not overlap it.
    assert_eq!(engine.check(&s, &req(0.0), ts(1)).verdict, Verdict::Green);
    // After it ends, the permit keeps blocking its area.
    let d = engine.check(&s, &req(0.0), at_min(2, 5));
    assert!(d.verdict.is_red(), "{d:?}");
    assert_eq!(
        engine.check(&s, &req(50.0), at_min(2, 5)).verdict,
        Verdict::Green
    );

    // Re-checks use the same rule: a later gated neighbour sees the ended one.
    let mut next = gated("next", 0.5);
    next.window = later;
    s.add_activity(next).unwrap();
    let out = engine.recheck_all(&s, at_min(2, 5));
    let got: Vec<_> = out
        .iter()
        .map(|o| (o.activity.to_string(), o.decision.verdict.is_red()))
        .collect();
    assert_eq!(
        got,
        vec![("next".to_string(), true), ("permit".to_string(), true)]
    );
}

/// A constraint whose `id()` panics.
struct PanickingId;
impl Constraint for PanickingId {
    fn id(&self) -> &str {
        panic!("intentional test panic in id")
    }
    fn evaluate(&self, _ctx: &EvalContext<'_>) -> Result<ConstraintResult, ConstraintError> {
        Ok(ConstraintResult {
            verdict: Verdict::Green,
            reasons: vec![],
        })
    }
}

#[test]
fn constraint_id_panic_is_red() {
    let engine = Engine::new(vec![fixed("ok", Verdict::Green), Box::new(PanickingId)]).unwrap();
    let d = engine.check(&site(), &request("mini/a", 0.0), ts(0));
    assert!(d.verdict.is_red(), "{d:?}");
    assert_eq!(
        d.reasons.last().unwrap().code,
        ReasonCode::ConstraintFailure {
            constraint: "unknown-constraint".into()
        }
    );
}

#[test]
fn sr_cnf_006_site_rejects_unknown_work_type_and_sensitivity() {
    let mut s = site();
    let mut unknown = gated("u", 0.0);
    unknown.work_type = Some(WorkTypeId::new("no-such-pack/thing"));
    assert!(matches!(
        s.add_activity(unknown),
        Err(SiteError::UnknownWorkType(w)) if w == WorkTypeId::new("no-such-pack/thing")
    ));
    let mut same_prefix = gated("u2", 0.0);
    same_prefix.work_type = Some(WorkTypeId::new("mini/zzz"));
    assert!(matches!(
        s.add_activity(same_prefix),
        Err(SiteError::UnknownWorkType(_))
    ));
    // `nope` has no hazard definition in the pack set.
    let mut sensitive = activity("v", 0.0, window(0, 4), &[]);
    sensitive.sensitive_to = tags(&["x-hazard", "nope"]);
    assert!(matches!(
        s.add_activity(sensitive),
        Err(SiteError::UnknownHazard(t)) if t == HazardTag::new("nope")
    ));
    for id in ["u", "u2", "v"] {
        assert!(s.activity(&ActivityId::new(id)).is_none());
    }
    // Known work type and defined sensitivities are accepted.
    let mut ok = activity("w", 0.0, window(0, 4), &[]);
    ok.work_type = Some(WorkTypeId::new("mini/b"));
    ok.sensitive_to = tags(&["x-hazard"]);
    s.add_activity(ok).unwrap();
}

/// The mini pack with `edit` applied to its in-memory sources.
fn mini_edited(edit: impl Fn(&mut permo_pack::PackSources)) -> PackSet {
    let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
    let mut sources = permo_pack::read_pack_sources(Path::new(MINI)).unwrap();
    edit(&mut sources);
    let pack = permo_pack::load_pack_from_sources(&sources).unwrap();
    PackSet::new(vec![pack], &vocab, vec![]).unwrap()
}

/// The mini pack with x-hazard reaching `horizontal` metres (y-hazard 0 m).
fn mini_with_x_reach(horizontal: f64) -> PackSet {
    mini_edited(|s| {
        s.insert(
            "hazards.toml".into(),
            format!(
                "[[hazard]]\ntag = \"x-hazard\"\nreach = {{ horizontal = {horizontal:.1} }}\n\n\
                 [[hazard]]\ntag = \"y-hazard\"\nreach = {{ horizontal = 0.0 }}\n"
            ),
        );
    })
}

#[test]
fn replace_packs_is_atomic() {
    let mut s = Site::new(SiteId::new("s1"), mini_with_x_reach(0.0), levels());
    s.add_activity(activity("a", 0.0, window(0, 4), &["x-hazard"]))
        .unwrap();
    s.add_activity(gated("g", 50.0)).unwrap();
    let before_refs = s.packs().refs();
    let before_a = s.activity(&ActivityId::new("a")).unwrap().clone();
    let before_g = s.activity(&ActivityId::new("g")).unwrap().clone();

    // Same hazards but a different pack id: `mini/a` no longer exists, and
    // "a" (recomputed first, id order) would otherwise grow to 10 m.
    let renamed = mini_edited(|src| {
        let manifest = src["pack.toml"].replace("id = \"mini\"", "id = \"other\"");
        src.insert("pack.toml".into(), manifest);
        src.insert(
            "hazards.toml".into(),
            "[[hazard]]\ntag = \"x-hazard\"\nreach = { horizontal = 10.0 }\n\n\
             [[hazard]]\ntag = \"y-hazard\"\nreach = { horizontal = 0.0 }\n"
                .into(),
        );
    });
    assert!(renamed.work_type(&WorkTypeId::new("mini/a")).is_none());
    assert!(matches!(
        s.replace_packs(renamed),
        Err(SiteError::UnknownWorkType(w)) if w == WorkTypeId::new("mini/a")
    ));
    assert_eq!(s.packs().refs(), before_refs);
    assert_eq!(s.activity(&ActivityId::new("a")).unwrap(), &before_a);
    assert_eq!(s.activity(&ActivityId::new("g")).unwrap(), &before_g);
    // The index is unchanged too: 5 m away from "a" finds nothing.
    assert!(echo_candidates(&s, &request("mini/b", 6.0)).is_empty());
}

#[test]
fn replace_packs_recomputes_reach() {
    let mut s = Site::new(SiteId::new("s1"), mini_with_x_reach(0.0), levels());
    s.add_activity(activity("a", 0.0, window(0, 4), &["x-hazard"]))
        .unwrap();
    let before = s.activity(&ActivityId::new("a")).unwrap().reach_bounds;
    assert_eq!(before, aabb_at(0.0));
    // 5 m away (x 6..7) with a 0 m request effect: nothing reaches.
    assert!(echo_candidates(&s, &request("mini/b", 6.0)).is_empty());

    s.replace_packs(mini_with_x_reach(10.0)).unwrap();
    let after = s.activity(&ActivityId::new("a")).unwrap().reach_bounds;
    assert_eq!(
        after,
        Aabb {
            min: Vec3 {
                x: -10.0,
                y: -10.0,
                z: 0.0
            },
            max: Vec3 {
                x: 11.0,
                y: 11.0,
                z: 1.0
            },
        }
    );
    assert_eq!(
        echo_candidates(&s, &request("mini/b", 6.0)),
        vec![ActivityId::new("a")]
    );
}

#[test]
fn replace_packs_refreshes_work_typed_hazard_tags() {
    let mut s = site();
    // Work-typed activity with stale tags; untyped activity with its own.
    let mut g = gated("g", 0.0);
    g.creates = tags(&["y-hazard"]);
    g.sensitive_to = tags(&["x-hazard"]);
    s.add_activity(g).unwrap();
    s.add_activity(activity("plain", 50.0, window(0, 4), &["y-hazard"]))
        .unwrap();

    // New pack version: `a` additionally creates y-hazard.
    let newer = mini_edited(|src| {
        let wt = src["work_types.toml"].replace(
            "id = \"a\"\nname = \"Work A\"\ncreates = [\"x-hazard\"]",
            "id = \"a\"\nname = \"Work A\"\ncreates = [\"x-hazard\", \"y-hazard\"]",
        );
        assert_ne!(wt, src["work_types.toml"]);
        src.insert("work_types.toml".into(), wt);
        // Work types are implicitly sensitive to area-closed: define it.
        let hazards = format!(
            "{}\n[[hazard]]\ntag = \"area-closed\"\nreach = {{ horizontal = 0.0 }}\n",
            src["hazards.toml"]
        );
        src.insert("hazards.toml".into(), hazards);
    });
    s.replace_packs(newer).unwrap();

    let ia = s.activity(&ActivityId::new("g")).unwrap();
    assert_eq!(ia.activity.creates, tags(&["x-hazard", "y-hazard"]));
    // Replaced, not unioned; the loader adds the implicit area-closed.
    assert_eq!(ia.activity.sensitive_to, tags(&["y-hazard", "area-closed"]));
    let effect_tags: Vec<&str> = ia.effects.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(effect_tags, ["x-hazard", "y-hazard"]);
    // x-hazard (5 m, one floor up) now drives the reach.
    assert_eq!(ia.reach_bounds.max.x, 6.0);

    let plain = s.activity(&ActivityId::new("plain")).unwrap();
    assert_eq!(plain.activity.creates, tags(&["y-hazard"]));
    assert!(plain.activity.sensitive_to.is_empty());
}

#[test]
fn required_controls_survive_a_red_join() {
    let control = |kind: &str| permo_core::Control {
        kind: permo_core::ControlKindId::new(kind),
        params: std::collections::BTreeMap::new(),
    };
    let engine = Engine::new(vec![
        fixed("needs", Verdict::Conditional([control("gas-test")].into())),
        fixed("red", Verdict::Red),
        Box::new(Failing),
        Box::new(Panicking),
    ])
    .unwrap();
    let req = request("mini/a", 0.0);
    // The decision is Red and names no controls, but the controls the
    // conditional rule requires are still reported, outside the decision.
    assert!(engine.check(&site(), &req, ts(0)).verdict.is_red());
    assert_eq!(
        engine.required_controls(&site(), &req, ts(0)),
        BTreeSet::from([control("gas-test")])
    );
    // A request the engine refuses as invalid requires nothing.
    let bad = request("mini/nope", 0.0);
    assert!(engine.required_controls(&site(), &bad, ts(0)).is_empty());
}
