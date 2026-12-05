use std::collections::{BTreeMap, BTreeSet};

use permo_core::{
    ActivityId, CertificateId, Control, HazardTag, Reason, SystemId, TimeWindow, Timestamp,
    Verdict, WorkTypeId,
};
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
    /// Systems the work needs live (running). Empty for advisory checks,
    /// which name no permit and so no systems.
    pub live_systems: Vec<SystemId>,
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
    /// Systems held by an isolation certificate, with the certificates
    /// holding each (see [`crate::Site::held_systems`]).
    pub held_systems: &'a BTreeMap<SystemId, Vec<CertificateId>>,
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

    /// Every control this constraint's conditional rules require for the
    /// request, whatever the verdict: a rule joined into Red by another rule
    /// still names its controls here (gas tests ruling F2: an override must
    /// still meet the evidence-linked ones). Never recorded in a decision.
    /// The default is the controls of a Conditional verdict; a constraint
    /// that joins several rules overrides it.
    fn required_controls(
        &self,
        ctx: &EvalContext<'_>,
    ) -> Result<BTreeSet<Control>, ConstraintError> {
        Ok(match self.evaluate(ctx)?.verdict {
            Verdict::Conditional(controls) => controls,
            Verdict::Green | Verdict::Red => BTreeSet::new(),
        })
    }
}
