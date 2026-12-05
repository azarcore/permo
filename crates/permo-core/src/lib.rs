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
pub mod reading;
pub mod time;

pub use decision::{Control, Decision, Reason, ReasonCode, Verdict};
pub use ids::{
    ActivityId, ActorId, CertificateId, ControlKindId, CourseId, GasId, GasReportId, GasTestId,
    HazardTag, ModuleId, PackRef, PermitId, PointId, RoleId, SiteId, SpaceId, SystemId,
    TrainingRecordId, WorkTypeId,
};
pub use isolation::{Need, SystemNeed};
pub use reading::{Reading, ReadingError};
/// Hazard tag created by area closures; every work type is implicitly
/// sensitive to it (spec §15.1).
pub const AREA_CLOSED: &str = "area-closed";

/// Module id of the activities gas tests create in the map.
pub const GAS_TESTS_MODULE: &str = "gas-tests";

/// Prefix of an atmosphere activity's id; the rest is its space id.
pub const ATMOSPHERE_ACTIVITY_PREFIX: &str = "atmosphere:";

/// The entry gas-test evidence lists as missing when part of a work volume
/// is not provably inside the leaf spaces it overlaps (outside the mapped
/// rooms): no test can ever cover it. Not a space of any site: new sites
/// refuse ':' in space ids.
pub const OUTSIDE_ROOMS: &str = "outside:mapped-rooms";

/// Hazard tag raised by an oxygen-rich atmosphere.
pub const OXYGEN_ENRICHMENT: &str = "oxygen-enrichment";

pub use time::{Clock, ManualClock, SystemClock, TimeError, TimeWindow, Timestamp};
