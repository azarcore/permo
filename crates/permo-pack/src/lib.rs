#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

pub mod load;
pub mod schema;
pub mod set;
pub mod validate;

pub use load::{
    PackError, PackSources, load_pack, load_pack_from_sources, load_vocabulary,
    load_vocabulary_from_str, read_pack_sources,
};
pub use schema::{
    AREA_AUTHORITY, COMPETENCY_ASSESSOR, ControlDef, CourseDef, EvidenceKind, GasDef, GasTestRule,
    GasTestSettings, HazardDef, ISOLATION_AUTHORITY, IsolationRule, Limit, MatrixRule,
    MatrixVerdict, OverrideRules, Pack, PackManifest, PermitTypeDef, RoleDef, SITE_ADMIN,
    SignableAction, StatementDef, TransitionName, Vocabulary, WorkTypeDef, statement_hash,
};
pub use set::{MatrixLookup, PackSet};
pub use validate::{PackIssue, validate};
