use crate::{Aabb, LevelTable, Shape, UNBOUNDED_EXTENT, Vec3};
use serde::{Deserialize, Serialize};

/// How far an activity's effect reaches beyond its work area (metres / storeys).
/// Unknown keys are rejected: a typo must not silently become zero reach.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reach {
    #[serde(default)]
    pub horizontal: f64,
    #[serde(default)]
    pub up: f64,
    #[serde(default)]
    pub down: f64,
    #[serde(default)]
    pub floors_up: u32,
    #[serde(default)]
    pub floors_down: u32,
}

/// Absolute slack (metres) for the exact round-shape tests, so floating-point
/// rounding on touching shapes can only produce a false positive.
const ROUND_SLACK: f64 = 1e-9;

/// Negative distances mean "no reach"; NaN is unknown and treated as
/// unbounded. Unbounded is capped at [`UNBOUNDED_EXTENT`], so adding it to a
/// finite coordinate can never overflow to infinity.
fn sanitize(d: f64) -> f64 {
    if d.is_nan() {
        UNBOUNDED_EXTENT
    } else {
        d.clamp(0.0, UNBOUNDED_EXTENT)
    }
}

/// The effect region of `shape` under `reach`. Always contains `shape`; may be
/// larger (conservative). Finite for a finite `shape`: "every floor below /
/// above" and unknown reach stop at [`UNBOUNDED_EXTENT`] beyond the shape or
/// the building, so the region stays recordable.
#[must_use]
pub fn inflate(shape: &Shape, reach: &Reach, levels: &LevelTable) -> Shape {
    let h = sanitize(reach.horizontal);
    let up = sanitize(reach.up);
    let down = sanitize(reach.down);
    let z_lo = |z_min: f64| (z_min - down).min(levels.extend_down(z_min, reach.floors_down));
    let z_hi = |z_max: f64| (z_max + up).max(levels.extend_up(z_max, reach.floors_up));
    let grown_box = |b: &Aabb| {
        Shape::Box(Aabb {
            min: Vec3 {
                x: b.min.x - h,
                y: b.min.y - h,
                z: z_lo(b.min.z),
            },
            max: Vec3 {
                x: b.max.x + h,
                y: b.max.y + h,
                z: z_hi(b.max.z),
            },
        })
    };
    match shape {
        Shape::Box(b) => grown_box(b),
        Shape::Cylinder {
            center,
            radius,
            z_min,
            z_max,
        } => Shape::Cylinder {
            center: *center,
            radius: radius + h,
            z_min: z_lo(*z_min),
            z_max: z_hi(*z_max),
        },
        Shape::Sphere { .. } | Shape::Prism { .. } => grown_box(&shape.aabb()),
        Shape::Union { parts } => Shape::Union {
            parts: parts.iter().map(|p| inflate(p, reach, levels)).collect(),
        },
    }
}

/// True if `shape` contains a NaN anywhere or an empty union. Such shapes are
/// malformed and must never be reported as disjoint.
fn malformed(shape: &Shape) -> bool {
    match shape {
        Shape::Box(b) => [b.min.x, b.min.y, b.min.z, b.max.x, b.max.y, b.max.z]
            .iter()
            .any(|v| v.is_nan()),
        Shape::Prism {
            polygon,
            z_min,
            z_max,
        } => z_min.is_nan() || z_max.is_nan() || polygon.iter().flatten().any(|v| v.is_nan()),
        Shape::Cylinder {
            center,
            radius,
            z_min,
            z_max,
        } => [center[0], center[1], *radius, *z_min, *z_max]
            .iter()
            .any(|v| v.is_nan()),
        Shape::Sphere { center, radius } => [center.x, center.y, center.z, *radius]
            .iter()
            .any(|v| v.is_nan()),
        Shape::Union { parts } => parts.is_empty() || parts.iter().any(malformed),
    }
}

fn z_overlap(a0: f64, a1: f64, b0: f64, b1: f64) -> bool {
    a0 <= b1 && b0 <= a1
}

fn box_cylinder(b: &Aabb, center: [f64; 2], radius: f64, z_min: f64, z_max: f64) -> bool {
    if !z_overlap(b.min.z, b.max.z, z_min, z_max) {
        return false;
    }
    // Closest point of the box footprint to the disc centre. `max`/`min` (not
    // `clamp`) so infinite box bounds never produce NaN.
    let px = center[0].max(b.min.x).min(b.max.x);
    let py = center[1].max(b.min.y).min(b.max.y);
    (center[0] - px).hypot(center[1] - py) <= radius + ROUND_SLACK
}

