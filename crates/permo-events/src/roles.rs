//! Event-sourced role grants. Roles used for authorisation come only from
//! here, never from the caller of a command.

use std::collections::{BTreeMap, BTreeSet};

use permo_core::{ActorId, RoleId};

/// Roles held by each actor. Actors without roles have no entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoleBook {
    pub(crate) roles: BTreeMap<ActorId, BTreeSet<RoleId>>,
}

impl RoleBook {
    pub fn grant(&mut self, actor: ActorId, role: RoleId) {
        self.roles.entry(actor).or_default().insert(role);
    }

    pub fn revoke(&mut self, actor: &ActorId, role: &RoleId) {
        if let Some(set) = self.roles.get_mut(actor) {
            set.remove(role);
            if set.is_empty() {
                self.roles.remove(actor);
            }
        }
    }

    pub fn roles_of(&self, actor: &ActorId) -> BTreeSet<RoleId> {
        self.roles.get(actor).cloned().unwrap_or_default()
    }

    pub fn has(&self, actor: &ActorId, role: &str) -> bool {
        self.roles
            .get(actor)
            .is_some_and(|set| set.iter().any(|r| r.as_str() == role))
    }

    /// Every actor holding at least one role, with its roles, in id order.
    pub fn members(&self) -> impl Iterator<Item = (&ActorId, &BTreeSet<RoleId>)> {
        self.roles.iter()
    }

    /// Every actor holding `role`, in id order.
    pub fn holders_of(&self, role: &str) -> Vec<&ActorId> {
        self.roles
            .iter()
            .filter(|(_, set)| set.iter().any(|r| r.as_str() == role))
            .map(|(actor, _)| actor)
            .collect()
    }

    /// Number of actors holding `role`.
    pub(crate) fn holders(&self, role: &str) -> usize {
        self.roles
            .values()
            .filter(|set| set.iter().any(|r| r.as_str() == role))
            .count()
    }
}
