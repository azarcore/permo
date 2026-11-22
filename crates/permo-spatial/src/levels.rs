use crate::GeometryError;
use permo_core::SpaceId;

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
    /// on a slab belongs to the storey above it). Returns `NEG_INFINITY` when `z`
    /// is in no level or there are not enough levels below. `floors == 0`
    /// returns `z` unchanged.
    #[must_use]
    pub fn extend_down(&self, z: f64, floors: u32) -> f64 {
        if floors == 0 {
            return z;
        }
        let Some(i) = self.levels.iter().position(|l| l.z_min <= z && z < l.z_max) else {
            return f64::NEG_INFINITY;
        };
        usize::try_from(floors)
            .ok()
            .and_then(|f| i.checked_sub(f))
            .and_then(|j| self.levels.get(j))
            .map_or(f64::NEG_INFINITY, |l| l.z_min)
    }

    /// `z_max` of the level `floors` above the level containing `z`.
    ///
    /// A level contains `z` when `z_min < z <= z_max` (a shape whose top touches
    /// a slab belongs to the storey below it). Returns `INFINITY` when `z` is in
    /// no level or there are not enough levels above. `floors == 0` returns `z`
    /// unchanged.
    #[must_use]
    pub fn extend_up(&self, z: f64, floors: u32) -> f64 {
        if floors == 0 {
            return z;
        }
        let Some(i) = self.levels.iter().position(|l| l.z_min < z && z <= l.z_max) else {
            return f64::INFINITY;
        };
        usize::try_from(floors)
            .ok()
            .and_then(|f| i.checked_add(f))
            .and_then(|j| self.levels.get(j))
            .map_or(f64::INFINITY, |l| l.z_max)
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
        assert_eq!(t.extend_up(5.0, 1), f64::INFINITY);
        assert_eq!(t.extend_up(-1.0, 1), f64::INFINITY);
        assert_eq!(t.extend_down(f64::NAN, 1), f64::NEG_INFINITY);
        assert_eq!(t.extend_up(f64::NAN, 1), f64::INFINITY);
        assert_eq!(t.extend_down(5.0, u32::MAX), f64::NEG_INFINITY);
        assert_eq!(t.extend_up(1.0, u32::MAX), f64::INFINITY);
    }

    #[test]
    fn floors_down_outside_levels_is_unbounded() {
        let t = two_levels();
        assert_eq!(t.extend_down(10.0, 1), f64::NEG_INFINITY);
        assert_eq!(t.extend_down(5.0, 1), 0.0);
        assert_eq!(t.extend_down(5.0, 2), f64::NEG_INFINITY);
        assert_eq!(t.extend_up(1.0, 1), 8.0);
    }
}
