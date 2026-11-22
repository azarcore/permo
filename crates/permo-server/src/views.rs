//! Request bodies of the command endpoints and the recorded-command
//! response.
//!
//! Every body is `deny_unknown_fields`: a client can name neither the actor
//! (taken from its token), nor roles, nor the time (the site actor's
//! clock). Such a field is an unknown field → `422 invalid_input`.

use permo_core::WorkTypeId;
use permo_core::{ActivityId, ActorId, ControlKindId, PermitId, RoleId, SiteId, TimeWindow};
use permo_events::{Command, PackPin, TransitionDto, WindowDto};
use permo_mod_permits::Transition;
use permo_spatial::Shape;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actor::Recorded;
use crate::error::ApiError;

/// `POST /api/sites`. The caller must be one of `admins`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateSiteRequest {
    pub site: SiteId,
    pub site_model_toml: String,
    pub vocabulary_toml: String,
    pub packs: Vec<PackPin>,
    pub admins: Vec<ActorId>,
}

/// `POST /api/sites/{site}/permits`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatePermitRequest {
    pub permit: PermitId,
    pub permit_type: String,
    pub holder: ActorId,
    pub volume: Shape,
    pub window: WindowDto,
}

impl CreatePermitRequest {
    pub fn into_command(self) -> Result<Command, ApiError> {
        Ok(Command::CreatePermit {
            permit: self.permit,
            permit_type: self.permit_type,
            holder: self.holder,
            volume: self.volume,
            window: window(self.window)?,
        })
    }
}

/// `POST /api/sites/{site}/permits/{permit}/transitions`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransitionRequest {
    pub transition: TransitionDto,
}

impl TransitionRequest {
    pub fn into_command(self, permit: PermitId) -> Command {
        Command::Transition {
            permit,
            transition: Transition::from(&self.transition),
        }
    }
}

/// `POST /api/sites/{site}/permits/{permit}/controls`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfirmControlRequest {
    pub control: ControlKindId,
}

impl ConfirmControlRequest {
    pub fn into_command(self, permit: PermitId) -> Command {
        Command::ConfirmControl {
            permit,
            control: self.control,
        }
    }
}

/// `POST /api/sites/{site}/areas`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CloseAreaRequest {
    pub area: ActivityId,
    pub label: String,
    pub volume: Shape,
    pub window: WindowDto,
}

impl CloseAreaRequest {
    pub fn into_command(self) -> Result<Command, ApiError> {
        Ok(Command::CloseArea {
            area: self.area,
            label: self.label,
            volume: self.volume,
            window: window(self.window)?,
        })
    }
}

/// `POST /api/sites/{site}/roles`. `actor` is the grantee, never the caller.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantRoleRequest {
    pub actor: ActorId,
    pub role: RoleId,
}

impl GrantRoleRequest {
    pub fn into_command(self) -> Command {
        Command::GrantRole {
            actor: self.actor,
            role: self.role,
        }
    }
}

/// `POST /api/sites/{site}/packs/activate`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivatePacksRequest {
    pub packs: Vec<PackPin>,
}

impl ActivatePacksRequest {
    pub fn into_command(self) -> Command {
        Command::ActivatePacks { packs: self.packs }
    }
}

/// `POST /api/sites/{site}/checks`: an explicit, recorded check.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckRequest {
    pub work_type: WorkTypeId,
    pub volume: Shape,
    pub window: WindowDto,
}

impl CheckRequest {
    pub fn into_command(self) -> Result<Command, ApiError> {
        Ok(Command::Check {
            work_type: self.work_type,
            volume: self.volume,
            window: window(self.window)?,
        })
    }
}

/// An inverted (or otherwise invalid) window writes nothing: `422`.
fn window(w: WindowDto) -> Result<TimeWindow, ApiError> {
    TimeWindow::try_from(w).map_err(|e| ApiError::InvalidInput(format!("window: {e}")))
}

/// The `201` body of a recorded command: `{"seq": <i64>, "event": <EventBody>}`.
/// A recorded error outcome is still a recorded command; the client reads
/// `event.outcome`.
pub fn recorded_view(recorded: &Recorded) -> Result<Value, ApiError> {
    let event = serde_json::to_value(&recorded.body)
        .map_err(|e| ApiError::Internal(format!("event serialization: {e}")))?;
    Ok(json!({"seq": recorded.seq, "event": event}))
}
