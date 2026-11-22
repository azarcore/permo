//! Commands: the inputs of a site. Not stored; each executed command is
//! recorded as exactly one [`crate::EventBody`].

use permo_core::{
    ActivityId, ActorId, ControlKindId, PermitId, RoleId, TimeWindow, Timestamp, WorkTypeId,
};
use permo_mod_permits::Transition;
use permo_pack::{SignableAction, StatementDef, statement_hash};
use permo_spatial::Shape;

use crate::dto::PackPin;

/// How long a re-authentication stays valid for signing: a signature's
/// `reauthenticated_at` must lie in `[now - 120 s, now]`.
pub const REAUTHENTICATION_WINDOW_SECS: i64 = 120;

/// An electronic signature presented with a signable command: the statement
/// signed (id and version of the site's statement for the action, and the
/// hash of the text the client says it showed the signer) and when the
/// signer re-authenticated. The server builds it from a consumed signing
/// ticket and the request's `statement_hash`; `SiteState` checks it against
/// the active packs' statement (a different hash is `StatementMismatch`) and
/// records it in the event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureInput {
    pub statement_id: String,
    pub statement_version: u32,
    pub statement_hash: String,
    pub reauthenticated_at: Timestamp,
}

impl SignatureInput {
    /// A signature of `statement` by someone who re-authenticated at
    /// `reauthenticated_at`.
    pub fn of(statement: &StatementDef, reauthenticated_at: Timestamp) -> SignatureInput {
        SignatureInput {
            statement_id: statement.id.clone(),
            statement_version: statement.version,
            statement_hash: statement_hash(&statement.text),
            reauthenticated_at,
        }
    }
}

/// Signable commands (`Transition`, `ConfirmControl`, `ActivatePacks`,
/// `Override`) carry `signature`; without a valid one they are recorded as
/// errors.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    ActivatePacks {
        packs: Vec<PackPin>,
        signature: Option<SignatureInput>,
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
        signature: Option<SignatureInput>,
    },
    ConfirmControl {
        permit: PermitId,
        control: ControlKindId,
        signature: Option<SignatureInput>,
    },
    /// Emergency override of a Red verdict (spec §15.9). `reason` is free
    /// text and must not contain personal data.
    Override {
        permit: PermitId,
        reason: String,
        category: String,
        duration_minutes: u32,
        signature: Option<SignatureInput>,
    },
    Tick,
    Check {
        work_type: WorkTypeId,
        volume: Shape,
        window: TimeWindow,
    },
}

impl Command {
    /// The action a signature of this command signs; `None` for commands
    /// that are not signed. Every transition is signable (mapped by name, so
    /// new transitions inherit signing).
    pub fn signable_action(&self) -> Option<SignableAction> {
        match self {
            Command::Transition { transition, .. } => Some(SignableAction::from(transition.name())),
            Command::ConfirmControl { .. } => Some(SignableAction::ConfirmControl),
            Command::ActivatePacks { .. } => Some(SignableAction::ActivatePacks),
            Command::Override { .. } => Some(SignableAction::Override),
            Command::GrantRole { .. }
            | Command::RevokeRole { .. }
            | Command::CloseArea { .. }
            | Command::ReopenArea { .. }
            | Command::CreatePermit { .. }
            | Command::Tick
            | Command::Check { .. } => None,
        }
    }

    /// The signature carried by a signable command.
    pub fn signature(&self) -> Option<&SignatureInput> {
        match self {
            Command::Transition { signature, .. }
            | Command::ConfirmControl { signature, .. }
            | Command::ActivatePacks { signature, .. }
            | Command::Override { signature, .. } => signature.as_ref(),
            _ => None,
        }
    }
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
    /// An input the log cannot record faithfully or the site cannot hold: a
    /// volume with a non-finite number or unions nested deeper than
    /// [`MAX_UNION_DEPTH`]; a `CreatePermit`/`CloseArea` volume that fails
    /// `Shape::validate` (other invalid `Check` volumes are recorded with a
    /// Red `invalid-input` decision); a timestamp (`now`, window bound)
    /// outside the years 1970..=9999; or an `ActivatePacks` with no packs.
    #[error("invalid input: {reason}")]
    InvalidInput { reason: String },
    /// The produced event would not decode back to itself, so it could not
    /// be replayed; nothing is recorded and the state is unchanged.
    #[error("event cannot be recorded: {reason}")]
    Unrecordable { reason: String },
    /// The command time is too far ahead of the server clock (checked by the
    /// service, not by `SiteState`): accepting it would make every later
    /// command `TimeWentBackwards`.
    #[error("command time {now} is ahead of the server clock {server}")]
    FutureTime { now: Timestamp, server: Timestamp },
    /// Revoking `SITE_ADMIN` would leave no holder whose personal data is
    /// not erased (checked by the service, which sees the actors table;
    /// `SiteState` only knows the "only holder" rule, `LastAdmin`).
    #[error("revoking would leave the site without a live admin")]
    LastLiveAdmin,
}

/// Deepest `Shape::Union` nesting a command volume may have.
pub const MAX_UNION_DEPTH: usize = 16;
