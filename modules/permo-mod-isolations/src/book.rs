use std::collections::{BTreeMap, BTreeSet};

use permo_core::{
    ActorId, CertificateId, Need, PermitId, PointId, SystemId, SystemNeed, Timestamp,
};
use permo_mod_zones::SiteModel;

use crate::model::{
    Certificate, CertificateState, IsolationError, IsolationGateError, PointLock, System,
};

/// Systems and isolation certificates of one site (design §5.1, §5.2).
/// Every method validates before it changes anything, so nothing changes on
/// error. Signatures, roles and permit states are checked by the runtime.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IsolationBook {
    systems: BTreeMap<SystemId, System>,
    certificates: BTreeMap<CertificateId, Certificate>,
}

/// Ids appear in reason short codes (`system-locked-out:<system>:<c1,c2>`),
/// so they must be non-empty and free of ':' and ','.
fn check_id(id: &str) -> Result<(), IsolationError> {
    if id.is_empty() || id.contains([':', ',']) {
        return Err(IsolationError::InvalidId(id.to_string()));
    }
    Ok(())
}

fn state_error(c: &Certificate, action: &'static str) -> IsolationError {
    IsolationError::CertificateState {
        certificate: c.id.clone(),
        state: c.state.name(),
        action,
    }
}

impl IsolationBook {
    pub fn new() -> IsolationBook {
        IsolationBook::default()
    }

    /// Creates or replaces a system. It needs at least one point and one
    /// served space, unique point ids, and every space must exist in the site
    /// model. Replacing is refused (`SystemHeld`) while any certificate
    /// covering the system is not Removed: a certificate snapshotted the
    /// points when it was planned.
    ///
    /// The caller's `retired` flag is ignored: a defined system is always
    /// active, so redefining a retired system revives it. Retiring is done
    /// only by [`IsolationBook::retire_system`].
    pub fn define_system(
        &mut self,
        mut system: System,
        model: &SiteModel,
    ) -> Result<(), IsolationError> {
        check_id(system.id.as_str())?;
        let invalid = |reason: &str| IsolationError::InvalidSystem {
            system: system.id.clone(),
            reason: reason.to_string(),
        };
        if system.points.is_empty() {
            return Err(invalid("a system needs at least one isolation point"));
        }
        if system.serves.is_empty() {
            return Err(invalid("a system needs at least one served space"));
        }
        let mut point_ids = BTreeSet::new();
        for p in &system.points {
            check_id(p.id.as_str())?;
            if !point_ids.insert(&p.id) {
                return Err(invalid(&format!("point {} is named twice", p.id)));
            }
        }
        let spaces = system
            .serves
            .iter()
            .chain(system.points.iter().map(|p| &p.space));
        for space in spaces {
            if !model.spaces.contains_key(space) {
                return Err(IsolationError::UnknownSpace {
                    system: system.id.clone(),
                    space: space.clone(),
                });
            }
        }
        if self.is_covered(&system.id) {
            return Err(IsolationError::SystemHeld(system.id));
        }
        system.retired = false;
        self.systems.insert(system.id.clone(), system);
        Ok(())
    }

    /// Hides a system from new permits and certificates. Refused
    /// (`SystemHeld`) while any certificate covering it is not Removed, as
    /// for [`IsolationBook::define_system`].
    pub fn retire_system(&mut self, id: &SystemId) -> Result<(), IsolationError> {
        if self.is_covered(id) {
            return Err(IsolationError::SystemHeld(id.clone()));
        }
        let system = self
            .systems
            .get_mut(id)
            .ok_or_else(|| IsolationError::UnknownSystem(id.clone()))?;
        if system.retired {
            return Err(IsolationError::SystemRetired(id.clone()));
        }
        system.retired = true;
        Ok(())
    }

    /// Plans a Draft certificate, snapshotting the systems' points.
    pub fn plan(
        &mut self,
        id: CertificateId,
        systems: Vec<SystemId>,
    ) -> Result<(), IsolationError> {
        check_id(id.as_str())?;
        if self.certificates.contains_key(&id) {
            return Err(IsolationError::DuplicateCertificate(id));
        }
        if systems.is_empty() {
            return Err(IsolationError::NoSystems(id));
        }
        let mut seen = BTreeSet::new();
        let mut points = Vec::new();
        for s in &systems {
            if !seen.insert(s) {
                return Err(IsolationError::DuplicateSystem(s.clone()));
            }
            let system = self
                .systems
                .get(s)
                .ok_or_else(|| IsolationError::UnknownSystem(s.clone()))?;
            if system.retired {
                return Err(IsolationError::SystemRetired(s.clone()));
            }
            points.extend(system.points.iter().map(|p| PointLock {
                system: s.clone(),
                point: p.id.clone(),
                locked_by: None,
                locked_at: None,
            }));
        }
        self.certificates.insert(
            id.clone(),
            Certificate {
                id,
                systems,
                points,
                state: CertificateState::Draft,
                joined: BTreeSet::new(),
                verified_by: None,
                verified_at: None,
            },
        );
        Ok(())
    }

