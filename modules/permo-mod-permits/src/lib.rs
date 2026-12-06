#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]
//! Permits module: permit lifecycle, role checks, controls, engine gating of
//! approve/issue/resume, re-check application and expiry (spec §9, §15.2,
//! §15.4, §7.5).

mod book;
mod model;

use permo_core::ModuleId;
use permo_engine::Constraint;
use permo_module::{Module, ModuleManifest};
use permo_pack::PackSet;
use semver::{Comparator, Op, Prerelease, VersionReq};

pub use book::{
    MissingTraining, PermitBook, atmosphere_spaces, check_request, evidence_linked,
    locked_out_systems, reduces_risk, transition_allowed, unconfirmed_evidence,
};
pub use model::{
    ActorContext, AttachedControl, Override, OverrideOrigin, PendingHandover, Permit, PermitError,
    PermitState, Signature, Transition, permit_activity_id,
};

/// Module id; also the `source` of every permit activity.
pub const MODULE_ID: &str = "permits";

/// Supplies no constraints: permits act through their gated activities.
pub struct PermitsModule;

impl Module for PermitsModule {
    fn manifest(&self) -> ModuleManifest {
        // `^0.1`
        let conflicts = VersionReq {
            comparators: vec![Comparator {
                op: Op::Caret,
                major: 0,
                minor: Some(1),
                patch: None,
                pre: Prerelease::EMPTY,
            }],
        };
        ModuleManifest {
            id: ModuleId::new(MODULE_ID),
            version: semver::Version::new(0, 1, 0),
            depends_on: vec![(ModuleId::new("conflicts"), conflicts)],
        }
    }

    fn constraints(&self, _packs: &PackSet) -> Vec<Box<dyn Constraint>> {
        vec![]
    }
}
