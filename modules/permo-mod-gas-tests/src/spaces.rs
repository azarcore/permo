//! Leaf spaces of the site model: the spaces gas tests are taken in.

use std::collections::BTreeSet;

use permo_core::SpaceId;
use permo_mod_zones::SiteModel;
use permo_spatial::{Aabb, Shape, Vec3, intersects};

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
pub(crate) fn overlaps(a: &Shape, b: &Shape) -> bool {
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

/// Whether some part of `volume` may lie outside every one of `leaves`
/// (gas tests ruling F3): true unless `volume` is provably inside their
/// union. A false "outside" only asks for the impossible; a false "inside"
/// would let untested air count as covered, so every test here errs
/// towards "outside". A malformed volume is outside.
///
/// A volume inside one leaf is inside. Otherwise its bounding box is cut
/// at every leaf boundary (coordinate compression); each cell that may
/// meet the volume must lie inside one leaf. For box leaves this is exact.
/// Inside a round or polygonal leaf means every corner is inside, which
/// is proof only for a convex shape: a non-convex prism contains nothing.
pub fn outside_leaves(model: &SiteModel, volume: &Shape, leaves: &[SpaceId]) -> bool {
    if volume.validate().is_err() {
        return true;
    }
    let shapes: Vec<&Shape> = leaves.iter().filter_map(|l| model.space_shape(l)).collect();
    !inside_union(volume, &shapes)
}

fn inside_union(volume: &Shape, leaves: &[&Shape]) -> bool {
    if let Shape::Union { parts } = volume {
        return parts.iter().all(|p| inside_union(p, leaves));
    }
    if leaves.iter().any(|leaf| contains_shape(leaf, volume)) {
        return true;
    }
    let bounds = volume.aabb();
    let mut cuts = [Vec::new(), Vec::new(), Vec::new()];
    for leaf in leaves {
        boundaries(leaf, &mut cuts);
    }
    let axes = [
        axis_cuts(bounds.min.x, bounds.max.x, &cuts[0]),
        axis_cuts(bounds.min.y, bounds.max.y, &cuts[1]),
        axis_cuts(bounds.min.z, bounds.max.z, &cuts[2]),
    ];
    for x in axes[0].windows(2) {
        for y in axes[1].windows(2) {
            for z in axes[2].windows(2) {
                let (&[x0, x1], &[y0, y1], &[z0, z1]) = (x, y, z) else {
                    return false;
                };
                let cell = Aabb {
                    min: Vec3 {
                        x: x0,
                        y: y0,
                        z: z0,
                    },
                    max: Vec3 {
                        x: x1,
                        y: y1,
                        z: z1,
                    },
                };
                let meets =
                    matches!(volume, Shape::Box(_)) || intersects(&Shape::Box(cell), volume);
                if meets
                    && !leaves
                        .iter()
                        .any(|leaf| contains_points(leaf, &corners(&cell)))
                {
                    return false;
                }
            }
        }
    }
    true
}

/// `lo`, `hi` and every cut strictly between them, ascending.
fn axis_cuts(lo: f64, hi: f64, cuts: &[f64]) -> Vec<f64> {
    let mut out: Vec<f64> = cuts
        .iter()
        .copied()
        .filter(|c| lo < *c && *c < hi)
        .collect();
    out.push(lo);
    out.push(hi);
    out.sort_by(f64::total_cmp);
    out.dedup();
    out
}

/// The bounding-box faces of `shape` and of each part of a union, per axis.
fn boundaries(shape: &Shape, cuts: &mut [Vec<f64>; 3]) {
    if let Shape::Union { parts } = shape {
        for p in parts {
            boundaries(p, cuts);
        }
    }
    let b = shape.aabb();
    for (axis, (lo, hi)) in
        cuts.iter_mut()
            .zip([(b.min.x, b.max.x), (b.min.y, b.max.y), (b.min.z, b.max.z)])
    {
        axis.push(lo);
        axis.push(hi);
    }
}

fn corners(b: &Aabb) -> Vec<[f64; 3]> {
    let mut out = Vec::with_capacity(8);
    for x in [b.min.x, b.max.x] {
        for y in [b.min.y, b.max.y] {
            for z in [b.min.z, b.max.z] {
                out.push([x, y, z]);
            }
        }
    }
    out
}

/// Whether `container` provably contains all of `volume`: a cylinder in a
/// cylinder exactly; otherwise the corners of `volume`'s convex hull (a
/// prism's vertices, or the bounding box of a round shape) all inside it.
fn contains_shape(container: &Shape, volume: &Shape) -> bool {
    match (container, volume) {
        (
            Shape::Cylinder {
                center: [cx, cy],
                radius: r,
                z_min,
                z_max,
            },
            Shape::Cylinder {
                center: [vx, vy],
                radius: vr,
                z_min: vz0,
                z_max: vz1,
            },
        ) => z_min <= vz0 && vz1 <= z_max && (vx - cx).hypot(vy - cy) + vr <= *r,
        (
            _,
            Shape::Prism {
                polygon,
                z_min,
                z_max,
            },
        ) => {
            let points: Vec<[f64; 3]> = polygon
                .iter()
                .flat_map(|[x, y]| [[*x, *y, *z_min], [*x, *y, *z_max]])
                .collect();
            contains_points(container, &points)
        }
        (_, Shape::Union { parts }) => parts.iter().all(|p| contains_shape(container, p)),
        _ => contains_points(container, &corners(&volume.aabb())),
    }
}

/// Whether every point is inside or on `container`, which then holds their
/// convex hull: only for convex containers (a non-convex prism holds
/// nothing; a union holds what one of its parts holds).
fn contains_points(container: &Shape, points: &[[f64; 3]]) -> bool {
    match container {
        Shape::Box(b) => points.iter().all(|[x, y, z]| {
            b.min.x <= *x
                && *x <= b.max.x
                && b.min.y <= *y
                && *y <= b.max.y
                && b.min.z <= *z
                && *z <= b.max.z
        }),
        Shape::Cylinder {
            center: [cx, cy],
            radius,
            z_min,
            z_max,
        } => points
            .iter()
            .all(|[x, y, z]| z_min <= z && z <= z_max && (x - cx).hypot(y - cy) <= *radius),
        Shape::Sphere { center, radius } => points.iter().all(|[x, y, z]| {
            ((x - center.x).powi(2) + (y - center.y).powi(2) + (z - center.z).powi(2)).sqrt()
                <= *radius
        }),
        Shape::Prism {
            polygon,
            z_min,
            z_max,
        } => {
            let Some(sign) = convex_orientation(polygon) else {
                return false;
            };
            points.iter().all(|[x, y, z]| {
                z_min <= z
                    && z <= z_max
                    && edges(polygon).all(|(a, b)| cross(a, b, [*x, *y]) * sign >= 0.0)
            })
        }
        Shape::Union { parts } => parts.iter().any(|p| contains_points(p, points)),
    }
}

fn edges(polygon: &[[f64; 2]]) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + '_ {
    polygon
        .iter()
        .zip(polygon.iter().cycle().skip(1))
        .map(|(a, b)| (*a, *b))
}

