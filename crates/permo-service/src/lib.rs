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
//! A command is executed on a clone of the state, its event appended
//! atomically after the state's head, and only then does the clone replace
//! the state — the in-memory state is never ahead of the database. A stale
//! service (another writer appended first) reloads and reports `Conflict`.
//! Any other append failure is ambiguous — the connection may have dropped
//! after PostgreSQL committed — so the service reloads from the log and
//! reports `OutcomeUnknown`.
//!
//! Before executing, the service checks what only it can know: the command
//! time is at most [`MAX_CLOCK_LEAD`] ahead of the server clock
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
    OutcomeDto, PackPin, ReplayError, SITE_ADMIN, SiteState, decode, replay, truncate_micros,
};
use permo_mod_permits::{Permit, PermitBook, Transition};
use permo_store::{ChainError, NewEvent, Store, StoreError};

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

/// Whether `id` is a registered, non-erased actor.
async fn is_live(store: &Store, id: &ActorId) -> Result<bool, ServiceError> {
    Ok(store
        .actor(id)
        .await?
        .is_some_and(|record| record.erased_at.is_none()))
}

/// Every id must be registered, and not erased where `Need::Live`.
async fn require_actors<'a>(
    store: &Store,
    ids: impl IntoIterator<Item = (&'a ActorId, Need)>,
) -> Result<(), ServiceError> {
    for (id, need) in ids {
        let ok = match need {
            Need::Live => is_live(store, id).await?,
            Need::Registered => store.actor(id).await?.is_some(),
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
    store: &Store,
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
        if is_live(store, holder).await? {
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

/// One open site.
pub struct SiteService {
    store: Store,
    clock: Arc<dyn Clock>,
    site: SiteId,
    state: SiteState,
    /// Every pack pinned by the site's events so far.
    resolver: MemoryResolver,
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
        let needs: Vec<(&ActorId, Need)> = admins.iter().map(|a| (a, Need::Live)).collect();
        require_actors(&store, needs).await?;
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
                    recorded_at: truncate_micros(clock.now()),
                },
            )
            .await?;
        Ok(SiteService {
            store,
            clock,
            site,
            state,
            resolver,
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
        })
    }

    /// Executes `env` and appends its event. Rejected commands write
    /// nothing. On a sequence conflict the site is reloaded and `Conflict`
    /// returned; on any other append failure it is reloaded and
    /// `OutcomeUnknown` returned; on any error the state is unchanged (or
    /// reloaded).
    pub async fn execute(&mut self, env: CommandEnvelope) -> Result<EventBody, ServiceError> {
        self.require_not_future(env.now)?;
        require_actors(&self.store, referenced_actors(&env)).await?;
        require_live_admin_left(&self.store, &self.state, &env).await?;
        let mut resolver = self.resolver.clone();
        if let Command::ActivatePacks { packs, .. } = &env.command {
            for pin in packs {
                if resolver.0.contains_key(pin) {
                    continue;
                }
                match self.store.pack_sources(pin).await {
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
        let mut next = self.state.clone();
        let body = next.execute(env, &resolver)?;
        self.commit(next, resolver, body).await
    }

    /// Executes `Command::Tick` (not attributed) at `now`, like
    /// [`SiteService::execute`], except that a tick which changed nothing —
    /// outcome `Ok`, no permit in `changed`, and every permit equal to its
    /// state before the tick (ignoring decision timestamps) — is discarded: nothing
    /// is appended, the state (including `seq` and `last_now`) is unchanged
    /// and `Ok(None)` is returned. Re-checks that reproduce the same
    /// decisions do not force recording. Otherwise the `Ticked` event is
    /// appended and returned.
    ///
    /// Replay stays exact: a discarded tick is neither applied live nor
    /// replayed, and it changed no permit and no activity (a tick changes
    /// activities only together with a permit state change).
    pub async fn execute_tick(
        &mut self,
        now: Timestamp,
    ) -> Result<Option<EventBody>, ServiceError> {
        self.require_not_future(now)?;
        let env = CommandEnvelope {
            actor: None,
            now,
            command: Command::Tick,
        };
        let mut next = self.state.clone();
        let body = next.execute(env, &self.resolver)?;
        if let EventBody::Ticked {
            changed, outcome, ..
        } = &body
            && changed.is_empty()
            && *outcome == OutcomeDto::Ok
            && same_permits(&self.state.runtime.permits, &next.runtime.permits)
        {
            return Ok(None);
        }
        let resolver = self.resolver.clone();
        self.commit(next, resolver, body).await.map(Some)
    }

    /// `FutureTime` when `now` is more than [`MAX_CLOCK_LEAD`] ahead of the
    /// server clock.
    fn require_not_future(&self, now: Timestamp) -> Result<(), ServiceError> {
        let server = self.clock.now();
        if now > server + MAX_CLOCK_LEAD {
            return Err(CommandRejected::FutureTime { now, server }.into());
        }
        Ok(())
    }

    /// Appends `body` after the current head; on success `next` and
    /// `resolver` replace the state. On a sequence conflict the site is
    /// reloaded and `Conflict` returned. Any other append error is
    /// ambiguous (the event may have been committed): the site is reloaded
    /// from the log and `OutcomeUnknown` returned. If that reload fails too
    /// the state stays at the old head — never ahead of the log — and the
    /// next append meets a sequence conflict and reloads then.
    async fn commit(
        &mut self,
        next: SiteState,
        resolver: MemoryResolver,
        body: EventBody,
    ) -> Result<EventBody, ServiceError> {
        let event = NewEvent {
            body: body.clone(),
            recorded_at: truncate_micros(self.clock.now()),
        };
        match self
            .store
            .append(&self.site, self.state.seq, std::slice::from_ref(&event))
            .await
        {
            Ok(_) => {
                self.state = next;
                self.resolver = resolver;
                Ok(body)
            }
            Err(StoreError::SeqConflict { .. }) => {
                *self = SiteService::open(
                    self.store.clone(),
                    Arc::clone(&self.clock),
                    self.site.clone(),
                )
                .await?;
                Err(ServiceError::Conflict)
            }
            Err(e) => {
                // A failed reload leaves the state at the old head (see
                // above); the caller sees `OutcomeUnknown` either way.
                if let Ok(reloaded) = SiteService::open(
                    self.store.clone(),
                    Arc::clone(&self.clock),
                    self.site.clone(),
                )
                .await
                {
                    *self = reloaded;
                }
                Err(ServiceError::OutcomeUnknown(e))
            }
        }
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
