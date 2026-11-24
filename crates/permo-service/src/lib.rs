#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! Site service: one site's in-memory state backed by its event log.
//!
//! A site is opened by verifying its hash chain and replaying every event.
//! Every command and tick runs inside the store's locked per-site write
//! ([`permo_store::SiteWrite`]): the service first catches up on events other
//! instances recorded, takes the time from the database clock, runs its
//! pre-checks on the transaction's connection, evaluates the command on a
//! clone of the state, appends its event and commits, and only then does the
//! clone replace the state — the in-memory state is never ahead of the
//! database. Should the head still move (it cannot under the lock), the
//! service reloads and reports `Conflict`.
//! Any other append failure is ambiguous — the connection may have dropped
//! after PostgreSQL committed — so the service reloads from the log and
//! reports `OutcomeUnknown`.
//!
//! Before executing, the service checks what only it can know: a caller
//! supplied command time is at most [`MAX_CLOCK_LEAD`] ahead of the
//! database clock
//! (`FutureTime`); every actor the command references is registered and
//! not erased — except a `RevokeRole` target, which only needs to be
//! registered, so an erased actor's roles can still be removed
//! (`UnknownActor`) — so events only ever carry opaque actor ids; and
//! revoking `SITE_ADMIN` never leaves the site without a live (non-erased)
//! admin (`LastLiveAdmin`).

use std::sync::Arc;

use chrono::TimeDelta;
use permo_core::{ActorId, Clock, SiteId, Timestamp};
use permo_events::{
    Command, CommandEnvelope, CommandRejected, ENGINE_VERSION, EventBody, MemoryResolver,
    OutcomeDto, PackPin, ReplayError, SITE_ADMIN, SiteState, decode, replay,
};
use permo_mod_permits::{Permit, PermitBook, Transition};
use permo_store::{ChainError, NewEvent, SiteWrite, Store, StoreError};

#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Chain(#[from] ChainError),
    #[error(transparent)]
    Replay(#[from] ReplayError),
    #[error("command rejected: {0}")]
    Rejected(#[from] CommandRejected),
    /// Another writer appended first; the service has reloaded the site and
    /// the command was not executed. The caller decides whether to retry.
    #[error("the site changed concurrently; reloaded, command not executed")]
    Conflict,
    /// The command references an actor that is not registered or (except
    /// as a `RevokeRole` target) whose personal data has been erased.
    #[error("unknown or erased actor {0}")]
    UnknownActor(ActorId),
    /// The append failed with something other than a sequence conflict
    /// (e.g. the connection dropped during `COMMIT`): the event may or may
    /// not have been recorded. The service has reloaded the site from the
    /// log (when the reload itself succeeded), so its state matches the log.
    #[error("the append failed; the command may or may not have been recorded: {0}")]
    OutcomeUnknown(StoreError),
}

/// How far a command time may be ahead of the server clock.
pub const MAX_CLOCK_LEAD: TimeDelta = TimeDelta::minutes(5);

/// What a referenced actor must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    /// Registered and not erased.
    Live,
    /// Registered (possibly erased).
    Registered,
}

/// Every actor id `env` references, with what it must be: the acting actor
/// (except for `Tick`, which is not attributed), grantees, permit holders
/// and handover targets must be live; a `RevokeRole` target only needs to be
/// registered.
fn referenced_actors(env: &CommandEnvelope) -> Vec<(&ActorId, Need)> {
    let mut ids = Vec::new();
    if matches!(env.command, Command::Tick) {
        return ids;
    }
    ids.extend(env.actor.as_ref().map(|a| (a, Need::Live)));
    match &env.command {
        Command::GrantRole { actor, .. } => ids.push((actor, Need::Live)),
        Command::RevokeRole { actor, .. } => ids.push((actor, Need::Registered)),
        Command::CreatePermit { holder, .. } => ids.push((holder, Need::Live)),
        Command::Transition {
            transition: Transition::Handover { to },
            ..
        } => ids.push((to, Need::Live)),
        _ => {}
    }
    ids
}

