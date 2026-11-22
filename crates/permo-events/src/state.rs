//! Site state rebuilt from events: command execution (every command becomes
//! exactly one event recording its inputs and outputs) and verified replay
//! (re-executing the inputs must reproduce the outputs byte-for-byte).

use std::collections::BTreeMap;

use permo_core::{
    ActivityId, ActorId, ControlKindId, PermitId, RoleId, SiteId, TimeError, TimeWindow, Timestamp,
    WorkTypeId,
};
use permo_mod_permits::{ActorContext, PermitError, Transition};
use permo_mod_zones::{SiteModel, ZonesError};
use permo_pack::{
    Pack, PackError, PackSet, PackSources, Vocabulary, load_pack_from_sources,
    load_vocabulary_from_str,
};
use permo_runtime::{RuntimeError, SiteRuntime};

use crate::SITE_ADMIN;
use crate::body::EventBody;
use crate::command::{Command, CommandEnvelope, CommandRejected};
use crate::dto::{
    DecisionDto, OutcomeDto, PackPin, RecheckDto, TransitionDto, WindowDto, error_name, state_name,
};
use crate::encode::{EncodeError, encode};
use crate::hash::content_hash;
use crate::roles::RoleBook;

/// Pack role allowed to close and reopen areas (besides `SITE_ADMIN`).
const AREA_AUTHORITY: &str = "area-authority";

/// Supplies the source files of a pinned pack version.
pub trait SourceResolver {
    /// Implementations must return sources whose `content_hash` equals
    /// `pin.content_hash`; callers re-check it.
    fn pack_sources(&self, pin: &PackPin) -> Result<PackSources, ResolveError>;
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    #[error("pack {id}@{version} not found")]
    NotFound { id: String, version: String },
    #[error("pack store: {0}")]
    Backend(String),
}

/// Resolver over an in-memory map (tests, CLI).
#[derive(Clone, Debug, Default)]
pub struct MemoryResolver(pub BTreeMap<PackPin, PackSources>);

