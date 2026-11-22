//! Commands: the inputs of a site. Not stored; each executed command is
//! recorded as exactly one [`crate::EventBody`].

use permo_core::{
    ActivityId, ActorId, ControlKindId, PermitId, RoleId, TimeWindow, Timestamp, WorkTypeId,
};
use permo_mod_permits::Transition;
use permo_spatial::Shape;

use crate::dto::PackPin;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    ActivatePacks {
        packs: Vec<PackPin>,
    },
    GrantRole {
        actor: ActorId,
        role: RoleId,
    },
    RevokeRole {
        actor: ActorId,
        role: RoleId,
    },
    CloseArea {
        area: ActivityId,
        label: String,
        volume: Shape,
        window: TimeWindow,
    },
    ReopenArea {
        area: ActivityId,
    },
    CreatePermit {
        permit: PermitId,
        permit_type: String,
        holder: ActorId,
        volume: Shape,
        window: TimeWindow,
    },
    Transition {
        permit: PermitId,
        transition: Transition,
    },
    ConfirmControl {
        permit: PermitId,
        control: ControlKindId,
    },
    Tick,
    Check {
        work_type: WorkTypeId,
        volume: Shape,
        window: TimeWindow,
    },
}

/// A command with its actor and command time. `actor` is `None` only for
/// `Tick` (any actor given with a `Tick` is ignored: ticks are not
/// attributed).
#[derive(Clone, Debug, PartialEq)]
pub struct CommandEnvelope {
    pub actor: Option<ActorId>,
    pub now: Timestamp,
    pub command: Command,
}

/// A command refused before execution: no event is produced and the site
/// state is unchanged.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CommandRejected {
    #[error("command time {now} is earlier than the site's last command time {last}")]
    TimeWentBackwards { last: Timestamp, now: Timestamp },
    #[error("command has no actor")]
    MissingActor,
    /// A pinned pack could not be resolved, or the resolved sources do not
    /// match the pin (hash, id or version). Resolver availability is not an
    /// input of the site, so it is never recorded as an outcome.
    #[error("pack {}@{} unavailable: {reason}", pin.id, pin.version)]
    PackUnavailable { pin: PackPin, reason: String },
}