/// Conservative intersection test: may return true for disjoint shapes, never
/// false for touching or overlapping ones. All comparisons are closed.
#[must_use]
pub fn intersects(a: &Shape, b: &Shape) -> bool {
    if malformed(a) || malformed(b) {
        return true;
    }
    match (a, b) {
        (Shape::Union { parts }, other) | (other, Shape::Union { parts }) => {
            parts.iter().any(|p| intersects(p, other))
        }
        _ if !a.aabb().intersects(&b.aabb()) => false,
        (Shape::Box(_), Shape::Box(_)) => true,
        (
            Shape::Box(bx),
            Shape::Cylinder {
                center,
                radius,
                z_min,
                z_max,
            },
        )
        | (
            Shape::Cylinder {
                center,
                radius,
                z_min,
                z_max,
            },
            Shape::Box(bx),
        ) => box_cylinder(bx, *center, *radius, *z_min, *z_max),
        (
            Shape::Cylinder {
                center: c1,
                radius: r1,
                z_min: a0,
                z_max: a1,
            },
            Shape::Cylinder {
                center: c2,
                radius: r2,
                z_min: b0,
                z_max: b1,
            },
        ) => {
            z_overlap(*a0, *a1, *b0, *b1)
                && (c1[0] - c2[0]).hypot(c1[1] - c2[1]) <= r1 + r2 + ROUND_SLACK
        }
        // Every other pair: the AABB result (already known to overlap).
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Aabb, LevelTable, Vec3};
    use permo_core::SpaceId;
    use proptest::prelude::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3 { x, y, z }
    }

    fn levels() -> LevelTable {
        LevelTable::new(vec![
            crate::Level {
                space: SpaceId::new("L1"),
                z_min: 0.0,
                z_max: 4.0,
            },
            crate::Level {
                space: SpaceId::new("L2"),
                z_min: 4.0,
                z_max: 8.0,
            },
        ])
        .unwrap()
    }

    fn unit_cube() -> Shape {
        Shape::Box(Aabb {
            min: v(0.0, 0.0, 0.0),
            max: v(1.0, 1.0, 1.0),
        })
    }

    fn cyl(cx: f64, cy: f64, r: f64) -> Shape {
        Shape::Cylinder {
            center: [cx, cy],
            radius: r,
            z_min: 0.0,
            z_max: 1.0,
        }
    }

    #[test]
    fn reach_rejects_unknown_fields() {
        assert!(toml::from_str::<Reach>("floor_down = 1").is_err());
        assert!(toml::from_str::<Reach>("horizontal_m = 10.0").is_err());
        let r: Reach = toml::from_str("floors_down = 1\nhorizontal = 10.0").unwrap();
        assert_eq!(
            r,
            Reach {
                horizontal: 10.0,
                floors_down: 1,
                ..Reach::default()
            }
        );
        assert_eq!(toml::from_str::<Reach>("").unwrap(), Reach::default());
    }

    #[test]
    fn inflate_box_and_cylinder() {
        let reach = Reach {
            horizontal: 11.0,
            floors_down: 1,
            ..Reach::default()
        };
        let b = Shape::Box(Aabb {
            min: v(0.0, 0.0, 4.0),
            max: v(2.0, 2.0, 6.0),
        });
        let out = inflate(&b, &reach, &levels());
        assert!(matches!(out, Shape::Box(_)));
        assert_eq!(
            out.aabb(),
            Aabb {
                min: v(-11.0, -11.0, 0.0),
                max: v(13.0, 13.0, 6.0)
            }
        );
        let c = Shape::Cylinder {
            center: [0.0, 0.0],
            radius: 1.0,
            z_min: 4.0,
            z_max: 6.0,
        };
        match inflate(&c, &reach, &levels()) {
            Shape::Cylinder { radius, .. } => assert_eq!(radius, 12.0),
            other => panic!("expected cylinder, got {other:?}"),
        }
    }

    #[test]
    fn inflate_sphere_prism_union_and_unbounded_z() {
        let reach = Reach {
            horizontal: 1.0,
            up: 0.5,
            down: 0.5,
            floors_down: 5,
            floors_up: 0,
        };
        let s = Shape::Sphere {
            center: v(0.0, 0.0, 2.0),
            radius: 1.0,
        };
        let out = inflate(&s, &reach, &levels());
        assert_eq!(
            out,
            Shape::Box(Aabb {
                min: v(-2.0, -2.0, -UNBOUNDED_EXTENT),
                max: v(2.0, 2.0, 3.5)
            })
        );
        let p = Shape::Prism {
            polygon: vec![[0.0, 0.0], [4.0, 0.0], [0.0, 2.0]],
            z_min: 1.0,
            z_max: 2.0,
        };
        let u = Shape::Union {
            parts: vec![p.clone(), s.clone()],
        };
        match inflate(&u, &reach, &levels()) {
            Shape::Union { parts } => {
                assert_eq!(parts.len(), 2);
                assert!(matches!(parts[0], Shape::Box(_)));
            }
            other => panic!("expected union, got {other:?}"),
        }
        // "Every floor below" still intersects anything below.
        let below = Shape::Box(Aabb {
            min: v(0.0, 0.0, -1000.0),
            max: v(1.0, 1.0, -999.0),
        });
        assert!(intersects(&out, &below));
        assert!(out.aabb().contains_aabb(&s.aabb()));
    }

    #[test]
    fn invalid_reach_is_conservative() {
        let reach = Reach {
            horizontal: f64::NAN,
            up: -3.0,
            ..Reach::default()
        };
        let out = inflate(&unit_cube(), &reach, &levels());
        let bb = out.aabb();
        assert!(bb.contains_aabb(&unit_cube().aabb()));
        assert_eq!(bb.min.x, -UNBOUNDED_EXTENT);
        assert_eq!(bb.max.z, 1.0);
    }

    /// Every coordinate of `shape`'s bounding box, plus a cylinder's radius.
    fn all_finite(shape: &Shape) -> bool {
        let bb = shape.aabb();
        let radius_ok = match shape {
            Shape::Cylinder { radius, .. } => radius.is_finite(),
            Shape::Union { parts } => parts.iter().all(all_finite),
            _ => true,
        };
        radius_ok
            && [bb.min.x, bb.min.y, bb.min.z, bb.max.x, bb.max.y, bb.max.z]
                .iter()
                .all(|v| v.is_finite())
    }

    #[test]
    fn inflate_of_finite_shape_is_finite() {
        // Unknown (NaN), huge and floors-beyond-the-building reaches all
        // give a finite, recordable effect region that contains the shape.
        let big = Shape::Box(Aabb {
            min: v(-f64::MAX, -f64::MAX, -f64::MAX),
            max: v(f64::MAX, f64::MAX, f64::MAX),
        });
        let cylinder = Shape::Cylinder {
            center: [0.0, 0.0],
            radius: f64::MAX,
            z_min: 0.0,
            z_max: 1.0,
        };
        for reach in [
            Reach {
                horizontal: f64::NAN,
                up: f64::NAN,
                down: f64::NAN,
                floors_up: 1,
                floors_down: 1,
            },
            Reach {
                horizontal: f64::MAX,
                up: f64::MAX,
                down: f64::MAX,
                floors_up: u32::MAX,
                floors_down: u32::MAX,
            },
        ] {
            for shape in [unit_cube(), big.clone(), cylinder.clone()] {
                let out = inflate(&shape, &reach, &levels());
                assert!(all_finite(&out), "{shape:?} under {reach:?}: {out:?}");
                assert!(out.aabb().contains_aabb(&shape.aabb()));
            }
        }
    }

    #[test]
    fn box_cylinder_exact() {
        assert!(!intersects(&unit_cube(), &cyl(3.0, 0.5, 1.9)));
        assert!(intersects(&unit_cube(), &cyl(3.0, 0.5, 2.0)));
        // Corner region: AABBs overlap but the disc misses the corner.
        assert!(!intersects(&unit_cube(), &cyl(2.0, 2.0, 1.2)));
        assert!(intersects(&unit_cube(), &cyl(2.0, 2.0, 1.5)));
    }

    #[test]
    fn cylinder_cylinder_exact_and_z() {
        assert!(intersects(&cyl(0.0, 0.0, 1.0), &cyl(2.0, 0.0, 1.0)));
        assert!(!intersects(&cyl(0.0, 0.0, 1.0), &cyl(2.0, 2.0, 1.0)));
        let high = Shape::Cylinder {
            center: [0.0, 0.0],
            radius: 1.0,
            z_min: 1.5,
            z_max: 2.0,
        };
        assert!(!intersects(&cyl(0.0, 0.0, 1.0), &high));
    }

    #[test]
    fn union_and_other_pairs() {
        let u = Shape::Union {
            parts: vec![cyl(10.0, 10.0, 1.0), cyl(3.0, 0.5, 2.0)],
        };
        assert!(intersects(&unit_cube(), &u));
        assert!(intersects(&u, &unit_cube()));
        let far = Shape::Union {
            parts: vec![cyl(10.0, 10.0, 1.0), cyl(2.0, 2.0, 1.2)],
        };
        assert!(!intersects(&far, &unit_cube()));
        // Sphere vs box falls back to AABB (conservative): corner miss reported as hit.
        let s = Shape::Sphere {
            center: v(2.0, 2.0, 2.0),
            radius: 1.2,
        };
        assert!(intersects(&s, &unit_cube()));
    }

    #[test]
    fn malformed_shapes_intersect_conservatively() {
        let nan = Shape::Box(Aabb {
            min: v(f64::NAN, 0.0, 0.0),
            max: v(1.0, 1.0, 1.0),
        });
        assert!(intersects(&nan, &unit_cube()));
        let nan_prism = Shape::Prism {
            polygon: vec![[100.0, 100.0], [101.0, 100.0], [f64::NAN, 0.0]],
            z_min: 0.0,
            z_max: 1.0,
        };
        assert!(intersects(&unit_cube(), &nan_prism));
        assert!(intersects(&Shape::Union { parts: vec![] }, &unit_cube()));
    }

    fn arb_box() -> impl Strategy<Value = Shape> {
        (
            -50.0..50.0f64,
            -50.0..50.0f64,
            -10.0..20.0f64,
            0.0..20.0f64,
            0.0..20.0f64,
            0.01..10.0f64,
        )
            .prop_map(|(x, y, z, w, d, h)| {
                Shape::Box(Aabb {
                    min: v(x, y, z),
                    max: v(x + w, y + d, z + h),
                })
            })
    }

    fn arb_cyl() -> impl Strategy<Value = Shape> {
        (
            -50.0..50.0f64,
            -50.0..50.0f64,
            0.01..20.0f64,
            -10.0..20.0f64,
            0.01..10.0f64,
        )
            .prop_map(|(x, y, r, z, h)| Shape::Cylinder {
                center: [x, y],
                radius: r,
                z_min: z,
                z_max: z + h,
            })
    }

    fn arb_prism() -> impl Strategy<Value = Shape> {
        (
            prop::collection::vec((-50.0..50.0f64, -50.0..50.0f64), 3..8),
            -10.0..20.0f64,
            0.01..10.0f64,
        )
            .prop_map(|(pts, z, h)| Shape::Prism {
                polygon: pts.into_iter().map(|(x, y)| [x, y]).collect(),
                z_min: z,
                z_max: z + h,
            })
    }

    fn arb_reach() -> impl Strategy<Value = Reach> {
        (0.0..30.0f64, 0.0..10.0f64, 0.0..10.0f64, 0u32..4, 0u32..4).prop_map(
            |(horizontal, up, down, floors_up, floors_down)| Reach {
                horizontal,
                up,
                down,
                floors_up,
                floors_down,
            },
        )
    }

    proptest! {
        #[test]
        fn sr_geo_001_inflation_contains_original(
            s in prop_oneof![arb_box(), arb_cyl(), arb_prism()],
            r in arb_reach(),
        ) {
            prop_assert!(s.validate().is_ok());
            let out = inflate(&s, &r, &levels());
            prop_assert!(out.aabb().contains_aabb(&s.aabb()));
        }

        #[test]
        fn sr_geo_002_intersects_symmetric(
            a in prop_oneof![arb_box(), arb_cyl()],
            b in prop_oneof![arb_box(), arb_cyl()],
        ) {
            prop_assert_eq!(intersects(&a, &b), intersects(&b, &a));
        }

        #[test]
        fn sr_geo_003_no_false_negative_on_aabb_overlap_for_boxes(
            a in arb_box(),
            b in arb_box(),
        ) {
            if a.aabb().intersects(&b.aabb()) {
                prop_assert!(intersects(&a, &b));
            }
        }
    }
}