/// Whether `id` is a registered, non-erased actor (read in the write
/// transaction).
async fn is_live(write: &mut SiteWrite, id: &ActorId) -> Result<bool, ServiceError> {
    Ok(write
        .actor(id)
        .await?
        .is_some_and(|record| record.erased_at.is_none()))
}

/// Every id must be registered, and not erased where `Need::Live`.
async fn require_actors<'a>(
    write: &mut SiteWrite,
    ids: impl IntoIterator<Item = (&'a ActorId, Need)>,
) -> Result<(), ServiceError> {
    for (id, need) in ids {
        let ok = match need {
            Need::Live => is_live(write, id).await?,
            Need::Registered => write.actor(id).await?.is_some(),
        };
        if !ok {
            return Err(ServiceError::UnknownActor(id.clone()));
        }
    }
    Ok(())
}

/// Revoking `SITE_ADMIN` from a holder, by an admin, when every *other*
/// holder is erased would leave no admin able to act → `LastLiveAdmin`.
/// With no other holder at all, `SiteState` records `LastAdmin` instead; a
/// non-admin's attempt is recorded as `Forbidden`.
async fn require_live_admin_left(
    write: &mut SiteWrite,
    state: &SiteState,
    env: &CommandEnvelope,
) -> Result<(), ServiceError> {
    let (Some(by), Command::RevokeRole { actor, role }) = (&env.actor, &env.command) else {
        return Ok(());
    };
    let roles = &state.roles;
    if role.as_str() != SITE_ADMIN || !roles.has(actor, SITE_ADMIN) || !roles.has(by, SITE_ADMIN) {
        return Ok(());
    }
    let others: Vec<&ActorId> = roles
        .holders_of(SITE_ADMIN)
        .into_iter()
        .filter(|holder| *holder != actor)
        .collect();
    if others.is_empty() {
        return Ok(());
    }
    for holder in others {
        if is_live(write, holder).await? {
            return Ok(());
        }
    }
    Err(CommandRejected::LastLiveAdmin.into())
}

/// Whether two permit books hold the same permits, ignoring only the
/// `evaluated_at` of each `last_decision`: every re-check stamps its decision
/// with the tick time, so a literal comparison would record every tick of a
/// site with a gated activity. Verdict, reasons, packs, controls and state
/// all still count.
fn same_permits(before: &PermitBook, after: &PermitBook) -> bool {
    fn normalized(p: &Permit) -> Permit {
        let mut p = p.clone();
        if let Some(d) = &mut p.last_decision {
            d.evaluated_at = Timestamp::UNIX_EPOCH;
        }
        p
    }
    before
        .permits()
        .map(normalized)
        .eq(after.permits().map(normalized))
}

/// The pins an applied event may bring into the resolver (as
/// `Store::resolver_for` collects them).
fn new_pins(body: &EventBody) -> &[PackPin] {
    match body {
        EventBody::SiteCreated { packs, .. } => packs,
        EventBody::PacksActivated { packs, outcome, .. } if !matches!(outcome, OutcomeDto::Error { error } if error == "Forbidden") => {
            packs
        }
        _ => &[],
    }
}

/// What one write recorded.
#[derive(Clone, Debug, PartialEq)]
pub struct Executed {
    pub seq: i64,
    pub body: EventBody,
    /// Events other instances recorded that this write applied first.
    pub caught_up: Vec<CaughtUp>,
}

/// An event recorded by another instance, applied by catch-up.
#[derive(Clone, Debug, PartialEq)]
pub struct CaughtUp {
    pub seq: i64,
    pub body: EventBody,
}

/// How a write gets its command and its time.
enum Mode {
    /// Caller-supplied envelope; `FutureTime` is checked against database time.
    Supplied(CommandEnvelope),
    /// Database time.
    Now(Option<ActorId>, Command),
    /// A tick at database time (`None`) or at a caller-supplied time.
    Tick(Option<Timestamp>),
}

