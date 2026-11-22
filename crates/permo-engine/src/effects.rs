use std::collections::BTreeSet;

use permo_core::{HazardTag, ReasonCode};
use permo_pack::PackSet;
use permo_spatial::{Aabb, LevelTable, Shape, inflate};

/// Effect region of each created hazard, in tag order. `UnknownHazard` if any
/// tag has no definition in `packs` (never silently dropped).
pub fn effect_volumes(
    volume: &Shape,
    creates: &BTreeSet<HazardTag>,
    packs: &PackSet,
    levels: &LevelTable,
) -> Result<Vec<(HazardTag, Shape)>, ReasonCode> {
    creates
        .iter()
        .map(|tag| {
            let def = packs.hazard(tag).ok_or(ReasonCode::UnknownHazard)?;
            Ok((tag.clone(), inflate(volume, &def.reach, levels)))
        })
        .collect()
}

/// Union of the volume AABB and every effect AABB.
pub(crate) fn reach_bounds(volume: &Shape, effects: &[(HazardTag, Shape)]) -> Aabb {
    effects
        .iter()
        .fold(volume.aabb(), |acc, (_, e)| acc.union(&e.aabb()))
}
