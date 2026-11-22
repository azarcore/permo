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

pub use actor::{
    ActorConfig, ActorError, ActorExit, HandleError, Hook, HookAction, LiveEvent, Recorded,
    SiteHandle, SiteRequest, SiteSnapshot, spawn_site_actor,
};
