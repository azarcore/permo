use std::collections::{BTreeMap, BTreeSet};

use permo_core::{
    ATMOSPHERE_ACTIVITY_PREFIX, ActivityId, ActorId, GasId, GasReportId, GasTestId, HazardTag,
    ModuleId, OUTSIDE_ROOMS, Reading, SpaceId, TimeWindow, Timestamp,
};
use permo_engine::Activity;
use permo_mod_zones::SiteModel;
use permo_pack::{GasDef, PackSet};
use permo_spatial::Shape;

use crate::model::{Atmosphere, Evidence, GasError, GasReport, GasTest, Outcome};
use crate::spaces::{leaf_spaces, leaves_overlapping, leaves_under, outside_leaves, overlaps};

static NEVER_TESTED: Atmosphere = Atmosphere::NeverTested;

/// Gas tests and reports of one site, and each leaf space's atmosphere
/// state (design §5.2). Every method validates before it changes anything,
/// so nothing changes on error. Signatures and roles are checked by the
/// runtime.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GasBook {
    tests: Vec<GasTest>,
    reports: Vec<GasReport>,
    atmospheres: BTreeMap<SpaceId, Atmosphere>,
}

impl GasBook {
    pub fn new() -> GasBook {
        GasBook::default()
    }

    /// Restores a book from recorded parts, as given: the atmospheres are
    /// never re-derived from the tests and reports (that would lose their
    /// interleaving and the labels of the time). Only for rebuilding a site
    /// from recorded effects or a checkpoint.
    pub fn from_parts(
        tests: Vec<GasTest>,
        reports: Vec<GasReport>,
        atmospheres: BTreeMap<SpaceId, Atmosphere>,
    ) -> GasBook {
        GasBook {
            tests,
            reports,
            atmospheres,
        }
    }

    /// Judges `readings` against the pack's `gases`. Failed gases and
    /// missing gases are listed in pack order; any failure makes the
    /// outcome Fail, else any missing gas makes it Incomplete. The tags are
    /// those of the failed limits. A reading of a gas the pack does not
    /// define is refused (`UnknownGas`).
    pub fn evaluate(
        gases: &[GasDef],
        readings: &BTreeMap<GasId, Reading>,
    ) -> Result<(Outcome, BTreeSet<HazardTag>), GasError> {
        if let Some(unknown) = readings
            .keys()
            .find(|id| !gases.iter().any(|g| &g.id == *id))
        {
            return Err(GasError::UnknownGas(unknown.clone()));
        }
        let mut failed = Vec::new();
        let mut missing = Vec::new();
        let mut raised = BTreeSet::new();
        for g in gases {
            match readings.get(&g.id) {
                None => missing.push(g.id.clone()),
                Some(r) => {
                    if let Some(tag) = g.evaluate(*r) {
                        failed.push(g.id.clone());
                        raised.insert(tag.clone());
                    }
                }
            }
        }
        let outcome = if !failed.is_empty() {
            Outcome::Fail { failed }
        } else if !missing.is_empty() {
            Outcome::Incomplete { missing }
        } else {
            Outcome::Pass
        };
        Ok((outcome, raised))
    }

    /// Records a test of a leaf space as `GT-<n>`, judged against the gases
    /// of the active pack that defines them. A Fail makes the space Unsafe
    /// (or adds its tags), a Pass makes it Clear until `now` plus the pack's
    /// validity, and an Incomplete changes nothing.
    ///
    /// When that pack marks floors (`mark_floor`, competency design §5.4),
    /// a level or the site may be tested too, judged the same way: its
    /// state is that space's own marking, so a pass clears only that
    /// marking (never the rooms beneath it) and is never evidence, which
    /// reads leaves only. Otherwise a non-leaf space is `UnknownSpace`,
    /// unless it already has an atmosphere state (a marking made under an
    /// earlier `mark_floor` pack; ruling C8).
    #[allow(clippy::too_many_arguments)]
    pub fn record_test(
        &mut self,
        model: &SiteModel,
        packs: &PackSet,
        space: &SpaceId,
        readings: BTreeMap<GasId, Reading>,
        instrument: String,
        by: &ActorId,
        now: Timestamp,
    ) -> Result<&GasTest, GasError> {
        // A level or the site that already carries a floor-wide marking
        // stays testable under a pack without `mark_floor` (ruling C8), so
        // a pack downgrade never leaves a marking nobody can clear.
        let testable = if marks_floor(packs) {
            model.spaces.contains_key(space)
        } else {
            leaf_spaces(model).contains(space)
                || (model.spaces.contains_key(space) && self.atmospheres.contains_key(space))
        };
        if !testable {
            return Err(GasError::UnknownSpace(space.clone()));
        }
        let (pack_ref, pack) = packs.gas_pack().ok_or(GasError::NoGases)?;
        let settings = pack.gas_test.ok_or(GasError::NoGases)?;
        let (outcome, raised) = Self::evaluate(&pack.gases, &readings)?;
        let id = GasTestId::new(format!("GT-{}", self.tests.len() + 1));
        let valid_until = (outcome == Outcome::Pass).then(|| {
            let valid_for = chrono::Duration::minutes(i64::from(settings.valid_for_minutes));
            // Beyond the calendar: expired at once (fail closed).
            now.checked_add_signed(valid_for).unwrap_or(now)
        });
        match (&outcome, valid_until) {
            (Outcome::Pass, Some(until)) => {
                self.atmospheres.insert(
                    space.clone(),
                    Atmosphere::Clear {
                        test: id.clone(),
                        until,
                    },
                );
            }
            (Outcome::Fail { failed }, _) => {
                let label = test_label(model, &pack.gases, space, &readings, failed, &id);
                self.mark_unsafe(space, &raised, now, id.as_str(), &label);
            }
            _ => {}
        }
        self.tests.push(GasTest {
            id,
            space: space.clone(),
            readings,
            instrument,
            tested_by: by.clone(),
            tested_at: now,
            pack: pack_ref.clone(),
            outcome,
            raised,
            valid_until,
        });
        self.tests.last().ok_or(GasError::NoGases)
    }

