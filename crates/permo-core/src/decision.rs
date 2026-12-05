//! Verdict lattice and decision types. `Green < Conditional < Red`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::ids::{ActivityId, CertificateId, ControlKindId, HazardTag, PackRef, SpaceId, SystemId};
use crate::time::Timestamp;

/// A control (mitigation) that must be in place, with free-form parameters.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Control {
    pub kind: ControlKindId,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
}

/// Outcome lattice: `Green < Conditional < Red`.
///
/// `Conditional(∅)` is a legal value and is deliberately not normalised to
/// `Green`: a conditional verdict with no listed controls is still not plain green.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum Verdict {
    Green,
    Conditional(BTreeSet<Control>),
    Red,
}

impl Verdict {
    /// Lattice join (least upper bound). Commutative, associative, monotone;
    /// `Conditional ⊔ Conditional` unions the controls.
    #[must_use]
    pub fn join(self, other: Verdict) -> Verdict {
        match (self, other) {
            (Verdict::Red, _) | (_, Verdict::Red) => Verdict::Red,
            (Verdict::Green, v) | (v, Verdict::Green) => v,
            (Verdict::Conditional(mut a), Verdict::Conditional(b)) => {
                a.extend(b);
                Verdict::Conditional(a)
            }
        }
    }

    pub fn rank(&self) -> u8 {
        match self {
            Verdict::Green => 0,
            Verdict::Conditional(_) => 1,
            Verdict::Red => 2,
        }
    }

    pub fn is_green(&self) -> bool {
        matches!(self, Verdict::Green)
    }

    pub fn is_red(&self) -> bool {
        matches!(self, Verdict::Red)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum ReasonCode {
    InvalidInput,
    UnknownWorkType,
    UnknownHazard,
    NoLevelData,
    HazardConflict {
        tag: HazardTag,
    },
    MatrixForbidden,
    MatrixConditional,
    AreaClosed,
    ConstraintFailure {
        constraint: String,
    },
    ControlMissing {
        kind: ControlKindId,
    },
    ControlExpired {
        kind: ControlKindId,
    },
    SystemLockedOut {
        system: SystemId,
        certificates: Vec<CertificateId>,
    },
    AtmosphereUnsafe {
        tag: HazardTag,
        spaces: Vec<SpaceId>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Reason {
    pub code: ReasonCode,
    /// Constraint id, or `"engine"`.
    pub source: String,
    pub message: String,
    pub related: Vec<ActivityId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Decision {
    pub verdict: Verdict,
    pub reasons: Vec<Reason>,
    pub evaluated_at: Timestamp,
    pub packs: Vec<PackRef>,
}

impl Decision {
    /// A fail-closed red decision carrying a single reason.
    pub fn red(reason: Reason, at: Timestamp, packs: Vec<PackRef>) -> Decision {
        Decision {
            verdict: Verdict::Red,
            reasons: vec![reason],
            evaluated_at: at,
            packs,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn c(kind: &str) -> Control {
        Control {
            kind: ControlKindId::new(kind),
            params: BTreeMap::new(),
        }
    }

    fn cond(cs: &[&Control]) -> Verdict {
        Verdict::Conditional(cs.iter().map(|x| (*x).clone()).collect())
    }

    fn arb_verdict() -> impl Strategy<Value = Verdict> {
        let kinds = prop::sample::select(vec!["fire-watch", "gas-test", "ventilation", "barrier"]);
        prop_oneof![
            Just(Verdict::Green),
            prop::collection::btree_set(kinds, 0..=3)
                .prop_map(|s| Verdict::Conditional(s.into_iter().map(c).collect())),
            Just(Verdict::Red),
        ]
    }

    #[test]
    fn join_examples() {
        let fw = c("fire-watch");
        let gt = c("gas-test");
        assert_eq!(Verdict::Green.join(Verdict::Red), Verdict::Red);
        assert_eq!(cond(&[&fw]).join(cond(&[&gt])), cond(&[&fw, &gt]));
        assert_eq!(cond(&[&fw]).join(Verdict::Green), cond(&[&fw]));
        assert_eq!(cond(&[&fw]).join(Verdict::Red), Verdict::Red);
    }

    #[test]
    fn empty_conditional_is_not_green() {
        let j = Verdict::Green.join(cond(&[]));
        assert_eq!(j, cond(&[]));
        assert!(!j.is_green());
        assert!(!j.is_red());
        assert_eq!(j.rank(), 1);
    }

    #[test]
    fn decision_red_is_red() {
        let at = chrono::DateTime::from_timestamp(0, 0).unwrap();
        let reason = Reason {
            code: ReasonCode::InvalidInput,
            source: "engine".into(),
            message: "bad".into(),
            related: vec![],
        };
        let d = Decision::red(reason.clone(), at, vec![]);
        assert!(d.verdict.is_red());
        assert_eq!(d.reasons, vec![reason]);
        assert_eq!(d.evaluated_at, at);
    }

    proptest! {
        #[test]
        fn sr_eng_001_join_is_monotone(a in arb_verdict(), b in arb_verdict()) {
            let j = a.clone().join(b.clone());
            prop_assert!(j.rank() >= a.rank() && j.rank() >= b.rank());
        }
        #[test]
        fn sr_eng_002_join_commutative(a in arb_verdict(), b in arb_verdict()) {
            prop_assert_eq!(a.clone().join(b.clone()), b.join(a));
        }
        #[test]
        fn sr_eng_003_join_associative(a in arb_verdict(), b in arb_verdict(), c in arb_verdict()) {
            prop_assert_eq!(
                a.clone().join(b.clone()).join(c.clone()),
                a.join(b.join(c))
            );
        }
    }
}
