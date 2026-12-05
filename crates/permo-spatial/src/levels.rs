use crate::GeometryError;
use permo_core::SpaceId;

/// How far (metres) "every storey below / above" reaches when the building
/// has no such storey. Finite so a reach recorded in an event stays
/// encodable (JSON has no infinity), and far beyond any real site, so
/// intersection results are the same as for an unbounded reach.
pub const UNBOUNDED_EXTENT: f64 = 1.0e6;

/// One storey of a building: a vertical slab `[z_min, z_max]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Level {
    pub space: SpaceId,
    pub z_min: f64,
    pub z_max: f64,
}

/// Levels sorted by `z_min`, pairwise non-overlapping (touching is allowed).
#[derive(Debug, Clone, PartialEq)]
pub struct LevelTable {
    levels: Vec<Level>,
}

impl LevelTable {
    /// Sorts by `z_min` and rejects non-finite, empty or overlapping levels.
    pub fn new(mut levels: Vec<Level>) -> Result<LevelTable, GeometryError> {
        for l in &levels {
            if !l.z_min.is_finite() || !l.z_max.is_finite() {
                return Err(GeometryError::NonFinite);
            }
            if l.z_min >= l.z_max {
                return Err(GeometryError::EmptyZRange);
            }
        }
        levels.sort_by(|a, b| a.z_min.total_cmp(&b.z_min));
        if levels.windows(2).any(|w| match w {
            [lo, hi] => hi.z_min < lo.z_max,
            _ => false,
        }) {
            return Err(GeometryError::OverlappingLevels);
        }
        Ok(LevelTable { levels })
    }

    /// `z_min` of the level `floors` below the level containing `z`.
    ///
    /// A level contains `z` when `z_min <= z < z_max` (a shape whose bottom sits
    /// on a slab belongs to the storey above it). Returns `-UNBOUNDED_EXTENT`
    /// ("everything below", finite so it stays recordable) when `z` is in no
    /// level or there are not enough levels below. `floors == 0` returns `z`
    /// unchanged.
    #[must_use]
    pub fn extend_down(&self, z: f64, floors: u32) -> f64 {
        if floors == 0 {
            return z;
        }
        let Some(i) = self.levels.iter().position(|l| l.z_min <= z && z < l.z_max) else {
            return -UNBOUNDED_EXTENT;
        };
        usize::try_from(floors)
            .ok()
            .and_then(|f| i.checked_sub(f))
            .and_then(|j| self.levels.get(j))
            .map_or(-UNBOUNDED_EXTENT, |l| l.z_min)
    }

    /// `z_max` of the level `floors` above the level containing `z`.
    ///
    /// A level contains `z` when `z_min < z <= z_max` (a shape whose top touches
    /// a slab belongs to the storey below it). Returns `UNBOUNDED_EXTENT`
    /// ("everything above", finite so it stays recordable) when `z` is in no
    /// level or there are not enough levels above. `floors == 0` returns `z`
    /// unchanged.
    #[must_use]
    pub fn extend_up(&self, z: f64, floors: u32) -> f64 {
        if floors == 0 {
            return z;
        }
        let Some(i) = self.levels.iter().position(|l| l.z_min < z && z <= l.z_max) else {
            return UNBOUNDED_EXTENT;
        };
        usize::try_from(floors)
            .ok()
            .and_then(|f| i.checked_add(f))
            .and_then(|j| self.levels.get(j))
            .map_or(UNBOUNDED_EXTENT, |l| l.z_max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use permo_core::SpaceId;

    pub(crate) fn two_levels() -> LevelTable {
        LevelTable::new(vec![
            Level {
                space: SpaceId::new("L2"),
                z_min: 4.0,
                z_max: 8.0,
            },
            Level {
                space: SpaceId::new("L1"),
                z_min: 0.0,
                z_max: 4.0,
            },
        ])
        .unwrap()
    }

    #[test]
    fn levels_validated() {
        let lvl = |z0: f64, z1: f64| Level {
            space: SpaceId::new("x"),
            z_min: z0,
            z_max: z1,
        };
        assert_eq!(
            LevelTable::new(vec![lvl(0.0, 4.0), lvl(3.0, 8.0)]),
            Err(GeometryError::OverlappingLevels)
        );
        assert_eq!(
            LevelTable::new(vec![lvl(4.0, 4.0)]),
            Err(GeometryError::EmptyZRange)
        );
        assert_eq!(
            LevelTable::new(vec![lvl(0.0, f64::INFINITY)]),
            Err(GeometryError::NonFinite)
        );
        assert!(LevelTable::new(vec![]).is_ok());
    }

    #[test]
    fn extend_edge_cases() {
        let t = two_levels();
        assert_eq!(t.extend_down(5.0, 0), 5.0);
        assert_eq!(t.extend_up(5.0, 0), 5.0);
        // Bottom on the slab at 4 is on L2; one floor down is L1.
        assert_eq!(t.extend_down(4.0, 1), 0.0);
        // Top at the slab at 4 is on L1; one floor up is L2.
        assert_eq!(t.extend_up(4.0, 1), 8.0);
        assert_eq!(t.extend_up(5.0, 1), UNBOUNDED_EXTENT);
        assert_eq!(t.extend_up(-1.0, 1), UNBOUNDED_EXTENT);
        assert_eq!(t.extend_down(f64::NAN, 1), -UNBOUNDED_EXTENT);
        assert_eq!(t.extend_up(f64::NAN, 1), UNBOUNDED_EXTENT);
        assert_eq!(t.extend_down(5.0, u32::MAX), -UNBOUNDED_EXTENT);
        assert_eq!(t.extend_up(1.0, u32::MAX), UNBOUNDED_EXTENT);
    }

    #[test]
    fn floors_down_outside_levels_is_unbounded() {
        let t = two_levels();
        assert_eq!(t.extend_down(10.0, 1), -UNBOUNDED_EXTENT);
        assert_eq!(t.extend_down(5.0, 1), 0.0);
        assert_eq!(t.extend_down(5.0, 2), -UNBOUNDED_EXTENT);
        assert_eq!(t.extend_up(1.0, 1), 8.0);
    }

    // A reach recorded in an event must be encodable: JSON has no infinity,
    // so "everything below / above" is the finite sentinel, never infinite.

    #[test]
    fn extend_down_below_lowest_level_is_finite() {
        let t = two_levels();
        // On L1, the lowest level: no storey below it.
        for floors in [1, 2, u32::MAX] {
            let z = t.extend_down(0.0, floors);
            assert!(z.is_finite(), "{floors}: {z}");
            assert_eq!(z, -UNBOUNDED_EXTENT);
        }
        assert_eq!(t.extend_down(5.0, 2), -UNBOUNDED_EXTENT);
    }

    #[test]
    fn extend_up_above_top_level_is_finite() {
        let t = two_levels();
        // On L2, the top level: no storey above it.
        for floors in [1, 2, u32::MAX] {
            let z = t.extend_up(8.0, floors);
            assert!(z.is_finite(), "{floors}: {z}");
            assert_eq!(z, UNBOUNDED_EXTENT);
        }
        assert_eq!(t.extend_up(1.0, 2), UNBOUNDED_EXTENT);
    }

    #[test]
    fn extend_outside_any_level_is_finite() {
        let t = two_levels();
        let empty = LevelTable::new(vec![]).unwrap();
        for z in [-1.0, 20.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for table in [&t, &empty] {
                assert_eq!(table.extend_down(z, 1), -UNBOUNDED_EXTENT, "{z}");
                assert_eq!(table.extend_up(z, 1), UNBOUNDED_EXTENT, "{z}");
            }
        }
    }
}