    /// Records a report of gas in any space as `GR-<n>`; every leaf at or
    /// beneath the space becomes Unsafe with every tag either limit of each
    /// reported gas raises. At least one gas, each defined by the pack.
    ///
    /// When the gas pack marks floors (`mark_floor`, competency design
    /// §5.4), a report on a level or the site also makes that space itself
    /// Unsafe, so its open floor and corridors not drawn as rooms are
    /// covered; only a passing test of that same space clears it. The
    /// report's `leaves` still lists the leaves only.
    #[allow(clippy::too_many_arguments)]
    pub fn report(
        &mut self,
        model: &SiteModel,
        packs: &PackSet,
        space: &SpaceId,
        gases: Vec<GasId>,
        note: String,
        by: &ActorId,
        now: Timestamp,
    ) -> Result<&GasReport, GasError> {
        let Some(reported) = model.spaces.get(space) else {
            return Err(GasError::UnknownSpace(space.clone()));
        };
        let (_, pack) = packs.gas_pack().ok_or(GasError::NoGases)?;
        if gases.is_empty() {
            return Err(GasError::NoGasNamed);
        }
        let mut seen = BTreeSet::new();
        let gases: Vec<GasId> = gases
            .into_iter()
            .filter(|g| seen.insert(g.clone()))
            .collect();
        let mut raised = BTreeSet::new();
        for g in &gases {
            let def = pack
                .gases
                .iter()
                .find(|d| &d.id == g)
                .ok_or_else(|| GasError::UnknownGas(g.clone()))?;
            raised.extend(
                def.low
                    .iter()
                    .chain(def.high.iter())
                    .map(|l| l.raises.clone()),
            );
        }
        let leaves = leaves_under(model, space);
        let id = GasReportId::new(format!("GR-{}", self.reports.len() + 1));
        let label = format!("Gas reported in {} (report {id})", reported.name);
        for leaf in &leaves {
            self.mark_unsafe(leaf, &raised, now, id.as_str(), &label);
        }
        if marks_floor(packs) && !leaves.contains(space) {
            self.mark_unsafe(space, &raised, now, id.as_str(), &label);
        }
        self.reports.push(GasReport {
            id,
            space: space.clone(),
            gases,
            note,
            reported_by: by.clone(),
            reported_at: now,
            leaves,
            raised,
        });
        self.reports.last().ok_or(GasError::NoGases)
    }

    /// Makes `space` Unsafe with `tags` from `now`, or adds them to its
    /// existing Unsafe state (keeping its `since`); `label` becomes its
    /// text.
    fn mark_unsafe(
        &mut self,
        space: &SpaceId,
        tags: &BTreeSet<HazardTag>,
        now: Timestamp,
        source: &str,
        label: &str,
    ) {
        let state = self
            .atmospheres
            .entry(space.clone())
            .or_insert(Atmosphere::NeverTested);
        match state {
            Atmosphere::Unsafe {
                tags: existing,
                sources,
                label: text,
                ..
            } => {
                existing.extend(tags.iter().cloned());
                sources.push(source.to_string());
                *text = label.to_string();
            }
            _ => {
                *state = Atmosphere::Unsafe {
                    tags: tags.clone(),
                    since: now,
                    sources: vec![source.to_string()],
                    label: label.to_string(),
                };
            }
        }
    }