impl SourceResolver for MemoryResolver {
    fn pack_sources(&self, pin: &PackPin) -> Result<PackSources, ResolveError> {
        self.0
            .get(pin)
            .cloned()
            .ok_or_else(|| ResolveError::NotFound {
                id: pin.id.clone(),
                version: pin.version.clone(),
            })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ReplayError {
    #[error("the first event of a site must be site_created")]
    NotSiteCreated,
    #[error("event {seq}: site_created may only be the first event")]
    UnexpectedSiteCreated { seq: i64 },
    #[error("pack {id}@{version}: content hash {actual} does not match pinned {expected}")]
    PackHashMismatch {
        id: String,
        version: String,
        expected: String,
        actual: String,
    },
    #[error("pin {pin_id}@{pin_version} resolves to pack {id}@{version}")]
    PackPinMismatch {
        pin_id: String,
        pin_version: String,
        id: String,
        version: String,
    },
    #[error("event {seq}: {source}")]
    Resolve { seq: i64, source: ResolveError },
    #[error(transparent)]
    Pack(#[from] PackError),
    #[error("invalid pack set: {0}")]
    PackSet(String),
    #[error(transparent)]
    Zones(#[from] ZonesError),
    #[error("site_created names site {site:?} but the site model is for {model:?}")]
    SiteMismatch { site: String, model: String },
    #[error("site_created lists no admins")]
    NoAdmins,
    #[error(transparent)]
    Runtime(#[from] RuntimeError),
    #[error("event {seq}: invalid window: {source}")]
    Window { seq: i64, source: TimeError },
    #[error("event {seq} rejected on replay: {source}")]
    Rejected { seq: i64, source: CommandRejected },
    #[error(transparent)]
    Encode(#[from] EncodeError),
    #[error("replay diverged at event {seq}")]
    Divergence {
        seq: i64,
        expected: String,
        produced: String,
    },
}

/// Why a command produced no event.
enum Refusal {
    Rejected(CommandRejected),
    Unavailable(Box<Unavailable>),
}

/// One site's state, rebuilt from its events.
#[derive(Clone)]
pub struct SiteState {
    pub site: SiteId,
    pub runtime: SiteRuntime,
    pub roles: RoleBook,
    /// Pins of the active pack set.
    pub packs: Vec<PackPin>,
    /// Command time of the last executed command.
    pub last_now: Option<Timestamp>,
    /// Sequence number of the last event (`site_created` is 1).
    pub seq: i64,
    vocabulary: Vocabulary,
}

/// Resolves, hash-checks and loads one pinned pack. `Resolve`,
/// `PackHashMismatch` and `PackPinMismatch` mean the pack is unavailable;
/// `Pack` means the pinned sources themselves are invalid.
fn load_pinned(
    pin: &PackPin,
    resolver: &dyn SourceResolver,
    seq: i64,
) -> Result<Pack, ReplayError> {
    let sources = resolver
        .pack_sources(pin)
        .map_err(|source| ReplayError::Resolve { seq, source })?;
    let actual = content_hash(&sources);
    if actual != pin.content_hash {
        return Err(ReplayError::PackHashMismatch {
            id: pin.id.clone(),
            version: pin.version.clone(),
            expected: pin.content_hash.clone(),
            actual,
        });
    }
    let pack = load_pack_from_sources(&sources)?;
    let version = pack.manifest.version.to_string();
    if pack.manifest.id != pin.id || version != pin.version {
        return Err(ReplayError::PackPinMismatch {
            pin_id: pin.id.clone(),
            pin_version: pin.version.clone(),
            id: pack.manifest.id.clone(),
            version,
        });
    }
    Ok(pack)
}

fn is_unavailable(e: &ReplayError) -> bool {
    matches!(
        e,
        ReplayError::Resolve { .. }
            | ReplayError::PackHashMismatch { .. }
            | ReplayError::PackPinMismatch { .. }
    )
}

/// Loads every pin. `Err(Unavailable)` for resolver/pin failures (never
/// recorded); `Ok(Err(_))` for failures deterministic in the sources.
fn load_all(
    pins: &[PackPin],
    resolver: &dyn SourceResolver,
    seq: i64,
) -> Result<Result<Vec<Pack>, ReplayError>, Box<Unavailable>> {
    let mut packs = Vec::new();
    for pin in pins {
        match load_pinned(pin, resolver, seq) {
            Ok(pack) => packs.push(pack),
            Err(error) if is_unavailable(&error) => {
                return Err(Box::new(Unavailable {
                    pin: pin.clone(),
                    error,
                }));
            }
            Err(error) => return Ok(Err(error)),
        }
    }
    Ok(Ok(packs))
}

/// A pinned pack that could not be obtained as pinned.
struct Unavailable {
    pin: PackPin,
    error: ReplayError,
}

fn pack_set(packs: Vec<Pack>, vocabulary: &Vocabulary) -> Result<PackSet, ReplayError> {
    PackSet::new(packs, vocabulary, vec![]).map_err(|issues| {
        ReplayError::PackSet(
            issues
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; "),
        )
    })
}

/// Outcome name of a failed pack activation.
fn activation_error(e: &ReplayError) -> String {
    match e {
        ReplayError::Runtime(r) => error_name(r),
        _ => "InvalidPack",
    }
    .to_string()
}

fn error(name: &str) -> OutcomeDto {
    OutcomeDto::Error {
        error: name.to_string(),
    }
}

fn outcome<T>(r: &Result<T, RuntimeError>) -> OutcomeDto {
    match r {
        Ok(_) => OutcomeDto::Ok,
        Err(e) => error(error_name(e)),
    }
}

fn window_of(seq: i64, w: &WindowDto) -> Result<TimeWindow, ReplayError> {
    TimeWindow::try_from(w.clone()).map_err(|source| ReplayError::Window { seq, source })
}

/// Rebuilds the command that produced `body` (event `seq`).
fn envelope_of(body: &EventBody, seq: i64) -> Result<CommandEnvelope, ReplayError> {
    let actor = |by: &str| Some(ActorId::new(by));
    let (actor, now, command) = match body {
        EventBody::SiteCreated { .. } => return Err(ReplayError::UnexpectedSiteCreated { seq }),
        EventBody::PacksActivated { by, packs, now, .. } => (
            actor(by),
            *now,
            Command::ActivatePacks {
                packs: packs.clone(),
            },
        ),
        EventBody::RoleGranted {
            by,
            actor: a,
            role,
            now,
            ..
        } => (
            actor(by),
            *now,
            Command::GrantRole {
                actor: ActorId::new(a.clone()),
                role: RoleId::new(role.clone()),
            },
        ),
        EventBody::RoleRevoked {
            by,
            actor: a,
            role,
            now,
            ..
        } => (
            actor(by),
            *now,
            Command::RevokeRole {
                actor: ActorId::new(a.clone()),
                role: RoleId::new(role.clone()),
            },
        ),
        EventBody::AreaClosed {
            by,
            area,
            label,
            volume,
            window,
            now,
            ..
        } => (
            actor(by),
            *now,
            Command::CloseArea {
                area: ActivityId::new(area.clone()),
                label: label.clone(),
                volume: volume.clone(),
                window: window_of(seq, window)?,
            },
        ),
        EventBody::AreaReopened { by, area, now, .. } => (
            actor(by),
            *now,
            Command::ReopenArea {
                area: ActivityId::new(area.clone()),
            },
        ),
        EventBody::PermitCreated {
            by,
            permit,
            permit_type,
            holder,
            volume,
            window,
            now,
            ..
        } => (
            actor(by),
            *now,
            Command::CreatePermit {
                permit: PermitId::new(permit.clone()),
                permit_type: permit_type.clone(),
                holder: ActorId::new(holder.clone()),
                volume: volume.clone(),
                window: window_of(seq, window)?,
            },
        ),
        EventBody::PermitTransitioned {
            by,
            permit,
            transition,
            now,
            ..
        } => (
            actor(by),
            *now,
            Command::Transition {
                permit: PermitId::new(permit.clone()),
                transition: Transition::from(transition),
            },
        ),
        EventBody::ControlConfirmed {
            by,
            permit,
            control,
            now,
            ..
        } => (
            actor(by),
            *now,
            Command::ConfirmControl {
                permit: PermitId::new(permit.clone()),
                control: ControlKindId::new(control.clone()),
            },
        ),
        EventBody::Ticked { now, .. } => (None, *now, Command::Tick),
        EventBody::CheckRecorded {
            by,
            work_type,
            volume,
            window,
            now,
            ..
        } => (
            actor(by),
            *now,
            Command::Check {
                work_type: WorkTypeId::new(work_type.clone()),
                volume: volume.clone(),
                window: window_of(seq, window)?,
            },
        ),
    };
    Ok(CommandEnvelope {
        actor,
        now,
        command,
    })
}

impl SiteState {
    /// Builds the initial state from a `SiteCreated` body (event 1).
    pub fn create(
        body: &EventBody,
        resolver: &dyn SourceResolver,
    ) -> Result<SiteState, ReplayError> {
        let EventBody::SiteCreated {
            site,
            site_model_toml,
            vocabulary_toml,
            packs,
            admins,
        } = body
        else {
            return Err(ReplayError::NotSiteCreated);
        };
        let model = SiteModel::from_toml_str("site_model.toml", site_model_toml)?;
        if model.site.as_str() != site {
            return Err(ReplayError::SiteMismatch {
                site: site.clone(),
                model: model.site.as_str().to_string(),
            });
        }
        if admins.is_empty() {
            return Err(ReplayError::NoAdmins);
        }
        let vocabulary = load_vocabulary_from_str("vocabulary.toml", vocabulary_toml)?;
        let loaded = packs
            .iter()
            .map(|pin| load_pinned(pin, resolver, 1))
            .collect::<Result<Vec<_>, _>>()?;
        let set = pack_set(loaded, &vocabulary)?;
        let mut runtime = SiteRuntime::new(model, set)?;
        runtime.take_recheck_log();
        let mut roles = RoleBook::default();
        for admin in admins {
            roles.grant(ActorId::new(admin.clone()), RoleId::new(SITE_ADMIN));
        }
        Ok(SiteState {
            site: SiteId::new(site.clone()),
            runtime,
            roles,
            packs: packs.clone(),
            last_now: None,
            seq: 1,
            vocabulary,
        })
    }

    /// Executes one command. Rejections produce no event and change
    /// nothing; every other command (including failed ones) produces exactly
    /// one event body, advances `seq` and sets `last_now`.
    pub fn execute(
        &mut self,
        env: CommandEnvelope,
        resolver: &dyn SourceResolver,
    ) -> Result<EventBody, CommandRejected> {
        self.execute_inner(env, resolver).map_err(|r| match r {
            Refusal::Rejected(c) => c,
            Refusal::Unavailable(u) => CommandRejected::PackUnavailable {
                reason: u.error.to_string(),
                pin: u.pin,
            },
        })
    }

    fn execute_inner(
        &mut self,
        env: CommandEnvelope,
        resolver: &dyn SourceResolver,
    ) -> Result<EventBody, Refusal> {
        let CommandEnvelope {
            actor,
            now,
            command,
        } = env;
        if let Some(last) = self.last_now
            && now < last
        {
            return Err(Refusal::Rejected(CommandRejected::TimeWentBackwards {
                last,
                now,
            }));
        }
        let body = match command {
            Command::Tick => self.tick(now),
            command => {
                let by = actor.ok_or(Refusal::Rejected(CommandRejected::MissingActor))?;
                // Packs are obtained before anything changes, so an
                // unavailable pack rejects the command without an event.
                let loaded = match &command {
                    Command::ActivatePacks { packs } if self.roles.has(&by, SITE_ADMIN) => Some(
                        load_all(packs, resolver, self.seq + 1).map_err(Refusal::Unavailable)?,
                    ),
                    _ => None,
                };
                self.run(by, now, command, loaded)
            }
        };
        // Nothing performed by this command may leak into the next event.
        self.runtime.take_recheck_log();
        self.last_now = Some(now);
        self.seq += 1;
        Ok(body)
    }

    /// Re-executes the command recorded in `body` and requires the produced
    /// event to encode identically. An unavailable or altered pinned pack is
    /// a `ReplayError` (`Resolve`, `PackHashMismatch`, `PackPinMismatch`),
    /// never a divergence. On error the state may be partially advanced and
    /// must be discarded.
    pub fn apply(
        &mut self,
        body: &EventBody,
        resolver: &dyn SourceResolver,
    ) -> Result<(), ReplayError> {
        let seq = self.seq + 1;
        let env = envelope_of(body, seq)?;
        let produced = self.execute_inner(env, resolver).map_err(|r| match r {
            Refusal::Rejected(source) => ReplayError::Rejected { seq, source },
            Refusal::Unavailable(u) => u.error,
        })?;
        let expected = encode(body)?;
        let produced = encode(&produced)?;
        if expected != produced {
            return Err(ReplayError::Divergence {
                seq,
                expected,
                produced,
            });
        }
        Ok(())
    }

    fn rechecks(&mut self) -> Vec<RecheckDto> {
        self.runtime
            .take_recheck_log()
            .iter()
            .map(RecheckDto::from)
            .collect()
    }

    fn ctx(&self, by: &ActorId) -> ActorContext {
        ActorContext {
            id: by.clone(),
            roles: self.roles.roles_of(by),
        }
    }

    fn tick(&mut self, now: Timestamp) -> EventBody {
        let r = self.runtime.tick(now);
        let changed = match &r {
            Ok(ids) => ids.iter().map(|id| id.as_str().to_string()).collect(),
            Err(_) => Vec::new(),
        };
        EventBody::Ticked {
            now,
            changed,
            outcome: outcome(&r),
            rechecks: self.rechecks(),
        }
    }

    fn activate(
        &mut self,
        pins: &[PackPin],
        loaded: Result<Vec<Pack>, ReplayError>,
        now: Timestamp,
    ) -> OutcomeDto {
        let result = loaded
            .and_then(|packs| pack_set(packs, &self.vocabulary))
            .and_then(|set| Ok(self.runtime.activate_packs(set, now)?));
        match result {
            Ok(_) => {
                self.packs = pins.to_vec();
                OutcomeDto::Ok
            }
            Err(e) => error(&activation_error(&e)),
        }
    }

    fn revoke(&mut self, actor: &ActorId, role: &RoleId) -> OutcomeDto {
        if role.as_str() == SITE_ADMIN
            && self.roles.has(actor, SITE_ADMIN)
            && self.roles.holders(SITE_ADMIN) <= 1
        {
            return error("LastAdmin");
        }
        self.roles.revoke(actor, role);
        OutcomeDto::Ok
    }

    fn run(
        &mut self,
        by: ActorId,
        now: Timestamp,
        command: Command,
        loaded: Option<Result<Vec<Pack>, ReplayError>>,
    ) -> EventBody {
        let forbidden = || error("Forbidden");
        let admin = self.roles.has(&by, SITE_ADMIN);
        let area_authority = admin || self.roles.has(&by, AREA_AUTHORITY);
        let by_name = by.as_str().to_string();
        match command {
            Command::ActivatePacks { packs } => {
                let outcome = match loaded {
                    Some(loaded) if admin => self.activate(&packs, loaded, now),
                    _ => forbidden(),
                };
                EventBody::PacksActivated {
                    by: by_name,
                    packs,
                    now,
                    outcome,
                    rechecks: self.rechecks(),
                }
            }
            Command::GrantRole { actor, role } => {
                let outcome = if admin {
                    self.roles.grant(actor.clone(), role.clone());
                    OutcomeDto::Ok
                } else {
                    forbidden()
                };
                EventBody::RoleGranted {
                    by: by_name,
                    actor: actor.as_str().to_string(),
                    role: role.as_str().to_string(),
                    now,
                    outcome,
                }
            }
            Command::RevokeRole { actor, role } => {
                let outcome = if admin {
                    self.revoke(&actor, &role)
                } else {
                    forbidden()
                };
                EventBody::RoleRevoked {
                    by: by_name,
                    actor: actor.as_str().to_string(),
                    role: role.as_str().to_string(),
                    now,
                    outcome,
                }
            }
            Command::CloseArea {
                area,
                label,
                volume,
                window,
            } => {
                let outcome = if area_authority {
                    outcome(&self.runtime.close_area(
                        area.clone(),
                        label.clone(),
                        volume.clone(),
                        window,
                        now,
                    ))
                } else {
                    forbidden()
                };
                EventBody::AreaClosed {
                    by: by_name,
                    area: area.as_str().to_string(),
                    label,
                    volume,
                    window: WindowDto::from(&window),
                    now,
                    outcome,
                    rechecks: self.rechecks(),
                }
            }
            Command::ReopenArea { area } => {
                let outcome = if area_authority {
                    outcome(&self.runtime.reopen_area(&area, now))
                } else {
                    forbidden()
                };
                EventBody::AreaReopened {
                    by: by_name,
                    area: area.as_str().to_string(),
                    now,
                    outcome,
                    rechecks: self.rechecks(),
                }
            }
            Command::CreatePermit {
                permit,
                permit_type,
                holder,
                volume,
                window,
            } => {
                let r = self.runtime.permit_create(
                    permit.clone(),
                    &permit_type,
                    holder.clone(),
                    volume.clone(),
                    window,
                );
                EventBody::PermitCreated {
                    by: by_name,
                    permit: permit.as_str().to_string(),
                    permit_type,
                    holder: holder.as_str().to_string(),
                    volume,
                    window: WindowDto::from(&window),
                    now,
                    outcome: outcome(&r),
                }
            }
            Command::Transition { permit, transition } => {
                let ctx = self.ctx(&by);
                let dto = TransitionDto::from(&transition);
                let gated = matches!(
                    transition,
                    Transition::Approve | Transition::Issue | Transition::Resume
                );
                let r = self
                    .runtime
                    .permit_transition(&ctx, &permit, transition, now);
                let decision = if !gated {
                    None
                } else if let Err(RuntimeError::Permit(PermitError::Blocked(d))) = &r {
                    // A blocked gate does not update `last_decision`; record
                    // the decision that blocked it.
                    Some(DecisionDto::from(d))
                } else if r.is_err() {
                    // Any other failure produced no decision: never show a
                    // stale `last_decision` as this command's.
                    None
                } else {
                    self.runtime
                        .permits
                        .get(&permit)
                        .and_then(|p| p.last_decision.as_ref())
                        .map(DecisionDto::from)
                };
                let outcome = match &r {
                    Ok(state) => OutcomeDto::State {
                        state: state_name(state).to_string(),
                    },
                    Err(e) => error(error_name(e)),
                };
                EventBody::PermitTransitioned {
                    by: by_name,
                    permit: permit.as_str().to_string(),
                    transition: dto,
                    now,
                    outcome,
                    decision,
                    rechecks: self.rechecks(),
                }
            }
            Command::ConfirmControl { permit, control } => {
                let ctx = self.ctx(&by);
                let r = self.runtime.confirm_control(&ctx, &permit, &control, now);
                EventBody::ControlConfirmed {
                    by: by_name,
                    permit: permit.as_str().to_string(),
                    control: control.as_str().to_string(),
                    now,
                    outcome: outcome(&r),
                }
            }
            Command::Check {
                work_type,
                volume,
                window,
            } => {
                let d = self.runtime.check(&work_type, volume.clone(), window, now);
                EventBody::CheckRecorded {
                    by: by_name,
                    work_type: work_type.as_str().to_string(),
                    volume,
                    window: WindowDto::from(&window),
                    now,
                    decision: DecisionDto::from(&d),
                }
            }
            Command::Tick => self.tick(now),
        }
    }
}

/// Rebuilds a site from its events: the first must be `SiteCreated`, every
/// later one is re-executed and must reproduce its recorded outputs.
pub fn replay(
    bodies: &[EventBody],
    resolver: &dyn SourceResolver,
) -> Result<SiteState, ReplayError> {
    let (first, rest) = bodies.split_first().ok_or(ReplayError::NotSiteCreated)?;
    let mut state = SiteState::create(first, resolver)?;
    for body in rest {
        state.apply(body, resolver)?;
    }
    Ok(state)
}
