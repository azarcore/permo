#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]
//! Zones module: the site model (spaces, levels) and area closures.

mod closure;
mod site_model;

use permo_core::ModuleId;
use permo_engine::Constraint;
use permo_module::{Module, ModuleManifest};
use permo_pack::PackSet;

pub use closure::closure_activity;
pub use site_model::{RESERVED_SPACE_ID_CHARS, SiteModel, Space, ZonesError, load_site_model};

/// Module id; also the `source` of every closure activity.
pub const MODULE_ID: &str = "zones";

/// Supplies no constraints: closures act through `area-closed` hazards.
pub struct ZonesModule;

impl Module for ZonesModule {
    fn manifest(&self) -> ModuleManifest {
        ModuleManifest {
            id: ModuleId::new(MODULE_ID),
            version: semver::Version::new(0, 1, 0),
            depends_on: vec![],
        }
    }

    fn constraints(&self, _packs: &PackSet) -> Vec<Box<dyn Constraint>> {
        vec![]
    }
}
