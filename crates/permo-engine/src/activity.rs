use std::collections::BTreeSet;

use permo_core::{ActivityId, HazardTag, ModuleId, SystemId, TimeWindow, WorkTypeId};
use permo_spatial::{Aabb, Shape};

/// Something happening on site in a volume over a time window.
#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    pub id: ActivityId,
    pub label: String,
    pub work_type: Option<WorkTypeId>,
    pub volume: Shape,
    pub window: TimeWindow,
    pub creates: BTreeSet<HazardTag>,
    pub sensitive_to: BTreeSet<HazardTag>,
    pub source: ModuleId,
    /// `true` means "re-check me on change" (permits).
    pub gated: bool,
    /// Systems the work needs live (running); re-checks pass them on in the
    /// activity's `CheckRequest`. Empty for activities that are not permits.
    pub live_systems: Vec<SystemId>,
}

/// An activity with its precomputed hazard effect volumes.
#[derive(Clone, Debug, PartialEq)]
pub struct IndexedActivity {
    pub activity: Activity,
    pub effects: Vec<(HazardTag, Shape)>,
    /// Union of the volume AABB and every effect AABB; stored in the spatial index.
    pub reach_bounds: Aabb,
}