    /// The atmosphere state of a space (NeverTested when it has none): a
    /// leaf's, or a level's or the site's own floor-wide marking.
    pub fn atmosphere(&self, space: &SpaceId) -> &Atmosphere {
        self.atmospheres.get(space).unwrap_or(&NEVER_TESTED)
    }

    /// One atmosphere activity per Unsafe space (leaf, or a marked level or
    /// site), in space id order:
    /// over the space's shape, open-ended from `since`, creating its tags,
    /// labelled with its newest source's text.
    pub fn activities(&self, model: &SiteModel) -> Vec<Activity> {
        self.atmospheres
            .iter()
            .filter_map(|(space, state)| {
                let Atmosphere::Unsafe {
                    tags, since, label, ..
                } = state
                else {
                    return None;
                };
                let volume = model.space_shape(space)?.clone();
                Some(Activity {
                    id: ActivityId::new(format!("{ATMOSPHERE_ACTIVITY_PREFIX}{space}")),
                    label: label.clone(),
                    work_type: None,
                    volume,
                    window: TimeWindow {
                        start: *since,
                        end: None,
                    },
                    creates: tags.clone(),
                    sensitive_to: BTreeSet::new(),
                    source: ModuleId::new(crate::MODULE_ID),
                    gated: false,
                    live_systems: Vec::new(),
                })
            })
            .collect()
    }

    /// Gas-test evidence for work in `volume` at `now` (design §5.3): each
    /// leaf space it overlaps is covered when Clear with a pass valid after
    /// `now`, and missing otherwise. When part of the volume is not
    /// provably inside those leaves (ruling F3), [`OUTSIDE_ROOMS`] is
    /// missing too, last: no test can ever cover it.
    pub fn evidence(&self, model: &SiteModel, volume: &Shape, now: Timestamp) -> Evidence {
        let mut covered = Vec::new();
        let mut missing = Vec::new();
        let leaves = leaves_overlapping(model, volume);
        for leaf in &leaves {
            match self.atmosphere(leaf) {
                Atmosphere::Clear { test, until } if *until > now => {
                    covered.push((leaf.clone(), test.clone(), *until));
                }
                _ => missing.push(leaf.clone()),
            }
        }
        if outside_leaves(model, volume, &leaves) {
            missing.push(SpaceId::new(OUTSIDE_ROOMS));
        }
        Evidence { covered, missing }
    }

    /// Whether any Unsafe space (a leaf, or a marked level or site)
    /// overlaps `volume` with positive volume; a malformed volume overlaps
    /// every one (fail closed).
    pub fn unsafe_over(&self, model: &SiteModel, volume: &Shape) -> bool {
        let malformed = volume.validate().is_err();
        self.atmospheres.iter().any(|(space, state)| {
            matches!(state, Atmosphere::Unsafe { .. })
                && (malformed
                    || model
                        .space_shape(space)
                        .is_some_and(|shape| overlaps(shape, volume)))
        })
    }

    /// Every space with a state, in id order (NeverTested spaces are
    /// absent): leaf spaces, and levels or the site marked by a floor-wide
    /// report or test (competency design §5.4). [`crate::leaf_spaces`] of
    /// the site model tells them apart.
    pub fn atmospheres(&self) -> &BTreeMap<SpaceId, Atmosphere> {
        &self.atmospheres
    }

    /// Every test, in log order.
    pub fn tests(&self) -> &[GasTest] {
        &self.tests
    }

    /// Every report, in log order.
    pub fn reports(&self) -> &[GasReport] {
        &self.reports
    }
}

/// Whether the active gas pack marks a level's or the site's own shape on
/// a report there, and lets it be tested (`[gas_test] mark_floor`; false
/// for packs before facility-maintenance 0.5.0, so their logs replay as
/// recorded).
fn marks_floor(packs: &PackSet) -> bool {
    packs
        .gas_pack()
        .and_then(|(_, pack)| pack.gas_test)
        .is_some_and(|settings| settings.mark_floor)
}

/// "{Gas name} {value} {unit} in {space name} (test {id})", naming the
/// worst failed gas: the first in pack order.
fn test_label(
    model: &SiteModel,
    gases: &[GasDef],
    space: &SpaceId,
    readings: &BTreeMap<GasId, Reading>,
    failed: &[GasId],
    id: &GasTestId,
) -> String {
    let space_name = model
        .spaces
        .get(space)
        .map_or(space.as_str(), |s| s.name.as_str());
    let worst = failed.first().and_then(|g| {
        let def = gases.iter().find(|d| &d.id == g)?;
        let value = readings.get(g)?;
        Some(format!("{} {value} {}", def.name, def.unit))
    });
    match worst {
        Some(gas) => format!("{gas} in {space_name} (test {id})"),
        None => format!("Unsafe air in {space_name} (test {id})"),
    }
}
