use std::collections::BTreeSet;

use permo_core::{ActorId, CertificateId, PermitId, PointId, SpaceId, SystemId, Timestamp};

/// One place where a system is isolated (a breaker, a valve).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IsolationPoint {
    pub id: PointId,
    pub name: String,
    pub space: SpaceId,
    /// Free text, e.g. "Open breaker 2.4, lock and tag".
    pub method: String,
}

/// A piece of plant that can be locked out (design §5.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct System {
    pub id: SystemId,
    pub name: String,
    /// Free text for display (electrical, mechanical, process).
    pub kind: String,
    pub serves: Vec<SpaceId>,
    pub points: Vec<IsolationPoint>,
    /// Hidden from new permits and certificates.
    pub retired: bool,
}

/// One point of a certificate, snapshotted from its system when planned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PointLock {
    pub system: SystemId,
    pub point: PointId,
    pub locked_by: Option<ActorId>,
    pub locked_at: Option<Timestamp>,
}

impl PointLock {
    pub fn is_locked(&self) -> bool {
        self.locked_by.is_some()
    }
}

/// `Draft → Applied → Verified → (Removed | Lost)` (design §5.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CertificateState {
    Draft,
    Applied,
    Verified,
    Removed,
    Lost {
        reason: String,
        by: ActorId,
        at: Timestamp,
    },
}

impl CertificateState {
    /// Lower-case state name, for error messages.
    pub fn name(&self) -> &'static str {
        match self {
            CertificateState::Draft => "draft",
            CertificateState::Applied => "applied",
            CertificateState::Verified => "verified",
            CertificateState::Removed => "removed",
            CertificateState::Lost { .. } => "lost",
        }
    }
}

/// An isolation certificate over one or more systems.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Certificate {
    pub id: CertificateId,
    pub systems: Vec<SystemId>,
    pub points: Vec<PointLock>,
    pub state: CertificateState,
    /// Permits joined to the certificate (group lockout).
    pub joined: BTreeSet<PermitId>,
    pub verified_by: Option<ActorId>,
    pub verified_at: Option<Timestamp>,
}

impl Certificate {
    /// A certificate holds its systems from its first locked point, through
    /// Applied and Verified, and while Lost (design §5.2).
    pub fn holds(&self) -> bool {
        match self.state {
            CertificateState::Draft => self.points.iter().any(PointLock::is_locked),
            CertificateState::Applied
            | CertificateState::Verified
            | CertificateState::Lost { .. } => true,
            CertificateState::Removed => false,
        }
    }

    pub fn covers(&self, system: &SystemId) -> bool {
        self.systems.contains(system)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum IsolationError {
    #[error("invalid id {0:?}: ids must be non-empty and contain no ':' or ','")]
    InvalidId(String),
    #[error("invalid system {system}: {reason}")]
    InvalidSystem { system: SystemId, reason: String },
    #[error("system {system} names unknown space {space}")]
    UnknownSpace { system: SystemId, space: SpaceId },
    #[error("unknown system {0}")]
    UnknownSystem(SystemId),
    #[error("system {0} is retired")]
    SystemRetired(SystemId),
    #[error("system {0} is held by an isolation certificate")]
    SystemHeld(SystemId),
    #[error("system {0} is named twice")]
    DuplicateSystem(SystemId),
    #[error("unknown isolation certificate {0}")]
    UnknownCertificate(CertificateId),
    #[error("isolation certificate {0} already exists")]
    DuplicateCertificate(CertificateId),
    #[error("isolation certificate {0} names no systems")]
    NoSystems(CertificateId),
    #[error("point {point} of system {system} is not on certificate {certificate}")]
    UnknownPoint {
        certificate: CertificateId,
        system: SystemId,
        point: PointId,
    },
    #[error("isolation certificate {certificate} is {state}: cannot {action}")]
    CertificateState {
        certificate: CertificateId,
        state: &'static str,
        action: &'static str,
    },
    #[error("isolation certificate {certificate} has permits joined: {permits:?}")]
    PermitsJoined {
        certificate: CertificateId,
        permits: Vec<PermitId>,
    },
    #[error(
        "isolation certificate {certificate} covers none of the systems permit {permit} needs isolated"
    )]
    NotCovered {
        certificate: CertificateId,
        permit: PermitId,
    },
    #[error("permit {permit} is not joined to isolation certificate {certificate}")]
    NotJoined {
        certificate: CertificateId,
        permit: PermitId,
    },
}

/// Why a permit may not start (or resume) work on isolated systems.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum IsolationGateError {
    #[error("isolation not verified for systems {systems:?}")]
    IsolationNotVerified { systems: Vec<SystemId> },
    #[error("joined to lost isolation certificates {certificates:?}")]
    JoinedToLostIsolation { certificates: Vec<CertificateId> },
}
