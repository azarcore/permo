//! Leaf spaces of the site model: the spaces gas tests are taken in.

use std::collections::BTreeSet;

use permo_core::SpaceId;
use permo_mod_zones::SiteModel;
use permo_spatial::{Aabb, Shape, intersects};

/// Spaces no other space names as its parent.
pub fn leaf_spaces(model: &SiteModel) -> BTreeSet<SpaceId> {
    let parents: BTreeSet<&SpaceId> = model
        .spaces
        .values()
        .filter_map(|s| s.parent.as_ref())
        .collect();
    model
        .spaces
        .keys()
        .filter(|id| !parents.contains(id))
        .cloned()
        .collect()
}

/// The leaf spaces at or beneath `space`, in id order: the space itself if
/// it is a leaf, none if it is unknown.
pub fn leaves_under(model: &SiteModel, space: &SpaceId) -> Vec<SpaceId> {
    if !model.spaces.contains_key(space) {
        return Vec::new();
    }
    leaf_spaces(model)
        .into_iter()
        .filter(|leaf| is_at_or_under(model, leaf, space))
        .collect()
}

/// Whether `ancestor` is `space` or one of its parents. The site model
/// refuses parent cycles; the walk is bounded anyway.
fn is_at_or_under(model: &SiteModel, space: &SpaceId, ancestor: &SpaceId) -> bool {
    let mut cur = Some(space);
    for _ in 0..=model.spaces.len() {
        match cur {
            Some(id) if id == ancestor => return true,
            Some(id) => cur = model.spaces.get(id).and_then(|s| s.parent.as_ref()),
            None => return false,
        }
    }
    false
}

/// The leaf spaces `volume` overlaps with positive volume, in id order.
/// Touching a leaf's face is not an overlap, so work in one room does not
/// need a test of the room below. A malformed volume overlaps every leaf
/// (fail closed, as `intersects` does).
pub fn leaves_overlapping(model: &SiteModel, volume: &Shape) -> Vec<SpaceId> {
    if volume.validate().is_err() {
        return leaf_spaces(model).into_iter().collect();
    }
    leaf_spaces(model)
        .into_iter()
        .filter(|leaf| {
            model
                .space_shape(leaf)
                .is_some_and(|shape| overlaps(shape, volume))
        })
        .collect()
}

/// Positive-volume overlap: the bounding boxes overlap on every axis with
/// open intervals and the shapes intersect. The shape test is the
/// conservative one the conflict constraints use, so for round shapes it
/// may count a mere touch as overlap: that only ever asks for more tests.
fn overlaps(a: &Shape, b: &Shape) -> bool {
    match (a, b) {
        (Shape::Union { parts }, other) | (other, Shape::Union { parts }) => {
            parts.iter().any(|p| overlaps(p, other))
        }
        _ => open_overlap(&a.aabb(), &b.aabb()) && intersects(a, b),
    }
}

fn open_overlap(a: &Aabb, b: &Aabb) -> bool {
    a.min.x < b.max.x
        && b.min.x < a.max.x
        && a.min.y < b.max.y
        && b.min.y < a.max.y
        && a.min.z < b.max.z
        && b.min.z < a.max.z
}
