#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

mod registry;

pub use registry::{Module, ModuleManifest, ModuleRegistry, RegistryError};
