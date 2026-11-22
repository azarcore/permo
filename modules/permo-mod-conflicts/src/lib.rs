#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]
//! Conflicts module: hazard-effect conflicts and the pack's simultaneous-
//! operations matrix (spec §15.1).

mod hazard;
mod matrix;

use permo_core::ModuleId;
use permo_engine::Constraint;
use permo_module::{Module, ModuleManifest};
use permo_pack::PackSet;

pub use hazard::HazardConstraint;
pub use matrix::MatrixConstraint;

/// Module id.
pub const MODULE_ID: &str = "conflicts";

/// Supplies [`HazardConstraint`] and [`MatrixConstraint`].
pub struct ConflictsModule;

impl Module for ConflictsModule {
    fn manifest(&self) -> ModuleManifest {
        ModuleManifest {
            id: ModuleId::new(MODULE_ID),
            version: semver::Version::new(0, 1, 0),
            depends_on: vec![],
        }
    }

    fn constraints(&self, _packs: &PackSet) -> Vec<Box<dyn Constraint>> {
        vec![Box::new(HazardConstraint), Box::new(MatrixConstraint)]
    }
}
