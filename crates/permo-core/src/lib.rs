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
pub mod isolation;
pub mod time;

pub use decision::{Control, Decision, Reason, ReasonCode, Verdict};
pub use ids::{
    ActivityId, ActorId, CertificateId, ControlKindId, HazardTag, ModuleId, PackRef, PermitId,
    PointId, RoleId, SiteId, SpaceId, SystemId, WorkTypeId,
};
pub use isolation::{Need, SystemNeed};
/// Hazard tag created by area closures; every work type is implicitly
/// sensitive to it (spec §15.1).
pub const AREA_CLOSED: &str = "area-closed";

pub use time::{Clock, ManualClock, SystemClock, TimeError, TimeWindow, Timestamp};
