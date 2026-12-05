use serde::{Deserialize, Serialize};
use std::fmt;

macro_rules! string_id {
    ($($(#[$m:meta])* $name:ident),* $(,)?) => {$(
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    )*};
}

string_id!(
    SiteId,
    SpaceId,
    ActivityId,
    ActorId,
    WorkTypeId,
    HazardTag,
    RoleId,
    ControlKindId,
    PermitId,
    ModuleId,
    SystemId,
    PointId,
    CertificateId,
    GasTestId,
    GasReportId,
    GasId,
    CourseId,
    TrainingRecordId,
);

impl WorkTypeId {
    /// Builds a pack-namespaced id: `"<pack>/<local>"`.
    pub fn namespaced(pack: &str, local: &str) -> WorkTypeId {
        WorkTypeId(format!("{pack}/{local}"))
    }

    /// The pack part of a namespaced id, if any.
    pub fn pack(&self) -> Option<&str> {
        self.0.split_once('/').map(|(pack, _)| pack)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PackRef {
    pub id: String,
    pub version: semver::Version,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_type_namespacing() {
        let id = WorkTypeId::namespaced("facility-maintenance", "hot-work");
        assert_eq!(id.as_str(), "facility-maintenance/hot-work");
        assert_eq!(id.pack(), Some("facility-maintenance"));
        assert_eq!(WorkTypeId::new("bare").pack(), None);
        assert_eq!(id.to_string(), "facility-maintenance/hot-work");
    }
}
