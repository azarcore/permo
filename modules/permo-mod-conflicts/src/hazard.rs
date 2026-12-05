use std::collections::{BTreeMap, BTreeSet};

use permo_core::{
    AREA_CLOSED, ATMOSPHERE_ACTIVITY_PREFIX, ActivityId, Control, GAS_TESTS_MODULE, HazardTag,
    Reason, ReasonCode, SpaceId, Verdict,
};
use permo_engine::{Constraint, ConstraintError, ConstraintResult, EvalContext};
use permo_spatial::intersects;

const ID: &str = "conflicts.hazard";

/// A hazard created by one side reaches the other side, which is sensitive to it.
///
/// Hazards of the gas tests module's atmosphere activities give one
/// `AtmosphereUnsafe` reason per tag, naming every space whose air reaches
/// the requested work (gas tests design §5.4); every other hazard gives a
/// `HazardConflict` (or `AreaClosed`) reason per activity and tag.
pub struct HazardConstraint;

impl Constraint for HazardConstraint {
    fn id(&self) -> &str {
        ID
    }

    fn evaluate(&self, ctx: &EvalContext<'_>) -> Result<ConstraintResult, ConstraintError> {
        Ok(run(ctx).0)
    }

    /// The controls of every Conditional hazard, even when another hazard
    /// is Forbidden (gas tests ruling F2).
    fn required_controls(
        &self,
        ctx: &EvalContext<'_>,
    ) -> Result<BTreeSet<Control>, ConstraintError> {
        Ok(run(ctx).1)
    }
}

/// The constraint's result, and the controls of every Conditional hazard
/// joined into it.
fn run(ctx: &EvalContext<'_>) -> (ConstraintResult, BTreeSet<Control>) {
    let mut out = Out {
        verdict: Verdict::Green,
        reasons: Vec::new(),
        controls: BTreeSet::new(),
    };
    // Atmosphere activities reaching the request, per tag.
    let mut atmospheres: BTreeMap<&HazardTag, Vec<(&ActivityId, &str)>> = BTreeMap::new();
    for c in &ctx.candidates {
        let a = &c.activity;
        // The request's hazards reaching the candidate.
        // Every work type is sensitive to area-closed (spec §15.1), even
        // when a hand-built activity's `sensitive_to` omits it.
        let sensitive = |tag: &HazardTag| {
            a.sensitive_to.contains(tag) || (a.work_type.is_some() && tag.as_str() == AREA_CLOSED)
        };
        for (tag, eff) in ctx.request_effects {
            if sensitive(tag) && intersects(eff, &a.volume) {
                let msg = format!("{tag} from the requested work reaches {}", a.id);
                let code = hazard_code(tag);
                let related = vec![a.id.clone()];
                conflict(ctx, tag, code, msg, related, &mut out);
            }
        }
        // The candidate's hazards reaching the request.
        for (tag, eff) in &c.effects {
            if ctx.work_type.sensitive_to.contains(tag) && intersects(eff, &ctx.request.volume) {
                if a.source.as_str() == GAS_TESTS_MODULE {
                    atmospheres
                        .entry(tag)
                        .or_default()
                        .push((&a.id, a.label.as_str()));
                    continue;
                }
                let msg = format!("{tag} from {} reaches the requested work", a.id);
                let code = hazard_code(tag);
                let related = vec![a.id.clone()];
                conflict(ctx, tag, code, msg, related, &mut out);
            }
        }
    }
    for (tag, mut activities) in atmospheres {
        // Sorted by space, so spaces, labels and related agree.
        activities.sort_by(|a, b| space_of(a.0).cmp(space_of(b.0)));
        let spaces: Vec<SpaceId> = activities
            .iter()
            .map(|(id, _)| SpaceId::new(space_of(id)))
            .collect();
        let labels: Vec<&str> = activities.iter().map(|(_, label)| *label).collect();
        let related = activities.iter().map(|(id, _)| (*id).clone()).collect();
        let code = ReasonCode::AtmosphereUnsafe {
            tag: tag.clone(),
            spaces,
        };
        let msg = labels.join("; ");
        conflict(ctx, tag, code, msg, related, &mut out);
    }
    let result = ConstraintResult {
        verdict: out.verdict,
        reasons: out.reasons,
    };
    (result, out.controls)
}

/// What [`run`] accumulates.
struct Out {
    verdict: Verdict,
    reasons: Vec<Reason>,
    controls: BTreeSet<Control>,
}

/// The space of an atmosphere activity: its id after the prefix.
fn space_of(id: &ActivityId) -> &str {
    let id = id.as_str();
    id.strip_prefix(ATMOSPHERE_ACTIVITY_PREFIX).unwrap_or(id)
}

fn hazard_code(tag: &HazardTag) -> ReasonCode {
    if tag.as_str() == AREA_CLOSED {
        ReasonCode::AreaClosed
    } else {
        ReasonCode::HazardConflict { tag: tag.clone() }
    }
}

/// Joins the pack's verdict for `tag` into the verdict with a reason (and
/// its controls, if Conditional), or a Red `UnknownHazard` when no active
/// pack defines the tag.
fn conflict(
    ctx: &EvalContext<'_>,
    tag: &HazardTag,
    code: ReasonCode,
    message: String,
    related: Vec<ActivityId>,
    out: &mut Out,
) {
    let Some(def) = ctx.packs.hazard(tag) else {
        out.verdict = Verdict::Red;
        out.reasons.push(Reason {
            code: ReasonCode::UnknownHazard,
            source: ID.into(),
            message: format!("no hazard definition for {tag}: {message}"),
            related,
        });
        return;
    };
    let v = def.verdict.to_verdict();
    if v.is_green() {
        return;
    }
    if let Verdict::Conditional(controls) = &v {
        out.controls.extend(controls.iter().cloned());
    }
    out.verdict = std::mem::replace(&mut out.verdict, Verdict::Green).join(v);
    out.reasons.push(Reason {
        code,
        source: ID.into(),
        message,
        related,
    });
}
