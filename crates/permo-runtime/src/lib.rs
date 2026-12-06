#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! Site runtime: composes the site, engine, building model and permit book
//! into one single-writer object; every change triggers re-checks (spec §15.4).

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use permo_core::{
    ATMOSPHERE_ACTIVITY_PREFIX, ActivityId, ActorId, CertificateId, Control, ControlKindId,
    CourseId, Decision, GasId, GasReportId, GasTestId, ModuleId, Need, OUTSIDE_ROOMS, PermitId,
    PointId, Reading, RoleId, SpaceId, SystemId, SystemNeed, TimeWindow, Timestamp,
    TrainingRecordId, WorkTypeId,
};
use permo_engine::{Activity, CheckRequest, Engine, EngineError, RecheckOutcome, Site, SiteError};
use permo_mod_competency::{CompetencyBook, CompetencyError};
use permo_mod_conflicts::ConflictsModule;
use permo_mod_gas_tests::{Atmosphere, Evidence, GasBook, GasError, Outcome};
use permo_mod_isolations::{
    CertificateState, IsolationBook, IsolationError, IsolationsModule, System,
};
use permo_mod_permits::{
    ActorContext, AttachedControl, Override, PermitBook, PermitError, PermitState, PermitsModule,
    Transition, atmosphere_spaces, check_request, evidence_linked, permit_activity_id,
    unconfirmed_evidence,
};
use permo_mod_zones::{SiteModel, ZonesModule, closure_activity};
use permo_module::{Module, ModuleRegistry, RegistryError};
use permo_pack::{
    AREA_AUTHORITY, COMPETENCY_ASSESSOR, EvidenceKind, ISOLATION_AUTHORITY, PackSet, SITE_ADMIN,
    SignableAction, TransitionName,
};
use permo_spatial::{Aabb, GeometryError, Shape};

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum RuntimeError {
    #[error(transparent)]
    Permit(#[from] PermitError),
    #[error(transparent)]
    Site(#[from] SiteError),
    #[error(transparent)]
    Registry(#[from] RegistryError),
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error(transparent)]
    Geometry(#[from] GeometryError),
    #[error("unknown area closure {0}")]
    UnknownArea(ActivityId),
    #[error(transparent)]
    Isolation(#[from] IsolationError),
    /// Joining an isolation certificate from a finished permit (Closed,
    /// Cancelled, Rejected or Expired).
    #[error("permit {permit} is {state}: it cannot join an isolation certificate")]
    JoinNotAllowed {
        permit: PermitId,
        state: &'static str,
    },
    /// Joining an isolation certificate for a permit the actor does not
    /// hold: only the permit holder puts on its "personal lock".
    #[error("only the holder of permit {permit} may join it to an isolation certificate")]
    NotHolder { permit: PermitId },
    /// Reporting an isolation lost, or gas, by an actor holding no role at
    /// the site.
    #[error("reporting a lost isolation or gas needs a role at the site")]
    NoSiteRole,
    /// Activating packs that do not define every isolation statement while
    /// some certificate is not Removed: its loss report, leave and removal
    /// could no longer be signed (ruling R16).
    #[error("isolation certificates are in use: the packs must define every isolation statement")]
    IsolationStatementsMissing,
    #[error(transparent)]
    Gas(#[from] GasError),
    /// Activating packs that drop the gases, the evidence-linked control or
    /// a gas statement while some space is Unsafe: it could no longer be
    /// tested clear, nor more gas reported (gas tests design §6, mirroring
    /// ruling R16).
    #[error(
        "a space has unsafe air: the packs must keep the gases, the gas-test control and both gas statements"
    )]
    GasStatementsRequired,
    /// Activating packs of which more than one defines gases (ruling P2):
    /// the limits a reading is judged by would be ambiguous.
    #[error("more than one pack defines gases")]
    GasPacksConflict,
    #[error(transparent)]
    Competency(#[from] CompetencyError),
}

/// The result of a permit transition: the permit's new state and the
/// isolation certificates it left in the same command (a permit reaching
/// Closed, Cancelled or Rejected leaves them all, design §5.2), in id order.
#[derive(Clone, Debug, PartialEq)]
pub struct TransitionOutcome {
    pub state: PermitState,
    pub left: Vec<CertificateId>,
}

fn role_set(roles: &[&str]) -> BTreeSet<RoleId> {
    roles.iter().map(|r| RoleId::new(*r)).collect()
}

/// The shared role check of a risk-increasing action: the actor may use one
/// of `roles` (`Forbidden`, or `TrainingNotCurrent` naming the courses).
fn require_role(actor: &ActorContext, roles: &[&str]) -> Result<(), RuntimeError> {
    actor.authorised(&role_set(roles))?;
    Ok(())
}

/// The role check of an action that makes the site safer: the actor holds
/// one of `roles`, training current or not (`Forbidden`).
fn require_held(actor: &ActorContext, roles: &[&str]) -> Result<(), RuntimeError> {
    actor.holding(&role_set(roles))?;
    Ok(())
}

/// The isolation actions, each signed with a pack statement.
pub const ISOLATION_ACTIONS: [SignableAction; 9] = [
    SignableAction::DefineSystem,
    SignableAction::RetireSystem,
    SignableAction::PlanIsolation,
    SignableAction::LockPoint,
    SignableAction::VerifyIsolation,
    SignableAction::JoinIsolation,
    SignableAction::LeaveIsolation,
    SignableAction::RemoveIsolation,
    SignableAction::ReportIsolationLost,
];

/// Whether `packs` may be active over `book` (ruling R16): while any
/// certificate is not Removed, the packs define a statement for every
/// isolation action, so its loss report, leave and removal stay signable.
pub fn isolation_statements_kept(book: &IsolationBook, packs: &PackSet) -> bool {
    let in_use = book
        .certificates()
        .any(|c| c.state != CertificateState::Removed);
    !in_use
        || ISOLATION_ACTIONS
            .iter()
            .all(|a| packs.statement(*a).is_some())
}

/// The pack role that records gas tests (besides [`SITE_ADMIN`]).
pub const GAS_TESTER: &str = "gas-tester";

/// The pack roles whose jobs the site admin could always do (their checks
/// had a [`SITE_ADMIN`] alternative before competency): recording gas
/// tests, the isolation-authority commands, and closing and reopening
/// areas. While such a role requires courses, the admin needs them current
/// (competency design §5.3). The stand-in counts in those jobs only: any
/// other step naming one of these roles, and every other pack role, needs
/// a grant (owner decision 2026-12-06).
pub const ADMIN_STANDS_IN_FOR: [&str; 3] = [GAS_TESTER, ISOLATION_AUTHORITY, AREA_AUTHORITY];

/// The gas actions, each signed with a pack statement.
pub const GAS_ACTIONS: [SignableAction; 2] =
    [SignableAction::RecordGasTest, SignableAction::ReportGas];

/// Whether `packs` may be active over `book` (gas tests design §6, the R16
/// mirror): while any leaf space is Unsafe, the packs define gases, an
/// evidence-linked control and a statement for every gas action, so the
/// space can still be tested clear and more gas reported.
pub fn gas_statements_kept(book: &GasBook, packs: &PackSet) -> bool {
    let unsafe_air = book
        .atmospheres()
        .values()
        .any(|a| matches!(a, Atmosphere::Unsafe { .. }));
    !unsafe_air
        || (packs.gas_pack().is_some()
            && packs
                .controls()
                .iter()
                .any(|c| c.evidence == Some(EvidenceKind::GasTest))
            && GAS_ACTIONS.iter().all(|a| packs.statement(*a).is_some()))
}

/// Whether permit state `s` still takes gas-test evidence: every state
/// before the work is completed or ended.
fn takes_evidence(s: &PermitState) -> bool {
    matches!(
        s,
        PermitState::Draft
            | PermitState::Requested
            | PermitState::Approved { .. }
            | PermitState::Active
            | PermitState::ActiveOverridden { .. }
            | PermitState::Suspended { .. }
    )
}

/// One site's state. All mutating methods take `&mut self` (single writer).
#[derive(Clone)]
pub struct SiteRuntime {
    pub site: Site,
    pub engine: Engine,
    pub model: SiteModel,
    pub permits: PermitBook,
    /// Systems and isolation certificates (isolations design §5.1, §5.2).
    pub isolations: IsolationBook,
    /// Gas tests, gas reports and each leaf space's atmosphere (gas tests
    /// design §5.2).
    pub gas: GasBook,
    /// Signers' training records (competency design §5.2).
    pub competency: CompetencyBook,
    /// Every re-check performed, in order, until drained.
    recheck_log: Vec<RecheckOutcome>,
}

fn build_engine(packs: &PackSet) -> Result<Engine, RuntimeError> {
    #[cfg_attr(not(feature = "test-engine-variant"), allow(unused_mut))]
    let mut modules: Vec<Box<dyn Module>> = vec![
        Box::new(ZonesModule),
        Box::new(ConflictsModule),
        Box::new(PermitsModule),
        Box::new(IsolationsModule),
    ];
    #[cfg(feature = "test-engine-variant")]
    modules.push(Box::new(test_variant::TestVariantModule));
    Ok(ModuleRegistry::new(modules)?.build_engine(packs)?)
}

impl SiteRuntime {
    pub fn new(model: SiteModel, packs: PackSet) -> Result<SiteRuntime, RuntimeError> {
        let engine = build_engine(&packs)?;
        let site = Site::new(model.site.clone(), packs, model.levels()?);
        Ok(SiteRuntime {
            site,
            engine,
            model,
            permits: PermitBook::new(),
            isolations: IsolationBook::new(),
            gas: GasBook::new(),
            competency: CompetencyBook::new(),
            recheck_log: Vec::new(),
        })
    }

    /// The context of `id` acting at `now` with the `granted` roles
    /// (competency design §5.3): a granted role is usable when every course
    /// it requires in the active packs is current; the site admin is always
    /// usable. `held` is every granted role; `lapsed` names the missing
    /// courses of each held role that is not usable. The admin stands in
    /// only for the pack roles it always could ([`ADMIN_STANDS_IN_FOR`],
    /// owner decision 2026-12-06): each of those with requirements that it
    /// is not granted goes in `stand_in`, with its missing courses, which
    /// only the checks of those roles' named jobs consult
    /// ([`ActorContext::in_named_job`]). So the admin does those jobs with
    /// the training like anyone else, can always do their risk-reducing
    /// forms (it holds the stand-in role, current or not), and its training
    /// gives it no other step naming any pack role: those need a grant.
    pub fn actor_context(
        &self,
        id: &ActorId,
        granted: BTreeSet<RoleId>,
        now: Timestamp,
    ) -> ActorContext {
        let packs = self.site.packs();
        let admin = granted.iter().any(|r| r.as_str() == SITE_ADMIN);
        let missing = |role: &RoleId| {
            if role.as_str() == SITE_ADMIN {
                BTreeSet::new()
            } else {
                self.competency.missing(id, &packs.role_requires(role), now)
            }
        };
        let stand_in = ADMIN_STANDS_IN_FOR
            .iter()
            .map(|r| RoleId::new(*r))
            .filter(|r| admin && !granted.contains(r))
            .filter(|r| !packs.role_requires(r).is_empty())
            .map(|r| {
                let courses = missing(&r);
                (r, courses)
            })
            .collect();
        let mut roles = BTreeSet::new();
        let mut lapsed = BTreeMap::new();
        for role in granted.iter().cloned() {
            let courses = missing(&role);
            if courses.is_empty() {
                roles.insert(role);
            } else {
                lapsed.insert(role, courses);
            }
        }
        ActorContext {
            id: id.clone(),
            roles,
            held: granted,
            lapsed,
            stand_in,
        }
    }

    /// The roles that may do the job of `role`, one of
    /// [`ADMIN_STANDS_IN_FOR`]: `role`, and the site admin while `role`
    /// requires no course (with requirements, the admin stands in for it
    /// with its training, through [`ActorContext::in_named_job`]; competency
    /// design §5.3). Only the checks of those named jobs use this.
    pub fn pack_role_job(&self, role: &'static str) -> Vec<&'static str> {
        if self
            .site
            .packs()
            .role_requires(&RoleId::new(role))
            .is_empty()
        {
            vec![role, SITE_ADMIN]
        } else {
            vec![role]
        }
    }

    /// Role check of the isolation-authority commands (define, retire, plan,
    /// lock, verify, remove).
    fn require_isolation_authority(&self, actor: &ActorContext) -> Result<(), RuntimeError> {
        require_role(
            &actor.in_named_job(),
            &self.pack_role_job(ISOLATION_AUTHORITY),
        )
    }

    /// Records `actor` passing `course` (competency assessor or site admin,
    /// never the trainee) as `TR-<n>` (see [`CompetencyBook::record`]).
    /// Nothing is re-checked: training gates actions, not running work.
    #[allow(clippy::too_many_arguments)]
    pub fn record_training(
        &mut self,
        by: &ActorContext,
        actor: &ActorId,
        course: &CourseId,
        passed_on: NaiveDate,
        expires_on: Option<NaiveDate>,
        certificate_sha256: String,
        now: Timestamp,
    ) -> Result<TrainingRecordId, RuntimeError> {
        require_role(by, &[COMPETENCY_ASSESSOR, SITE_ADMIN])?;
        Ok(self
            .competency
            .record(
                self.site.packs(),
                actor,
                course,
                passed_on,
                expires_on,
                certificate_sha256,
                &by.id,
                now,
            )?
            .id
            .clone())
    }

    /// Withdraws a training record (competency assessor or site admin held,
    /// training current or not; never its subject).
    pub fn withdraw_training(
        &mut self,
        by: &ActorContext,
        record: &TrainingRecordId,
        reason_sha256: String,
        now: Timestamp,
    ) -> Result<(), RuntimeError> {
        require_held(by, &[COMPETENCY_ASSESSOR, SITE_ADMIN])?;
        self.competency
            .withdraw(record, reason_sha256, &by.id, now)?;
        Ok(())
    }

    /// Whether `actor` may reopen an area closure: an area authority, or
    /// the site admin (while that role requires courses, standing in for it
    /// with them current; a named job, [`ActorContext::in_named_job`]).
    pub fn may_reopen_area(&self, actor: &ActorContext) -> Result<(), RuntimeError> {
        require_role(&actor.in_named_job(), &self.pack_role_job(AREA_AUTHORITY))
    }

    /// Whether `actor` may close an area: an area authority or the site
    /// admin held, training current or not (closing makes the site safer).
    pub fn may_close_area(&self, actor: &ActorContext) -> Result<(), RuntimeError> {
        require_held(actor, &[AREA_AUTHORITY, SITE_ADMIN])
    }

    pub fn check(
        &self,
        work_type: &WorkTypeId,
        volume: Shape,
        window: TimeWindow,
        now: Timestamp,
    ) -> Decision {
        let req = CheckRequest {
            work_type: work_type.clone(),
            volume,
            window,
            exclude: None,
            live_systems: Vec::new(),
        };
        self.engine.check(&self.site, &req, now)
    }

    /// Applies re-check outcomes to the permit book and appends them to the
    /// re-check log.
    fn apply_rechecks(&mut self, outcomes: &[RecheckOutcome]) {
        self.permits.apply_recheck(outcomes);
        self.recheck_log.extend_from_slice(outcomes);
    }

    fn recheck_over(&mut self, bounds: &Aabb, now: Timestamp) -> Vec<RecheckOutcome> {
        let outcomes = self.engine.recheck_affected(&self.site, bounds, now);
        self.apply_rechecks(&outcomes);
        outcomes
    }

    fn recheck_everything(&mut self, now: Timestamp) -> Vec<RecheckOutcome> {
        let outcomes = self.engine.recheck_all(&self.site, now);
        self.apply_rechecks(&outcomes);
        outcomes
    }

    /// Activates a new pack set (spec §15.4: activating a pack version
    /// triggers a site-wide re-check). Refused when isolation statements
    /// would go while certificates are in use
    /// (`IsolationStatementsMissing`), when more than one pack defines gases
    /// (`GasPacksConflict`), and when the gases, the evidence-linked control
    /// or a gas statement would go while a space is Unsafe
    /// (`GasStatementsRequired`). The engine is built and the site's
    /// activities recomputed before anything is swapped in, so on any error
    /// the runtime is unchanged.
    pub fn activate_packs(
        &mut self,
        packs: PackSet,
        now: Timestamp,
    ) -> Result<Vec<RecheckOutcome>, RuntimeError> {
        if !isolation_statements_kept(&self.isolations, &packs) {
            return Err(RuntimeError::IsolationStatementsMissing);
        }
        if packs.gas_packs().len() > 1 {
            return Err(RuntimeError::GasPacksConflict);
        }
        if !gas_statements_kept(&self.gas, &packs) {
            return Err(RuntimeError::GasStatementsRequired);
        }
        let engine = build_engine(&packs)?;
        self.site.replace_packs(packs)?;
        self.engine = engine;
        let mut outcomes = self.recheck_everything(now);
        outcomes.extend(self.sync_gas(now)?);
        Ok(outcomes)
    }

    /// Swaps in a pack set as recorded (rebuilding a site from recorded
    /// effects): the engine is rebuilt and the site's activities re-derived
    /// under the new packs, but nothing is re-checked. Unchanged on error.
    pub fn install_packs(&mut self, packs: PackSet) -> Result<(), RuntimeError> {
        let engine = build_engine(&packs)?;
        self.site.replace_packs(packs)?;
        self.engine = engine;
        Ok(())
    }

    /// Re-checks every gated activity (every live permit) against the
    /// current engine: the site-wide re-check of pack activation and ticks,
    /// without changing the pack set or expiring anything. Results are also
    /// appended to the re-check log. Not for live command paths outside
    /// `SiteState`: every re-check must be recorded in an event, which
    /// `SiteState::upgrade` does.
    pub fn recheck_all(&mut self, now: Timestamp) -> Vec<RecheckOutcome> {
        let outcomes = self.recheck_everything(now);
        self.sync_evidence(now, None);
        outcomes
    }

    /// Drains the log of every re-check performed so far, in the order
    /// performed.
    pub fn take_recheck_log(&mut self) -> Vec<RecheckOutcome> {
        std::mem::take(&mut self.recheck_log)
    }

    pub fn close_area(
        &mut self,
        id: ActivityId,
        label: String,
        volume: Shape,
        window: TimeWindow,
        now: Timestamp,
    ) -> Result<Vec<RecheckOutcome>, RuntimeError> {
        self.site
            .add_activity(closure_activity(id.clone(), label, volume, window))?;
        let bounds = self
            .site
            .activity(&id)
            .ok_or(RuntimeError::UnknownArea(id))?
            .reach_bounds;
        let outcomes = self.recheck_over(&bounds, now);
        self.sync_evidence(now, None);
        Ok(outcomes)
    }

    /// The areas closed and not yet reopened (closures added by
    /// [`Self::close_area`]; an ended window is still listed, the window
    /// says when it applies), in area-id order: id, label, volume and
    /// window.
    pub fn closed_areas(&self) -> Vec<(ActivityId, String, Shape, TimeWindow)> {
        self.site
            .activities()
            .map(|a| &a.activity)
            .filter(|a| a.source == ModuleId::new(permo_mod_zones::MODULE_ID))
            .map(|a| (a.id.clone(), a.label.clone(), a.volume.clone(), a.window))
            .collect()
    }

    pub fn reopen_area(
        &mut self,
        id: &ActivityId,
        now: Timestamp,
    ) -> Result<Vec<RecheckOutcome>, RuntimeError> {
        let bounds = self
            .site
            .activity(id)
            .filter(|a| a.activity.source == ModuleId::new(permo_mod_zones::MODULE_ID))
            .ok_or_else(|| RuntimeError::UnknownArea(id.clone()))?
            .reach_bounds;
        self.site.remove_activity(id);
        let outcomes = self.recheck_over(&bounds, now);
        self.sync_evidence(now, None);
        Ok(outcomes)
    }

    /// Creates a Draft permit (see [`PermitBook::create`]). Every system in
    /// `systems` must be defined (`UnknownSystem`), not retired
    /// (`SystemRetired`) and named once (`DuplicateSystem`).
    pub fn permit_create(
        &mut self,
        id: PermitId,
        permit_type: &str,
        holder: ActorId,
        volume: Shape,
        window: TimeWindow,
        systems: Vec<SystemNeed>,
    ) -> Result<(), RuntimeError> {
        let mut seen = BTreeSet::new();
        for n in &systems {
            let system = self
                .isolations
                .system(&n.system)
                .ok_or_else(|| IsolationError::UnknownSystem(n.system.clone()))?;
            if system.retired {
                return Err(IsolationError::SystemRetired(n.system.clone()).into());
            }
            if !seen.insert(&n.system) {
                return Err(IsolationError::DuplicateSystem(n.system.clone()).into());
            }
        }
        // No evidence sync here: creation has no time, and a Draft needs no
        // confirmed control; the next transition syncs it.
        Ok(self
            .permits
            .create(&self.site, id, permit_type, holder, volume, window, systems)?)
    }

    /// The isolation gate of permit `id` (isolations design §5.3); passes for
    /// an unknown permit (the permit book reports it).
    fn isolation_gate(
        &self,
        id: &PermitId,
    ) -> Result<(), permo_mod_isolations::IsolationGateError> {
        match self.permits.get(id) {
            Some(p) => self.isolations.gate(id, &p.systems),
            None => Ok(()),
        }
    }

    pub fn permit_transition(
        &mut self,
        actor: &ActorContext,
        id: &PermitId,
        t: Transition,
        now: Timestamp,
    ) -> Result<PermitState, RuntimeError> {
        self.permit_transition_leaving(actor, id, t, now)
            .map(|o| o.state)
    }

    /// [`Self::permit_transition`], also returning the isolation
    /// certificates the permit left (for the recorded event).
    pub fn permit_transition_leaving(
        &mut self,
        actor: &ActorContext,
        id: &PermitId,
        t: Transition,
        now: Timestamp,
    ) -> Result<TransitionOutcome, RuntimeError> {
        // Before an Issue or Resume the actor may apply, the permit's own
        // evidence is synced for `now`, including the controls the
        // transition itself would attach, so the gate reads fresh evidence.
        // Nothing else changes before the book's role and validity checks:
        // a refused transition leaves every other permit as it was (ruling
        // T3-c); every permit is synced after a successful one.
        if matches!(t, Transition::Issue | Transition::Resume)
            && self.allowed_transitions(actor, id, now).contains(&t.name())
        {
            self.attach_gate_controls(id, now);
            self.sync_evidence(now, Some(id));
        }
        let activity = permit_activity_id(id);
        let before = self.site.activity(&activity).cloned();
        let gate = self.isolation_gate(id);
        let competency = &self.competency;
        let training = |a: &ActorId, c: &BTreeSet<CourseId>| competency.missing(a, c, now);
        let state = self.permits.transition(
            &mut self.site,
            &self.engine,
            actor,
            id,
            t,
            now,
            gate,
            &training,
        )?;
        // A permit reaching Closed, Cancelled or Rejected leaves its
        // certificates in the same command; Expired does not (design §5.2).
        let left = if matches!(
            state,
            PermitState::Closed | PermitState::Cancelled | PermitState::Rejected
        ) {
            self.isolations.leave_all(id)
        } else {
            Vec::new()
        };
        // Any transition that adds, removes or replaces the permit's activity
        // re-checks the neighbours over the old and new reach (spec §15.4).
        let after = self.site.activity(&activity);
        if before.as_ref() != after {
            let bounds = match (
                before.map(|a| a.reach_bounds),
                after.map(|a| a.reach_bounds),
            ) {
                (Some(b), Some(a)) => Some(b.union(&a)),
                (b, a) => b.or(a),
            };
            if let Some(bounds) = bounds {
                self.recheck_over(&bounds, now);
            }
        }
        self.sync_gas(now)?;
        Ok(TransitionOutcome { state, left })
    }

    /// The transitions of permit `id` that `actor` may apply at `now`
    /// ([`PermitBook::allowed_transitions`]; the verdict is decided on
    /// execution).
    pub fn allowed_transitions(
        &self,
        actor: &ActorContext,
        id: &PermitId,
        now: Timestamp,
    ) -> Vec<TransitionName> {
        let training = |a: &ActorId, c: &BTreeSet<CourseId>| self.competency.missing(a, c, now);
        self.permits
            .allowed_transitions(&self.site, actor, id, now, &training)
    }

    /// Whether `actor` may override permit `id` at `now` as far as role,
    /// state and window go ([`PermitBook::can_override`]), the isolation
    /// gate passes and no system the permit needs live is held (an override
    /// never skips isolation nor covers live work on a locked-out system,
    /// ruling R14): what [`Self::override_permit`] would refuse whatever the
    /// request. Nor does an override ever cover gas (gas tests design
    /// §5.3): every evidence-linked control must be confirmed and valid
    /// (those attached, and those the conditional rules require even when
    /// the verdict is Red, ruling F2), and
    /// the permit's work must not be Red because of unsafe air (checked
    /// against the engine now). Reason, category, duration and a Red
    /// verdict are checked on execution.
    pub fn can_override(&self, actor: &ActorContext, id: &PermitId, now: Timestamp) -> bool {
        self.may_override(actor, id, now) && self.override_blocker(id, now).is_none()
    }

    /// Why an actor who may otherwise override permit `id` (role, state and
    /// window pass) is still refused by the holder's training or the
    /// isolation, lockout or gas rules, in plain language: "The holder's
    /// training is not current: {courses}", "The isolation is not
    /// verified", "{system} is locked out", "No passing gas test covers
    /// {spaces}" or "The air in {spaces} is unsafe". `None` when the actor
    /// cannot override for other reasons, or the rules allow it. Uses the
    /// same checks as [`Self::can_override`].
    pub fn override_blocked(
        &self,
        actor: &ActorContext,
        id: &PermitId,
        now: Timestamp,
    ) -> Option<String> {
        let training = |a: &ActorId, c: &BTreeSet<CourseId>| self.competency.missing(a, c, now);
        match self.permits.override_check(actor, id, now, &training) {
            Ok(()) => self.override_blocker(id, now),
            // The holder gate is the override's last check: the caller may
            // override but for the holder's training.
            Err(PermitError::HolderTrainingNotCurrent { courses }) => Some(format!(
                "The holder's training is not current: {}",
                self.course_names(&courses)
            )),
            Err(_) => None,
        }
    }

    /// Why `actor` sees no Issue, Resume or AcceptHandover on permit `id`
    /// at `now` although it holds a role for the step: training, in plain
    /// words ("Your training for the Issuer role is not current: Permit
    /// issuer authorisation", "The holder's training is not current: Hot
    /// work", or for the new holder accepting a handover "You need current
    /// training to hold this permit: Hot work"). One entry per such step,
    /// in lifecycle order (see [`PermitBook::blocked_transitions`]).
    pub fn blocked_transitions(
        &self,
        actor: &ActorContext,
        id: &PermitId,
        now: Timestamp,
    ) -> Vec<(TransitionName, String)> {
        let training = |a: &ActorId, c: &BTreeSet<CourseId>| self.competency.missing(a, c, now);
        self.permits
            .blocked_transitions(&self.site, actor, id, now, &training)
            .into_iter()
            .filter_map(|(name, e)| {
                let reason = match e {
                    PermitError::TrainingNotCurrent { role, courses } => format!(
                        "Your training for the {} role is not current: {}",
                        self.site
                            .packs()
                            .role(&role)
                            .map_or_else(|| role.to_string(), |d| d.name.clone()),
                        self.course_names(&courses)
                    ),
                    PermitError::HolderTrainingNotCurrent { courses }
                        if name == TransitionName::AcceptHandover =>
                    {
                        format!(
                            "You need current training to hold this permit: {}",
                            self.course_names(&courses)
                        )
                    }
                    PermitError::HolderTrainingNotCurrent { courses } => format!(
                        "The holder's training is not current: {}",
                        self.course_names(&courses)
                    ),
                    _ => return None,
                };
                Some((name, reason))
            })
            .collect()
    }

    /// The names of `courses` in the active packs (the id for a course
    /// they do not define), comma-separated, in id order.
    pub fn course_names(&self, courses: &BTreeSet<CourseId>) -> String {
        let packs = self.site.packs();
        courses
            .iter()
            .map(|c| {
                packs
                    .course(c)
                    .map_or_else(|| c.to_string(), |d| d.name.clone())
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Who would lose the use of a granted role if `next` replaced the
    /// active packs, at `now` (competency design §5.3: activating packs
    /// that add course requirements is allowed, after this warning): each
    /// `(actor, role, courses)` where the role is usable now and `next`
    /// requires the `courses` the actor has no current record of. The site
    /// admin role is always usable and is never listed.
    pub fn roles_lost_under<'a>(
        &self,
        next: &PackSet,
        members: impl IntoIterator<Item = (&'a ActorId, &'a BTreeSet<RoleId>)>,
        now: Timestamp,
    ) -> Vec<(ActorId, RoleId, BTreeSet<CourseId>)> {
        let packs = self.site.packs();
        let mut lost = Vec::new();
        for (actor, granted) in members {
            for role in granted.iter().filter(|r| r.as_str() != SITE_ADMIN) {
                let usable_now = self
                    .competency
                    .missing(actor, &packs.role_requires(role), now)
                    .is_empty();
                let missing = self
                    .competency
                    .missing(actor, &next.role_requires(role), now);
                if usable_now && !missing.is_empty() {
                    lost.push((actor.clone(), role.clone(), missing));
                }
            }
        }
        lost
    }

    /// [`PermitBook::can_override`] with the holder gate read from the
    /// training records at `now`.
    fn may_override(&self, actor: &ActorContext, id: &PermitId, now: Timestamp) -> bool {
        let training = |a: &ActorId, c: &BTreeSet<CourseId>| self.competency.missing(a, c, now);
        self.permits.can_override(actor, id, now, &training)
    }

    /// The isolation, lockout and gas rules that refuse an override of
    /// permit `id` whoever asks (rulings R14, T5-a and gas tests design
    /// §5.3), first match: the isolation gate fails; a system the work needs live is locked out; an evidence-linked
    /// control is unmet with spaces lacking a passing test; the work is Red
    /// because of unsafe air (checked against the engine now).
    fn override_blocker(&self, id: &PermitId, now: Timestamp) -> Option<String> {
        let permit = self.permits.get(id)?;
        match self.isolation_gate(id) {
            Ok(()) => {}
            Err(permo_mod_isolations::IsolationGateError::IsolationNotVerified { .. }) => {
                return Some("The isolation is not verified".to_string());
            }
            Err(permo_mod_isolations::IsolationGateError::JoinedToLostIsolation { .. }) => {
                return Some("The permit is joined to a lost isolation".to_string());
            }
        }
        let held = self.site.held_systems();
        let locked_out: Vec<String> = permit
            .systems_needing(Need::Live)
            .iter()
            .filter(|s| held.get(s).is_some_and(|c| !c.is_empty()))
            .map(|s| {
                self.isolations
                    .system(s)
                    .map_or_else(|| s.to_string(), |known| known.name.clone())
            })
            .collect();
        if !locked_out.is_empty() {
            let verb = if locked_out.len() == 1 { "is" } else { "are" };
            return Some(format!("{} {verb} locked out", locked_out.join(", ")));
        }
        let space_names = |spaces: &[SpaceId]| {
            spaces
                .iter()
                .map(|s| {
                    self.model
                        .spaces
                        .get(s)
                        .map_or_else(|| s.to_string(), |known| known.name.clone())
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let evidence = self.gas.evidence(&self.model, &permit.volume, now);
        let needs_evidence = !unconfirmed_evidence(self.site.packs(), permit, now).is_empty()
            || !self.unattached_evidence_controls(id, now).is_empty();
        if needs_evidence && !evidence.satisfied() {
            let outside = SpaceId::new(OUTSIDE_ROOMS);
            return Some(if evidence.missing.contains(&outside) {
                "Part of the work is outside the mapped rooms, where no gas test can cover it"
                    .to_string()
            } else if evidence.missing.is_empty() {
                "No passing gas test covers the work area".to_string()
            } else {
                format!(
                    "No passing gas test covers {}",
                    space_names(&evidence.missing)
                )
            });
        }
        let d = self.engine.check(&self.site, &check_request(permit), now);
        let unsafe_spaces = atmosphere_spaces(&d);
        if !unsafe_spaces.is_empty() {
            return Some(format!(
                "The air in {} is unsafe",
                space_names(&unsafe_spaces)
            ));
        }
        None
    }

    /// The control kinds of permit `id` that `actor` may confirm and that
    /// are not confirmed and valid at `now`
    /// ([`PermitBook::confirmable_controls`]).
    pub fn confirmable_controls(
        &self,
        actor: &ActorContext,
        id: &PermitId,
        now: Timestamp,
    ) -> Vec<ControlKindId> {
        self.permits
            .confirmable_controls(self.site.packs(), actor, id, now)
    }

    pub fn confirm_control(
        &mut self,
        actor: &ActorContext,
        id: &PermitId,
        kind: &ControlKindId,
        now: Timestamp,
    ) -> Result<(), RuntimeError> {
        Ok(self
            .permits
            .confirm_control(actor, id, kind, self.site.packs(), now)?)
    }

    /// Emergency override of permit `id` (spec §15.9) under the active packs'
    /// override rules (`InvalidOverride` when they define none). The engine's
    /// verdict is unchanged. The evidence-linked controls the conditional
    /// rules require are attached first, even under a Red verdict (ruling
    /// F2), so the override is refused (`GasEvidenceMissing`) without a
    /// covering pass; on refusal they are not kept. Every gated activity
    /// within the permit's reach
    /// is re-checked, so conflicting Active neighbours are suspended by the
    /// system with the override named in their reason.
    pub fn override_permit(
        &mut self,
        actor: &ActorContext,
        id: &PermitId,
        reason: String,
        category: String,
        duration_minutes: u32,
        now: Timestamp,
    ) -> Result<PermitState, RuntimeError> {
        let rules = self.site.packs().override_rules().ok_or_else(|| {
            PermitError::InvalidOverride("the active packs define no override rules".into())
        })?;
        // The permit's own evidence is synced for `now` before the rules
        // read it; a refused override restores it (ruling T3-c: a refused
        // command changes nothing). Every permit is synced after success.
        // The evidence-linked controls the conditional rules require are
        // attached first, even when the verdict is Red (ruling F2): a Red
        // decision names no controls, but an override never covers gas.
        let before = self.permits.clone();
        let required = self.unattached_evidence_controls(id, now);
        self.permits.attach_unconfirmed(id, &required);
        self.sync_evidence(now, Some(id));
        let gate = self.isolation_gate(id);
        let gas_missing = self
            .gas_evidence(id, now)
            .map(|e| e.missing)
            .unwrap_or_default();
        let competency = &self.competency;
        let training = |a: &ActorId, c: &BTreeSet<CourseId>| competency.missing(a, c, now);
        let overridden = self.permits.override_permit(
            &mut self.site,
            &self.engine,
            actor,
            id,
            reason,
            category,
            duration_minutes,
            &rules,
            now,
            gate,
            &gas_missing,
            &training,
        );
        let state = match overridden {
            Ok(state) => state,
            Err(e) => {
                self.permits = before;
                return Err(e.into());
            }
        };
        let bounds = self
            .site
            .activity(&permit_activity_id(id))
            .map(|a| a.reach_bounds);
        if let Some(bounds) = bounds {
            self.recheck_over(&bounds, now);
        }
        self.sync_gas(now)?;
        Ok(state)
    }

    /// Every override, current and expired, by permit id then in order.
    pub fn overrides(&self) -> Vec<(PermitId, Override)> {
        self.permits
            .permits()
            .flat_map(|p| p.overrides.iter().map(|o| (p.id.clone(), o.clone())))
            .collect()
    }

    pub fn tick(&mut self, now: Timestamp) -> Result<Vec<PermitId>, RuntimeError> {
        let expired = self.permits.tick(&mut self.site, &self.engine, now)?;
        self.recheck_everything(now);
        self.sync_gas(now)?;
        Ok(expired)
    }

    /// Systems and isolation certificates.
    pub fn isolations(&self) -> &IsolationBook {
        &self.isolations
    }

    /// After an isolation command: if the held systems changed, hands them
    /// to the site and re-checks every gated activity (a certificate starting
    /// or stopping to hold may turn live-need permits Red or clear them,
    /// design §5.4). Returns the re-check outcomes (empty if nothing changed).
    fn sync_held(&mut self, now: Timestamp) -> Vec<RecheckOutcome> {
        let held = self.isolations.held();
        if &held == self.site.held_systems() {
            return Vec::new();
        }
        self.site.set_held_systems(held);
        let outcomes = self.recheck_everything(now);
        self.sync_evidence(now, None);
        outcomes
    }

    /// Creates or replaces a system (isolation authority or site admin).
    pub fn define_system(
        &mut self,
        actor: &ActorContext,
        system: System,
    ) -> Result<(), RuntimeError> {
        self.require_isolation_authority(actor)?;
        Ok(self.isolations.define_system(system, &self.model)?)
    }

    /// Retires a system (isolation authority or site admin).
    pub fn retire_system(
        &mut self,
        actor: &ActorContext,
        id: &SystemId,
    ) -> Result<(), RuntimeError> {
        self.require_isolation_authority(actor)?;
        Ok(self.isolations.retire_system(id)?)
    }

    /// Plans a Draft certificate (isolation authority or site admin).
    pub fn plan_isolation(
        &mut self,
        actor: &ActorContext,
        id: CertificateId,
        systems: Vec<SystemId>,
    ) -> Result<(), RuntimeError> {
        self.require_isolation_authority(actor)?;
        Ok(self.isolations.plan(id, systems)?)
    }

    /// Records one signed lock (isolation authority or site admin). The
    /// first lock makes the certificate hold its systems: every gated
    /// activity is re-checked; the outcomes are returned.
    pub fn lock_point(
        &mut self,
        actor: &ActorContext,
        certificate: &CertificateId,
        system: &SystemId,
        point: &PointId,
        now: Timestamp,
    ) -> Result<Vec<RecheckOutcome>, RuntimeError> {
        self.require_isolation_authority(actor)?;
        self.isolations
            .lock_point(certificate, system, point, &actor.id, now)?;
        Ok(self.sync_held(now))
    }

    /// Records the zero-energy test: Applied → Verified (isolation authority
    /// or site admin).
    pub fn verify_isolation(
        &mut self,
        actor: &ActorContext,
        certificate: &CertificateId,
        now: Timestamp,
    ) -> Result<(), RuntimeError> {
        self.require_isolation_authority(actor)?;
        Ok(self.isolations.verify(certificate, &actor.id, now)?)
    }

    /// Joins permit `permit` to a Verified certificate covering a system it
    /// needs isolated (group lockout). Only the permit holder may join, and
    /// not once the permit is Closed, Cancelled, Rejected or Expired
    /// (`JoinNotAllowed`).
    pub fn join_isolation(
        &mut self,
        actor: &ActorContext,
        certificate: &CertificateId,
        permit: &PermitId,
    ) -> Result<(), RuntimeError> {
        let isolated = self.join_allowed(actor, permit)?;
        Ok(self.isolations.join(certificate, permit, &isolated)?)
    }

    /// The permit-side checks of [`Self::join_isolation`] (holder, state);
    /// returns the systems the permit needs isolated.
    fn join_allowed(
        &self,
        actor: &ActorContext,
        permit: &PermitId,
    ) -> Result<Vec<SystemId>, RuntimeError> {
        let p = self.permits.get(permit).ok_or(PermitError::UnknownPermit)?;
        if p.holder != actor.id {
            return Err(RuntimeError::NotHolder {
                permit: permit.clone(),
            });
        }
        if matches!(
            p.state,
            PermitState::Closed
                | PermitState::Cancelled
                | PermitState::Rejected
                | PermitState::Expired
        ) {
            return Err(RuntimeError::JoinNotAllowed {
                permit: permit.clone(),
                state: p.state.name(),
            });
        }
        Ok(p.systems_needing(Need::Isolated))
    }

    /// The certificates `actor` may join permit `permit` to now (every
    /// check of [`Self::join_isolation`] passes), not counting those it has
    /// joined already; in id order.
    pub fn joinable_certificates(
        &self,
        actor: &ActorContext,
        permit: &PermitId,
    ) -> Vec<CertificateId> {
        let Ok(isolated) = self.join_allowed(actor, permit) else {
            return Vec::new();
        };
        self.isolations
            .certificates()
            .filter(|c| !c.joined.contains(permit))
            .filter(|c| self.isolations.check_join(&c.id, permit, &isolated).is_ok())
            .map(|c| c.id.clone())
            .collect()
    }

    /// Leaves a certificate, by the permit holder or an area authority.
    /// Allowed while the permit is Draft, Requested, Approved or
    /// AwaitingClose, and from a Lost certificate in any state; otherwise
    /// `LeaveNotAllowed` (design §5.2).
    pub fn leave_isolation(
        &mut self,
        actor: &ActorContext,
        certificate: &CertificateId,
        permit: &PermitId,
    ) -> Result<(), RuntimeError> {
        self.leave_allowed(actor, certificate, permit)?;
        Ok(self.isolations.leave(certificate, permit)?)
    }

    /// The checks of [`Self::leave_isolation`] before the book's (that the
    /// permit is joined).
    fn leave_allowed(
        &self,
        actor: &ActorContext,
        certificate: &CertificateId,
        permit: &PermitId,
    ) -> Result<(), RuntimeError> {
        let p = self.permits.get(permit).ok_or(PermitError::UnknownPermit)?;
        if p.holder != actor.id {
            require_held(actor, &[AREA_AUTHORITY])?;
        }
        let cert = self
            .isolations
            .certificate(certificate)
            .ok_or_else(|| IsolationError::UnknownCertificate(certificate.clone()))?;
        let lost = matches!(cert.state, CertificateState::Lost { .. });
        let state_allows = matches!(
            p.state,
            PermitState::Draft
                | PermitState::Requested
                | PermitState::Approved { .. }
                | PermitState::AwaitingClose
        );
        if !lost && !state_allows {
            return Err(PermitError::LeaveNotAllowed.into());
        }
        Ok(())
    }

    /// The certificates permit `permit` has joined that `actor` may make it
    /// leave now (every check of [`Self::leave_isolation`] passes); in id
    /// order.
    pub fn leavable_certificates(
        &self,
        actor: &ActorContext,
        permit: &PermitId,
    ) -> Vec<CertificateId> {
        self.isolations
            .certificates()
            .filter(|c| c.joined.contains(permit))
            .filter(|c| self.leave_allowed(actor, &c.id, permit).is_ok())
            .map(|c| c.id.clone())
            .collect()
    }

    /// Removes a certificate (isolation authority or site admin); refused
    /// while any permit is joined. Its systems may stop being held: every
    /// gated activity is re-checked; the outcomes are returned.
    pub fn remove_isolation(
        &mut self,
        actor: &ActorContext,
        certificate: &CertificateId,
        now: Timestamp,
    ) -> Result<Vec<RecheckOutcome>, RuntimeError> {
        self.require_isolation_authority(actor)?;
        self.isolations.remove(certificate)?;
        Ok(self.sync_held(now))
    }

    /// Reports a certificate lost, by any actor holding a role at the site.
    /// Never refused otherwise, except for an unknown certificate; one that
    /// holds nothing (an unlocked Draft, Removed) is an accepted no-op. Every joined Active or ActiveOverridden permit is
    /// suspended by the system ("Isolation {id} reported lost: {reason}");
    /// the joins stay. Returns the permits suspended, in id order.
    pub fn report_isolation_lost(
        &mut self,
        actor: &ActorContext,
        certificate: &CertificateId,
        reason: String,
        now: Timestamp,
    ) -> Result<Vec<PermitId>, RuntimeError> {
        if actor.held.is_empty() {
            return Err(RuntimeError::NoSiteRole);
        }
        let joined = self
            .isolations
            .report_lost(certificate, reason.clone(), &actor.id, now)?;
        let why = format!("Isolation {certificate} reported lost: {reason}");
        let suspended = joined
            .into_iter()
            .filter(|p| self.permits.suspend_by_system(p, &why))
            .collect();
        self.sync_held(now);
        Ok(suspended)
    }

    /// Gas tests, gas reports and atmospheres.
    pub fn gas(&self) -> &GasBook {
        &self.gas
    }

    /// The gas-test evidence of permit `id`'s work volume at `now` (gas
    /// tests design §5.3); `None` for an unknown permit.
    pub fn gas_evidence(&self, id: &PermitId, now: Timestamp) -> Option<Evidence> {
        let permit = self.permits.get(id)?;
        Some(self.gas.evidence(&self.model, &permit.volume, now))
    }

    /// Records a signed gas test of a leaf space (gas tester or site
    /// admin) as `GT-<n>`, judged against the active gas pack; under a
    /// `mark_floor` pack also of a level or the site, whose pass clears only
    /// its own floor-wide marking and is never evidence (competency design
    /// §5.4). A fail makes
    /// the space Unsafe, which re-checks every gated activity; a pass clears
    /// it and becomes evidence. Unchanged on error. A Fail or Incomplete
    /// makes the site safer and needs only the role held; a Pass needs it
    /// usable (`TrainingNotCurrent`, competency design §5.3), and the site
    /// admin only while the gas tester role requires no course.
    pub fn record_gas_test(
        &mut self,
        actor: &ActorContext,
        space: &SpaceId,
        readings: BTreeMap<GasId, Reading>,
        instrument: String,
        now: Timestamp,
    ) -> Result<GasTestId, RuntimeError> {
        require_held(actor, &[GAS_TESTER, SITE_ADMIN])?;
        let before = self.gas.clone();
        let test = self.gas.record_test(
            &self.model,
            self.site.packs(),
            space,
            readings,
            instrument,
            &actor.id,
            now,
        )?;
        let (id, pass) = (test.id.clone(), test.outcome == Outcome::Pass);
        if pass && let Err(e) = require_role(&actor.in_named_job(), &self.pack_role_job(GAS_TESTER))
        {
            self.gas = before;
            return Err(e);
        }
        if let Err(e) = self.sync_gas(now) {
            self.gas = before;
            return Err(e);
        }
        Ok(id)
    }

    /// Records a report of gas in any space, by any actor holding a role at
    /// the site (`NoSiteRole` otherwise), as `GR-<n>`: every leaf at or
    /// beneath it becomes Unsafe (and, under a `mark_floor` pack, a level or
    /// the site itself), which re-checks every gated activity.
    /// Never refused otherwise, except for malformed input or an unknown
    /// space. Unchanged on error.
    pub fn report_gas(
        &mut self,
        actor: &ActorContext,
        space: &SpaceId,
        gases: Vec<GasId>,
        note: String,
        now: Timestamp,
    ) -> Result<GasReportId, RuntimeError> {
        if actor.held.is_empty() {
            return Err(RuntimeError::NoSiteRole);
        }
        let before = self.gas.clone();
        let id = self
            .gas
            .report(
                &self.model,
                self.site.packs(),
                space,
                gases,
                note,
                &actor.id,
                now,
            )?
            .id
            .clone();
        if let Err(e) = self.sync_gas(now) {
            self.gas = before;
            return Err(e);
        }
        Ok(id)
    }

    /// The atmosphere activities on the site, in id order.
    fn atmosphere_activities(&self) -> Vec<Activity> {
        self.site
            .activities()
            .map(|ia| &ia.activity)
            .filter(|a| {
                a.id.as_str().starts_with(ATMOSPHERE_ACTIVITY_PREFIX)
                    && a.source == ModuleId::new(permo_mod_gas_tests::MODULE_ID)
            })
            .cloned()
            .collect()
    }

    /// Replaces the site's atmosphere activities with the gas book's;
    /// returns whether they changed. Unchanged on error.
    fn sync_atmosphere(&mut self) -> Result<bool, RuntimeError> {
        let wanted = self.gas.activities(&self.model);
        let current = self.atmosphere_activities();
        if wanted == current {
            return Ok(false);
        }
        for a in &current {
            self.site.remove_activity(&a.id);
        }
        for (i, a) in wanted.iter().enumerate() {
            if let Err(e) = self.site.add_activity(a.clone()) {
                for added in wanted.iter().take(i) {
                    self.site.remove_activity(&added.id);
                }
                for old in current {
                    // Re-adding activities that were just indexed cannot fail.
                    let _ = self.site.add_activity(old);
                }
                return Err(e.into());
            }
        }
        Ok(true)
    }

    /// After a gas command, permit transition, override, activation or tick
    /// (gas tests design §5.3, §5.4): hands the atmosphere activities to the
    /// site and, if they changed, re-checks every gated activity (as
    /// [`Self::sync_held`] does for held systems, so commands that change
    /// no atmosphere record no extra re-check); then syncs the evidence of
    /// every evidence-linked control. Returns the re-check outcomes.
    fn sync_gas(&mut self, now: Timestamp) -> Result<Vec<RecheckOutcome>, RuntimeError> {
        let outcomes = if self.sync_atmosphere()? {
            self.recheck_everything(now)
        } else {
            Vec::new()
        };
        self.sync_evidence(now, None);
        Ok(outcomes)
    }

    /// Before an Issue or Resume the actor may apply: attaches the controls
    /// permit `id`'s current decision requires (as the book's gate would),
    /// so their evidence is synced before the gate reads them. Nothing for
    /// a blocked permit or a Red decision (the gate refuses those first).
    fn attach_gate_controls(&mut self, id: &PermitId, now: Timestamp) {
        let Some(permit) = self.permits.get(id) else {
            return;
        };
        if matches!(permit.state, PermitState::Approved { blocked: true }) {
            return;
        }
        let d = self.engine.check(&self.site, &check_request(permit), now);
        if !d.verdict.is_red() {
            self.permits.attach_decision_controls(id, &d);
        }
    }

    /// The evidence-linked controls the engine's conditional rules require
    /// for permit `id`'s work at `now`, whatever the verdict
    /// ([`Engine::required_controls`]), that are not attached to it yet.
    fn unattached_evidence_controls(&self, id: &PermitId, now: Timestamp) -> Vec<Control> {
        let Some(permit) = self.permits.get(id) else {
            return Vec::new();
        };
        let packs = self.site.packs();
        self.engine
            .required_controls(&self.site, &check_request(permit), now)
            .into_iter()
            .filter(|c| evidence_linked(packs, &c.kind))
            .filter(|c| !permit.controls.iter().any(|a| &a.control == c))
            .collect()
    }

    /// Whether control `c` is confirmed by a recorded pass (its tester, time
    /// and expiry), not by a signature.
    fn confirmed_by_test(&self, c: &AttachedControl) -> bool {
        self.gas.tests().iter().any(|t| {
            t.outcome == Outcome::Pass
                && c.confirmed_by.as_ref() == Some(&t.tested_by)
                && c.confirmed_at == Some(t.tested_at)
                && c.valid_until == t.valid_until
        })
    }

    /// Writes the gas-test evidence of every permit still taking it (only
    /// permit `only`, when given) into its evidence-linked controls: when
    /// every leaf space of its work has a valid pass, the control is
    /// confirmed as by the earliest-expiring of them (its tester and time);
    /// otherwise a confirmation by a test is cleared. A signature made
    /// under packs without the evidence link is kept, and stands until it
    /// expires, or until a leaf space of the work is Unsafe: then it is
    /// cleared too. First, an ActiveOverridden permit (Red, so its
    /// decision names no controls) gets the evidence-linked controls the
    /// conditional rules now require of it, unconfirmed. An Active or ActiveOverridden permit with an
    /// evidence-linked control that neither a covering pass at `now` nor a
    /// still-valid signature confirms is suspended by the system, whatever
    /// the control's previous state: "gas test no longer valid: {spaces}".
    fn sync_evidence(&mut self, now: Timestamp, only: Option<&PermitId>) {
        // Overridden work is Red, so no re-check attaches the controls its
        // decision would otherwise require; but an override never covers
        // gas (owner decision §9.3): the evidence-linked ones the
        // conditional rules require now (`Engine::required_controls`) are
        // attached, unconfirmed, and synced below like any other.
        let overridden: Vec<PermitId> = self
            .permits
            .permits()
            .filter(|p| matches!(p.state, PermitState::ActiveOverridden { .. }))
            .filter(|p| only.is_none_or(|id| *id == p.id))
            .map(|p| p.id.clone())
            .collect();
        for id in overridden {
            let required = self.unattached_evidence_controls(&id, now);
            if !required.is_empty() {
                self.permits.attach_unconfirmed(&id, &required);
            }
        }
        let packs = self.site.packs();
        // (permit, kind, the evidence to write or None to keep the
        // signature, the uncovered spaces when running work is suspended)
        type Change = (
            PermitId,
            ControlKindId,
            Option<Option<(ActorId, Timestamp, Timestamp)>>,
            Option<Vec<SpaceId>>,
        );
        let mut changes: Vec<Change> = Vec::new();
        for p in self.permits.permits() {
            if !takes_evidence(&p.state) || only.is_some_and(|id| *id != p.id) {
                continue;
            }
            let kinds: BTreeSet<&ControlKindId> = p
                .controls
                .iter()
                .map(|c| &c.control.kind)
                .filter(|k| evidence_linked(packs, k))
                .collect();
            if kinds.is_empty() {
                continue;
            }
            let evidence = self.gas.evidence(&self.model, &p.volume, now);
            let pass = if evidence.satisfied() {
                evidence
                    .covered
                    .iter()
                    .min_by_key(|(_, _, until)| *until)
                    .and_then(|(_, test, until)| {
                        let t = self.gas.tests().iter().find(|t| &t.id == test)?;
                        Some((t.tested_by.clone(), t.tested_at, *until))
                    })
            } else {
                None
            };
            // A signature stands only while no space of the work is Unsafe
            // (a room, or a level or the site marked floor-wide): unsafe air
            // voids it, in date or not (only a pass clears it).
            let unsafe_air = self.gas.unsafe_over(&self.model, &p.volume);
            // Whatever the control's previous state (confirmed, expired,
            // never confirmed): running work without a covering pass or a
            // valid signature is suspended.
            let running = matches!(
                p.state,
                PermitState::Active | PermitState::ActiveOverridden { .. }
            );
            for kind in kinds {
                let attached: Vec<&AttachedControl> = p
                    .controls
                    .iter()
                    .filter(|c| &c.control.kind == kind)
                    .collect();
                let signed = attached
                    .iter()
                    .any(|c| c.confirmed_by.is_some() && !self.confirmed_by_test(c));
                let lost = || running.then(|| evidence.missing.clone());
                if pass.is_none() && signed && !unsafe_air {
                    if !attached.iter().all(|c| c.is_confirmed_at(now))
                        && let Some(missing) = lost()
                    {
                        changes.push((p.id.clone(), kind.clone(), None, Some(missing)));
                    }
                    continue;
                }
                let lost = if pass.is_none() { lost() } else { None };
                changes.push((p.id.clone(), kind.clone(), Some(pass.clone()), lost));
            }
        }
        for (id, kind, pass, lost) in changes {
            if let Some(pass) = pass {
                // The permit and its controls were just read.
                let _ = self.permits.set_evidence(&id, &kind, pass);
            }
            if let Some(missing) = lost {
                let spaces = if missing.is_empty() {
                    "the work is in no space that can be tested".to_string()
                } else {
                    missing
                        .iter()
                        .map(|s| {
                            if s.as_str() == OUTSIDE_ROOMS {
                                "part of the work is outside the mapped rooms"
                            } else {
                                s.as_str()
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                self.permits
                    .suspend_by_system(&id, &format!("gas test no longer valid: {spaces}"));
            }
        }
    }
}

#[cfg(all(feature = "test-engine-variant", not(debug_assertions)))]
compile_error!(
    "the `test-engine-variant` feature (test-only engine variant 0.6.1-test) must never be in a release build"
);

/// **Test-only** (feature `test-engine-variant`, enabled through
/// `permo-events/test-engine-variant`): the extra rule of engine `0.6.1-test`. It
/// refuses (Red) every check of work type
/// `facility-maintenance/gas-line-work`, which engine 0.3.0 allows when
/// nothing conflicts, so a permit 0.3.0 made Active is suspended by the
/// upgrade's re-check.
#[cfg(feature = "test-engine-variant")]
pub mod test_variant {
    use permo_core::{ModuleId, Reason, ReasonCode, Verdict};
    use permo_engine::{Constraint, ConstraintError, ConstraintResult, EvalContext};
    use permo_module::{Module, ModuleManifest};
    use permo_pack::PackSet;

    /// Constraint id (also the reason's `constraint-failure:` name).
    pub const CONSTRAINT_ID: &str = "test-variant.no-gas-line-work";
    /// The work type refused.
    pub const REFUSED_WORK_TYPE: &str = "facility-maintenance/gas-line-work";

    pub struct TestVariantModule;

    impl Module for TestVariantModule {
        fn manifest(&self) -> ModuleManifest {
            ModuleManifest {
                id: ModuleId::new("test-variant"),
                version: semver::Version::new(0, 1, 0),
                depends_on: vec![],
            }
        }

        fn constraints(&self, _packs: &PackSet) -> Vec<Box<dyn Constraint>> {
            vec![Box::new(NoGasLineWork)]
        }
    }

    struct NoGasLineWork;

    impl Constraint for NoGasLineWork {
        fn id(&self) -> &str {
            CONSTRAINT_ID
        }

        fn evaluate(&self, ctx: &EvalContext<'_>) -> Result<ConstraintResult, ConstraintError> {
            if ctx.request.work_type.as_str() != REFUSED_WORK_TYPE {
                return Ok(ConstraintResult {
                    verdict: Verdict::Green,
                    reasons: vec![],
                });
            }
            Ok(ConstraintResult {
                verdict: Verdict::Red,
                reasons: vec![Reason {
                    code: ReasonCode::ConstraintFailure {
                        constraint: CONSTRAINT_ID.into(),
                    },
                    source: CONSTRAINT_ID.into(),
                    message: "engine 0.6.1-test refuses gas-line work".into(),
                    related: vec![],
                }],
            })
        }
    }
}

#[cfg(all(feature = "test-support", not(debug_assertions)))]
compile_error!(
    "the `test-support` feature (test-only training helpers) must never be in a release build"
);

/// **Test-only** (feature `test-support`, or this crate's own unit tests):
/// training records for tests whose actors sign in roles, or hold permit
/// types, that require courses (competency design §5.3).
#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::panic)]
pub mod testing {
    use std::collections::BTreeSet;

    use chrono::Days;
    use permo_core::{ActorId, CourseId, RoleId, Timestamp};
    use permo_mod_permits::ActorContext;
    use permo_pack::COMPETENCY_ASSESSOR;

    use crate::SiteRuntime;

    /// Records `actor` passing each of `courses` 30 days before `now` (the
    /// course's default expiry), signed by a competency assessor at `now`:
    /// current from before `now` until well after it.
    pub fn train(rt: &mut SiteRuntime, actor: &str, courses: &[&str], now: Timestamp) {
        let assessor = ActorContext::new(
            ActorId::new("test-assessor"),
            BTreeSet::from([RoleId::new(COMPETENCY_ASSESSOR)]),
        );
        let passed_on = now
            .date_naive()
            .checked_sub_days(Days::new(30))
            .unwrap_or_else(|| panic!("no date 30 days before {now}"));
        for c in courses {
            if let Err(e) = rt.record_training(
                &assessor,
                &ActorId::new(actor),
                &CourseId::new(*c),
                passed_on,
                None,
                "0".repeat(64),
                now,
            ) {
                panic!("training {actor} in {c}: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use permo_core::{RoleId, SpaceId};
    use permo_mod_zones::load_site_model;
    use permo_pack::{load_pack, load_vocabulary};
    use permo_spatial::Vec3;
    use std::collections::BTreeSet;
    use std::path::Path;

    const VOCAB: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../packs/_vocabulary/hazards.toml"
    );
    const FACILITY: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../packs/facility-maintenance"
    );
    const BUILDING: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scenarios/sites/demo-building.toml"
    );

    fn runtime() -> SiteRuntime {
        let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
        let packs = PackSet::new(
            vec![load_pack(Path::new(FACILITY)).unwrap()],
            &vocab,
            vec![],
        )
        .unwrap();
        let model = load_site_model(Path::new(BUILDING)).unwrap();
        let mut rt = SiteRuntime::new(model, packs).unwrap();
        // alice holds the hot work and confined-space entries.
        testing::train(
            &mut rt,
            "alice",
            &["hot-work", "confined-space-entry"],
            at(6, 0),
        );
        isolate_supply(&mut rt);
        rt
    }

    /// Pack 0.3.0 requires gas-line work to name a system it needs
    /// isolated: these tests (not about isolation) name `supply`, covered by
    /// the Verified certificate `c-supply` every gas permit joins.
    fn isolate_supply(rt: &mut SiteRuntime) {
        let ian = actor("ian", "isolation-authority");
        rt.define_system(
            &ian,
            System {
                id: SystemId::new("supply"),
                name: "Plant supply".into(),
                kind: "process".into(),
                serves: vec![permo_core::SpaceId::new("L2-plant-room")],
                points: vec![permo_mod_isolations::IsolationPoint {
                    id: PointId::new("v1"),
                    name: "Valve 1".into(),
                    space: permo_core::SpaceId::new("L2-plant-room"),
                    method: "Close, lock and tag".into(),
                }],
                retired: false,
            },
        )
        .unwrap();
        let c = CertificateId::new("c-supply");
        rt.plan_isolation(&ian, c.clone(), vec![SystemId::new("supply")])
            .unwrap();
        rt.lock_point(
            &ian,
            &c,
            &SystemId::new("supply"),
            &PointId::new("v1"),
            at(6, 0),
        )
        .unwrap();
        rt.verify_isolation(&ian, &c, at(6, 5)).unwrap();
        rt.take_recheck_log();
    }

    fn supply_isolated() -> Vec<SystemNeed> {
        vec![SystemNeed {
            system: SystemId::new("supply"),
            need: Need::Isolated,
        }]
    }

    fn join_supply(rt: &mut SiteRuntime, id: &str) {
        rt.join_isolation(
            &actor("alice", "requester"),
            &CertificateId::new("c-supply"),
            &pid(id),
        )
        .unwrap();
    }

    fn at(h: u32, m: u32) -> Timestamp {
        Utc.with_ymd_and_hms(2026, 11, 23, h, m, 0).unwrap()
    }

    fn win(h0: u32, h1: u32) -> TimeWindow {
        TimeWindow::new(at(h0, 0), Some(at(h1, 0))).unwrap()
    }

    fn actor(id: &str, role: &str) -> ActorContext {
        ActorContext::new(ActorId::new(id), BTreeSet::from([RoleId::new(role)]))
    }

    fn near_plant_room() -> Shape {
        Shape::Box(Aabb {
            min: Vec3 {
                x: 15.0,
                y: 0.0,
                z: 4.0,
            },
            max: Vec3 {
                x: 16.0,
                y: 10.0,
                z: 8.0,
            },
        })
    }

    fn pid(s: &str) -> PermitId {
        PermitId::new(s)
    }

    fn hot_work_active(rt: &mut SiteRuntime) {
        let alice = actor("alice", "requester");
        let bob = actor("bob", "area-authority");
        let ivan = actor("ivan", "issuer");
        rt.permit_create(
            pid("hot"),
            "facility-maintenance/hot-work",
            ActorId::new("alice"),
            near_plant_room(),
            win(8, 12),
            vec![],
        )
        .unwrap();
        rt.permit_transition(&alice, &pid("hot"), Transition::Request, at(7, 0))
            .unwrap();
        rt.permit_transition(&bob, &pid("hot"), Transition::Approve, at(7, 30))
            .unwrap();
        let s = rt
            .permit_transition(&ivan, &pid("hot"), Transition::Issue, at(8, 0))
            .unwrap();
        assert_eq!(s, PermitState::Active);
    }

    fn hot_state(rt: &SiteRuntime) -> PermitState {
        rt.permits.get(&pid("hot")).unwrap().state.clone()
    }

    fn close_plant_side(rt: &mut SiteRuntime) -> Vec<RecheckOutcome> {
        rt.close_area(
            ActivityId::new("closure"),
            "Closed".into(),
            near_plant_room(),
            win(9, 10),
            at(9, 0),
        )
        .unwrap()
    }

    #[test]
    fn approve_triggers_recheck_of_neighbours() {
        let mut rt = runtime();
        hot_work_active(&mut rt);
        assert_eq!(hot_state(&rt), PermitState::Active);

        // Gas-line work in the plant room conflicts with the active hot work.
        let plant = rt
            .model
            .space_shape(&SpaceId::new("L2-plant-room"))
            .unwrap()
            .clone();
        rt.permit_create(
            pid("gas"),
            "facility-maintenance/gas-line-work",
            ActorId::new("alice"),
            plant,
            win(8, 12),
            supply_isolated(),
        )
        .unwrap();
        join_supply(&mut rt, "gas");
        rt.permit_transition(
            &actor("alice", "requester"),
            &pid("gas"),
            Transition::Request,
            at(8, 30),
        )
        .unwrap();
        let err = rt
            .permit_transition(
                &actor("bob", "area-authority"),
                &pid("gas"),
                Transition::Approve,
                at(8, 45),
            )
            .unwrap_err();
        assert!(
            matches!(err, RuntimeError::Permit(PermitError::Blocked(ref d)) if d.verdict.is_red()),
            "{err:?}"
        );

        // The area authority closes the area: the hot work is suspended.
        let outcomes = close_plant_side(&mut rt);
        assert!(
            outcomes
                .iter()
                .any(|o| o.activity == ActivityId::new("permit:hot"))
        );
        assert!(matches!(hot_state(&rt), PermitState::Suspended { .. }));
    }

    #[test]
    fn reopen_unblocks() {
        let mut rt = runtime();
        hot_work_active(&mut rt);
        close_plant_side(&mut rt);
        assert!(matches!(hot_state(&rt), PermitState::Suspended { .. }));
        let outcomes = rt
            .reopen_area(&ActivityId::new("closure"), at(9, 30))
            .unwrap();
        assert!(
            outcomes.iter().any(
                |o| o.activity == ActivityId::new("permit:hot") && !o.decision.verdict.is_red()
            )
        );
        assert!(rt.site.activity(&ActivityId::new("closure")).is_none());
        // System-suspended permits stay suspended: resuming is a human act.
        let s = rt
            .permit_transition(
                &actor("ivan", "issuer"),
                &pid("hot"),
                Transition::Resume,
                at(9, 31),
            )
            .unwrap();
        assert_eq!(s, PermitState::Active);
    }

    #[test]
    fn closed_areas_lists_closures_only() {
        let mut rt = runtime();
        hot_work_active(&mut rt);
        assert!(rt.closed_areas().is_empty());
        close_plant_side(&mut rt);
        assert_eq!(
            rt.closed_areas(),
            vec![(
                ActivityId::new("closure"),
                "Closed".to_string(),
                near_plant_room(),
                win(9, 10),
            )]
        );
        rt.reopen_area(&ActivityId::new("closure"), at(9, 30))
            .unwrap();
        assert!(rt.closed_areas().is_empty());
    }

    #[test]
    fn reopen_unknown_area_errors() {
        let mut rt = runtime();
        let err = rt
            .reopen_area(&ActivityId::new("nope"), at(9, 0))
            .unwrap_err();
        assert_eq!(err, RuntimeError::UnknownArea(ActivityId::new("nope")));
    }

    #[test]
    fn close_removes_activity_and_tick_expires() {
        let mut rt = runtime();
        hot_work_active(&mut rt);
        assert!(rt.tick(at(9, 0)).unwrap().is_empty());
        rt.permit_transition(
            &actor("alice", "requester"),
            &pid("hot"),
            Transition::Complete,
            at(11, 0),
        )
        .unwrap();
        rt.permit_transition(
            &actor("bob", "area-authority"),
            &pid("hot"),
            Transition::Close,
            at(11, 30),
        )
        .unwrap();
        assert_eq!(hot_state(&rt), PermitState::Closed);
        assert!(rt.site.activity(&ActivityId::new("permit:hot")).is_none());
    }

    fn far_box(x: f64) -> Shape {
        Shape::Box(Aabb {
            min: Vec3 { x, y: 0.0, z: 4.0 },
            max: Vec3 {
                x: x + 1.0,
                y: 10.0,
                z: 8.0,
            },
        })
    }

    #[test]
    fn reopen_refuses_permit_activities() {
        let mut rt = runtime();
        hot_work_active(&mut rt);
        let id = ActivityId::new("permit:hot");
        let err = rt.reopen_area(&id, at(9, 0)).unwrap_err();
        assert_eq!(err, RuntimeError::UnknownArea(id.clone()));
        assert!(rt.site.activity(&id).is_some());
    }

    #[test]
    fn approve_rechecks_active_neighbour_and_suspends_it() {
        let mut rt = runtime();
        hot_work_active(&mut rt);
        rt.permit_create(
            pid("hot2"),
            "facility-maintenance/hot-work",
            ActorId::new("alice"),
            far_box(21.0),
            win(8, 12),
            vec![],
        )
        .unwrap();
        rt.permit_transition(
            &actor("alice", "requester"),
            &pid("hot2"),
            Transition::Request,
            at(8, 30),
        )
        .unwrap();
        rt.permit_transition(
            &actor("bob", "area-authority"),
            &pid("hot2"),
            Transition::Approve,
            at(8, 45),
        )
        .unwrap();
        let PermitState::Suspended { by_system, reason } = hot_state(&rt) else {
            panic!("expected Suspended, got {:?}", hot_state(&rt));
        };
        assert!(by_system);
        assert!(reason.contains("fire-watch"), "{reason}");
    }

    #[test]
    fn close_rechecks_neighbours_and_unblocks_them() {
        let mut rt = runtime();
        let (alice, bob, ivan) = (
            actor("alice", "requester"),
            actor("bob", "area-authority"),
            actor("ivan", "issuer"),
        );
        let plant = rt
            .model
            .space_shape(&SpaceId::new("L2-plant-room"))
            .unwrap()
            .clone();
        // Gas work later in the day; hot work earlier, both approved.
        rt.permit_create(
            pid("gas"),
            "facility-maintenance/gas-line-work",
            ActorId::new("alice"),
            plant,
            win(14, 18),
            supply_isolated(),
        )
        .unwrap();
        join_supply(&mut rt, "gas");
        rt.permit_create(
            pid("hot"),
            "facility-maintenance/hot-work",
            ActorId::new("alice"),
            near_plant_room(),
            win(8, 12),
            vec![],
        )
        .unwrap();
        for id in ["gas", "hot"] {
            rt.permit_transition(&alice, &pid(id), Transition::Request, at(7, 0))
                .unwrap();
            rt.permit_transition(&bob, &pid(id), Transition::Approve, at(7, 30))
                .unwrap();
        }
        rt.permit_transition(&ivan, &pid("hot"), Transition::Issue, at(8, 0))
            .unwrap();
        // Completed hot work stays open-ended until closed: it now overlaps gas.
        rt.permit_transition(&alice, &pid("hot"), Transition::Complete, at(11, 0))
            .unwrap();
        rt.tick(at(11, 0)).unwrap();
        let gas = || rt.permits.get(&pid("gas")).unwrap().state.clone();
        assert_eq!(gas(), PermitState::Approved { blocked: true });
        rt.permit_transition(&bob, &pid("hot"), Transition::Close, at(11, 30))
            .unwrap();
        assert_eq!(
            rt.permits.get(&pid("gas")).unwrap().state,
            PermitState::Approved { blocked: false }
        );
    }

    fn office(rt: &SiteRuntime) -> Shape {
        rt.model
            .space_shape(&SpaceId::new("L2-office"))
            .unwrap()
            .clone()
    }

    #[test]
    fn sr_pmt_006_complete_rechecks_neighbours() {
        let mut rt = runtime();
        let (alice, bob, ivan) = (
            actor("alice", "requester"),
            actor("bob", "area-authority"),
            actor("ivan", "issuer"),
        );
        let room = office(&rt);
        rt.permit_create(
            pid("hot"),
            "facility-maintenance/hot-work",
            ActorId::new("alice"),
            room.clone(),
            win(8, 10),
            vec![],
        )
        .unwrap();
        rt.permit_create(
            pid("gas"),
            "facility-maintenance/gas-line-work",
            ActorId::new("alice"),
            room,
            win(10, 12),
            supply_isolated(),
        )
        .unwrap();
        join_supply(&mut rt, "gas");
        for id in ["hot", "gas"] {
            rt.permit_transition(&alice, &pid(id), Transition::Request, at(7, 0))
                .unwrap();
            rt.permit_transition(&bob, &pid(id), Transition::Approve, at(7, 30))
                .unwrap();
            rt.permit_transition(&ivan, &pid(id), Transition::Issue, at(8, 0))
                .unwrap();
        }
        let gas = |rt: &SiteRuntime| rt.permits.get(&pid("gas")).unwrap().state.clone();
        assert_eq!(gas(&rt), PermitState::Active);
        // Completing early makes the hot work open-ended: it now overlaps the
        // gas work, which must be re-checked at once (no tick in between).
        rt.permit_transition(&alice, &pid("hot"), Transition::Complete, at(9, 0))
            .unwrap();
        let PermitState::Suspended { by_system, .. } = gas(&rt) else {
            panic!("expected Suspended, got {:?}", gas(&rt));
        };
        assert!(by_system);
    }

    #[test]
    fn ended_permit_blocks_before_any_tick() {
        let mut rt = runtime();
        let (alice, bob, ivan) = (
            actor("alice", "requester"),
            actor("bob", "area-authority"),
            actor("ivan", "issuer"),
        );
        rt.permit_create(
            pid("gas"),
            "facility-maintenance/gas-line-work",
            ActorId::new("alice"),
            office(&rt),
            win(8, 10),
            supply_isolated(),
        )
        .unwrap();
        join_supply(&mut rt, "gas");
        rt.permit_transition(&alice, &pid("gas"), Transition::Request, at(7, 0))
            .unwrap();
        rt.permit_transition(&bob, &pid("gas"), Transition::Approve, at(7, 30))
            .unwrap();
        rt.permit_transition(&ivan, &pid("gas"), Transition::Issue, at(8, 0))
            .unwrap();
        // No tick: at 10:05 the permit is still Active in the book, but its
        // area must not read green.
        let later = TimeWindow::new(at(10, 5), Some(at(11, 0))).unwrap();
        let d = rt.check(
            &WorkTypeId::new("facility-maintenance/hot-work"),
            office(&rt),
            later,
            at(10, 5),
        );
        assert!(d.verdict.is_red(), "{d:?}");
        assert_eq!(
            rt.permits.get(&pid("gas")).unwrap().state,
            PermitState::Active
        );
    }

    #[test]
    fn sr_pmt_007_pack_activation_rechecks_site() {
        let mut rt = runtime();
        let (alice, bob, ivan) = (
            actor("alice", "requester"),
            actor("bob", "area-authority"),
            actor("ivan", "issuer"),
        );
        let room = office(&rt);
        rt.permit_create(
            pid("hot"),
            "facility-maintenance/hot-work",
            ActorId::new("alice"),
            room.clone(),
            win(8, 12),
            vec![],
        )
        .unwrap();
        rt.permit_create(
            pid("gm"),
            "facility-maintenance/general-maintenance",
            ActorId::new("alice"),
            room,
            win(8, 12),
            vec![],
        )
        .unwrap();
        for id in ["hot", "gm"] {
            rt.permit_transition(&alice, &pid(id), Transition::Request, at(7, 0))
                .unwrap();
            rt.permit_transition(&bob, &pid(id), Transition::Approve, at(7, 30))
                .unwrap();
            rt.permit_transition(&ivan, &pid(id), Transition::Issue, at(8, 0))
                .unwrap();
        }
        let gm = |rt: &SiteRuntime| rt.permits.get(&pid("gm")).unwrap().state.clone();
        assert_eq!(gm(&rt), PermitState::Active);
        assert_eq!(hot_state(&rt), PermitState::Active);

        // A stricter copy of the pack: hot work forbids general maintenance.
        let mut sources = permo_pack::read_pack_sources(Path::new(FACILITY)).unwrap();
        let allowed = "a = \"hot-work\"\nb = \"general-maintenance\"\nverdict = \"allowed\"";
        let forbidden = "a = \"hot-work\"\nb = \"general-maintenance\"\nverdict = \"forbidden\"";
        assert!(sources["matrix.toml"].contains(allowed));
        let matrix = sources["matrix.toml"].replace(allowed, forbidden);
        sources.insert("matrix.toml".into(), matrix);
        let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
        let stricter = PackSet::new(
            vec![permo_pack::load_pack_from_sources(&sources).unwrap()],
            &vocab,
            vec![],
        )
        .unwrap();

        rt.take_recheck_log();
        let outcomes = rt.activate_packs(stricter, at(9, 0)).unwrap();
        let red: Vec<_> = outcomes
            .iter()
            .filter(|o| o.decision.verdict.is_red())
            .map(|o| o.activity.as_str().to_string())
            .collect();
        assert_eq!(red, ["permit:gm", "permit:hot"]);
        let PermitState::Suspended { by_system, .. } = gm(&rt) else {
            panic!("expected Suspended, got {:?}", gm(&rt));
        };
        assert!(by_system);
        assert!(matches!(
            hot_state(&rt),
            PermitState::Suspended {
                by_system: true,
                ..
            }
        ));
        // The activation's re-checks are logged.
        assert_eq!(rt.take_recheck_log(), outcomes);
    }

    #[test]
    fn activate_packs_failure_leaves_runtime_unchanged() {
        let mut rt = runtime();
        hot_work_active(&mut rt);
        rt.take_recheck_log();
        // A pack set without facility-maintenance: the permit's work type is
        // unknown, so activation must fail and change nothing.
        let mut sources = permo_pack::read_pack_sources(Path::new(FACILITY)).unwrap();
        let manifest = sources["pack.toml"].replace(
            "id = \"facility-maintenance\"",
            "id = \"other-maintenance\"",
        );
        assert_ne!(manifest, sources["pack.toml"]);
        sources.insert("pack.toml".into(), manifest);
        let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
        let other = PackSet::new(
            vec![permo_pack::load_pack_from_sources(&sources).unwrap()],
            &vocab,
            vec![],
        )
        .unwrap();
        let before_refs = rt.site.packs().refs();
        let before_activity = rt.site.activity(&ActivityId::new("permit:hot")).cloned();
        let err = rt.activate_packs(other, at(9, 0)).unwrap_err();
        assert!(
            matches!(err, RuntimeError::Site(SiteError::UnknownWorkType(_))),
            "{err:?}"
        );
        assert_eq!(rt.site.packs().refs(), before_refs);
        assert_eq!(
            rt.site.activity(&ActivityId::new("permit:hot")).cloned(),
            before_activity
        );
        assert_eq!(hot_state(&rt), PermitState::Active);
        assert!(rt.take_recheck_log().is_empty());
        // The engine still works against the old packs.
        let d = rt.check(
            &WorkTypeId::new("facility-maintenance/hot-work"),
            far_box(40.0),
            win(9, 10),
            at(9, 0),
        );
        assert!(!d.verdict.is_red(), "{d:?}");
    }

    #[test]
    fn recheck_log_records_every_recheck() {
        let mut rt = runtime();
        hot_work_active(&mut rt);
        // The approval and issue re-checks were logged; start clean.
        assert!(!rt.take_recheck_log().is_empty());
        close_plant_side(&mut rt);
        let log = rt.take_recheck_log();
        assert_eq!(log.len(), 1, "{log:?}");
        assert_eq!(log[0].activity, ActivityId::new("permit:hot"));
        assert!(log[0].decision.verdict.is_red());
        assert!(rt.take_recheck_log().is_empty());
    }

    #[test]
    fn sr_pmt_007_activation_applies_new_hazard_tags() {
        let mut rt = runtime();
        let (alice, bob, ivan) = (
            actor("alice", "requester"),
            actor("bob", "area-authority"),
            actor("ivan", "issuer"),
        );
        let room = office(&rt);
        for (id, ty) in [("hot", "hot-work"), ("gm", "general-maintenance")] {
            rt.permit_create(
                pid(id),
                &format!("facility-maintenance/{ty}"),
                ActorId::new("alice"),
                room.clone(),
                win(8, 12),
                vec![],
            )
            .unwrap();
        }
        for id in ["hot", "gm"] {
            rt.permit_transition(&alice, &pid(id), Transition::Request, at(7, 0))
                .unwrap();
            rt.permit_transition(&bob, &pid(id), Transition::Approve, at(7, 30))
                .unwrap();
            rt.permit_transition(&ivan, &pid(id), Transition::Issue, at(8, 0))
                .unwrap();
        }
        let gm = |rt: &SiteRuntime| rt.permits.get(&pid("gm")).unwrap().state.clone();
        assert_eq!(gm(&rt), PermitState::Active);

        // New version: hot work also creates toxic-atmosphere (general
        // maintenance is already sensitive to it). The matrix is unchanged.
        let mut sources = permo_pack::read_pack_sources(Path::new(FACILITY)).unwrap();
        let hot_old = "creates = [\"ignition\", \"sparks\", \"hot-surface\"]";
        let hot_new = "creates = [\"ignition\", \"sparks\", \"hot-surface\", \"toxic-atmosphere\"]";
        let wt = &sources["work_types.toml"];
        assert!(wt.contains(hot_old));
        let wt = wt.replace(hot_old, hot_new);
        sources.insert("work_types.toml".into(), wt);
        let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
        let newer = PackSet::new(
            vec![permo_pack::load_pack_from_sources(&sources).unwrap()],
            &vocab,
            vec![],
        )
        .unwrap();

        let outcomes = rt.activate_packs(newer, at(9, 0)).unwrap();
        let gm_outcome = outcomes
            .iter()
            .find(|o| o.activity == ActivityId::new("permit:gm"))
            .unwrap();
        assert!(gm_outcome.decision.verdict.is_red(), "{gm_outcome:?}");
        assert!(
            gm_outcome.decision.reasons.iter().any(|r| r.code
                == permo_core::ReasonCode::HazardConflict {
                    tag: permo_core::HazardTag::new("toxic-atmosphere")
                }),
            "{gm_outcome:?}"
        );
        let PermitState::Suspended { by_system, .. } = gm(&rt) else {
            panic!("expected Suspended, got {:?}", gm(&rt));
        };
        assert!(by_system);
    }

    fn plant(rt: &SiteRuntime) -> Shape {
        rt.model
            .space_shape(&SpaceId::new("L2-plant-room"))
            .unwrap()
            .clone()
    }

    fn oscar() -> ActorContext {
        actor("oscar", "override-authority")
    }

    fn state_of(rt: &SiteRuntime, id: &str) -> PermitState {
        rt.permits.get(&pid(id)).unwrap().state.clone()
    }

    /// Gas-line work in the plant room, Active 08:00-10:00; hot work next to
    /// it approved for 10:00-12:00 (no overlap at approval).
    fn gas_then_hot(rt: &mut SiteRuntime) {
        let (alice, bob, ivan) = (
            actor("alice", "requester"),
            actor("bob", "area-authority"),
            actor("ivan", "issuer"),
        );
        let plant = plant(rt);
        rt.permit_create(
            pid("gas"),
            "facility-maintenance/gas-line-work",
            ActorId::new("alice"),
            plant,
            win(8, 10),
            supply_isolated(),
        )
        .unwrap();
        join_supply(rt, "gas");
        rt.permit_create(
            pid("hot"),
            "facility-maintenance/hot-work",
            ActorId::new("alice"),
            near_plant_room(),
            win(10, 12),
            vec![],
        )
        .unwrap();
        for id in ["gas", "hot"] {
            rt.permit_transition(&alice, &pid(id), Transition::Request, at(7, 0))
                .unwrap();
            let s = rt
                .permit_transition(&bob, &pid(id), Transition::Approve, at(7, 30))
                .unwrap();
            assert_eq!(s, PermitState::Approved { blocked: false });
        }
        rt.permit_transition(&ivan, &pid("gas"), Transition::Issue, at(8, 0))
            .unwrap();
    }

    #[test]
    fn sr_ovr_001_override_activates_blocked_permit() {
        let mut rt = runtime();
        gas_then_hot(&mut rt);
        // Completing early leaves the gas work open-ended: it now overlaps
        // the hot work, which is blocked.
        rt.permit_transition(
            &actor("alice", "requester"),
            &pid("gas"),
            Transition::Complete,
            at(9, 0),
        )
        .unwrap();
        assert_eq!(
            state_of(&rt, "hot"),
            PermitState::Approved { blocked: true }
        );
        // An issuer cannot override; the override authority can.
        let err = rt
            .override_permit(
                &actor("ivan", "issuer"),
                &pid("hot"),
                "fire in the riser".into(),
                "life-safety".into(),
                60,
                at(9, 30),
            )
            .unwrap_err();
        assert!(
            matches!(err, RuntimeError::Permit(PermitError::Forbidden { .. })),
            "{err:?}"
        );
        let s = rt
            .override_permit(
                &oscar(),
                &pid("hot"),
                "fire in the riser".into(),
                "life-safety".into(),
                60,
                at(9, 30),
            )
            .unwrap();
        let expected = Override {
            by: ActorId::new("oscar"),
            reason: "fire in the riser".into(),
            category: "life-safety".into(),
            signed_at: at(9, 30),
            expires_at: at(10, 30),
            from: permo_mod_permits::OverrideOrigin::Approved,
        };
        assert_eq!(
            s,
            PermitState::ActiveOverridden {
                override_: expected.clone()
            }
        );
        assert_eq!(state_of(&rt, "hot"), s);
        // The engine's verdict is unchanged: the work is still Red.
        let d = rt.check(
            &WorkTypeId::new("facility-maintenance/hot-work"),
            near_plant_room(),
            win(10, 12),
            at(9, 31),
        );
        assert!(d.verdict.is_red(), "{d:?}");
        let last = rt.permits.get(&pid("hot")).unwrap().last_decision.clone();
        assert!(last.unwrap().verdict.is_red());
        // Its own Red re-check keeps it running until the override expires.
        rt.tick(at(10, 0)).unwrap();
        assert_eq!(state_of(&rt, "hot"), s);
        assert_eq!(rt.overrides(), vec![(pid("hot"), expected.clone())]);
        // At expiry it returns to its gate: still Red, so Approved, blocked.
        assert_eq!(rt.tick(at(10, 30)).unwrap(), vec![pid("hot")]);
        assert_eq!(
            state_of(&rt, "hot"),
            PermitState::Approved { blocked: true }
        );
        // Expired overrides stay in the report.
        assert_eq!(rt.overrides(), vec![(pid("hot"), expected)]);
    }

    #[test]
    fn sr_ovr_002_override_suspends_neighbours() {
        let mut rt = runtime();
        hot_work_active(&mut rt);
        // An urgent gas-leak repair next to the active hot work: its approval
        // is refused, the permit stays Requested.
        let plant = plant(&rt);
        rt.permit_create(
            pid("gas"),
            "facility-maintenance/gas-line-work",
            ActorId::new("alice"),
            plant.clone(),
            win(8, 12),
            supply_isolated(),
        )
        .unwrap();
        join_supply(&mut rt, "gas");
        rt.permit_transition(
            &actor("alice", "requester"),
            &pid("gas"),
            Transition::Request,
            at(8, 30),
        )
        .unwrap();
        let err = rt
            .permit_transition(
                &actor("bob", "area-authority"),
                &pid("gas"),
                Transition::Approve,
                at(8, 45),
            )
            .unwrap_err();
        assert!(
            matches!(err, RuntimeError::Permit(PermitError::Blocked(ref d)) if d.verdict.is_red()),
            "{err:?}"
        );
        assert_eq!(state_of(&rt, "gas"), PermitState::Requested);
        assert!(rt.site.activity(&permit_activity_id(&pid("gas"))).is_none());

        rt.take_recheck_log();
        let s = rt
            .override_permit(
                &oscar(),
                &pid("gas"),
                "gas leak in the plant room".into(),
                "environmental-release".into(),
                60,
                at(9, 0),
            )
            .unwrap();
        assert!(matches!(s, PermitState::ActiveOverridden { .. }), "{s:?}");
        assert_eq!(state_of(&rt, "gas"), s);
        assert!(rt.site.activity(&permit_activity_id(&pid("gas"))).is_some());
        // The conflicting Active hot work is suspended at once, naming the
        // override.
        let PermitState::Suspended { by_system, reason } = hot_state(&rt) else {
            panic!("expected Suspended, got {:?}", hot_state(&rt));
        };
        assert!(by_system);
        assert!(
            reason.starts_with("override of permit gas by oscar (environmental-release): "),
            "{reason}"
        );
        // The engine's verdict for the gas work is still Red.
        let d = rt.check(
            &WorkTypeId::new("facility-maintenance/gas-line-work"),
            plant,
            win(8, 12),
            at(9, 1),
        );
        assert!(d.verdict.is_red(), "{d:?}");
        let log = rt.take_recheck_log();
        let ids: Vec<&str> = log.iter().map(|o| o.activity.as_str()).collect();
        assert_eq!(ids, ["permit:gas", "permit:hot"]);
        assert!(log.iter().all(|o| o.decision.verdict.is_red()));
        // Resuming the hot work stays blocked while the override runs.
        let err = rt
            .permit_transition(
                &actor("ivan", "issuer"),
                &pid("hot"),
                Transition::Resume,
                at(9, 10),
            )
            .unwrap_err();
        assert!(
            matches!(err, RuntimeError::Permit(PermitError::Blocked(_))),
            "{err:?}"
        );
        // At expiry the gas permit returns to Requested and its activity is
        // removed; the hot work is not resumed automatically, but can be.
        assert_eq!(rt.tick(at(10, 0)).unwrap(), vec![pid("gas")]);
        assert_eq!(state_of(&rt, "gas"), PermitState::Requested);
        assert!(rt.site.activity(&permit_activity_id(&pid("gas"))).is_none());
        assert!(matches!(
            hot_state(&rt),
            PermitState::Suspended {
                by_system: true,
                ..
            }
        ));
        let s = rt
            .permit_transition(
                &actor("ivan", "issuer"),
                &pid("hot"),
                Transition::Resume,
                at(10, 5),
            )
            .unwrap();
        assert_eq!(s, PermitState::Active);
    }

    #[test]
    fn override_suspends_neighbour_with_ended_window() {
        let mut rt = runtime();
        gas_then_hot(&mut rt);
        // 10:05, before any tick: the gas work's window has ended, so it
        // reaches open-ended into the hot work's window while still Active.
        let now = at(10, 5);
        assert_eq!(state_of(&rt, "gas"), PermitState::Active);
        let d = rt.check(
            &WorkTypeId::new("facility-maintenance/hot-work"),
            near_plant_room(),
            win(10, 12),
            now,
        );
        assert!(d.verdict.is_red(), "{d:?}");
        rt.take_recheck_log();
        rt.override_permit(
            &oscar(),
            &pid("hot"),
            "fire in the riser".into(),
            "life-safety".into(),
            60,
            now,
        )
        .unwrap();
        // The conflicting Active neighbour is suspended at once, naming the
        // override; the overridden permit keeps running.
        let PermitState::Suspended { by_system, reason } = state_of(&rt, "gas") else {
            panic!("expected Suspended, got {:?}", state_of(&rt, "gas"));
        };
        assert!(by_system);
        assert!(
            reason.starts_with("override of permit hot by oscar (life-safety): "),
            "{reason}"
        );
        assert!(matches!(
            state_of(&rt, "hot"),
            PermitState::ActiveOverridden { .. }
        ));
        // The override's re-checks are logged.
        let log = rt.take_recheck_log();
        let ids: Vec<&str> = log.iter().map(|o| o.activity.as_str()).collect();
        assert_eq!(ids, ["permit:gas", "permit:hot"]);
        assert!(log.iter().all(|o| o.decision.verdict.is_red()));
    }

    #[test]
    fn override_needs_pack_rules() {
        let mut rt = runtime();
        gas_then_hot(&mut rt);
        // A pack set without overrides.toml (and so without the role).
        let mut sources = permo_pack::read_pack_sources(Path::new(FACILITY)).unwrap();
        sources.remove("overrides.toml");
        let roles = sources["roles.toml"].replace(
            "[[role]]\nid = \"override-authority\"\nname = \"Override authority\"\n",
            "",
        );
        assert_ne!(roles, sources["roles.toml"]);
        sources.insert("roles.toml".into(), roles);
        let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
        let packs = PackSet::new(
            vec![permo_pack::load_pack_from_sources(&sources).unwrap()],
            &vocab,
            vec![],
        )
        .unwrap();
        rt.activate_packs(packs, at(7, 45)).unwrap();
        let err = rt
            .override_permit(
                &oscar(),
                &pid("hot"),
                "fire".into(),
                "life-safety".into(),
                60,
                at(9, 0),
            )
            .unwrap_err();
        assert!(
            matches!(err, RuntimeError::Permit(PermitError::InvalidOverride(_))),
            "{err:?}"
        );
        assert_eq!(
            state_of(&rt, "hot"),
            PermitState::Approved { blocked: false }
        );
    }
}
