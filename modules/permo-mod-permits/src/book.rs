//! The permit book: lifecycle state machine, role checks, controls, engine
//! gating, re-check application and expiry (spec §9, §15.2, §15.4, §7.5).

use std::collections::{BTreeMap, BTreeSet};

use chrono::TimeDelta;
use permo_core::{
    ActorId, Control, ControlKindId, CourseId, Decision, ModuleId, Need, PermitId, ReasonCode,
    RoleId, SpaceId, SystemId, SystemNeed, TimeWindow, Timestamp, Verdict,
};
use permo_engine::{Activity, CheckRequest, Engine, RecheckOutcome, Site};
use permo_mod_isolations::IsolationGateError;
use permo_pack::{
    ControlDef, EvidenceKind, GasTestRule, IsolationRule, OverrideRules, PackSet, TransitionName,
};
use permo_spatial::Shape;

use crate::model::{
    ActorContext, AttachedControl, Override, OverrideOrigin, PendingHandover, Permit, PermitError,
    PermitState, Signature, Transition,
};

/// Pack role allowed to override a Red verdict (spec §15.9).
const OVERRIDE_AUTHORITY: &str = "override-authority";

/// Longest override reason, in characters.
const MAX_REASON_CHARS: usize = 500;

/// The courses among the given ones that a person does not have current at
/// the time of the check (computed by the caller from the training
/// records).
pub type MissingTraining<'a> = &'a dyn Fn(&ActorId, &BTreeSet<CourseId>) -> BTreeSet<CourseId>;

/// The holder gate (competency design §5.3): `HolderTrainingNotCurrent`
/// unless `holder` has every course of the permit's `holder_requires`.
fn holder_gate(
    permit: &Permit,
    holder: &ActorId,
    training: MissingTraining<'_>,
) -> Result<(), PermitError> {
    if permit.holder_requires.is_empty() {
        return Ok(());
    }
    let courses = training(holder, &permit.holder_requires);
    if courses.is_empty() {
        Ok(())
    } else {
        Err(PermitError::HolderTrainingNotCurrent { courses })
    }
}

/// Whether transition `name` makes the site safer (it stops or ends work):
/// its role check reads the roles held, training current or not
/// (competency design §5.3), recorded apply accepts its signer with the
/// role only held, and the effects guard never refuses it. The one source
/// of this list. Exhaustive on purpose: a new transition must be
/// classified here.
pub fn reduces_risk(name: TransitionName) -> bool {
    use TransitionName as T;
    match name {
        T::Suspend | T::Cancel | T::Reject | T::Complete | T::Close => true,
        T::Request
        | T::Approve
        | T::Issue
        | T::Resume
        | T::Handover
        | T::AcceptHandover
        | T::WithdrawHandover => false,
    }
}

/// All permits of one site, keyed by id.
#[derive(Clone, Debug, Default)]
pub struct PermitBook {
    permits: BTreeMap<PermitId, Permit>,
}

/// Is `t` allowed from `state` (spec §9 diagram; handover keeps the state)?
/// `approved`: whether the permit went through `Approve` (ruling S18). A
/// `Suspended` permit that never was (suspended under an override from
/// `Requested`) cannot be resumed; it may be approved, staying `Suspended`.
fn is_valid(state: &PermitState, approved: bool, t: TransitionName) -> bool {
    use PermitState as S;
    use TransitionName as T;
    match (state, t) {
        (S::Suspended { .. }, T::Resume) => return approved,
        (S::Suspended { .. }, T::Approve) => return !approved,
        _ => {}
    }
    matches!(
        (state, t),
        (S::Draft, T::Request | T::Cancel)
            | (S::Requested, T::Approve | T::Reject)
            | (S::Approved { .. }, T::Issue | T::Cancel)
            | (
                S::Active,
                T::Suspend | T::Complete | T::Handover | T::AcceptHandover | T::WithdrawHandover
            )
            | (
                S::Suspended { .. },
                T::Resume | T::Handover | T::AcceptHandover | T::WithdrawHandover
            )
            // An overridden permit can always be stopped or finished.
            | (S::ActiveOverridden { .. }, T::Suspend | T::Complete)
            | (S::AwaitingClose | S::Expired, T::Close)
    )
}

/// Whether the lifecycle allows transition `t` from `state` (`approved`:
/// the permit went through `Approve`). Role, window and handover-party
/// checks are not included.
pub fn transition_allowed(state: &PermitState, approved: bool, t: TransitionName) -> bool {
    is_valid(state, approved, t)
}

