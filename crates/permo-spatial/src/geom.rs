use serde::{Deserialize, Serialize};
use thiserror::Error;

/// A point or vector in building space (metres).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// Axis-aligned bounding box with closed intervals.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    /// Closed-interval overlap: touching boxes intersect.
    #[must_use]
    pub fn intersects(&self, o: &Aabb) -> bool {
        self.min.x <= o.max.x
            && o.min.x <= self.max.x
            && self.min.y <= o.max.y
            && o.min.y <= self.max.y
            && self.min.z <= o.max.z
            && o.min.z <= self.max.z
    }

    #[must_use]
    pub fn union(&self, o: &Aabb) -> Aabb {
        Aabb {
            min: Vec3 {
                x: self.min.x.min(o.min.x),
                y: self.min.y.min(o.min.y),
                z: self.min.z.min(o.min.z),
            },
            max: Vec3 {
                x: self.max.x.max(o.max.x),
                y: self.max.y.max(o.max.y),
                z: self.max.z.max(o.max.z),
            },
        }
    }

    #[must_use]
    pub fn contains_aabb(&self, o: &Aabb) -> bool {
        self.min.x <= o.min.x
            && self.min.y <= o.min.y
            && self.min.z <= o.min.z
            && self.max.x >= o.max.x
            && self.max.y >= o.max.y
            && self.max.z >= o.max.z
    }
}

#[derive(Debug, Clone, PartialEq, Error)]
pub enum GeometryError {
    #[error("non-finite number in shape")]
    NonFinite,
    #[error("radius must be positive")]
    NonPositiveRadius,
    #[error("z_min must be less than z_max")]
    EmptyZRange,
    #[error("box min exceeds max on some axis")]
    InvertedBox,
    #[error("polygon needs at least 3 points")]
    PolygonTooSmall,
    #[error("union must have at least one part")]
    EmptyUnion,
    #[error("levels overlap vertically")]
    OverlappingLevels,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Shape {
    Box(Aabb),
    Prism {
        polygon: Vec<[f64; 2]>,
        z_min: f64,
        z_max: f64,
    },
    Cylinder {
        center: [f64; 2],
        radius: f64,
        z_min: f64,
        z_max: f64,
    },
    Sphere {
        center: Vec3,
        radius: f64,
    },
    Union {
        parts: Vec<Shape>,
    },
}

fn check_finite(vals: &[f64]) -> Result<(), GeometryError> {
    if vals.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(GeometryError::NonFinite)
    }
}

fn check_z(z_min: f64, z_max: f64) -> Result<(), GeometryError> {
    check_finite(&[z_min, z_max])?;
    if z_min < z_max {
        Ok(())
    } else {
        Err(GeometryError::EmptyZRange)
    }
}

fn check_radius(radius: f64) -> Result<(), GeometryError> {
    check_finite(&[radius])?;
    if radius > 0.0 {
        Ok(())
    } else {
        Err(GeometryError::NonPositiveRadius)
    }
}

impl Shape {
    /// Reject malformed shapes. Must pass before `aabb` is meaningful.
    pub fn validate(&self) -> Result<(), GeometryError> {
        match self {
            Shape::Box(b) => {
                check_finite(&[b.min.x, b.min.y, b.min.z, b.max.x, b.max.y, b.max.z])?;
                if b.min.x > b.max.x || b.min.y > b.max.y || b.min.z > b.max.z {
                    return Err(GeometryError::InvertedBox);
                }
                Ok(())
            }
            Shape::Prism {
                polygon,
                z_min,
                z_max,
            } => {
                if polygon.len() < 3 {
                    return Err(GeometryError::PolygonTooSmall);
                }
                for p in polygon {
                    check_finite(p)?;
                }
                check_z(*z_min, *z_max)
            }
            Shape::Cylinder {
                center,
                radius,
                z_min,
                z_max,
            } => {
                check_finite(center)?;
                check_radius(*radius)?;
                check_z(*z_min, *z_max)
            }
            Shape::Sphere { center, radius } => {
                check_finite(&[center.x, center.y, center.z])?;
                check_radius(*radius)
            }
            Shape::Union { parts } => {
                if parts.is_empty() {
                    return Err(GeometryError::EmptyUnion);
                }
                parts.iter().try_for_each(Shape::validate)
            }
        }
    }

