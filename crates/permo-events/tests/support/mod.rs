//! Shared test helpers. Pack 0.3.0 requires gas-line and electrical work
//! to name a system it needs isolated (`IsolationRequired` at Request) and
//! a verified, joined certificate covering it (the Issue gate). Tests that
//! are not about isolation name `supply`, covered by the Verified
//! certificate `c-supply` (set up by the site admin), which each such
//! permit joins right after creation.
#![allow(dead_code)]

use permo_core::{CertificateId, Need, PermitId, PointId, SystemId, SystemNeed, Timestamp};
use permo_events::{Command, PointDto, SignatureInput, SiteState, SystemDto};
use permo_pack::IsolationRule;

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

/// The commands (by the site admin) defining `supply` and verifying
/// `c-supply`; empty once the certificate exists.
pub fn supply_setup(state: &SiteState) -> Vec<Command> {
    let cert = CertificateId::new(CERT);
    if state.runtime.isolations.certificate(&cert).is_some() {
        return Vec::new();
    }
    vec![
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
    ]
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