/// The checks made before transition `name` of `permit` by `actor` is
/// executed, in order: role (`Forbidden`, or `TrainingNotCurrent` for a
/// role held with training missing; transitions that make the site safer
/// read the roles held), transition validity incl. an
/// ended window for `Issue`/`Resume` and the pending-handover rules
/// (`InvalidTransition`), handover party (`Forbidden`), and the holder gate
/// of `Request`, `Issue`, `Resume` and `AcceptHandover` (on the new holder;
/// `HolderTrainingNotCurrent`). The engine is not
/// consulted. For `Handover`, `to` is the actor offered; `None` asks
/// whether an offer to some actor other than the holder would pass.
/// Returns the role the actor signs with.
fn admissible(
    packs: &PackSet,
    permit: &Permit,
    actor: &ActorContext,
    name: TransitionName,
    to: Option<&ActorId>,
    now: Timestamp,
    training: MissingTraining<'_>,
) -> Result<RoleId, PermitError> {
    use TransitionName as T;
    let (_, pt) = packs
        .permit_type(&permit.permit_type)
        .ok_or(PermitError::UnknownPermitType)?;
    let needed = pt.approvals.get(&name).cloned().unwrap_or_default();
    let role = if reduces_risk(name) {
        actor.holding(&needed)?
    } else {
        actor.authorised(&needed)?
    };
    let ended = matches!(name, T::Issue | T::Resume) && permit.window.has_ended_at(now);
    // An offer needs none pending (and is never to the holder); accept and
    // withdraw need one.
    let pending_ok = match name {
        T::Handover => {
            permit.pending_handover.is_none() && to.is_none_or(|to| to != &permit.holder)
        }
        T::AcceptHandover | T::WithdrawHandover => permit.pending_handover.is_some(),
        _ => true,
    };
    if ended || !pending_ok || !is_valid(&permit.state, permit.approved, name) {
        return Err(PermitError::InvalidTransition {
            from: permit.state.name().to_string(),
            transition: name,
        });
    }

    // Only the holder may offer or withdraw, only the offered actor may accept
    // (the role was checked above; `needed` is empty: it is identity).
    let wrong_party = match (name, &permit.pending_handover) {
        (T::Handover, _) => permit.holder != actor.id,
        (T::AcceptHandover, Some(p)) => p.to != actor.id,
        (T::WithdrawHandover, Some(_)) => permit.holder != actor.id,
        _ => false,
    };
    if wrong_party {
        return Err(PermitError::Forbidden {
            needed: BTreeSet::new(),
        });
    }
    match name {
        T::Request | T::Issue | T::Resume => holder_gate(permit, &permit.holder, training)?,
        T::AcceptHandover => holder_gate(permit, &actor.id, training)?,
        _ => {}
    }
    Ok(role)
}

/// The checks of an override of `permit` by `actor` that depend on neither
/// the request nor the engine, in order: role `override-authority`
/// (`Forbidden` or `TrainingNotCurrent`), state and window
/// (`InvalidOverride`), the holder gate (`HolderTrainingNotCurrent`: an
/// override never covers an untrained holder). Returns the gate the
/// override would return the permit to.
fn override_admissible(
    permit: &Permit,
    actor: &ActorContext,
    now: Timestamp,
    training: MissingTraining<'_>,
) -> Result<OverrideOrigin, PermitError> {
    actor.authorised(&BTreeSet::from([RoleId::new(OVERRIDE_AUTHORITY)]))?;
    let from = match permit.state {
        PermitState::Requested => OverrideOrigin::Requested,
        PermitState::Approved { .. } => OverrideOrigin::Approved,
        PermitState::Suspended { .. } => OverrideOrigin::Suspended,
        _ => {
            return Err(PermitError::InvalidOverride(format!(
                "not allowed from state {}",
                permit.state.name()
            )));
        }
    };
    if permit.window.has_ended_at(now) {
        return Err(PermitError::InvalidOverride(
            "the permit's window has ended".into(),
        ));
    }
    holder_gate(permit, &permit.holder, training)?;
    Ok(from)
}

/// The definition of control `kind` if `actor` may confirm it: it holds the
/// pack's `confirm_role`. An undefined kind can be confirmed by nobody.
fn confirmable<'a>(
    packs: &'a PackSet,
    actor: &ActorContext,
    kind: &ControlKindId,
) -> Result<&'a ControlDef, PermitError> {
    let def = packs.control(kind).ok_or(PermitError::Forbidden {
        needed: BTreeSet::new(),
    })?;
    actor.authorised(&BTreeSet::from([def.confirm_role.clone()]))?;
    Ok(def)
}

/// The gated site activity representing `permit`, built from its pack work type.
fn permit_activity(site: &Site, permit: &Permit) -> Result<Activity, PermitError> {
    let wt = site
        .packs()
        .work_type(&permit.work_type)
        .ok_or(PermitError::UnknownPermitType)?;
    Ok(Activity {
        id: permit.activity_id(),
        label: permit.id.to_string(),
        work_type: Some(permit.work_type.clone()),
        volume: permit.volume.clone(),
        window: permit.window,
        creates: wt.creates.clone(),
        sensitive_to: wt.sensitive_to.clone(),
        source: ModuleId::new(crate::MODULE_ID),
        gated: true,
        live_systems: permit.systems_needing(Need::Live),
    })
}

