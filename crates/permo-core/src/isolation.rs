//! What a piece of work needs from a system: isolated or live.

use serde::{Deserialize, Serialize};

use crate::ids::SystemId;

/// Whether work needs a system isolated (locked out) or live (running).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Need {
    Isolated,
    Live,
}

/// One system together with what the work needs of it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SystemNeed {
    pub system: SystemId,
    pub need: Need,
}
