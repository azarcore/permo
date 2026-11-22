use permo_core::{ActivityId, HazardTag, Reason, TimeWindow, Timestamp, Verdict, WorkTypeId};
use permo_pack::{PackSet, WorkTypeDef};
use permo_spatial::Shape;

use crate::IndexedActivity;

/// "May this work happen here, then?"
#[derive(Clone, Debug, PartialEq)]
pub struct CheckRequest {
    pub work_type: WorkTypeId,
    pub volume: Shape,
    pub window: TimeWindow,
    /// Activity to ignore (the request's own activity when re-checking).
    pub exclude: Option<ActivityId>,
}

/// What a constraint sees: the validated request and the conservatively
/// pre-filtered candidates (overlapping in time, possibly interacting in space).
pub struct EvalContext<'a> {
    pub request: &'a CheckRequest,
    pub work_type: &'a WorkTypeDef,
    pub request_effects: &'a [(HazardTag, Shape)],
    pub candidates: Vec<&'a IndexedActivity>,
    pub packs: &'a PackSet,
    pub now: Timestamp,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConstraintResult {
    pub verdict: Verdict,
    pub reasons: Vec<Reason>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ConstraintError {
    pub message: String,
}

/// A rule that can only add restriction. Errors and panics are treated as Red.
pub trait Constraint: Send + Sync {
    fn id(&self) -> &str;
    fn evaluate(&self, ctx: &EvalContext<'_>) -> Result<ConstraintResult, ConstraintError>;
}
