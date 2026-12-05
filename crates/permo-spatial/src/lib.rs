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
mod index;
mod inflate;
mod levels;

pub use geom::{Aabb, GeometryError, Shape, Vec3};
pub use index::SpatialIndex;
pub use inflate::{Reach, inflate, intersects};
pub use levels::{Level, LevelTable, UNBOUNDED_EXTENT};
