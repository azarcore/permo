use std::collections::BTreeSet;

use permo_core::{AREA_CLOSED, ActivityId, HazardTag, ModuleId, TimeWindow};
use permo_engine::Activity;
use permo_spatial::Shape;

/// An "area closed" activity: creates the `area-closed` hazard over `volume`.
pub fn closure_activity(
    id: ActivityId,
    label: String,
    volume: Shape,
    window: TimeWindow,
) -> Activity {
    Activity {
        id,
        label,
        work_type: None,
        volume,
        window,
        creates: BTreeSet::from([HazardTag::new(AREA_CLOSED)]),
        sensitive_to: BTreeSet::new(),
        source: ModuleId::new(crate::MODULE_ID),
        gated: false,
        live_systems: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use permo_spatial::{Aabb, Vec3};

    #[test]
    fn closure_activity_shape() {
        let volume = Shape::Box(Aabb {
            min: Vec3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Vec3 {
                x: 1.0,
                y: 1.0,
                z: 1.0,
            },
        });
        let start = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        let window = TimeWindow::new(start, None).unwrap();
        let a = closure_activity(
            ActivityId::new("c1"),
            "Closed".into(),
            volume.clone(),
            window,
        );
        assert_eq!(a.creates, BTreeSet::from([HazardTag::new("area-closed")]));
        assert!(a.sensitive_to.is_empty());
        assert_eq!(a.work_type, None);
        assert!(!a.gated);
        assert_eq!(a.source, ModuleId::new("zones"));
        assert_eq!(a.volume, volume);
        assert_eq!(a.window, window);
    }
}
