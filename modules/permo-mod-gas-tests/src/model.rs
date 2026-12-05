use std::collections::{BTreeMap, BTreeSet};

use permo_core::{
    ActorId, GasId, GasReportId, GasTestId, HazardTag, PackRef, Reading, SpaceId, Timestamp,
};

/// The result of a gas test against the pack's limits (design §5.2).
/// A failing reading wins over a missing one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Every pack gas read, all within limits.
    Pass,
    /// Gases whose reading is outside a limit, in pack order.
    Fail { failed: Vec<GasId> },
    /// Gases with no reading, in pack order; no reading failed.
    Incomplete { missing: Vec<GasId> },
}

/// One recorded test of a leaf space's air (or, when the gas pack marks
/// floors, of a level's or the site's own floor-wide marking).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GasTest {
    pub id: GasTestId,
    pub space: SpaceId,
    pub readings: BTreeMap<GasId, Reading>,
    pub instrument: String,
    pub tested_by: ActorId,
    pub tested_at: Timestamp,
    /// The pack whose limits the readings were judged against.
    pub pack: PackRef,
    pub outcome: Outcome,
    /// Tags of the failed limits; empty unless the outcome is Fail.
    pub raised: BTreeSet<HazardTag>,
    /// `tested_at` plus the pack's validity; Pass only.
    pub valid_until: Option<Timestamp>,
}

/// Someone reporting gas in a space, which may be a level or the site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GasReport {
    pub id: GasReportId,
    pub space: SpaceId,
    pub gases: Vec<GasId>,
    pub note: String,
    pub reported_by: ActorId,
    pub reported_at: Timestamp,
    /// The leaf spaces the report marks Unsafe, in id order.
    pub leaves: Vec<SpaceId>,
    /// Every tag either limit of a reported gas raises.
    pub raised: BTreeSet<HazardTag>,
}

/// A space's atmosphere state, from its history (design §5.2): a leaf's,
/// or a level's or the site's own floor-wide marking (competency design
/// §5.4), which only a pass of that same space clears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Atmosphere {
    NeverTested,
    /// Cleared by a pass. `until` may be past: the pass is then expired and
    /// no longer evidence, but the space is still not Unsafe.
    Clear {
        test: GasTestId,
        until: Timestamp,
    },
    /// Made Unsafe by fails and reports; only a pass clears it.
    Unsafe {
        tags: BTreeSet<HazardTag>,
        since: Timestamp,
        /// Test and report ids, oldest first.
        sources: Vec<String>,
        /// The newest source's text, built when it was recorded: "{Gas
        /// name} {value} {unit} in {space name} (test {id})" or "Gas
        /// reported in {space name} (report {id})".
        label: String,
    },
}

/// Which leaf spaces of a work volume have a valid pass (design §5.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    /// Leaves with a Clear state and a pass valid after `now`, with that
    /// pass and its `valid_until`.
    pub covered: Vec<(SpaceId, GasTestId, Timestamp)>,
    /// Leaves without one, in id order; then [`permo_core::OUTSIDE_ROOMS`]
    /// when part of the volume is outside the leaves it overlaps.
    pub missing: Vec<SpaceId>,
}

impl Evidence {
    /// Every overlapped leaf is covered, there is at least one, and no part
    /// of the volume is outside them: a volume partly or wholly outside the
    /// mapped rooms never has evidence.
    pub fn satisfied(&self) -> bool {
        self.missing.is_empty() && !self.covered.is_empty()
    }

    /// The earliest `valid_until` among the covering passes.
    pub fn valid_until(&self) -> Option<Timestamp> {
        self.covered.iter().map(|(_, _, until)| *until).min()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum GasError {
    /// Not in the site model, or (for a test, unless the gas pack marks
    /// floors) not a leaf space.
    #[error("unknown space {0} (gas tests need a leaf space)")]
    UnknownSpace(SpaceId),
    #[error("unknown gas {0}")]
    UnknownGas(GasId),
    #[error("no active pack defines gases")]
    NoGases,
    #[error("a gas report must name at least one gas")]
    NoGasNamed,
}
