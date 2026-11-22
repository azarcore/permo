#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

mod geom;

pub use geom::{Aabb, GeometryError, Shape, Vec3};
