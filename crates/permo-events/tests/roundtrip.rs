#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! Every finite coordinate must survive encode → decode bit-for-bit, or a
//! stored event would fail its canonical check on reopen (SR-AUD-006).

use chrono::{TimeZone, Utc};
use permo_events::{DecisionDto, EventBody, WindowDto, decode, encode};
use permo_spatial::{Aabb, Shape, Vec3};
use proptest::prelude::*;

fn finite() -> impl Strategy<Value = f64> {
    prop_oneof![
        any::<f64>().prop_filter("finite", |v| v.is_finite()),
        (-1.0e4..1.0e4f64),
        Just(957.600_000_000_000_1),
        Just(f64::MIN_POSITIVE),
        Just(5e-324),
        Just(f64::MAX),
        Just(-0.0),
    ]
}

fn vec3() -> impl Strategy<Value = Vec3> {
    (finite(), finite(), finite()).prop_map(|(x, y, z)| Vec3 { x, y, z })
}

fn leaf() -> impl Strategy<Value = Shape> {
    prop_oneof![
        (vec3(), vec3()).prop_map(|(min, max)| Shape::Box(Aabb { min, max })),
        (
            prop::collection::vec([finite(), finite()], 0..6),
            finite(),
            finite()
        )
            .prop_map(|(polygon, z_min, z_max)| Shape::Prism {
                polygon,
                z_min,
                z_max
            }),
        ([finite(), finite()], finite(), finite(), finite()).prop_map(
            |(center, radius, z_min, z_max)| Shape::Cylinder {
                center,
                radius,
                z_min,
                z_max
            }
        ),
        (vec3(), finite()).prop_map(|(center, radius)| Shape::Sphere { center, radius }),
    ]
}

fn shape() -> impl Strategy<Value = Shape> {
    leaf().prop_recursive(3, 16, 4, |inner| {
        prop::collection::vec(inner, 0..4).prop_map(|parts| Shape::Union { parts })
    })
}

fn check(volume: Shape) -> EventBody {
    let t = Utc.with_ymd_and_hms(2026, 11, 23, 9, 0, 0).unwrap();
    EventBody::CheckRecorded {
        by: "act_x".into(),
        work_type: "facility-maintenance/hot-work".into(),
        volume,
        window: WindowDto {
            start: t,
            end: None,
        },
        now: t,
        decision: DecisionDto {
            verdict: "red".into(),
            controls: vec![],
            reasons: vec![],
            evaluated_at: t,
            packs: vec![],
        },
    }
}

/// Bit-level shape equality (`-0.0 != 0.0`), stricter than `PartialEq`.
fn bits(s: &Shape) -> String {
    format!("{s:?}")
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn sr_aud_006_finite_shapes_round_trip(volume in shape()) {
        let body = check(volume.clone());
        let text = encode(&body).unwrap();
        let decoded = decode(&text).unwrap();
        prop_assert_eq!(&decoded, &body);
        let EventBody::CheckRecorded { volume: got, .. } = decoded else {
            panic!("kind changed");
        };
        prop_assert_eq!(bits(&got), bits(&volume));
    }
}

#[test]
fn sr_aud_006_known_float_round_trips() {
    let body = check(Shape::Box(Aabb {
        min: Vec3 {
            x: 957.600_000_000_000_1,
            y: 0.0,
            z: 0.0,
        },
        max: Vec3 {
            x: 958.0,
            y: 1.0,
            z: 1.0,
        },
    }));
    let text = encode(&body).unwrap();
    assert_eq!(decode(&text).unwrap(), body);
}
