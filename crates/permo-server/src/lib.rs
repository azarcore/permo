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
pub mod openapi;
pub mod registry;
pub mod routes;
pub mod stream;
pub mod views;

pub use actor::{
    ActorConfig, ActorError, ActorExit, HandleError, Hook, HookAction, LiveEvent, Recorded,
    SiteHandle, SiteRequest, SiteSnapshot, StopToken, spawn_site_actor,
};
pub use auth::Authenticated;
pub use config::{ConfigError, ServerConfig, TomlError};
pub use error::ApiError;
pub use registry::{RegistryError, SiteRegistry, SlotStatus};
pub use routes::{ApiJson, ApiQuery, AppState, StrictJson, router, serve, serve_on};