    /// Exact bounding box of a validated shape.
    #[must_use]
    pub fn aabb(&self) -> Aabb {
        match self {
            Shape::Box(b) => *b,
            Shape::Prism {
                polygon,
                z_min,
                z_max,
            } => {
                let (mut x0, mut y0) = (f64::INFINITY, f64::INFINITY);
                let (mut x1, mut y1) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
                for [x, y] in polygon {
                    x0 = x0.min(*x);
                    y0 = y0.min(*y);
                    x1 = x1.max(*x);
                    y1 = y1.max(*y);
                }
                Aabb {
                    min: Vec3 {
                        x: x0,
                        y: y0,
                        z: *z_min,
                    },
                    max: Vec3 {
                        x: x1,
                        y: y1,
                        z: *z_max,
                    },
                }
            }
            Shape::Cylinder {
                center,
                radius,
                z_min,
                z_max,
            } => Aabb {
                min: Vec3 {
                    x: center[0] - radius,
                    y: center[1] - radius,
                    z: *z_min,
                },
                max: Vec3 {
                    x: center[0] + radius,
                    y: center[1] + radius,
                    z: *z_max,
                },
            },
            Shape::Sphere { center, radius } => Aabb {
                min: Vec3 {
                    x: center.x - radius,
                    y: center.y - radius,
                    z: center.z - radius,
                },
                max: Vec3 {
                    x: center.x + radius,
                    y: center.y + radius,
                    z: center.z + radius,
                },
            },
            Shape::Union { parts } => parts
                .iter()
                .map(Shape::aabb)
                .reduce(|a, b| a.union(&b))
                .unwrap_or(Aabb {
                    min: Vec3 {
                        x: 0.0,
                        y: 0.0,
                        z: 0.0,
                    },
                    max: Vec3 {
                        x: 0.0,
                        y: 0.0,
                        z: 0.0,
                    },
                }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3 { x, y, z }
    }

    fn unit_box(ox: f64) -> Aabb {
        Aabb {
            min: v(ox, 0.0, 0.0),
            max: v(ox + 1.0, 1.0, 1.0),
        }
    }

    #[test]
    fn invalid_shapes_rejected() {
        let nan = Shape::Box(Aabb {
            min: v(f64::NAN, 0.0, 0.0),
            max: v(1.0, 1.0, 1.0),
        });
        assert!(nan.validate().is_err());
        let r0 = Shape::Sphere {
            center: v(0.0, 0.0, 0.0),
            radius: 0.0,
        };
        assert!(r0.validate().is_err());
        let flat = Shape::Cylinder {
            center: [0.0, 0.0],
            radius: 1.0,
            z_min: 2.0,
            z_max: 2.0,
        };
        assert!(flat.validate().is_err());
        let tri2 = Shape::Prism {
            polygon: vec![[0.0, 0.0], [1.0, 0.0]],
            z_min: 0.0,
            z_max: 1.0,
        };
        assert!(tri2.validate().is_err());
        assert!(Shape::Union { parts: vec![] }.validate().is_err());
        let inverted = Shape::Box(Aabb {
            min: v(2.0, 0.0, 0.0),
            max: v(1.0, 1.0, 1.0),
        });
        assert!(inverted.validate().is_err());
        let nested_bad = Shape::Union { parts: vec![r0] };
        assert!(nested_bad.validate().is_err());
        assert!(Shape::Box(unit_box(0.0)).validate().is_ok());
    }

    #[test]
    fn aabb_of_each_shape() {
        let cyl = Shape::Cylinder {
            center: [5.0, 5.0],
            radius: 2.0,
            z_min: 0.0,
            z_max: 3.0,
        };
        assert_eq!(
            cyl.aabb(),
            Aabb {
                min: v(3.0, 3.0, 0.0),
                max: v(7.0, 7.0, 3.0)
            }
        );
        let prism = Shape::Prism {
            polygon: vec![[0.0, 0.0], [4.0, 0.0], [0.0, 2.0]],
            z_min: 1.0,
            z_max: 2.0,
        };
        assert_eq!(
            prism.aabb(),
            Aabb {
                min: v(0.0, 0.0, 1.0),
                max: v(4.0, 2.0, 2.0)
            }
        );
        let sph = Shape::Sphere {
            center: v(1.0, 1.0, 1.0),
            radius: 1.0,
        };
        assert_eq!(
            sph.aabb(),
            Aabb {
                min: v(0.0, 0.0, 0.0),
                max: v(2.0, 2.0, 2.0)
            }
        );
        let u = Shape::Union {
            parts: vec![cyl.clone(), prism.clone()],
        };
        assert_eq!(u.aabb(), cyl.aabb().union(&prism.aabb()));
        assert_eq!(Shape::Box(unit_box(0.0)).aabb(), unit_box(0.0));
    }

    #[test]
    fn touching_faces_intersect() {
        assert!(unit_box(0.0).intersects(&unit_box(1.0)));
        assert!(!unit_box(0.0).intersects(&unit_box(1.5)));
    }

    #[test]
    fn contains_aabb_works() {
        let big = Aabb {
            min: v(0.0, 0.0, 0.0),
            max: v(10.0, 10.0, 10.0),
        };
        assert!(big.contains_aabb(&unit_box(1.0)));
        assert!(big.contains_aabb(&big));
        assert!(!unit_box(1.0).contains_aabb(&big));
    }
}
