//! Gas tests module: gas tests and reports, each leaf space's atmosphere
//! state, atmosphere activities and gas-test evidence (gas tests design
//! §5.2, §5.3).

mod book;
mod model;
mod spaces;

pub use book::GasBook;
pub use model::{Atmosphere, Evidence, GasError, GasReport, GasTest, Outcome};
pub use spaces::{leaf_spaces, leaves_overlapping, leaves_under};

/// Module id; also the `source` of every atmosphere activity.
pub const MODULE_ID: &str = permo_core::GAS_TESTS_MODULE;