/// The z component of (b - a) × (p - a): positive when p is left of a→b.
fn cross(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

/// `Some(1.0)` for a convex counter-clockwise polygon, `Some(-1.0)` for a
/// convex clockwise one, `None` when it is not convex or is degenerate:
/// every vertex must be on the same side of (or on) every edge, which a
/// self-intersecting star fails.
fn convex_orientation(polygon: &[[f64; 2]]) -> Option<f64> {
    let mut sign = 0.0;
    for (a, b) in edges(polygon) {
        for p in polygon {
            let side = cross(a, b, *p);
            if side == 0.0 {
                continue;
            }
            if sign == 0.0 {
                sign = side.signum();
            } else if side.signum() != sign {
                return None;
            }
        }
    }
    (sign != 0.0).then_some(sign)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prism(polygon: &[[f64; 2]]) -> Shape {
        Shape::Prism {
            polygon: polygon.to_vec(),
            z_min: 0.0,
            z_max: 4.0,
        }
    }

    #[test]
    fn only_convex_prisms_contain_points() {
        let square = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let clockwise: Vec<[f64; 2]> = square.iter().rev().copied().collect();
        let point = [[5.0, 5.0, 1.0]];
        assert!(contains_points(&prism(&square), &point));
        assert!(contains_points(&prism(&clockwise), &point));
        assert!(!contains_points(&prism(&square), &[[11.0, 5.0, 1.0]]));
        // An L shape holds the corners of a box that crosses its notch.
        let l_shape = [
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 4.0],
            [4.0, 4.0],
            [4.0, 10.0],
            [0.0, 10.0],
        ];
        assert_eq!(convex_orientation(&l_shape), None);
        let across_notch = [[2.0, 2.0, 1.0], [9.0, 2.0, 1.0], [2.0, 9.0, 1.0]];
        assert!(!contains_points(&prism(&l_shape), &across_notch));
        // A self-intersecting star turns the same way at every vertex.
        let star = [
            [0.0, 10.0],
            [6.0, -8.0],
            [-9.5, 3.0],
            [9.5, 3.0],
            [-6.0, -8.0],
        ];
        assert_eq!(convex_orientation(&star), None);
    }
}
