//! Scenario files: a site, packs, actors and a list of steps run against a
//! [`SiteRuntime`], each with an expected outcome (spec §13).
//!
//! Errors in the scenario itself (unreadable file, broken pack, unknown
//! actor, missing field, time going backwards) are a [`ScenarioError`];
//! an engine or lifecycle outcome that differs from the expectation is a
//! failing [`StepResult`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use permo_core::{
    ActivityId, ActorId, ControlKindId, Decision, PermitId, ReasonCode, RoleId, SpaceId,
    TimeWindow, Timestamp, Verdict, WorkTypeId,
};
use permo_mod_permits::{ActorContext, PermitError, PermitState, Transition};
use permo_mod_zones::load_site_model;
use permo_pack::{PackSet, load_pack, load_vocabulary};
use permo_runtime::{RuntimeError, SiteRuntime};
use permo_spatial::Shape;
use serde::Deserialize;

#[derive(Debug, thiserror::Error)]
pub enum ScenarioError {
    #[error("{}: cannot read: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{}: {message}", path.display())]
    Parse { path: PathBuf, message: String },
    #[error("{0}")]
    Pack(String),
    #[error("{}: {message}", path.display())]
    Site { path: PathBuf, message: String },
    #[error("cannot build site runtime: {0}")]
    Runtime(RuntimeError),
    #[error("step {index}: {message}")]
    InvalidStep { index: usize, message: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepResult {
    pub index: usize,
    pub ok: bool,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScenarioReport {
    pub name: String,
    pub steps: Vec<StepResult>,
}

impl ScenarioReport {
    /// True when every step met its expectation.
    pub fn passed(&self) -> bool {
        self.steps.iter().all(|s| s.ok)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenarioFile {
    scenario: Header,
    #[serde(default)]
    actor: Vec<ActorDef>,
    #[serde(default)]
    step: Vec<Step>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    name: String,
    site: PathBuf,
    packs: Vec<PathBuf>,
    vocabulary: PathBuf,
    start: Timestamp,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ActorDef {
    id: String,
    #[serde(default)]
    roles: Vec<String>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    CreatePermit,
    Transition,
    ConfirmControl,
    Check,
    CloseArea,
    ReopenArea,
    ExpectState,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    at: Option<Timestamp>,
    action: Action,
    permit: Option<String>,
    permit_type: Option<String>,
    holder: Option<String>,
    space: Option<String>,
    shape: Option<Shape>,
    from: Option<Timestamp>,
    to: Option<Timestamp>,
    transition: Option<String>,
    actor: Option<String>,
    control: Option<String>,
    work_type: Option<String>,
    area: Option<String>,
    state: Option<String>,
    /// Reason recorded by a `suspend` transition.
    reason: Option<String>,
    /// New holder for a `handover` transition.
    handover_to: Option<String>,
    expect: Option<String>,
    expect_reason: Option<String>,
}

/// Short form of a reason code, as written in `expect_reason`.
pub fn reason_short(code: &ReasonCode) -> String {
    match code {
        ReasonCode::InvalidInput => "invalid-input".into(),
        ReasonCode::UnknownWorkType => "unknown-work-type".into(),
        ReasonCode::UnknownHazard => "unknown-hazard".into(),
        ReasonCode::NoLevelData => "no-level-data".into(),
        ReasonCode::HazardConflict { tag } => format!("hazard:{}", tag.as_str()),
        ReasonCode::MatrixForbidden => "matrix:forbidden".into(),
        ReasonCode::MatrixConditional => "matrix:conditional".into(),
        ReasonCode::AreaClosed => "area-closed".into(),
        ReasonCode::ConstraintFailure { .. } => "constraint-failure".into(),
        ReasonCode::ControlMissing { kind } => format!("control-missing:{}", kind.as_str()),
        ReasonCode::ControlExpired { kind } => format!("control-expired:{}", kind.as_str()),
    }
}

/// Scenario name of a permit state.
pub fn state_name(state: &PermitState) -> &'static str {
    match state {
        PermitState::Draft => "draft",
        PermitState::Requested => "requested",
        PermitState::Approved { blocked: false } => "approved",
        PermitState::Approved { blocked: true } => "approved_blocked",
        PermitState::Active => "active",
        PermitState::Suspended {
            by_system: false, ..
        } => "suspended",
        PermitState::Suspended {
            by_system: true, ..
        } => "suspended_system",
        PermitState::AwaitingClose => "awaiting_close",
        PermitState::Expired => "expired",
        PermitState::Closed => "closed",
        PermitState::Rejected => "rejected",
        PermitState::Cancelled => "cancelled",
    }
}

const STATE_NAMES: [&str; 12] = [
    "draft",
    "requested",
    "approved",
    "approved_blocked",
    "active",
    "suspended",
    "suspended_system",
    "awaiting_close",
    "expired",
    "closed",
    "rejected",
    "cancelled",
];

fn verdict_name(v: &Verdict) -> &'static str {
    match v {
        Verdict::Green => "green",
        Verdict::Conditional(_) => "conditional",
        Verdict::Red => "red",
    }
}

/// `error:<Variant>` name: the `PermitError` variant for permit errors,
/// otherwise the `RuntimeError` variant.
pub fn error_name(e: &RuntimeError) -> &'static str {
    match e {
        RuntimeError::Permit(p) => match p {
            PermitError::UnknownPermit => "UnknownPermit",
            PermitError::UnknownPermitType => "UnknownPermitType",
            PermitError::Forbidden { .. } => "Forbidden",
            PermitError::InvalidTransition { .. } => "InvalidTransition",
            PermitError::Blocked(_) => "Blocked",
            PermitError::ControlsNotConfirmed(_) => "ControlsNotConfirmed",
            PermitError::WindowTooLong => "WindowTooLong",
            PermitError::InvalidWindow => "InvalidWindow",
            PermitError::Site(_) => "Site",
        },
        RuntimeError::Site(_) => "Site",
        RuntimeError::Registry(_) => "Registry",
        RuntimeError::Engine(_) => "Engine",
        RuntimeError::Geometry(_) => "Geometry",
        RuntimeError::UnknownArea(_) => "UnknownArea",
    }
}

fn reasons_text(d: &Decision) -> String {
    let codes: Vec<String> = d.reasons.iter().map(|r| reason_short(&r.code)).collect();
    format!("[{}]", codes.join(", "))
}

/// Checks `expect_reason` against a decision's reasons (if given).
fn reason_check(expect: Option<&str>, decision: Option<&Decision>) -> Result<String, String> {
    let Some(want) = expect else {
        return Ok(String::new());
    };
    match decision {
        Some(d) if d.reasons.iter().any(|r| reason_short(&r.code) == want) => {
            Ok(format!(" reasons {}", reasons_text(d)))
        }
        Some(d) => Err(format!(
            "expected reason {want}, got reasons {}",
            reasons_text(d)
        )),
        None => Err(format!("expected reason {want}, but no decision")),
    }
}

fn read_text(path: &Path) -> Result<String, ScenarioError> {
    std::fs::read_to_string(path).map_err(|source| ScenarioError::Io {
        path: path.to_path_buf(),
        source,
    })
}

struct Runner {
    rt: SiteRuntime,
    actors: BTreeMap<String, ActorContext>,
    now: Timestamp,
}

impl Runner {
    fn actor(&self, index: usize, step: &Step) -> Result<ActorContext, ScenarioError> {
        let id = need(index, "actor", step.actor.as_ref())?;
        self.actors
            .get(id)
            .cloned()
            .ok_or_else(|| invalid(index, format!("unknown actor {id:?}")))
    }

    fn volume(&self, index: usize, step: &Step) -> Result<Shape, ScenarioError> {
        match (&step.space, &step.shape) {
            (Some(space), None) => self
                .rt
                .model
                .space_shape(&SpaceId::new(space.as_str()))
                .cloned()
                .ok_or_else(|| invalid(index, format!("unknown space {space:?}"))),
            (None, Some(shape)) => Ok(shape.clone()),
            _ => Err(invalid(
                index,
                "exactly one of `space` or `shape` is required",
            )),
        }
    }

    fn window(
        &self,
        index: usize,
        step: &Step,
        need_end: bool,
    ) -> Result<TimeWindow, ScenarioError> {
        let from = *need(index, "from", step.from.as_ref())?;
        let to = if need_end {
            Some(*need(index, "to", step.to.as_ref())?)
        } else {
            step.to
        };
        TimeWindow::new(from, to).map_err(|e| invalid(index, e.to_string()))
    }

    fn transition(&self, index: usize, step: &Step) -> Result<Transition, ScenarioError> {
        let name = need(index, "transition", step.transition.as_ref())?;
        Ok(match name.as_str() {
            "request" => Transition::Request,
            "approve" => Transition::Approve,
            "reject" => Transition::Reject,
            "issue" => Transition::Issue,
            "suspend" => Transition::Suspend {
                reason: step.reason.clone().unwrap_or_else(|| "suspended".into()),
            },
            "resume" => Transition::Resume,
            "complete" => Transition::Complete,
            "close" => Transition::Close,
            "cancel" => Transition::Cancel,
            "handover" => Transition::Handover {
                to: ActorId::new(need(index, "handover_to", step.handover_to.as_ref())?.as_str()),
            },
            other => return Err(invalid(index, format!("unknown transition {other:?}"))),
        })
    }

    /// Runs one step; `Ok` carries the step result, `Err` a scenario bug.
    fn step(&mut self, index: usize, step: &Step) -> Result<StepResult, ScenarioError> {
        if let Some(at) = step.at {
            if at < self.now {
                return Err(invalid(
                    index,
                    format!("`at` {at} goes backwards (current time {})", self.now),
                ));
            }
            self.now = at;
            if let Err(e) = self.rt.tick(at) {
                return Ok(StepResult {
                    index,
                    ok: false,
                    detail: format!("tick({at}) failed: {e}"),
                });
            }
        }
        let now = self.now;
        let expect = step.expect.as_deref();
        let expect_reason = step.expect_reason.as_deref();
        let label = format!("{:?}", step.action);

        let outcome: Result<String, String> = match step.action {
            Action::Check => {
                let wt =
                    WorkTypeId::new(need(index, "work_type", step.work_type.as_ref())?.as_str());
                let volume = self.volume(index, step)?;
                let window = self.window(index, step, false)?;
                let d = self.rt.check(&wt, volume, window, now);
                let got = verdict_name(&d.verdict);
                let want = expect.unwrap_or("green");
                if !["green", "conditional", "red"].contains(&want) {
                    return Err(invalid(
                        index,
                        format!("check expects green|conditional|red, not {want:?}"),
                    ));
                }
                if got == want {
                    reason_check(expect_reason, Some(&d)).map(|r| format!("{got}{r}"))
                } else {
                    Err(format!("expected {want}, got {got} {}", reasons_text(&d)))
                }
            }
            Action::ExpectState => {
                let pid = need(index, "permit", step.permit.as_ref())?;
                let want = step
                    .state
                    .as_deref()
                    .or(expect)
                    .ok_or_else(|| invalid(index, "missing field `state`"))?;
                check_state_name(index, want)?;
                match self.rt.permits.get(&PermitId::new(pid.as_str())) {
                    None => Err(format!("unknown permit {pid}")),
                    Some(p) => {
                        let got = state_name(&p.state);
                        if got == want {
                            reason_check(expect_reason, p.last_decision.as_ref())
                                .map(|r| format!("{pid} is {got}{r}"))
                        } else {
                            Err(format!("expected {want}, got {got}"))
                        }
                    }
                }
            }
            Action::CreatePermit => {
                let pid = need(index, "permit", step.permit.as_ref())?;
                let pt = need(index, "permit_type", step.permit_type.as_ref())?;
                let holder = need(index, "holder", step.holder.as_ref())?;
                let volume = self.volume(index, step)?;
                let window = self.window(index, step, false)?;
                let r = self.rt.permit_create(
                    PermitId::new(pid.as_str()),
                    pt,
                    ActorId::new(holder.as_str()),
                    volume,
                    window,
                );
                result_outcome(index, expect, expect_reason, r.map(|()| None))?
            }
            Action::Transition => {
                let pid = need(index, "permit", step.permit.as_ref())?;
                let actor = self.actor(index, step)?;
                let t = self.transition(index, step)?;
                let r = self
                    .rt
                    .permit_transition(&actor, &PermitId::new(pid.as_str()), t, now);
                result_outcome(index, expect, expect_reason, r.map(Some))?
            }
            Action::ConfirmControl => {
                let pid = need(index, "permit", step.permit.as_ref())?;
                let actor = self.actor(index, step)?;
                let kind = need(index, "control", step.control.as_ref())?;
                let r = self.rt.confirm_control(
                    &actor,
                    &PermitId::new(pid.as_str()),
                    &ControlKindId::new(kind.as_str()),
                    now,
                );
                result_outcome(index, expect, expect_reason, r.map(|()| None))?
            }
            Action::CloseArea => {
                let area = need(index, "area", step.area.as_ref())?;
                let volume = self.volume(index, step)?;
                let window = self.window(index, step, false)?;
                let r = self.rt.close_area(
                    ActivityId::new(area.as_str()),
                    area.clone(),
                    volume,
                    window,
                    now,
                );
                result_outcome(index, expect, expect_reason, r.map(|_| None))?
            }
            Action::ReopenArea => {
                let area = need(index, "area", step.area.as_ref())?;
                let r = self.rt.reopen_area(&ActivityId::new(area.as_str()), now);
                result_outcome(index, expect, expect_reason, r.map(|_| None))?
            }
        };
        Ok(match outcome {
            Ok(d) => StepResult {
                index,
                ok: true,
                detail: format!("{label}: {d}"),
            },
            Err(d) => StepResult {
                index,
                ok: false,
                detail: format!("{label}: {d}"),
            },
        })
    }
}

fn invalid(index: usize, message: impl Into<String>) -> ScenarioError {
    ScenarioError::InvalidStep {
        index,
        message: message.into(),
    }
}

fn need<'a, T>(index: usize, field: &str, v: Option<&'a T>) -> Result<&'a T, ScenarioError> {
    v.ok_or_else(|| invalid(index, format!("missing field `{field}`")))
}

fn check_state_name(index: usize, s: &str) -> Result<(), ScenarioError> {
    if STATE_NAMES.contains(&s) {
        Ok(())
    } else {
        Err(invalid(index, format!("unknown state name {s:?}")))
    }
}

/// Compares a mutating call's result with `expect` (`ok`, `error:<Variant>`
/// or, for transitions, the resulting state name; default `ok`).
fn result_outcome(
    index: usize,
    expect: Option<&str>,
    expect_reason: Option<&str>,
    r: Result<Option<PermitState>, RuntimeError>,
) -> Result<Result<String, String>, ScenarioError> {
    let want = expect.unwrap_or("ok");
    let want_error = want.strip_prefix("error:");
    if want_error.is_none() && want != "ok" {
        check_state_name(index, want)?;
    }
    Ok(match (r, want_error) {
        (Ok(state), None) => {
            let got = state.as_ref().map(state_name);
            if want != "ok" && got != Some(want) {
                Err(format!("expected {want}, got {}", got.unwrap_or("ok")))
            } else if let Some(r) = expect_reason {
                Err(format!("expected reason {r}, but the action succeeded"))
            } else {
                Ok(got.map_or_else(|| "ok".to_string(), |s| format!("ok -> {s}")))
            }
        }
        (Ok(state), Some(variant)) => Err(format!(
            "expected error:{variant}, got ok{}",
            state
                .map(|s| format!(" -> {}", state_name(&s)))
                .unwrap_or_default()
        )),
        (Err(e), None) => Err(format!(
            "expected {want}, got error:{} ({e})",
            error_name(&e)
        )),
        (Err(e), Some(variant)) => {
            let got = error_name(&e);
            if got != variant {
                Err(format!("expected error:{variant}, got error:{got} ({e})"))
            } else {
                let decision = match &e {
                    RuntimeError::Permit(PermitError::Blocked(d)) => Some(d),
                    _ => None,
                };
                reason_check(expect_reason, decision).map(|r| format!("error:{got}{r}"))
            }
        }
    })
}

/// Loads and runs one scenario file. Paths inside it are relative to it.
pub fn run_scenario(path: &Path) -> Result<ScenarioReport, ScenarioError> {
    let text = read_text(path)?;
    let file: ScenarioFile = toml::from_str(&text).map_err(|e| ScenarioError::Parse {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    let base = path.parent().unwrap_or(Path::new("."));
    let h = &file.scenario;

    let vocab_path = base.join(&h.vocabulary);
    let vocab = load_vocabulary(&vocab_path).map_err(|e| ScenarioError::Pack(e.to_string()))?;
    let mut packs = Vec::new();
    for p in &h.packs {
        packs.push(load_pack(&base.join(p)).map_err(|e| ScenarioError::Pack(e.to_string()))?);
    }
    let packs = PackSet::new(packs, &vocab, vec![]).map_err(|issues| {
        ScenarioError::Pack(
            issues
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; "),
        )
    })?;
    let site_path = base.join(&h.site);
    let model = load_site_model(&site_path).map_err(|e| ScenarioError::Site {
        path: site_path.clone(),
        message: e.to_string(),
    })?;
    let rt = SiteRuntime::new(model, packs).map_err(ScenarioError::Runtime)?;

    let actors = file
        .actor
        .iter()
        .map(|a| {
            (
                a.id.clone(),
                ActorContext {
                    id: ActorId::new(a.id.as_str()),
                    roles: a
                        .roles
                        .iter()
                        .map(|r| RoleId::new(r.as_str()))
                        .collect::<BTreeSet<_>>(),
                },
            )
        })
        .collect();
    let mut runner = Runner {
        rt,
        actors,
        now: h.start,
    };
    let mut steps = Vec::new();
    for (i, step) in file.step.iter().enumerate() {
        steps.push(runner.step(i + 1, step)?);
    }
    Ok(ScenarioReport {
        name: h.name.clone(),
        steps,
    })
}
