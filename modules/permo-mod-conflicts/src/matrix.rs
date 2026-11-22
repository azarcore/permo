use permo_core::{Reason, ReasonCode, Verdict};
use permo_engine::{Constraint, ConstraintError, ConstraintResult, EvalContext, IndexedActivity};
use permo_pack::{MatrixLookup, MatrixVerdict};
use permo_spatial::intersects;

const ID: &str = "conflicts.matrix";

/// The pack's work-type pair matrix, applied to work in proximity.
pub struct MatrixConstraint;

/// Volumes intersect, or either side's effects reach the other's volume.
fn in_proximity(ctx: &EvalContext<'_>, c: &IndexedActivity) -> bool {
    let req = &ctx.request.volume;
    let vol = &c.activity.volume;
    intersects(req, vol)
        || ctx.request_effects.iter().any(|(_, e)| intersects(e, vol))
        || c.effects.iter().any(|(_, e)| intersects(e, req))
}

impl Constraint for MatrixConstraint {
    fn id(&self) -> &str {
        ID
    }

    fn evaluate(&self, ctx: &EvalContext<'_>) -> Result<ConstraintResult, ConstraintError> {
        let mut verdict = Verdict::Green;
        let mut reasons = Vec::new();
        let ours = &ctx.request.work_type;
        for c in &ctx.candidates {
            let Some(theirs) = &c.activity.work_type else {
                continue;
            };
            if !in_proximity(ctx, c) {
                continue;
            }
            let (v, code, message) = match ctx.packs.matrix(ours, theirs) {
                MatrixLookup::Rule(MatrixVerdict::Allowed) | MatrixLookup::CrossPackUnspecified => {
                    continue;
                }
                MatrixLookup::Rule(m @ MatrixVerdict::Conditional { .. }) => (
                    m.to_verdict(),
                    ReasonCode::MatrixConditional,
                    format!("{ours} near {theirs} needs controls"),
                ),
                MatrixLookup::Rule(m @ MatrixVerdict::Forbidden) => (
                    m.to_verdict(),
                    ReasonCode::MatrixForbidden,
                    format!("{ours} is forbidden near {theirs}"),
                ),
                MatrixLookup::Unknown => (
                    Verdict::Red,
                    ReasonCode::UnknownWorkType,
                    format!("no loaded pack defines work type {theirs} or {ours}"),
                ),
                MatrixLookup::MissingSamePack => (
                    Verdict::Red,
                    ReasonCode::MatrixForbidden,
                    "matrix entry missing".to_string(),
                ),
            };
            verdict = verdict.join(v);
            reasons.push(Reason {
                code,
                source: ID.into(),
                message,
                related: vec![c.activity.id.clone()],
            });
        }
        Ok(ConstraintResult { verdict, reasons })
    }
}
