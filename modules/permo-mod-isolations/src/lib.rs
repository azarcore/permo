#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]
//! Isolations module (lockout/tagout): systems, isolation certificates and
//! the live-need constraint (isolations design §5).

mod book;
mod constraint;
mod model;

use permo_core::ModuleId;
use permo_engine::Constraint;
use permo_module::{Module, ModuleManifest};
use permo_pack::PackSet;
use semver::{Comparator, Op, Prerelease, VersionReq};

pub use book::IsolationBook;
pub use constraint::LiveNeedConstraint;
pub use model::{
    Certificate, CertificateState, IsolationError, IsolationGateError, IsolationPoint, PointLock,
    System,
};

/// Module id.
pub const MODULE_ID: &str = "isolations";

/// Supplies [`LiveNeedConstraint`].
pub struct IsolationsModule;

impl Module for IsolationsModule {
    fn manifest(&self) -> ModuleManifest {
        // `^0.1`
        let permits = VersionReq {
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
            depends_on: vec![(ModuleId::new("permits"), permits)],
        }
    }

    fn constraints(&self, _packs: &PackSet) -> Vec<Box<dyn Constraint>> {
        vec![Box::new(LiveNeedConstraint)]
    }
}
