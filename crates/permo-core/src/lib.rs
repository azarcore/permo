#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

pub mod decision;
pub mod ids;
pub mod time;

pub use decision::{Control, Decision, Reason, ReasonCode, Verdict};
pub use ids::{
    ActivityId, ActorId, ControlKindId, HazardTag, ModuleId, PackRef, PermitId, RoleId, SiteId,
    SpaceId, WorkTypeId,
};
/// Hazard tag created by area closures; every work type is implicitly
/// sensitive to it (spec §15.1).
pub const AREA_CLOSED: &str = "area-closed";

pub use time::{Clock, ManualClock, SystemClock, TimeError, TimeWindow, Timestamp};
