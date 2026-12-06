//! Shared test helpers. Pack 0.3.0 requires gas-line and electrical work
//! to name a system it needs isolated (`IsolationRequired` at Request) and
//! a verified, joined certificate covering it (the Issue gate). Tests that
//! are not about isolation name `supply`, covered by the Verified
//! certificate `c-supply` (set up by the site admin), which each such
//! permit joins right after creation.
//!
//! Under a pack whose roles or permit types require courses (competency
//! design §5.3), [`training`] gives the people a test signs or holds as the
//! training they need, recorded by the competency assessor `assessor`.
#![allow(dead_code)]

use std::collections::BTreeSet;

use chrono::Days;
use permo_core::{
    ActorId, CertificateId, CourseId, Need, PermitId, PointId, RoleId, SystemId, SystemNeed,
    Timestamp,
};
use permo_events::{Command, PointDto, SignatureInput, SiteState, SystemDto, text_hash};
use permo_pack::{COMPETENCY_ASSESSOR, ISOLATION_AUTHORITY, IsolationRule};

pub const SUPPLY: &str = "supply";
pub const CERT: &str = "c-supply";

/// Whether the active packs require isolation for `permit_type`.
pub fn requires_isolation(state: &SiteState, permit_type: &str) -> bool {
    state
        .runtime
        .site
        .packs()
        .permit_type(permit_type)
        .is_some_and(|(_, pt)| pt.isolation == IsolationRule::Required)
}

/// The systems a permit of `permit_type` names: `supply` isolated when the
/// type requires isolation, none otherwise.
pub fn needs_for(state: &SiteState, permit_type: &str) -> Vec<SystemNeed> {
    if requires_isolation(state, permit_type) {
        vec![SystemNeed {
            system: SystemId::new(SUPPLY),
            need: Need::Isolated,
        }]
    } else {
        Vec::new()
    }
}

/// The commands, each with its actor, by which the site admin `root`
/// defines `supply` and verifies `c-supply` (after the isolation training
/// the pack requires of that job, see [`role_training`]); empty once the
/// certificate exists.
pub fn supply_setup(state: &SiteState, now: Timestamp) -> Vec<(ActorId, Command)> {
    let cert = CertificateId::new(CERT);
    if state.runtime.isolations.certificate(&cert).is_some() {
        return Vec::new();
    }
    let mut commands = role_training(state, "root", ISOLATION_AUTHORITY, now);
    let setup = vec![
        Command::DefineSystem {
            system: SystemDto {
                id: SUPPLY.into(),
                name: "Plant supply".into(),
                kind: "process".into(),
                serves: vec!["L2-plant-room".into()],
                points: vec![PointDto {
                    id: "v1".into(),
                    name: "Valve 1".into(),
                    space: "L2-plant-room".into(),
                    method: "Close, lock and tag".into(),
                }],
            },
            signature: None,
        },
        Command::PlanIsolation {
            certificate: cert.clone(),
            systems: vec![SystemId::new(SUPPLY)],
            signature: None,
        },
        Command::LockPoint {
            certificate: cert.clone(),
            system: SystemId::new(SUPPLY),
            point: PointId::new("v1"),
            signature: None,
        },
        Command::VerifyIsolation {
            certificate: cert,
            signature: None,
        },
    ];
    commands.extend(setup.into_iter().map(|c| (ActorId::new("root"), c)));
    commands
}

/// The competency assessor who records every test's training.
pub const ASSESSOR: &str = "assessor";

/// The commands, each with its actor, giving `person` current training in
/// each of `courses` they lack at `now`: site admin `admin` grants
/// `assessor` the competency assessor role (unless held), who records each
/// course passed 30 days before `now` (expiring by the course's validity).
pub fn training_by(
    state: &SiteState,
    admin: &ActorId,
    assessor: &ActorId,
    person: &ActorId,
    courses: &BTreeSet<CourseId>,
    now: Timestamp,
) -> Vec<(ActorId, Command)> {
    let missing = state.runtime.competency.missing(person, courses, now);
    if missing.is_empty() {
        return Vec::new();
    }
    let mut commands = Vec::new();
    let role = RoleId::new(COMPETENCY_ASSESSOR);
    if !state.roles.roles_of(assessor).contains(&role) {
        commands.push((
            admin.clone(),
            Command::GrantRole {
                actor: assessor.clone(),
                role,
            },
        ));
    }
    let passed_on = now
        .date_naive()
        .checked_sub_days(Days::new(30))
        .expect("a date 30 days before now");
    for course in missing {
        commands.push((
            assessor.clone(),
            Command::RecordTraining {
                actor: person.clone(),
                certificate_sha256: text_hash(&format!("{course}-{person}")),
                course,
                passed_on,
                expires_on: None,
                signature: None,
            },
        ));
    }
    commands
}

/// [`training_by`] the site admin `root` and [`ASSESSOR`].
pub fn training(
    state: &SiteState,
    person: &str,
    courses: &BTreeSet<CourseId>,
    now: Timestamp,
) -> Vec<(ActorId, Command)> {
    training_by(
        state,
        &ActorId::new("root"),
        &ActorId::new(ASSESSOR),
        &ActorId::new(person),
        courses,
        now,
    )
}

/// The courses the active packs require of `role`.
pub fn role_courses(state: &SiteState, role: &str) -> BTreeSet<CourseId> {
    state.runtime.site.packs().role_requires(&RoleId::new(role))
}

/// The courses the active packs require of a holder of `permit_type`.
pub fn holder_courses(state: &SiteState, permit_type: &str) -> BTreeSet<CourseId> {
    state
        .runtime
        .site
        .packs()
        .permit_type(permit_type)
        .map(|(_, pt)| pt.holder_requires.iter().cloned().collect())
        .unwrap_or_default()
}

/// [`training`] in the courses the active packs require of `role`.
pub fn role_training(
    state: &SiteState,
    person: &str,
    role: &str,
    now: Timestamp,
) -> Vec<(ActorId, Command)> {
    training(state, person, &role_courses(state, role), now)
}

/// [`training`] in the courses the active packs require of a holder of
/// `permit_type`.
pub fn holder_training(
    state: &SiteState,
    person: &str,
    permit_type: &str,
    now: Timestamp,
) -> Vec<(ActorId, Command)> {
    training(state, person, &holder_courses(state, permit_type), now)
}

/// The holder's command joining `permit` to `c-supply`.
pub fn join_supply(permit: &str) -> Command {
    Command::JoinIsolation {
        certificate: CertificateId::new(CERT),
        permit: PermitId::new(permit),
        signature: None,
    }
}

/// `command` with its signature set to the active packs' statement for its
/// action, re-authenticated at `at` (unchanged if not signable).
pub fn signed(state: &SiteState, mut command: Command, at: Timestamp) -> Command {
    let sig = command
        .signable_action()
        .and_then(|a| state.runtime.site.packs().statement(a))
        .map(|(_, s)| SignatureInput::of(s, at));
    if let Some(slot) = command.signature_mut() {
        *slot = sig;
    }
    command
}
