//! The permit book: lifecycle state machine, role checks, controls, engine
//! gating, re-check application and expiry (spec §9, §15.2, §15.4, §7.5).

use std::collections::{BTreeMap, BTreeSet};

use chrono::TimeDelta;
use permo_core::{
    ActorId, ControlKindId, Decision, ModuleId, PermitId, TimeWindow, Timestamp, Verdict,
};
use permo_engine::{Activity, CheckRequest, Engine, RecheckOutcome, Site};
use permo_pack::PackSet;
use permo_spatial::Shape;

use crate::model::{
    ActorContext, AttachedControl, PendingHandover, Permit, PermitError, PermitState, Signature,
    Transition,
};

/// All permits of one site, keyed by id.
#[derive(Clone, Debug, Default)]
pub struct PermitBook {
    permits: BTreeMap<PermitId, Permit>,
}

/// Is `t` allowed from `state` (spec §9 diagram; handover keeps the state)?
fn is_valid(state: &PermitState, t: &Transition) -> bool {
    use PermitState as S;
    use Transition as T;
    matches!(
        (state, t),
        (S::Draft, T::Request | T::Cancel)
            | (S::Requested, T::Approve | T::Reject)
            | (S::Approved { .. }, T::Issue | T::Cancel)
            | (
                S::Active,
                T::Suspend { .. }
                    | T::Complete
                    | T::Handover { .. }
                    | T::AcceptHandover
                    | T::WithdrawHandover
            )
            | (
                S::Suspended { .. },
                T::Resume | T::Handover { .. } | T::AcceptHandover | T::WithdrawHandover
            )
            | (S::AwaitingClose | S::Expired, T::Close)
    )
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
    })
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

    /// All permits, in id order.
    pub fn permits(&self) -> impl Iterator<Item = &Permit> {
        self.permits.values()
    }

    /// Creates a `Draft` permit. The window must end after it starts
    /// (`InvalidWindow`), be closed and no longer than
    /// the permit type's `max_duration_hours`. A duplicate id is reported as
    /// the duplicate activity it would become.
    pub fn create(
        &mut self,
        site: &Site,
        id: PermitId,
        permit_type: &str,
        holder: ActorId,
        volume: Shape,
        window: TimeWindow,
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
        let permit = Permit {
            id: id.clone(),
            permit_type: permit_type.to_string(),
            work_type: pt.work_type.clone(),
            volume,
            window,
            holder,
            pending_handover: None,
            state: PermitState::Draft,
            pack: pack.clone(),
            controls: Vec::new(),
            signatures: Vec::new(),
            last_decision: None,
        };
        self.permits.insert(id, permit);
        Ok(())
    }

    /// Applies `t` to permit `id`. Order: role check, transition validity,
    /// engine gate (Approve/Issue/Resume), control confirmation, effects.
    pub fn transition(
        &mut self,
        site: &mut Site,
        engine: &Engine,
        actor: &ActorContext,
        id: &PermitId,
        t: Transition,
        now: Timestamp,
    ) -> Result<PermitState, PermitError> {
        let permit = self.permits.get_mut(id).ok_or(PermitError::UnknownPermit)?;
        let (_, pt) = site
            .packs()
            .permit_type(&permit.permit_type)
            .ok_or(PermitError::UnknownPermitType)?;
        let name = t.name();
        let needed = pt.approvals.get(&name).cloned().unwrap_or_default();
        let Some(role) = needed.iter().find(|r| actor.roles.contains(*r)).cloned() else {
            return Err(PermitError::Forbidden { needed });
        };
        let ended =
            matches!(t, Transition::Issue | Transition::Resume) && permit.window.has_ended_at(now);
        // An offer needs none pending; accept and withdraw need one.
        let pending_ok = match &t {
            Transition::Handover { to } => {
                permit.pending_handover.is_none() && to != &permit.holder
            }
            Transition::AcceptHandover | Transition::WithdrawHandover => {
                permit.pending_handover.is_some()
            }
            _ => true,
        };
        if ended || !pending_ok || !is_valid(&permit.state, &t) {
            return Err(PermitError::InvalidTransition {
                from: permit.state.name().to_string(),
                transition: name,
            });
        }

        // Only the holder may offer or withdraw, only the offered actor may accept
        // (the role was checked above; `needed` is empty: it is identity).
        let wrong_party = match (&t, &permit.pending_handover) {
            (Transition::Handover { .. }, _) => permit.holder != actor.id,
            (Transition::AcceptHandover, Some(p)) => p.to != actor.id,
            (Transition::WithdrawHandover, Some(_)) => permit.holder != actor.id,
            _ => false,
        };
        if wrong_party {
            return Err(PermitError::Forbidden {
                needed: BTreeSet::new(),
            });
        }

        let mut decision = None;
        let next = match t {
            Transition::Request => PermitState::Requested,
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
                site.add_activity(permit_activity(site, permit)?)
                    .map_err(PermitError::Site)?;
                attach_controls(permit, &d);
                decision = Some(d);
                PermitState::Approved { blocked: false }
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

    /// Records confirmation of every attached control of `kind` (attaching
    /// one if none is). The actor must hold the pack's `confirm_role`; an
    /// undefined kind can be confirmed by nobody.
    pub fn confirm_control(
        &mut self,
        actor: &ActorContext,
        id: &PermitId,
        kind: &ControlKindId,
        packs: &PackSet,
        now: Timestamp,
    ) -> Result<(), PermitError> {
        let permit = self.permits.get_mut(id).ok_or(PermitError::UnknownPermit)?;
        let def = packs.control(kind).ok_or(PermitError::Forbidden {
            needed: BTreeSet::new(),
        })?;
        if !actor.roles.contains(&def.confirm_role) {
            return Err(PermitError::Forbidden {
                needed: BTreeSet::from([def.confirm_role.clone()]),
            });
        }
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

    /// Applies engine re-check outcomes (spec §15.4). Red suspends Active
    /// permits (by system) and blocks Approved ones; non-Red unblocks Approved.
    /// A Conditional outcome attaches new controls (unconfirmed) to Approved
    /// and Active permits; an Active permit with any control not confirmed
    /// and valid at the decision's `evaluated_at` is suspended by the system
    /// (ruling R16). System-suspended permits stay suspended: resuming is a
    /// human act.
    pub fn apply_recheck(&mut self, outcomes: &[RecheckOutcome]) {
        for o in outcomes {
            let Some(permit) = self
                .permits
                .values_mut()
                .find(|p| p.activity_id() == o.activity)
            else {
                continue;
            };
            let red = o.decision.verdict.is_red();
            match (&permit.state, red) {
                (PermitState::Active, true) => {
                    let reason = o
                        .decision
                        .reasons
                        .iter()
                        .map(|r| r.message.as_str())
                        .collect::<Vec<_>>()
                        .join("; ");
                    permit.state = PermitState::Suspended {
                        by_system: true,
                        reason,
                    };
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

    /// Time-driven changes: ended windows expire Approved/Active/Suspended
    /// permits (their activity stays, open-ended, until `Close`); an expired
    /// control (`valid_until <= now`) suspends an Active permit. Returns the
    /// permits whose state changed, in id order.
    pub fn tick(&mut self, site: &mut Site, now: Timestamp) -> Result<Vec<PermitId>, PermitError> {
        let mut changed = Vec::new();
        for permit in self.permits.values_mut() {
            let live = matches!(
                permit.state,
                PermitState::Approved { .. } | PermitState::Active | PermitState::Suspended { .. }
            );
            if live && permit.window.has_ended_at(now) {
                keep_open_ended(site, permit)?;
                permit.state = PermitState::Expired;
                permit.pending_handover = None;
                changed.push(permit.id.clone());
                continue;
            }
            if permit.state == PermitState::Active {
                let expired: BTreeSet<&str> = permit
                    .controls
                    .iter()
                    .filter(|c| c.valid_until.is_some_and(|v| v <= now))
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
fn check_request(permit: &Permit) -> CheckRequest {
    CheckRequest {
        work_type: permit.work_type.clone(),
        volume: permit.volume.clone(),
        window: permit.window,
        exclude: Some(permit.activity_id()),
    }
}
