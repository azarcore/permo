//! Request bodies of the command endpoints and the recorded-command
//! response.
//!
//! Every body is `deny_unknown_fields`: a client can name neither the actor
//! (taken from its token), nor roles, nor the time (the site actor's
//! clock). Such a field is an unknown field → `422 invalid_input`.

use permo_core::WorkTypeId;
use permo_core::{
    ActivityId, ActorId, ControlKindId, PermitId, RoleId, SiteId, SpaceId, TimeWindow, Timestamp,
};
use permo_events::dto::state_name;
use permo_events::{Command, DecisionDto, PackPin, TransitionDto, WindowDto};
use permo_mod_permits::{Permit, Transition};
use permo_spatial::Shape;
use permo_store::VerifyReport;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::actor::Recorded;
use crate::error::ApiError;

/// `POST /api/sites`. The caller must be one of `admins`.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateSiteRequest {
    pub site: SiteId,
    pub site_model_toml: String,
    pub vocabulary_toml: String,
    pub packs: Vec<PackPin>,
    pub admins: Vec<ActorId>,
}

/// `POST /api/sites/{site}/permits`.
#[derive(Debug, Deserialize, Serialize)]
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
#[derive(Debug, Deserialize, Serialize)]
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
#[derive(Debug, Deserialize, Serialize)]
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
#[derive(Debug, Deserialize, Serialize)]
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
#[derive(Debug, Deserialize, Serialize)]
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
#[derive(Debug, Deserialize, Serialize)]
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
#[derive(Debug, Deserialize, Serialize)]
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

/// One control of a permit with its confirmation evidence.
#[derive(Debug, Serialize)]
pub struct ControlView {
    pub kind: String,
    pub confirmed_by: Option<ActorId>,
    pub valid_until: Option<Timestamp>,
}

/// `GET /permits` and `GET /permits/{permit}`.
#[derive(Debug, Serialize)]
pub struct PermitView {
    pub id: PermitId,
    pub permit_type: String,
    pub work_type: WorkTypeId,
    pub holder: ActorId,
    /// `permo_events::state_name`.
    pub state: &'static str,
    pub window: WindowDto,
    pub volume: Shape,
    pub controls: Vec<ControlView>,
    pub last_decision: Option<DecisionDto>,
}

impl From<&Permit> for PermitView {
    fn from(p: &Permit) -> PermitView {
        PermitView {
            id: p.id.clone(),
            permit_type: p.permit_type.clone(),
            work_type: p.work_type.clone(),
            holder: p.holder.clone(),
            state: state_name(&p.state),
            window: WindowDto::from(&p.window),
            volume: p.volume.clone(),
            controls: p
                .controls
                .iter()
                .map(|c| ControlView {
                    kind: c.control.kind.as_str().to_string(),
                    confirmed_by: c.confirmed_by.clone(),
                    valid_until: c.valid_until,
                })
                .collect(),
            last_decision: p.last_decision.as_ref().map(DecisionDto::from),
        }
    }
}

/// `GET /api/sites/{site}`.
#[derive(Debug, Serialize)]
pub struct SiteView {
    pub site: SiteId,
    pub seq: i64,
    pub packs: Vec<PackPin>,
    pub roles_of_caller: Vec<String>,
}

/// One row of `GET /api/sites`.
#[derive(Debug, Serialize)]
pub struct SiteListItem {
    pub site: SiteId,
    pub roles_of_caller: Vec<String>,
}

/// One row of `GET /events`.
#[derive(Debug, Serialize)]
pub struct EventView {
    pub seq: i64,
    pub kind: String,
    pub recorded_at: Timestamp,
    pub hash: String,
    pub event: Value,
}

/// One space of `GET /verdict-map`.
#[derive(Debug, Serialize)]
pub struct SpaceVerdict {
    pub space: SpaceId,
    pub name: String,
    pub decision: DecisionDto,
}

/// `GET /events` query: `seq >= from`, at most `limit` rows.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventsQuery {
    #[serde(default)]
    pub from: i64,
    #[serde(default = "default_limit")]
    pub limit: i64,
}

/// Largest accepted `limit` of `GET /events`.
pub const MAX_EVENTS_LIMIT: i64 = 500;

fn default_limit() -> i64 {
    100
}

impl EventsQuery {
    /// `(from, limit)` once validated: `from >= 0`, `1 <= limit <= 500`.
    pub fn validated(&self) -> Result<(i64, usize), ApiError> {
        if self.from < 0 {
            return Err(ApiError::InvalidInput("from must be >= 0".into()));
        }
        if !(1..=MAX_EVENTS_LIMIT).contains(&self.limit) {
            return Err(ApiError::InvalidInput(format!(
                "limit must be between 1 and {MAX_EVENTS_LIMIT}"
            )));
        }
        let limit = usize::try_from(self.limit)
            .map_err(|_| ApiError::InvalidInput("limit out of range".into()))?;
        Ok((self.from, limit))
    }
}

/// `GET /verdict-map` query. Timestamps are RFC 3339 with `Z` (a `+` offset
/// must be percent-encoded).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerdictMapQuery {
    pub work_type: WorkTypeId,
    pub start: Timestamp,
    pub end: Option<Timestamp>,
}

impl VerdictMapQuery {
    pub fn window(&self) -> Result<TimeWindow, ApiError> {
        window(WindowDto {
            start: self.start,
            end: self.end,
        })
    }
}

/// `GET /verify`.
#[derive(Debug, Serialize)]
pub struct VerifyView {
    pub events: usize,
    pub head_seq: i64,
    pub head_hash: String,
}

impl From<VerifyReport> for VerifyView {
    fn from(r: VerifyReport) -> VerifyView {
        VerifyView {
            events: r.events,
            head_seq: r.head_seq,
            head_hash: r.head_hash,
        }
    }
}
