//! R-tree index of activity reach bounds.

use std::collections::{BTreeMap, BTreeSet};

use permo_core::ActivityId;
use rstar::{AABB, RTree, RTreeObject};

use crate::Aabb;

/// Finite stand-in for infinity in R-tree envelopes (metres); conservative for any real site.
const CLAMP: f64 = 1e12;

fn clamp(v: f64, nan_fallback: f64) -> f64 {
    if v.is_nan() {
        nan_fallback
    } else {
        v.clamp(-CLAMP, CLAMP)
    }
}

fn envelope(b: &Aabb) -> AABB<[f64; 3]> {
    if has_nan(b) {
        // Fail-safe: a NaN bound matches everywhere.
        return AABB::from_corners([-CLAMP; 3], [CLAMP; 3]);
    }
    AABB::from_corners(
        [
            clamp(b.min.x, -CLAMP),
            clamp(b.min.y, -CLAMP),
            clamp(b.min.z, -CLAMP),
        ],
        [
            clamp(b.max.x, CLAMP),
            clamp(b.max.y, CLAMP),
            clamp(b.max.z, CLAMP),
        ],
    )
}

fn has_nan(b: &Aabb) -> bool {
    [b.min.x, b.min.y, b.min.z, b.max.x, b.max.y, b.max.z]
        .iter()
        .any(|v| v.is_nan())
}

#[derive(Debug, Clone, PartialEq)]
struct Entry {
    id: ActivityId,
    env: AABB<[f64; 3]>,
}

impl RTreeObject for Entry {
    type Envelope = AABB<[f64; 3]>;

    fn envelope(&self) -> Self::Envelope {
        self.env
    }
}

/// Spatial index over activity reach bounds. Queries never miss entries whose
/// bounds touch or overlap the query; they may only over-report via the tree
/// and are then re-filtered with exact `Aabb::intersects`.
#[derive(Clone, Debug, Default)]
pub struct SpatialIndex {
    tree: RTree<Entry>,
    bounds: BTreeMap<ActivityId, Aabb>,
}

impl SpatialIndex {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or replace the bounds of `id`.
    pub fn insert(&mut self, id: ActivityId, bounds: Aabb) {
        self.remove(&id);
        self.tree.insert(Entry {
            id: id.clone(),
            env: envelope(&bounds),
        });
        self.bounds.insert(id, bounds);
    }

    /// Remove `id`; returns whether it was present.
    pub fn remove(&mut self, id: &ActivityId) -> bool {
        let Some(b) = self.bounds.remove(id) else {
            return false;
        };
        self.tree.remove(&Entry {
            id: id.clone(),
            env: envelope(&b),
        });
        true
    }

    /// Ids whose bounds overlap or touch `bounds` (closed intervals). NaN
    /// bounds match everything (fail-safe).
    #[must_use]
    pub fn query(&self, bounds: &Aabb) -> BTreeSet<ActivityId> {
        let query_nan = has_nan(bounds);
        self.tree
            .locate_in_envelope_intersecting(&envelope(bounds))
            .filter(|e| {
                self.bounds
                    .get(&e.id)
                    .is_none_or(|exact| query_nan || has_nan(exact) || exact.intersects(bounds))
            })
            .map(|e| e.id.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Vec3;

    fn bx(min: [f64; 3], max: [f64; 3]) -> Aabb {
        Aabb {
            min: Vec3 {
                x: min[0],
                y: min[1],
                z: min[2],
            },
            max: Vec3 {
                x: max[0],
                y: max[1],
                z: max[2],
            },
        }
    }

    fn id(s: &str) -> ActivityId {
        ActivityId::new(s)
    }

    #[test]
    fn query_finds_overlapping_and_touching() {
        let mut idx = SpatialIndex::new();
        idx.insert(id("a"), bx([0.0; 3], [1.0; 3]));
        idx.insert(id("far"), bx([10.0; 3], [11.0; 3]));
        let overlap = idx.query(&bx([0.5; 3], [2.0; 3]));
        assert_eq!(overlap, BTreeSet::from([id("a")]));
        let touch = idx.query(&bx([1.0; 3], [2.0; 3]));
        assert_eq!(touch, BTreeSet::from([id("a")]));
        assert!(idx.query(&bx([1.5; 3], [2.0; 3])).is_empty());
    }

    #[test]
    fn remove_then_query_empty() {
        let mut idx = SpatialIndex::new();
        idx.insert(id("a"), bx([0.0; 3], [1.0; 3]));
        assert!(idx.remove(&id("a")));
        assert!(!idx.remove(&id("a")));
        assert!(idx.query(&bx([0.0; 3], [1.0; 3])).is_empty());
    }

    #[test]
    fn reinsert_replaces_bounds() {
        let mut idx = SpatialIndex::new();
        idx.insert(id("a"), bx([0.0; 3], [1.0; 3]));
        idx.insert(id("a"), bx([10.0; 3], [11.0; 3]));
        assert!(idx.query(&bx([0.0; 3], [1.0; 3])).is_empty());
        assert_eq!(idx.query(&bx([10.0; 3], [10.5; 3])).len(), 1);
    }

    #[test]
    fn infinite_bounds_are_found() {
        let mut idx = SpatialIndex::new();
        idx.insert(id("a"), bx([0.0, 0.0, f64::NEG_INFINITY], [1.0, 1.0, 5.0]));
        let hit = idx.query(&bx([0.0, 0.0, -1010.0], [1.0, 1.0, -1000.0]));
        assert_eq!(hit, BTreeSet::from([id("a")]));
    }

    #[test]
    fn beyond_clamp_is_not_a_false_negative() {
        let mut idx = SpatialIndex::new();
        idx.insert(id("a"), bx([0.0, 0.0, 2e12], [1.0, 1.0, 3e12]));
        assert_eq!(
            idx.query(&bx([0.0, 0.0, 2.5e12], [1.0, 1.0, 4e12])).len(),
            1
        );
        assert!(
            idx.query(&bx([0.0, 0.0, 5e12], [1.0, 1.0, 6e12]))
                .is_empty()
        );
    }

    #[test]
    fn nan_bounds_match_everything() {
        let mut idx = SpatialIndex::new();
        idx.insert(id("nan"), bx([f64::NAN, 0.0, 0.0], [1.0, 1.0, 1.0]));
        idx.insert(id("far"), bx([100.0; 3], [101.0; 3]));
        assert!(idx.query(&bx([50.0; 3], [51.0; 3])).contains(&id("nan")));
        let q = idx.query(&bx([f64::NAN; 3], [1.0; 3]));
        assert_eq!(q.len(), 2);
    }
}
