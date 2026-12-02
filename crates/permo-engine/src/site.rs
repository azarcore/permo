use std::collections::BTreeMap;

use permo_core::{ActivityId, CertificateId, HazardTag, SiteId, SystemId, TimeWindow, WorkTypeId};
use permo_pack::PackSet;
use permo_spatial::{Aabb, GeometryError, LevelTable, Shape, SpatialIndex};

use crate::effects::{effect_volumes, reach_bounds};
use crate::{Activity, IndexedActivity};

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum SiteError {
    #[error("activity {0} already exists")]
    DuplicateActivity(ActivityId),
    #[error("invalid activity volume: {0}")]
    InvalidGeometry(GeometryError),
    #[error("invalid activity time window")]
    InvalidWindow,
    #[error("no hazard definition for {0}")]
    UnknownHazard(HazardTag),
    #[error("unknown work type {0}")]
    UnknownWorkType(WorkTypeId),
}

/// All activities on one site, with their effect volumes and a spatial index
/// of their reach bounds. Mutated only through `&mut self` (single writer);
/// `activities` and `index` are kept private so they can never diverge.
#[derive(Clone, Debug)]
pub struct Site {
    pub id: SiteId,
    pub(crate) packs: PackSet,
    pub(crate) levels: LevelTable,
    pub(crate) activities: BTreeMap<ActivityId, IndexedActivity>,
    pub(crate) index: SpatialIndex,
    /// Systems held by isolation certificates, set by the runtime.
    pub(crate) held_systems: BTreeMap<SystemId, Vec<CertificateId>>,
}

impl Site {
    pub fn new(id: SiteId, packs: PackSet, levels: LevelTable) -> Site {
        Site {
            id,
            packs,
            levels,
            activities: BTreeMap::new(),
            index: SpatialIndex::new(),
            held_systems: BTreeMap::new(),
        }
    }

    pub fn packs(&self) -> &PackSet {
        &self.packs
    }

    pub fn levels(&self) -> &LevelTable {
        &self.levels
    }

    /// Replaces the systems held by isolation certificates: for each held
    /// system, the certificates holding it. Constraints see it as
    /// `EvalContext::held_systems`.
    pub fn set_held_systems(&mut self, held: BTreeMap<SystemId, Vec<CertificateId>>) {
        self.held_systems = held;
    }

    /// Systems held by isolation certificates, in id order.
    pub fn held_systems(&self) -> &BTreeMap<SystemId, Vec<CertificateId>> {
        &self.held_systems
    }

    /// All activities, in id order.
    pub fn activities(&self) -> impl Iterator<Item = &IndexedActivity> {
        self.activities.values()
    }

    /// Validates the volume, window, work type (must be defined by a loaded
    /// pack) and hazard tags (every created and sensitive tag needs a hazard
    /// definition), computes effects and reach bounds, and indexes the
    /// activity. Nothing changes on error.
    pub fn add_activity(&mut self, a: Activity) -> Result<(), SiteError> {
        if self.activities.contains_key(&a.id) {
            return Err(SiteError::DuplicateActivity(a.id));
        }
        a.volume.validate().map_err(SiteError::InvalidGeometry)?;
        TimeWindow::new(a.window.start, a.window.end).map_err(|_| SiteError::InvalidWindow)?;
        let (effects, bounds) = derive(&a, &self.packs, &self.levels)?;
        self.index.insert(a.id.clone(), bounds);
        self.activities.insert(
            a.id.clone(),
            IndexedActivity {
                activity: a,
                effects,
                reach_bounds: bounds,
            },
        );
        Ok(())
    }

    /// Activates a new pack set: re-validates every activity's work type,
    /// refreshes work-typed activities' `creates`/`sensitive_to` from the new
    /// work type definition, validates hazard tags, recomputes its effects and reach bounds and rebuilds the
    /// index. Atomic: the new state is built off to the side, so on the first
    /// failing activity (in id order) the site is left unchanged.
    pub fn replace_packs(&mut self, packs: PackSet) -> Result<(), SiteError> {
        let mut activities = BTreeMap::new();
        let mut index = SpatialIndex::new();
        for (id, ia) in &self.activities {
            let mut activity = ia.activity.clone();
            // New safety rules apply immediately (spec §15.4): a work-typed
            // activity takes its hazard tags from the new work type (replace,
            // not union); untyped activities keep their own tags.
            if let Some(wt) = &activity.work_type {
                let def = packs
                    .work_type(wt)
                    .ok_or_else(|| SiteError::UnknownWorkType(wt.clone()))?;
                activity.creates = def.creates.clone();
                activity.sensitive_to = def.sensitive_to.clone();
            }
            let (effects, bounds) = derive(&activity, &packs, &self.levels)?;
            index.insert(id.clone(), bounds);
            activities.insert(
                id.clone(),
                IndexedActivity {
                    activity,
                    effects,
                    reach_bounds: bounds,
                },
            );
        }
        self.packs = packs;
        self.activities = activities;
        self.index = index;
        Ok(())
    }

    pub fn remove_activity(&mut self, id: &ActivityId) -> Option<Activity> {
        self.index.remove(id);
        self.activities.remove(id).map(|ia| ia.activity)
    }

    pub fn activity(&self, id: &ActivityId) -> Option<&IndexedActivity> {
        self.activities.get(id)
    }
}

/// Validates an activity's work type (must be defined by a loaded pack) and
/// hazard tags (every created and sensitive tag needs a hazard definition)
/// against `packs`, and computes its effect volumes and reach bounds.
fn derive(
    a: &Activity,
    packs: &PackSet,
    levels: &LevelTable,
) -> Result<(Vec<(HazardTag, Shape)>, Aabb), SiteError> {
    if let Some(wt) = &a.work_type
        && packs.work_type(wt).is_none()
    {
        return Err(SiteError::UnknownWorkType(wt.clone()));
    }
    if let Some(tag) = a.sensitive_to.iter().find(|t| packs.hazard(t).is_none()) {
        return Err(SiteError::UnknownHazard(tag.clone()));
    }
    let effects = effect_volumes(&a.volume, &a.creates, packs, levels).map_err(|_| {
        let missing = a.creates.iter().find(|t| packs.hazard(t).is_none());
        SiteError::UnknownHazard(missing.cloned().unwrap_or_else(|| HazardTag::new("")))
    })?;
    let bounds = reach_bounds(&a.volume, &effects);
    Ok((effects, bounds))
}