/// The systems a decision reports locked out (`SystemLockedOut` reasons:
/// live work on a held system, isolations design §5.4), in id order.
pub fn locked_out_systems(decision: &Decision) -> Vec<SystemId> {
    decision
        .reasons
        .iter()
        .filter_map(|r| match &r.code {
            ReasonCode::SystemLockedOut { system, .. } => Some(system.clone()),
            _ => None,
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// The spaces a decision reports unsafe air in (`AtmosphereUnsafe`
/// reasons, gas tests design §5.3), in id order.
pub fn atmosphere_spaces(decision: &Decision) -> Vec<SpaceId> {
    decision
        .reasons
        .iter()
        .filter_map(|r| match &r.code {
            ReasonCode::AtmosphereUnsafe { spaces, .. } => Some(spaces.iter().cloned()),
            _ => None,
        })
        .flatten()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Whether control `kind` is confirmed by gas-test evidence in `packs`
/// rather than by a signature.
pub fn evidence_linked(packs: &PackSet, kind: &ControlKindId) -> bool {
    packs
        .control(kind)
        .is_some_and(|d| d.evidence == Some(EvidenceKind::GasTest))
}

/// The evidence-linked control kinds attached to `permit` that are not
/// confirmed and valid at `now`, in kind order.
pub fn unconfirmed_evidence(
    packs: &PackSet,
    permit: &Permit,
    now: Timestamp,
) -> Vec<ControlKindId> {
    permit
        .controls
        .iter()
        .filter(|c| evidence_linked(packs, &c.control.kind) && !c.is_confirmed_at(now))
        .map(|c| c.control.kind.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// The messages of the decision's reasons matching `pick`, joined.
fn reasons_where(decision: &Decision, pick: impl Fn(&ReasonCode) -> bool) -> String {
    decision
        .reasons
        .iter()
        .filter(|r| pick(&r.code))
        .map(|r| r.message.as_str())
        .collect::<Vec<_>>()
        .join("; ")
}

/// Replaces the permit's activity with the same activity, open-ended, so it
/// keeps blocking until `Close` (spec §7.5). Nothing changes on error.
fn keep_open_ended(site: &mut Site, permit: &Permit) -> Result<(), PermitError> {
    let aid = permit.activity_id();
    let mut activity = match site.activity(&aid) {
        Some(ia) if ia.activity.window.end.is_none() => return Ok(()),
        Some(ia) => ia.activity.clone(),
        None => permit_activity(site, permit)?,
    };
    activity.window.end = None;
    let old = site.remove_activity(&aid);
    if let Err(e) = site.add_activity(activity) {
        if let Some(old) = old {
            // Re-adding the activity that was just indexed cannot fail.
            let _ = site.add_activity(old);
        }
        return Err(PermitError::Site(e));
    }
    Ok(())
}

/// Adds the decision's Conditional controls not already attached.
fn attach_controls(permit: &mut Permit, decision: &Decision) {
    if let Verdict::Conditional(controls) = &decision.verdict {
        for c in controls {
            if !permit.controls.iter().any(|a| &a.control == c) {
                permit
                    .controls
                    .push(AttachedControl::unconfirmed(c.clone()));
            }
        }
    }
}

/// The messages of the decision's reasons, joined.
fn reasons_text(decision: &Decision) -> String {
    decision
        .reasons
        .iter()
        .map(|r| r.message.as_str())
        .collect::<Vec<_>>()
        .join("; ")
}

fn unconfirmed_kinds(permit: &Permit, now: Timestamp) -> Vec<ControlKindId> {
    permit
        .controls
        .iter()
        .filter(|c| !c.is_confirmed_at(now))
        .map(|c| c.control.kind.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

impl PermitBook {
    pub fn new() -> PermitBook {
        PermitBook::default()
    }

    pub fn get(&self, id: &PermitId) -> Option<&Permit> {
        self.permits.get(id)
    }

    /// Inserts or replaces a permit as recorded, without any lifecycle
    /// check: only for rebuilding a site from recorded effects (the caller
    /// checks the recorded change against [`transition_allowed`] first).
    pub fn put_recorded(&mut self, permit: Permit) {
        self.permits.insert(permit.id.clone(), permit);
    }

    /// All permits, in id order.
    pub fn permits(&self) -> impl Iterator<Item = &Permit> {
        self.permits.values()
    }

    /// The transitions of permit `id` that `actor` may apply at `now`, in
    /// declaration order: exactly those passing the checks
    /// [`PermitBook::transition`] makes before executing one (role, state,
    /// window, pending handover, handover party). The engine's verdict is
    /// not evaluated: it is decided on execution. `Handover` is listed when
    /// an offer to some actor other than the holder would pass. Empty for an
    /// unknown permit. `training`: see [`PermitBook::transition`].
    pub fn allowed_transitions(
        &self,
        site: &Site,
        actor: &ActorContext,
        id: &PermitId,
        now: Timestamp,
        training: MissingTraining<'_>,
    ) -> Vec<TransitionName> {
        let Some(permit) = self.permits.get(id) else {
            return Vec::new();
        };
        TransitionName::ALL
            .into_iter()
            .filter(|n| admissible(site.packs(), permit, actor, *n, None, now, training).is_ok())
            .collect()
    }

    /// The training refusals of the steps that start or hand on work
    /// (Issue, Resume, AcceptHandover) that `actor` holds a role for but
    /// may not take now only because of training: its own role's courses
    /// (`TrainingNotCurrent`, when the step would otherwise pass or fail
    /// only the holder gate) or the holder's (`HolderTrainingNotCurrent`,
    /// the new holder's for AcceptHandover). In lifecycle order; empty
    /// for an unknown permit.
    pub fn blocked_transitions(
        &self,
        site: &Site,
        actor: &ActorContext,
        id: &PermitId,
        now: Timestamp,
        training: MissingTraining<'_>,
    ) -> Vec<(TransitionName, PermitError)> {
        use TransitionName as T;
        let Some(permit) = self.permits.get(id) else {
            return Vec::new();
        };
        // The actor with every held role usable: what it could do were its
        // training current.
        let trained = ActorContext {
            roles: actor.roles.union(&actor.held).cloned().collect(),
            lapsed: BTreeMap::new(),
            ..actor.clone()
        };
        let check =
            |a: &ActorContext, n| admissible(site.packs(), permit, a, n, None, now, training);
        [T::Issue, T::Resume, T::AcceptHandover]
            .into_iter()
            .filter_map(|n| match check(actor, n) {
                Err(e @ PermitError::HolderTrainingNotCurrent { .. }) => Some((n, e)),
                Err(e @ PermitError::TrainingNotCurrent { .. }) => matches!(
                    check(&trained, n),
                    Ok(_) | Err(PermitError::HolderTrainingNotCurrent { .. })
                )
                .then_some((n, e)),
                _ => None,
            })
            .collect()
    }

    /// Whether `actor` may override permit `id` at `now` as far as role,
    /// state and window go (see [`PermitBook::override_permit`]); the
    /// request (reason, category, duration) and the engine's verdict are
    /// checked on execution. `training`: see [`PermitBook::transition`].
    pub fn can_override(
        &self,
        actor: &ActorContext,
        id: &PermitId,
        now: Timestamp,
        training: MissingTraining<'_>,
    ) -> bool {
        self.override_check(actor, id, now, training).is_ok()
    }

    /// Why [`PermitBook::can_override`] says no, as the override itself
    /// would be refused: role, state, window, then the holder's training
    /// (`HolderTrainingNotCurrent`, the last check).
    pub fn override_check(
        &self,
        actor: &ActorContext,
        id: &PermitId,
        now: Timestamp,
        training: MissingTraining<'_>,
    ) -> Result<(), PermitError> {
        let permit = self.permits.get(id).ok_or(PermitError::UnknownPermit)?;
        override_admissible(permit, actor, now, training).map(|_| ())
    }

    /// The control kinds the permit's last decision requires that `actor`
    /// may confirm (see [`PermitBook::confirm_control`]) and that are not
    /// confirmed and valid at `now`, in kind order. Evidence-linked kinds
    /// are never listed: no one confirms them.
    pub fn confirmable_controls(
        &self,
        packs: &PackSet,
        actor: &ActorContext,
        id: &PermitId,
        now: Timestamp,
    ) -> Vec<ControlKindId> {
        let Some(permit) = self.permits.get(id) else {
            return Vec::new();
        };
        let Some(Verdict::Conditional(required)) =
            permit.last_decision.as_ref().map(|d| &d.verdict)
        else {
            return Vec::new();
        };
        // Every attached control of the kind (at least one) confirmed and valid.
        let confirmed = |kind: &ControlKindId| {
            let mut attached = permit
                .controls
                .iter()
                .filter(|c| &c.control.kind == kind)
                .peekable();
            attached.peek().is_some() && attached.all(|c| c.is_confirmed_at(now))
        };
        required
            .iter()
            .map(|c| &c.kind)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|k| {
                !evidence_linked(packs, k) && confirmable(packs, actor, k).is_ok() && !confirmed(k)
            })
            .cloned()
            .collect()
    }

    /// Creates a `Draft` permit. The window must end after it starts
    /// (`InvalidWindow`), be closed and no longer than
    /// the permit type's `max_duration_hours`. A duplicate id is reported as
    /// the duplicate activity it would become. `systems` are the systems the
    /// work needs isolated or live; the caller checks that they exist and
    /// are not retired. When the permit type is `gas_test = "required"`,
    /// the permit records it (`gas_test_required`) and carries the packs'
    /// evidence-linked control, unconfirmed, from creation.
    #[allow(clippy::too_many_arguments)]
    pub fn create(
        &mut self,
        site: &Site,
        id: PermitId,
        permit_type: &str,
        holder: ActorId,
        volume: Shape,
        window: TimeWindow,
        systems: Vec<SystemNeed>,
    ) -> Result<(), PermitError> {
        let (pack, pt) = site
            .packs()
            .permit_type(permit_type)
            .ok_or(PermitError::UnknownPermitType)?;
        TimeWindow::new(window.start, window.end).map_err(|_| PermitError::InvalidWindow)?;
        let end = window.end.ok_or(PermitError::WindowTooLong)?;
        let max = TimeDelta::try_hours(i64::from(pt.max_duration_hours))
            .ok_or(PermitError::WindowTooLong)?;
        if end.signed_duration_since(window.start) > max {
            return Err(PermitError::WindowTooLong);
        }
        if self.permits.contains_key(&id) {
            return Err(PermitError::Site(
                permo_engine::SiteError::DuplicateActivity(crate::model::permit_activity_id(&id)),
            ));
        }
        let gas_test_required = pt.gas_test == GasTestRule::Required;
        let mut controls = Vec::new();
        if gas_test_required {
            // Pack validation guarantees the evidence-linked control of a
            // pack with a required type; fail closed if it is missing.
            let kind = site
                .packs()
                .controls()
                .into_iter()
                .find(|c| c.evidence == Some(EvidenceKind::GasTest))
                .map(|c| c.kind.clone())
                .ok_or(PermitError::UnknownPermitType)?;
            controls.push(AttachedControl::unconfirmed(Control {
                kind,
                params: BTreeMap::new(),
            }));
        }
        let permit = Permit {
            overrides: Vec::new(),
            id: id.clone(),
            permit_type: permit_type.to_string(),
            work_type: pt.work_type.clone(),
            volume,
            window,
            holder,
            pending_handover: None,
            state: PermitState::Draft,
            approved: false,
            pack: pack.clone(),
            controls,
            signatures: Vec::new(),
            last_decision: None,
            systems,
            isolation_required: pt.isolation == IsolationRule::Required,
            gas_test_required,
            holder_requires: pt.holder_requires.iter().cloned().collect(),
        };
        self.permits.insert(id, permit);
        Ok(())
    }

    /// Applies `t` to permit `id`. Order: role check, transition validity,
    /// engine gate (Approve/Issue/Resume), control confirmation, isolation
    /// gate (Issue/Resume: `iso_gate`, computed by the caller from the
    /// isolation book), effects. `Request` is refused (`IsolationRequired`)
    /// when the pack version the permit was created under required isolation
    /// for its type (`Permit::isolation_required`) and no system is named
    /// with need Isolated.
    /// `Resume` of a permit never approved is an `InvalidTransition`; such a
    /// `Suspended` permit accepts `Approve`, which keeps it `Suspended`
    /// (ruling S18). `training` gives the courses a person lacks at `now`,
    /// for the holder gate (competency design §5.3), checked with the role
    /// and validity checks, before anything changes.
    #[allow(clippy::too_many_arguments)]
    pub fn transition(
        &mut self,
        site: &mut Site,
        engine: &Engine,
        actor: &ActorContext,
        id: &PermitId,
        t: Transition,
        now: Timestamp,
        iso_gate: Result<(), IsolationGateError>,
        training: MissingTraining<'_>,
    ) -> Result<PermitState, PermitError> {
        let permit = self.permits.get_mut(id).ok_or(PermitError::UnknownPermit)?;
        let name = t.name();
        let to = match &t {
            Transition::Handover { to } => Some(to),
            _ => None,
        };
        let role = admissible(site.packs(), permit, actor, name, to, now, training)?;

        let mut decision = None;
        let next = match t {
            Transition::Request => {
                if permit.isolation_required && permit.systems_needing(Need::Isolated).is_empty() {
                    return Err(PermitError::IsolationRequired);
                }
                PermitState::Requested
            }
            Transition::Reject => {
                site.remove_activity(&permit.activity_id());
                PermitState::Rejected
            }
            Transition::Cancel => {
                site.remove_activity(&permit.activity_id());
                PermitState::Cancelled
            }
            Transition::Close => {
                site.remove_activity(&permit.activity_id());
                PermitState::Closed
            }
            Transition::Suspend { reason } => PermitState::Suspended {
                by_system: false,
                reason,
            },
            Transition::Complete => {
                keep_open_ended(site, permit)?;
                PermitState::AwaitingClose
            }
            Transition::Handover { to } => {
                permit.pending_handover = Some(PendingHandover {
                    to,
                    offered_by: actor.id.clone(),
                    offered_at: now,
                });
                permit.state.clone()
            }
            Transition::AcceptHandover => {
                if let Some(p) = permit.pending_handover.take() {
                    permit.holder = p.to;
                }
                permit.state.clone()
            }
            Transition::WithdrawHandover => {
                permit.pending_handover = None;
                permit.state.clone()
            }
            Transition::Approve => {
                let d = engine.check(site, &check_request(permit), now);
                if d.verdict.is_red() {
                    return Err(PermitError::Blocked(d));
                }
                // A Suspended permit (overridden from Requested, then
                // suspended) already has its activity and stays Suspended:
                // the approval only enables a later Resume (ruling S18).
                let next = match &permit.state {
                    PermitState::Suspended { .. } => {
                        if site.activity(&permit.activity_id()).is_none() {
                            site.add_activity(permit_activity(site, permit)?)
                                .map_err(PermitError::Site)?;
                        }
                        permit.state.clone()
                    }
                    _ => {
                        site.add_activity(permit_activity(site, permit)?)
                            .map_err(PermitError::Site)?;
                        PermitState::Approved { blocked: false }
                    }
                };
                attach_controls(permit, &d);
                permit.approved = true;
                decision = Some(d);
                next
            }
            Transition::Issue | Transition::Resume => {
                let d = engine.check(site, &check_request(permit), now);
                if matches!(permit.state, PermitState::Approved { blocked: true }) {
                    let shown = permit
                        .last_decision
                        .clone()
                        .filter(|l| l.verdict.is_red())
                        .unwrap_or(d);
                    return Err(PermitError::Blocked(shown));
                }
                if d.verdict.is_red() {
                    return Err(PermitError::Blocked(d));
                }
                attach_controls(permit, &d);
                let missing = unconfirmed_kinds(permit, now);
                if !missing.is_empty() {
                    return Err(PermitError::ControlsNotConfirmed(missing));
                }
                // Controls attached above are unconfirmed, so any would have
                // been refused just above: a refusal here changes nothing.
                iso_gate?;
                decision = Some(d);
                PermitState::Active
            }
        };

        permit.state = next.clone();
        // An offer only lives while the permit is Active or Suspended.
        if !matches!(next, PermitState::Active | PermitState::Suspended { .. }) {
            permit.pending_handover = None;
        }
        permit.signatures.push(Signature {
            actor: actor.id.clone(),
            role,
            transition: name,
            at: now,
        });
        if decision.is_some() {
            permit.last_decision = decision;
        }
        Ok(next)
    }

    /// Emergency override (spec §15.9): puts a `Requested`, `Approved` (also
    /// blocked) or `Suspended` permit whose verdict is Red into
    /// `ActiveOverridden` for `duration_minutes` (a non-Red verdict, or an
    /// override expiring at or before the window start, is
    /// `InvalidOverride`). From `Requested` (typically after an `Approve`
    /// refused as Blocked) the override stands in for the approval chain:
    /// the permit's activity is inserted into the site (ruling S9), but the
    /// permit stays unapproved (`approved: false`): if it is suspended, it
    /// must be approved before it can be resumed (ruling S18).
    /// The engine's verdict is not changed (it is recorded as the permit's
    /// `last_decision`, typically Red); controls are not required to be
    /// confirmed but are still attached. Order: role `override-authority`
    /// (`Forbidden`), state and window (`InvalidOverride`), reason
    /// (1..=500 characters, not blank), category (one of `rules`), duration
    /// (1..=`max_override_minutes`). An override never skips isolation
    /// (owner decision 2026-12-02): after role, state and window, `iso_gate`
    /// (computed by the caller from the isolation book) must pass; and it
    /// never covers live work on a locked-out system (ruling R14): a Red
    /// verdict carrying any `SystemLockedOut` reason is refused
    /// (`SystemLockedOut`). Nor does it ever cover gas (owner decision
    /// 2026-12-05): after `iso_gate`, every evidence-linked control must be
    /// confirmed and valid (`GasEvidenceMissing`, naming `gas_missing`, the
    /// leaf spaces of the work without a valid pass, computed by the
    /// caller), and a Red verdict carrying any `AtmosphereUnsafe` reason is
    /// refused (`AtmosphereUnsafe`). The
    /// permit's activity is (re-)added to the site if missing. Nothing
    /// changes on error. After role, state and window, the holder must
    /// have their `holder_requires` courses current (`training`;
    /// `HolderTrainingNotCurrent`).
    #[allow(clippy::too_many_arguments)]
    pub fn override_permit(
        &mut self,
        site: &mut Site,
        engine: &Engine,
        actor: &ActorContext,
        id: &PermitId,
        reason: String,
        category: String,
        duration_minutes: u32,
        rules: &OverrideRules,
        now: Timestamp,
        iso_gate: Result<(), IsolationGateError>,
        gas_missing: &[SpaceId],
        training: MissingTraining<'_>,
    ) -> Result<PermitState, PermitError> {
        let permit = self.permits.get_mut(id).ok_or(PermitError::UnknownPermit)?;
        let from = override_admissible(permit, actor, now, training)?;
        iso_gate?;
        if !unconfirmed_evidence(site.packs(), permit, now).is_empty() {
            return Err(PermitError::GasEvidenceMissing {
                spaces: gas_missing.to_vec(),
            });
        }
        let invalid = |m: String| Err(PermitError::InvalidOverride(m));
        if reason.trim().is_empty() || reason.chars().count() > MAX_REASON_CHARS {
            return invalid(format!(
                "reason must be 1 to {MAX_REASON_CHARS} characters and not blank"
            ));
        }
        if !rules.categories.contains(&category) {
            return invalid(format!("unknown category {category:?}"));
        }
        if duration_minutes == 0 || duration_minutes > rules.max_override_minutes {
            return invalid(format!(
                "duration must be 1 to {} minutes",
                rules.max_override_minutes
            ));
        }
        let Some(expires_at) = TimeDelta::try_minutes(i64::from(duration_minutes))
            .and_then(|d| now.checked_add_signed(d))
        else {
            return invalid("expiry time out of range".into());
        };
        if expires_at <= permit.window.start {
            return invalid("the override would expire before the permit's window starts".into());
        }
        // Only a Red verdict can be overridden; the permit's own activity is
        // excluded, as for Approve (ruling S10).
        let decision = engine.check(site, &check_request(permit), now);
        if !decision.verdict.is_red() {
            return invalid("verdict is not red; use the normal transition".into());
        }
        let locked = locked_out_systems(&decision);
        if !locked.is_empty() {
            return Err(PermitError::SystemLockedOut { systems: locked });
        }
        if decision
            .reasons
            .iter()
            .any(|r| matches!(r.code, ReasonCode::AtmosphereUnsafe { .. }))
        {
            return Err(PermitError::AtmosphereUnsafe {
                spaces: atmosphere_spaces(&decision),
            });
        }
        if site.activity(&permit.activity_id()).is_none() {
            site.add_activity(permit_activity(site, permit)?)
                .map_err(PermitError::Site)?;
        }
        attach_controls(permit, &decision);
        let override_ = Override {
            by: actor.id.clone(),
            reason,
            category,
            signed_at: now,
            expires_at,
            from,
        };
        permit.overrides.push(override_.clone());
        permit.state = PermitState::ActiveOverridden { override_ };
        // An offer only lives while the permit is Active or Suspended.
        permit.pending_handover = None;
        permit.last_decision = Some(decision);
        Ok(permit.state.clone())
    }

    /// Records confirmation of every attached control of `kind` (attaching
    /// one if none is). A kind the active packs link to gas-test evidence is
    /// never confirmed by a signature (`EvidenceLinked`). The actor must
    /// hold the pack's `confirm_role`; an undefined kind can be confirmed by
    /// nobody.
    pub fn confirm_control(
        &mut self,
        actor: &ActorContext,
        id: &PermitId,
        kind: &ControlKindId,
        packs: &PackSet,
        now: Timestamp,
    ) -> Result<(), PermitError> {
        let permit = self.permits.get_mut(id).ok_or(PermitError::UnknownPermit)?;
        if evidence_linked(packs, kind) {
            return Err(PermitError::EvidenceLinked);
        }
        let def = confirmable(packs, actor, kind)?;
        // Fail closed: an unrepresentable expiry is treated as already expired.
        let valid_until = def.valid_for_minutes.map(|m| {
            TimeDelta::try_minutes(i64::from(m))
                .and_then(|d| now.checked_add_signed(d))
                .unwrap_or(now)
        });
        let mut found = false;
        for c in permit
            .controls
            .iter_mut()
            .filter(|c| &c.control.kind == kind)
        {
            found = true;
            c.confirmed_by = Some(actor.id.clone());
            c.confirmed_at = Some(now);
            c.valid_until = valid_until;
        }
        if !found {
            permit.controls.push(AttachedControl {
                control: permo_core::Control {
                    kind: kind.clone(),
                    params: BTreeMap::new(),
                },
                confirmed_by: Some(actor.id.clone()),
                confirmed_at: Some(now),
                valid_until,
            });
        }
        Ok(())
    }

    /// Attaches the Conditional controls of `decision` not already attached
    /// to permit `id` (unconfirmed), as the Issue/Resume gate does; nothing
    /// for an unknown permit or a non-Conditional decision.
    pub fn attach_decision_controls(&mut self, id: &PermitId, decision: &Decision) {
        if let Some(permit) = self.permits.get_mut(id) {
            attach_controls(permit, decision);
        }
    }

    /// Attaches each of `controls` not already attached to permit `id`
    /// (unconfirmed); nothing for an unknown permit.
    pub fn attach_unconfirmed(&mut self, id: &PermitId, controls: &[Control]) {
        if let Some(permit) = self.permits.get_mut(id) {
            for c in controls {
                if !permit.controls.iter().any(|a| &a.control == c) {
                    permit
                        .controls
                        .push(AttachedControl::unconfirmed(c.clone()));
                }
            }
        }
    }

    /// Sets the gas-test evidence of every attached control of `kind` on
    /// permit `id`: `Some((tester, tested_at, valid_until))` confirms it as
    /// by that pass, `None` makes it unconfirmed. Attaches nothing.
    pub fn set_evidence(
        &mut self,
        id: &PermitId,
        kind: &ControlKindId,
        evidence: Option<(ActorId, Timestamp, Timestamp)>,
    ) -> Result<(), PermitError> {
        let permit = self.permits.get_mut(id).ok_or(PermitError::UnknownPermit)?;
        for c in permit
            .controls
            .iter_mut()
            .filter(|c| &c.control.kind == kind)
        {
            match &evidence {
                Some((by, at, until)) => {
                    c.confirmed_by = Some(by.clone());
                    c.confirmed_at = Some(*at);
                    c.valid_until = Some(*until);
                }
                None => {
                    c.confirmed_by = None;
                    c.confirmed_at = None;
                    c.valid_until = None;
                }
            }
        }
        Ok(())
    }

    /// Applies engine re-check outcomes (spec §15.4). Red suspends Active
    /// permits (by system) and blocks Approved ones; non-Red unblocks Approved.
    /// A Conditional outcome attaches new controls (unconfirmed) to Approved
    /// and Active permits; an Active permit with any control not confirmed
    /// and valid at the decision's `evaluated_at` is suspended by the system
    /// (ruling R16). System-suspended permits stay suspended: resuming is a
    /// human act.
    ///
    /// An `ActiveOverridden` permit is not suspended by a re-check (its
    /// expiry is handled by `tick`, which returns it to its origin gate),
    /// except when a system it needs live becomes held: an override never
    /// covers live work on a locked-out system (ruling R14), so a decision
    /// carrying `SystemLockedOut` suspends it by the system, the reason
    /// naming the lockout. Nor does it cover unsafe air (gas tests design
    /// §5.3): a decision carrying `AtmosphereUnsafe` suspends it by the
    /// system, `"override cannot cover unsafe air: …"`.
    /// An Active permit
    /// suspended by Red because of a current override names it in its
    /// reason: `"override of permit <id> by <actor> (<category>): …"`.
    pub fn apply_recheck(&mut self, outcomes: &[RecheckOutcome]) {
        for o in outcomes {
            let Some(id) = self
                .permits
                .values()
                .find(|p| p.activity_id() == o.activity)
                .map(|p| p.id.clone())
            else {
                continue;
            };
            // Only an Active permit about to be suspended needs the name of
            // the current override its reasons relate to.
            let overridden = match self.permits.get(&id) {
                Some(p) if p.state == PermitState::Active && o.decision.verdict.is_red() => {
                    self.current_override_related_to(&o.decision)
                }
                _ => None,
            };
            let Some(permit) = self.permits.get_mut(&id) else {
                continue;
            };
            let red = o.decision.verdict.is_red();
            match (&permit.state, red) {
                (PermitState::Active, true) => {
                    let reasons = reasons_text(&o.decision);
                    let reason = match &overridden {
                        Some((pid, ov)) => format!(
                            "override of permit {pid} by {} ({}): {reasons}",
                            ov.by, ov.category
                        ),
                        None => reasons,
                    };
                    permit.state = PermitState::Suspended {
                        by_system: true,
                        reason,
                    };
                }
                (PermitState::ActiveOverridden { .. }, _) => {
                    let lockouts = reasons_where(&o.decision, |c| {
                        matches!(c, ReasonCode::SystemLockedOut { .. })
                    });
                    let unsafe_air = reasons_where(&o.decision, |c| {
                        matches!(c, ReasonCode::AtmosphereUnsafe { .. })
                    });
                    if !locked_out_systems(&o.decision).is_empty() {
                        permit.state = PermitState::Suspended {
                            by_system: true,
                            reason: format!("override cannot cover live work: {lockouts}"),
                        };
                    } else if !atmosphere_spaces(&o.decision).is_empty() {
                        permit.state = PermitState::Suspended {
                            by_system: true,
                            reason: format!("override cannot cover unsafe air: {unsafe_air}"),
                        };
                    } else {
                        attach_controls(permit, &o.decision);
                    }
                }
                (PermitState::Approved { .. }, true) => {
                    permit.state = PermitState::Approved { blocked: true };
                }
                (PermitState::Approved { blocked }, false) => {
                    if *blocked {
                        permit.state = PermitState::Approved { blocked: false };
                    }
                    attach_controls(permit, &o.decision);
                }
                (PermitState::Active, false) => {
                    attach_controls(permit, &o.decision);
                    let missing = unconfirmed_kinds(permit, o.decision.evaluated_at);
                    if !missing.is_empty() {
                        let kinds = missing
                            .iter()
                            .map(ControlKindId::as_str)
                            .collect::<Vec<_>>()
                            .join(", ");
                        permit.state = PermitState::Suspended {
                            by_system: true,
                            reason: format!("control missing: {kinds}"),
                        };
                    }
                }
                _ => {}
            }
            permit.last_decision = Some(o.decision.clone());
        }
    }

    /// Suspends permit `id` by the system with `reason` if it is Active or
    /// ActiveOverridden (an isolation it relies on was reported lost,
    /// isolations design §5.2); returns whether it was suspended. Any other
    /// state, or an unknown permit, is left unchanged.
    pub fn suspend_by_system(&mut self, id: &PermitId, reason: &str) -> bool {
        let Some(permit) = self.permits.get_mut(id) else {
            return false;
        };
        if !matches!(
            permit.state,
            PermitState::Active | PermitState::ActiveOverridden { .. }
        ) {
            return false;
        }
        permit.state = PermitState::Suspended {
            by_system: true,
            reason: reason.to_string(),
        };
        true
    }

    /// The current override (permit id and override) whose permit's
    /// activity one of `decision`'s reasons relates to.
    fn current_override_related_to(&self, decision: &Decision) -> Option<(PermitId, Override)> {
        self.permits.values().find_map(|p| {
            let PermitState::ActiveOverridden { override_ } = &p.state else {
                return None;
            };
            let aid = p.activity_id();
            let related = decision.reasons.iter().any(|r| r.related.contains(&aid));
            (related && decision.evaluated_at < override_.expires_at)
                .then(|| (p.id.clone(), override_.clone()))
        })
    }

    /// Time-driven changes: ended windows expire Approved/Active/
    /// ActiveOverridden/Suspended permits (their activity stays, open-ended,
    /// until `Close`); an override at or after its `expires_at` re-checks the
    /// permit and returns it to its origin gate, never `Active`: `Requested`
    /// (its activity removed), `Approved { blocked: <Red> }`, or
    /// `Suspended { by_system: true, reason: "override expired…" }`; an
    /// expired control (`valid_until <= now`)
    /// suspends an Active permit, and an expired evidence-linked control an
    /// ActiveOverridden one too (an override never covers gas). Returns the
    /// permits whose state changed, in id order.
    pub fn tick(
        &mut self,
        site: &mut Site,
        engine: &Engine,
        now: Timestamp,
    ) -> Result<Vec<PermitId>, PermitError> {
        let mut changed = Vec::new();
        let evidence_kinds: BTreeSet<ControlKindId> = site
            .packs()
            .controls()
            .into_iter()
            .filter(|c| c.evidence == Some(EvidenceKind::GasTest))
            .map(|c| c.kind.clone())
            .collect();
        for permit in self.permits.values_mut() {
            let live = matches!(
                permit.state,
                PermitState::Approved { .. }
                    | PermitState::Active
                    | PermitState::ActiveOverridden { .. }
                    | PermitState::Suspended { .. }
            );
            if live && permit.window.has_ended_at(now) {
                keep_open_ended(site, permit)?;
                permit.state = PermitState::Expired;
                permit.pending_handover = None;
                changed.push(permit.id.clone());
                continue;
            }
            if let PermitState::ActiveOverridden { override_ } = &permit.state
                && now >= override_.expires_at
            {
                // Back to the gate it was overridden from (ruling S11).
                let from = override_.from;
                let d = engine.check(site, &check_request(permit), now);
                let red = d.verdict.is_red();
                permit.state = match from {
                    OverrideOrigin::Requested => {
                        site.remove_activity(&permit.activity_id());
                        PermitState::Requested
                    }
                    OverrideOrigin::Approved => {
                        if !red {
                            attach_controls(permit, &d);
                        }
                        PermitState::Approved { blocked: red }
                    }
                    OverrideOrigin::Suspended => PermitState::Suspended {
                        by_system: true,
                        reason: if red {
                            format!("override expired: {}", reasons_text(&d))
                        } else {
                            "override expired".to_string()
                        },
                    },
                };
                permit.last_decision = Some(d);
                changed.push(permit.id.clone());
                continue;
            }
            let overridden = matches!(permit.state, PermitState::ActiveOverridden { .. });
            if permit.state == PermitState::Active || overridden {
                let expired: BTreeSet<&str> = permit
                    .controls
                    .iter()
                    .filter(|c| c.valid_until.is_some_and(|v| v <= now))
                    .filter(|c| !overridden || evidence_kinds.contains(&c.control.kind))
                    .map(|c| c.control.kind.as_str())
                    .collect();
                if !expired.is_empty() {
                    let kinds = expired.into_iter().collect::<Vec<_>>().join(", ");
                    permit.state = PermitState::Suspended {
                        by_system: true,
                        reason: format!("control expired: {kinds}"),
                    };
                    changed.push(permit.id.clone());
                }
            }
        }
        Ok(changed)
    }
}

/// Engine request for the permit's own work, excluding its own activity.
pub fn check_request(permit: &Permit) -> CheckRequest {
    CheckRequest {
        work_type: permit.work_type.clone(),
        volume: permit.volume.clone(),
        window: permit.window,
        exclude: Some(permit.activity_id()),
        live_systems: permit.systems_needing(Need::Live),
    }
}