/// One open site.
pub struct SiteService {
    store: Store,
    #[allow(dead_code)]
    clock: Arc<dyn Clock>,
    site: SiteId,
    state: SiteState,
    /// Every pack pinned by the site's events so far.
    resolver: MemoryResolver,
    /// Events applied by catch-up whose write then failed (or was discarded):
    /// not yet handed to the caller. Drained by the next success, by
    /// [`SiteService::catch_up`] and by [`SiteService::take_caught_up`].
    unreported: Vec<CaughtUp>,
}

impl SiteService {
    /// Creates `site`. The `SiteCreated` body is checked with
    /// `SiteState::create` before anything is written.
    pub async fn create(
        store: Store,
        clock: Arc<dyn Clock>,
        site: SiteId,
        site_model_toml: String,
        vocabulary_toml: String,
        packs: Vec<PackPin>,
        admins: Vec<ActorId>,
    ) -> Result<SiteService, ServiceError> {
        // Collected first: a closure-carrying iterator held across the
        // awaits would keep this future from being provably `Send`.
        for id in &admins {
            let live = store
                .actor(id)
                .await?
                .is_some_and(|record| record.erased_at.is_none());
            if !live {
                return Err(ServiceError::UnknownActor(id.clone()));
            }
        }
        let body = EventBody::SiteCreated {
            site: site.as_str().to_string(),
            engine_version: ENGINE_VERSION.to_string(),
            site_model_toml,
            vocabulary_toml,
            packs,
            admins: admins.iter().map(|a| a.as_str().to_string()).collect(),
        };
        let resolver = store.resolver_for(std::slice::from_ref(&body)).await?;
        let state = SiteState::create(&body, &resolver)?;
        store
            .create_site(
                &site,
                NewEvent {
                    body,
                    recorded_at: store.db_now().await?,
                },
            )
            .await?;
        Ok(SiteService {
            store,
            clock,
            site,
            state,
            resolver,
            unreported: Vec::new(),
        })
    }

    /// Opens `site`: verifies its hash chain, decodes every payload and
    /// replays the events (which re-checks every recorded outcome).
    pub async fn open(
        store: Store,
        clock: Arc<dyn Clock>,
        site: SiteId,
    ) -> Result<SiteService, ServiceError> {
        let report = store.verify_chain(&site).await?;
        // Events appended after verification are ignored: only the verified
        // prefix is replayed (the log is append-only).
        let events: Vec<_> = store
            .read_events(&site)
            .await?
            .into_iter()
            .take(report.events)
            .collect();
        if events.last().map(|e| (e.seq, e.hash.as_str()))
            != Some((report.head_seq, report.head_hash.as_str()))
        {
            return Err(ChainError::HeadMismatch {
                head_seq: report.head_seq,
                last_seq: events.last().map_or(0, |e| e.seq),
            }
            .into());
        }
        let bodies = events
            .iter()
            .map(|e| decode(&e.payload).map_err(ReplayError::from))
            .collect::<Result<Vec<_>, _>>()?;
        let resolver = store.resolver_for(&bodies).await?;
        let state = replay(&bodies, &resolver)?;
        Ok(SiteService {
            store,
            clock,
            site,
            state,
            resolver,
            unreported: Vec::new(),
        })
    }

    /// Executes `env` (caller-supplied time: CLI scenarios, tests) under the
    /// site lock and appends its event. `FutureTime` is checked against the
    /// database time, which is also what the event is recorded with.
    /// Rejected commands write nothing. See the module docs for conflicts
    /// and ambiguous appends.
    pub async fn execute(&mut self, env: CommandEnvelope) -> Result<Executed, ServiceError> {
        // Only a discarded tick yields `None`; neither mode here discards.
        self.write(Mode::Supplied(env))
            .await?
            .0
            .ok_or(ServiceError::Conflict)
    }

    /// Executes `command` with `env.now` = the write transaction's database
    /// time.
    pub async fn execute_now(
        &mut self,
        actor: Option<ActorId>,
        command: Command,
    ) -> Result<Executed, ServiceError> {
        self.write(Mode::Now(actor, command))
            .await?
            .0
            .ok_or(ServiceError::Conflict)
    }

