#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]
//! Decision engine: site state, candidate selection and the fail-closed
//! join of constraint verdicts.

mod activity;
mod constraint;
mod effects;
mod engine;
mod site;

pub use activity::{Activity, IndexedActivity};
pub use constraint::{CheckRequest, Constraint, ConstraintError, ConstraintResult, EvalContext};
pub use effects::effect_volumes;
pub use engine::{Engine, EngineError, RecheckOutcome};
pub use site::{Site, SiteError};