    fn certificate_mut(&mut self, c: &CertificateId) -> Result<&mut Certificate, IsolationError> {
        self.certificates
            .get_mut(c)
            .ok_or_else(|| IsolationError::UnknownCertificate(c.clone()))
    }

    /// Records one lock on a Draft certificate; locking its last point makes
    /// it Applied. Locking a point twice is refused.
    pub fn lock_point(
        &mut self,
        c: &CertificateId,
        s: &SystemId,
        p: &PointId,
        by: &ActorId,
        now: Timestamp,
    ) -> Result<(), IsolationError> {
        let cert = self.certificate_mut(c)?;
        if cert.state != CertificateState::Draft {
            return Err(state_error(cert, "lock a point"));
        }
        let Some(index) = cert
            .points
            .iter()
            .position(|l| &l.system == s && &l.point == p)
        else {
            return Err(IsolationError::UnknownPoint {
                certificate: c.clone(),
                system: s.clone(),
                point: p.clone(),
            });
        };
        let already = cert.points.get(index).is_some_and(PointLock::is_locked);
        if already {
            return Err(state_error(cert, "lock a point that is already locked"));
        }
        if let Some(lock) = cert.points.get_mut(index) {
            lock.locked_by = Some(by.clone());
            lock.locked_at = Some(now);
        }
        if cert.points.iter().all(PointLock::is_locked) {
            cert.state = CertificateState::Applied;
        }
        Ok(())
    }

    /// Zero-energy test done: Applied → Verified.
    pub fn verify(
        &mut self,
        c: &CertificateId,
        by: &ActorId,
        now: Timestamp,
    ) -> Result<(), IsolationError> {
        let cert = self.certificate_mut(c)?;
        if cert.state != CertificateState::Applied {
            return Err(state_error(cert, "verify"));
        }
        cert.state = CertificateState::Verified;
        cert.verified_by = Some(by.clone());
        cert.verified_at = Some(now);
        Ok(())
    }

    /// Joins a permit to a Verified certificate that covers at least one of
    /// the systems the permit needs isolated. Joining twice is a no-op.
    pub fn join(
        &mut self,
        c: &CertificateId,
        permit: &PermitId,
        isolated_systems: &[SystemId],
    ) -> Result<(), IsolationError> {
        self.check_join(c, permit, isolated_systems)?;
        self.certificate_mut(c)?.joined.insert(permit.clone());
        Ok(())
    }

    /// Whether [`Self::join`] would accept, without changing anything.
    pub fn check_join(
        &self,
        c: &CertificateId,
        permit: &PermitId,
        isolated_systems: &[SystemId],
    ) -> Result<(), IsolationError> {
        let cert = self
            .certificates
            .get(c)
            .ok_or_else(|| IsolationError::UnknownCertificate(c.clone()))?;
        if cert.state != CertificateState::Verified {
            return Err(state_error(cert, "join"));
        }
        if !isolated_systems.iter().any(|s| cert.covers(s)) {
            return Err(IsolationError::NotCovered {
                certificate: c.clone(),
                permit: permit.clone(),
            });
        }
        Ok(())
    }

    /// Leaves a certificate the permit is joined to.
    pub fn leave(&mut self, c: &CertificateId, permit: &PermitId) -> Result<(), IsolationError> {
        let cert = self.certificate_mut(c)?;
        if !cert.joined.remove(permit) {
            return Err(IsolationError::NotJoined {
                certificate: c.clone(),
                permit: permit.clone(),
            });
        }
        Ok(())
    }

    /// → Removed, from Draft, Applied, Verified or Lost. Refused while any
    /// permit is joined. A Draft's locked points are recorded as unlocked.
    pub fn remove(&mut self, c: &CertificateId) -> Result<(), IsolationError> {
        let cert = self.certificate_mut(c)?;
        if cert.state == CertificateState::Removed {
            return Err(state_error(cert, "remove"));
        }
        if !cert.joined.is_empty() {
            return Err(IsolationError::PermitsJoined {
                certificate: c.clone(),
                permits: cert.joined.iter().cloned().collect(),
            });
        }
        if cert.state == CertificateState::Draft {
            for lock in &mut cert.points {
                lock.locked_by = None;
                lock.locked_at = None;
            }
        }
        cert.state = CertificateState::Removed;
        Ok(())
    }