    /// Executes `Command::Tick` (not attributed) at the database time. A tick
    /// which changed nothing — outcome `Ok`, no permit in `changed`, and
    /// every permit equal to its state before the tick (ignoring decision
    /// timestamps) — is discarded: nothing is appended, the state (including
    /// `seq` and `last_now`) is unchanged and `(None, caught_up)` is
    /// returned. Re-checks that reproduce the same decisions do not force
    /// recording. Replay stays exact: a discarded tick is neither applied
    /// live nor replayed, and it changed no permit and no activity.
    pub async fn execute_tick(
        &mut self,
    ) -> Result<(Option<Executed>, Vec<CaughtUp>), ServiceError> {
        self.write(Mode::Tick(None)).await
    }

    /// [`SiteService::execute_tick`] at a caller-supplied time (checked for
    /// `FutureTime` against the database time); for tests and tools.
    pub async fn execute_tick_at(
        &mut self,
        now: Timestamp,
    ) -> Result<(Option<Executed>, Vec<CaughtUp>), ServiceError> {
        self.write(Mode::Tick(Some(now))).await
    }

    /// Applies the events recorded after the in-memory head (pool read, no
    /// lock) and returns them, together with any events an earlier failed
    /// write applied but never reported.
    pub async fn catch_up(&mut self) -> Result<Vec<CaughtUp>, ServiceError> {
        let events = self.store.events_after(&self.site, self.state.seq).await?;
        for event in events {
            let mut resolver = self.resolver.clone();
            let body = decode(&event.payload).map_err(ReplayError::from)?;
            for pin in new_pins(&body) {
                if !resolver.0.contains_key(pin) {
                    resolver
                        .0
                        .insert(pin.clone(), self.store.pack_sources(pin).await?);
                }
            }
            self.apply_caught_up(event.seq, body, resolver)?;
        }
        Ok(std::mem::take(&mut self.unreported))
    }

    /// Takes the events applied by catch-up during a write that then failed
    /// (so they were not in any `Executed`).
    pub fn take_caught_up(&mut self) -> Vec<CaughtUp> {
        std::mem::take(&mut self.unreported)
    }

    /// Applies one recorded event (the next in sequence) on a clone; only a
    /// successful apply replaces the state.
    fn apply_caught_up(
        &mut self,
        seq: i64,
        body: EventBody,
        resolver: MemoryResolver,
    ) -> Result<(), ServiceError> {
        if seq != self.state.seq + 1 {
            return Err(ChainError::HeadMismatch {
                head_seq: seq,
                last_seq: self.state.seq,
            }
            .into());
        }
        let mut next = self.state.clone();
        next.apply(&body, &resolver)?;
        self.state = next;
        self.resolver = resolver;
        self.unreported.push(CaughtUp { seq, body });
        Ok(())
    }

