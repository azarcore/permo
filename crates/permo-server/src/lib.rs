#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! Permo real-time server core.

pub mod actor;
pub mod auth;
pub mod config;
pub mod error;
pub mod instance;
pub mod listener;
pub mod openapi;
pub mod registry;
pub mod routes;
pub mod stream;
pub mod views;

pub use actor::{
    ActorConfig, ActorError, ActorExit, EventTime, HandleError, Hook, HookAction, LiveEvent,
    Recorded, SiteHandle, SiteRequest, SiteSnapshot, StopToken, spawn_site_actor,
};
pub use auth::Authenticated;
pub use config::{ConfigError, ServerConfig, TomlError};
pub use error::ApiError;
pub use listener::Listener;
pub use registry::{RegistryError, SiteRegistry, SlotStatus};
#[cfg(feature = "test-seams")]
pub use routes::serve_on_with;
pub use routes::{
    ApiJson, ApiQuery, AppState, MIN_SEQ_HEADER, MinSeq, StrictJson, router, serve, serve_on,
};

#[cfg(all(feature = "test-seams", not(debug_assertions)))]
compile_error!(
    "the `test-seams` feature (injected event clock) must never be in a release build; \
     build with `cargo build --release -p permo-cli`, which does not enable it"
);