    /// → Lost, from any holding state. Joined permits stay joined and are
    /// returned (the runtime suspends them). Never refused for a known
    /// certificate (design §5.2): reporting an already Lost certificate is a
    /// no-op that keeps the first report and returns the joined permits
    /// again, and reporting one that holds nothing (a Draft with no lock, or
    /// Removed) is an accepted no-op that returns no permits.
    pub fn report_lost(
        &mut self,
        c: &CertificateId,
        reason: String,
        by: &ActorId,
        now: Timestamp,
    ) -> Result<BTreeSet<PermitId>, IsolationError> {
        let cert = self.certificate_mut(c)?;
        if matches!(cert.state, CertificateState::Lost { .. }) {
            return Ok(cert.joined.clone());
        }
        if !cert.holds() {
            return Ok(BTreeSet::new());
        }
        cert.state = CertificateState::Lost {
            reason,
            by: by.clone(),
            at: now,
        };
        Ok(cert.joined.clone())
    }

    /// Leaves every certificate the permit is joined to; returns them in id
    /// order.
    pub fn leave_all(&mut self, permit: &PermitId) -> Vec<CertificateId> {
        self.certificates
            .values_mut()
            .filter_map(|c| c.joined.remove(permit).then(|| c.id.clone()))
            .collect()
    }

    /// Any certificate covering the system that is not Removed.
    fn is_covered(&self, system: &SystemId) -> bool {
        self.certificates
            .values()
            .any(|c| c.state != CertificateState::Removed && c.covers(system))
    }

    /// Every held system (id order) with the certificates holding it (id
    /// order): Draft with at least one lock, Applied, Verified and Lost.
    pub fn held(&self) -> BTreeMap<SystemId, Vec<CertificateId>> {
        let mut held: BTreeMap<SystemId, Vec<CertificateId>> = BTreeMap::new();
        for c in self.certificates.values().filter(|c| c.holds()) {
            for s in &c.systems {
                held.entry(s.clone()).or_default().push(c.id.clone());
            }
        }
        held
    }

    /// The isolation gate of `Issue`, `Resume` and override (design §5.3):
    /// the permit must not be joined to a Lost certificate, and every system
    /// it needs isolated must be covered by a Verified certificate it joined.
    pub fn gate(&self, permit: &PermitId, needs: &[SystemNeed]) -> Result<(), IsolationGateError> {
        let lost: Vec<CertificateId> = self
            .certificates
            .values()
            .filter(|c| matches!(c.state, CertificateState::Lost { .. }))
            .filter(|c| c.joined.contains(permit))
            .map(|c| c.id.clone())
            .collect();
        if !lost.is_empty() {
            return Err(IsolationGateError::JoinedToLostIsolation { certificates: lost });
        }
        let missing: BTreeSet<SystemId> = needs
            .iter()
            .filter(|n| n.need == Need::Isolated)
            .map(|n| &n.system)
            .filter(|s| {
                !self.certificates.values().any(|c| {
                    c.state == CertificateState::Verified
                        && c.joined.contains(permit)
                        && c.covers(s)
                })
            })
            .cloned()
            .collect();
        if !missing.is_empty() {
            return Err(IsolationGateError::IsolationNotVerified {
                systems: missing.into_iter().collect(),
            });
        }
        Ok(())
    }

    /// Inserts or replaces a system as recorded, without any check: only for
    /// rebuilding a site from recorded effects (the caller checks the
    /// recorded change first).
    pub fn put_recorded_system(&mut self, system: System) {
        self.systems.insert(system.id.clone(), system);
    }

    /// Inserts or replaces a certificate as recorded, without any check:
    /// only for rebuilding a site from recorded effects (the caller checks
    /// the recorded change first).
    pub fn put_recorded_certificate(&mut self, certificate: Certificate) {
        self.certificates
            .insert(certificate.id.clone(), certificate);
    }

    /// System `id` (retired included).
    pub fn system(&self, id: &SystemId) -> Option<&System> {
        self.systems.get(id)
    }

    /// Certificate `id` (Removed included).
    pub fn certificate(&self, id: &CertificateId) -> Option<&Certificate> {
        self.certificates.get(id)
    }

    /// All systems (retired included), in id order.
    pub fn systems(&self) -> impl Iterator<Item = &System> {
        self.systems.values()
    }

    /// All certificates (Removed included), in id order.
    pub fn certificates(&self) -> impl Iterator<Item = &Certificate> {
        self.certificates.values()
    }
}