    /// The locked write (module docs): lock, catch up, database time,
    /// `FutureTime`, pre-checks, evaluate on a clone, append, commit,
    /// replace the state. `Ok((None, _))` only for a discarded tick.
    async fn write(
        &mut self,
        mode: Mode,
    ) -> Result<(Option<Executed>, Vec<CaughtUp>), ServiceError> {
        // 1. Lock.
        let mut write = self.store.begin_site_write(&self.site).await?;
        // 2. Catch up (applied even if the command is then rejected).
        let events = write.events_after(self.state.seq).await?;
        for event in events {
            let mut resolver = self.resolver.clone();
            let body = decode(&event.payload).map_err(ReplayError::from)?;
            for pin in new_pins(&body) {
                if !resolver.0.contains_key(pin) {
                    resolver
                        .0
                        .insert(pin.clone(), write.pack_sources(pin).await?);
                }
            }
            self.apply_caught_up(event.seq, body, resolver)?;
        }
        // 3. Database time.
        let now = write.now().await?;
        let is_tick = matches!(mode, Mode::Tick(_));
        let env = match mode {
            Mode::Supplied(env) => env,
            Mode::Now(actor, command) => CommandEnvelope {
                actor,
                now,
                command,
            },
            Mode::Tick(at) => CommandEnvelope {
                actor: None,
                now: at.unwrap_or(now),
                command: Command::Tick,
            },
        };
        // 4. FutureTime against the database time (a database-time command
        // is never in the future).
        if env.now > now + MAX_CLOCK_LEAD {
            return Err(CommandRejected::FutureTime {
                now: env.now,
                server: now,
            }
            .into());
        }
        // 5. Pre-checks on the transaction.
        require_actors(&mut write, referenced_actors(&env)).await?;
        require_live_admin_left(&mut write, &self.state, &env).await?;
        let mut resolver = self.resolver.clone();
        if let Command::ActivatePacks { packs, .. } = &env.command {
            for pin in packs {
                if resolver.0.contains_key(pin) {
                    continue;
                }
                match write.pack_sources(pin).await {
                    Ok(sources) => {
                        resolver.0.insert(pin.clone(), sources);
                    }
                    // Not published (or a pin whose hash is not the
                    // published one): `execute` rejects it with
                    // `PackUnavailable`, without an event. A hash mismatch
                    // (stored files altered) is a tamper signal and is
                    // reported as a store error, never as "not found".
                    Err(StoreError::PackNotFound { .. }) => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        // 6. Evaluate on a clone.
        let mut next = self.state.clone();
        let body = next.execute(env, &resolver)?;
        if is_tick
            && let EventBody::Ticked {
                changed, outcome, ..
            } = &body
            && changed.is_empty()
            && *outcome == OutcomeDto::Ok
            && same_permits(&self.state.runtime.permits, &next.runtime.permits)
        {
            return Ok((None, std::mem::take(&mut self.unreported)));
        }
        // 7-9. Append, commit, replace the state.
        self.commit(write, next, resolver, body, now)
            .await
            .map(|executed| (Some(executed), Vec::new()))
    }

    /// Appends `body` after the current head and commits; on success `next`
    /// and `resolver` replace the state. On a sequence conflict the site is
    /// reloaded and `Conflict` returned. Any other append or commit error is
    /// ambiguous (the event may have been committed): the site is reloaded
    /// from the log and `OutcomeUnknown` returned. If that reload fails too
    /// the state stays at the old head — never ahead of the log — and the
    /// next write catches up.
    async fn commit(
        &mut self,
        mut write: SiteWrite,
        next: SiteState,
        resolver: MemoryResolver,
        body: EventBody,
        recorded_at: Timestamp,
    ) -> Result<Executed, ServiceError> {
        let event = NewEvent {
            body: body.clone(),
            recorded_at,
        };
        let result = match write
            .append(self.state.seq, std::slice::from_ref(&event))
            .await
        {
            Ok(_) => write.commit().await,
            Err(e) => {
                drop(write);
                Err(e)
            }
        };
        match result {
            Ok(()) => {
                let seq = next.seq;
                self.state = next;
                self.resolver = resolver;
                Ok(Executed {
                    seq,
                    body,
                    caught_up: std::mem::take(&mut self.unreported),
                })
            }
            Err(StoreError::SeqConflict { .. }) => {
                self.reload().await?;
                Err(ServiceError::Conflict)
            }
            Err(e) => {
                // A failed reload leaves the state at the old head (see
                // above); the caller sees `OutcomeUnknown` either way.
                let _ = self.reload().await;
                Err(ServiceError::OutcomeUnknown(e))
            }
        }
    }

    /// Reopens the site from its log, keeping the unreported events.
    async fn reload(&mut self) -> Result<(), ServiceError> {
        let mut reloaded = SiteService::open(
            self.store.clone(),
            Arc::clone(&self.clock),
            self.site.clone(),
        )
        .await?;
        reloaded.unreported = std::mem::take(&mut self.unreported);
        *self = reloaded;
        Ok(())
    }

    /// The store this service appends to.
    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn state(&self) -> &SiteState {
        &self.state
    }

    pub fn site(&self) -> &SiteId {
        &self.site
    }
}
