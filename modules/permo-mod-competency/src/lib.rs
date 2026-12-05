//! Competency module: signers' training records, each with an expiry, and
//! whether a course is current for someone (competency design).

mod book;
mod model;

pub use book::CompetencyBook;
pub use model::{CompetencyError, TrainingRecord, Withdrawal};
