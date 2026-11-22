use permo_core::{HazardTag, Reason, ReasonCode, Verdict};
use permo_engine::{Constraint, ConstraintError, ConstraintResult, EvalContext, IndexedActivity};
use permo_spatial::intersects;

const ID: &str = "conflicts.hazard";
const AREA_CLOSED: &str = "area-closed";

/// A hazard created by one side reaches the other side, which is sensitive to it.
pub struct HazardConstraint;

impl Constraint for HazardConstraint {
    fn id(&self) -> &str {
        ID
    }

    fn evaluate(&self, ctx: &EvalContext<'_>) -> Result<ConstraintResult, ConstraintError> {
        let mut verdict = Verdict::Green;
        let mut reasons = Vec::new();
        for c in &ctx.candidates {
            let a = &c.activity;
            // The request's hazards reaching the candidate.
            // Every work type is sensitive to area-closed (spec §15.1), even
            // when a hand-built activity's `sensitive_to` omits it.
            let sensitive = |tag: &HazardTag| {
                a.sensitive_to.contains(tag)
                    || (a.work_type.is_some() && tag.as_str() == AREA_CLOSED)
            };
            for (tag, eff) in ctx.request_effects {
                if sensitive(tag) && intersects(eff, &a.volume) {
                    let msg = format!("{tag} from the requested work reaches {}", a.id);
                    conflict(ctx, c, tag, msg, &mut verdict, &mut reasons);
                }
            }
            // The candidate's hazards reaching the request.
            for (tag, eff) in &c.effects {
                if ctx.work_type.sensitive_to.contains(tag) && intersects(eff, &ctx.request.volume)
                {
                    let msg = format!("{tag} from {} reaches the requested work", a.id);
                    conflict(ctx, c, tag, msg, &mut verdict, &mut reasons);
                }
            }
        }
        Ok(ConstraintResult { verdict, reasons })
    }
}

fn conflict(
    ctx: &EvalContext<'_>,
    c: &IndexedActivity,
    tag: &HazardTag,
    message: String,
    verdict: &mut Verdict,
    reasons: &mut Vec<Reason>,
) {
    let related = vec![c.activity.id.clone()];
    let Some(def) = ctx.packs.hazard(tag) else {
        *verdict = Verdict::Red;
        reasons.push(Reason {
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
    let code = if tag.as_str() == AREA_CLOSED {
        ReasonCode::AreaClosed
    } else {
        ReasonCode::HazardConflict { tag: tag.clone() }
    };
    *verdict = std::mem::replace(verdict, Verdict::Green).join(v);
    reasons.push(Reason {
        code,
        source: ID.into(),
        message,
        related,
    });
}
