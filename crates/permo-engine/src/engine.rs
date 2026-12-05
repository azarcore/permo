use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use permo_core::{
    ActivityId, Control, Decision, Reason, ReasonCode, TimeWindow, Timestamp, Verdict,
};

use permo_spatial::Aabb;

use crate::effects::{effect_volumes, reach_bounds};
use crate::{Activity, CheckRequest, Constraint, EvalContext, IndexedActivity, Site};

/// Result of re-checking one gated activity.
#[derive(Clone, Debug, PartialEq)]
pub struct RecheckOutcome {
    pub activity: ActivityId,
    pub decision: Decision,
}

const ENGINE: &str = "engine";
/// Constraint id reported when a constraint's own `id()` panics.
const UNKNOWN_CONSTRAINT: &str = "unknown-constraint";

/// The window an activity occupies as seen at `now`. A gated (permit)
/// activity whose window has ended keeps blocking, open-ended, until it is
/// removed (spec §7.5): expiry must not depend on a tick having run.
fn effective_window(a: &Activity, now: Timestamp) -> TimeWindow {
    if a.gated && a.window.has_ended_at(now) {
        TimeWindow {
            start: a.window.start,
            end: None,
        }
    } else {
        a.window
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EngineError {
    #[error("an engine needs at least one constraint")]
    NoConstraints,
}

/// Joins the verdicts of all constraints. Fail-closed: invalid input, unknown
/// ids, constraint errors and constraint panics all yield Red with a reason.
/// Constraints are shared (`Arc`), so cloning an engine is cheap and both
/// copies evaluate the same immutable constraints.
#[derive(Clone)]
pub struct Engine {
    constraints: Vec<Arc<dyn Constraint>>,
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
        Ok(Engine {
            constraints: constraints.into_iter().map(Arc::from).collect(),
        })
    }

    pub fn check(&self, site: &Site, req: &CheckRequest, now: Timestamp) -> Decision {
        match self.with_context(site, req, now, |ctx| self.evaluate_all(ctx)) {
            Ok((verdict, reasons)) => Decision {
                verdict,
                reasons,
                evaluated_at: now,
                packs: site.packs.refs(),
            },
            Err(red) => red,
        }
    }

    /// Every control the constraints' conditional rules require for `req`
    /// at `now`, whatever the overall verdict (gas tests ruling F2): a Red
    /// decision carries no controls, but an override must still meet the
    /// evidence-linked ones. Not part of any [`Decision`], so nothing
    /// recorded changes. Empty for a request [`Self::check`] refuses as
    /// invalid; a constraint that errors or panics adds nothing here (its
    /// Red stands in the decision).
    pub fn required_controls(
        &self,
        site: &Site,
        req: &CheckRequest,
        now: Timestamp,
    ) -> BTreeSet<Control> {
        self.with_context(site, req, now, |ctx| {
            let mut controls = BTreeSet::new();
            for c in &self.constraints {
                if let Ok(Ok(cs)) = catch_unwind(AssertUnwindSafe(|| c.required_controls(ctx))) {
                    controls.extend(cs);
                }
            }
            controls
        })
        .unwrap_or_default()
    }

    /// Validates `req` and selects its candidates, then runs `f` on the
    /// evaluation context; a fail-closed Red decision for invalid input.
    fn with_context<R>(
        &self,
        site: &Site,
        req: &CheckRequest,
        now: Timestamp,
        f: impl FnOnce(&EvalContext<'_>) -> R,
    ) -> Result<R, Decision> {
        let red = |code: ReasonCode, message: String| {
            Decision::red(engine_reason(code, message), now, site.packs.refs())
        };

        // 1. Validate.
        let Some(work_type) = site.packs.work_type(&req.work_type) else {
            return Err(red(
                ReasonCode::UnknownWorkType,
                format!("unknown work type {}", req.work_type),
            ));
        };
        if let Err(e) = req.volume.validate() {
            return Err(red(
                ReasonCode::InvalidInput,
                format!("invalid volume: {e}"),
            ));
        }
        if let Err(e) = TimeWindow::new(req.window.start, req.window.end) {
            return Err(red(
                ReasonCode::InvalidInput,
                format!("invalid window: {e}"),
            ));
        }
        let request_effects =
            match effect_volumes(&req.volume, &work_type.creates, &site.packs, &site.levels) {
                Ok(e) => e,
                Err(code) => {
                    return Err(red(
                        code,
                        format!("work type {} creates an undefined hazard", req.work_type),
                    ));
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
                return Err(red(
                    ReasonCode::InvalidInput,
                    format!("site index references missing activity {id}"),
                ));
            };
            if effective_window(&c.activity, now).overlaps(&req.window) {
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
            held_systems: &site.held_systems,
        };
        Ok(f(&ctx))
    }

    /// Evaluates every constraint, isolating errors and panics, and joins
    /// their verdicts; reasons in deterministic order.
    fn evaluate_all(&self, ctx: &EvalContext<'_>) -> (Verdict, Vec<Reason>) {
        let mut verdict = Verdict::Green;
        let mut reasons = Vec::new();
        for c in &self.constraints {
            let (id, outcome) = match catch_unwind(AssertUnwindSafe(|| c.id().to_string())) {
                Ok(id) => (id, catch_unwind(AssertUnwindSafe(|| c.evaluate(ctx)))),
                // A constraint that cannot even name itself is broken: Red.
                Err(_) => (UNKNOWN_CONSTRAINT.to_string(), Err(Box::new(()) as _)),
            };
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
                ReasonCode::ConstraintFailure { constraint: id },
                failure,
            ));
        }

        reasons.sort_by(|a, b| {
            (&a.code, &a.source, &a.related).cmp(&(&b.code, &b.source, &b.related))
        });
        (verdict, reasons)
    }

    /// Re-checks every gated activity whose reach intersects `changed`.
    pub fn recheck_affected(
        &self,
        site: &Site,
        changed: &Aabb,
        now: Timestamp,
    ) -> Vec<RecheckOutcome> {
        self.recheck_where(site, now, |a| a.reach_bounds.intersects(changed))
    }

    /// Re-checks every gated activity (pack activation, expiry ticks).
    pub fn recheck_all(&self, site: &Site, now: Timestamp) -> Vec<RecheckOutcome> {
        self.recheck_where(site, now, |_| true)
    }

    fn recheck_where(
        &self,
        site: &Site,
        now: Timestamp,
        select: impl Fn(&IndexedActivity) -> bool,
    ) -> Vec<RecheckOutcome> {
        // `site.activities` is a BTreeMap, so outcomes are sorted by id.
        site.activities
            .values()
            .filter(|a| a.activity.gated && select(a))
            .map(|a| {
                let decision = match &a.activity.work_type {
                    Some(work_type) => {
                        let req = CheckRequest {
                            work_type: work_type.clone(),
                            volume: a.activity.volume.clone(),
                            window: effective_window(&a.activity, now),
                            exclude: Some(a.activity.id.clone()),
                            live_systems: a.activity.live_systems.clone(),
                        };
                        self.check(site, &req, now)
                    }
                    // A gated activity must be checkable; never skip it.
                    None => Decision::red(
                        engine_reason(
                            ReasonCode::InvalidInput,
                            format!("gated activity {} has no work type", a.activity.id),
                        ),
                        now,
                        site.packs.refs(),
                    ),
                };
                RecheckOutcome {
                    activity: a.activity.id.clone(),
                    decision,
                }
            })
            .collect()
    }
}
