use std::panic::{AssertUnwindSafe, catch_unwind};

use permo_core::{Decision, PackRef, Reason, ReasonCode, TimeWindow, Timestamp, Verdict};

use crate::effects::{effect_volumes, reach_bounds};
use crate::{CheckRequest, Constraint, EvalContext, IndexedActivity, Site};

const ENGINE: &str = "engine";

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EngineError {
    #[error("an engine needs at least one constraint")]
    NoConstraints,
}

/// Joins the verdicts of all constraints. Fail-closed: invalid input, unknown
/// ids, constraint errors and constraint panics all yield Red with a reason.
pub struct Engine {
    constraints: Vec<Box<dyn Constraint>>,
}

fn engine_reason(code: ReasonCode, message: String) -> Reason {
    Reason {
        code,
        source: ENGINE.into(),
        message,
        related: vec![],
    }
}

impl Engine {
    pub fn new(constraints: Vec<Box<dyn Constraint>>) -> Result<Engine, EngineError> {
        if constraints.is_empty() {
            return Err(EngineError::NoConstraints);
        }
        Ok(Engine { constraints })
    }

    pub fn check(&self, site: &Site, req: &CheckRequest, now: Timestamp) -> Decision {
        let packs: Vec<PackRef> = site.packs.refs();
        let red = |code: ReasonCode, message: String| {
            Decision::red(engine_reason(code, message), now, packs.clone())
        };

        // 1. Validate.
        let Some(work_type) = site.packs.work_type(&req.work_type) else {
            return red(
                ReasonCode::UnknownWorkType,
                format!("unknown work type {}", req.work_type),
            );
        };
        if let Err(e) = req.volume.validate() {
            return red(ReasonCode::InvalidInput, format!("invalid volume: {e}"));
        }
        if let Err(e) = TimeWindow::new(req.window.start, req.window.end) {
            return red(ReasonCode::InvalidInput, format!("invalid window: {e}"));
        }
        let request_effects =
            match effect_volumes(&req.volume, &work_type.creates, &site.packs, &site.levels) {
                Ok(e) => e,
                Err(code) => {
                    return red(
                        code,
                        format!("work type {} creates an undefined hazard", req.work_type),
                    );
                }
            };

        // 2. Conservative candidate selection; constraints do the exact tests.
        let bounds = reach_bounds(&req.volume, &request_effects);
        let mut candidates: Vec<&IndexedActivity> = Vec::new();
        for id in site.index.query(&bounds) {
            if req.exclude.as_ref() == Some(&id) {
                continue;
            }
            let Some(c) = site.activities.get(&id) else {
                return red(
                    ReasonCode::InvalidInput,
                    format!("site index references missing activity {id}"),
                );
            };
            if c.activity.window.overlaps(&req.window) {
                candidates.push(c);
            }
        }

        let ctx = EvalContext {
            request: req,
            work_type,
            request_effects: &request_effects,
            candidates,
            packs: &site.packs,
            now,
        };

        // 3. Evaluate every constraint, isolating errors and panics.
        let mut verdict = Verdict::Green;
        let mut reasons = Vec::new();
        for c in &self.constraints {
            let id = c.id();
            let outcome = catch_unwind(AssertUnwindSafe(|| c.evaluate(&ctx)));
            let failure = match outcome {
                Ok(Ok(result)) => {
                    verdict = verdict.join(result.verdict);
                    reasons.extend(result.reasons);
                    continue;
                }
                Ok(Err(e)) => format!("constraint {id} failed: {}", e.message),
                Err(_) => format!("constraint {id} panicked"),
            };
            verdict = Verdict::Red;
            reasons.push(engine_reason(
                ReasonCode::ConstraintFailure {
                    constraint: id.to_string(),
                },
                failure,
            ));
        }

        // 4. Deterministic output.
        reasons.sort_by(|a, b| {
            (&a.code, &a.source, &a.related).cmp(&(&b.code, &b.source, &b.related))
        });
        Decision {
            verdict,
            reasons,
            evaluated_at: now,
            packs,
        }
    }
}
