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
//! A site recorded by an older engine opens read-only (exact or recorded
//! replay): [`SiteService::open`] never writes. [`SiteService::upgrade`] is
//! the one write that moves such a site to this build's engine
//! (`EngineUpgraded`, with the same locked write as a command); only the
//! server's site actor calls it.
//!
//! Catch-up that meets an `EngineUpgraded` past this build's engine does not
//! apply it: it answers [`ServiceError::Upgraded`] (see there), before the
//! write goes any further, so an older instance never writes to a site
//! upgraded past it.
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
    OutcomeDto, PackPin, ReplayError, SITE_ADMIN, SiteState, TrainingRefusal, decode,
    engine_newer_than_running, replay,
};
use permo_mod_permits::{Permit, PermitBook, Transition};
use permo_store::{
    ChainError, NewEvent, SaltedText, SiteWrite, Store, StoreError, StoredEvent, TrainingText,
    verify_content, verify_link,
};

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
    /// Another instance recorded an `EngineUpgraded` to engine `to`, which
    /// is newer than this build's engine. It is not applied
    /// and this service never writes the site again: the caller must stop
    /// serving it (drain). The state stays at the last event this engine
    /// understands.
    #[error("the site was upgraded to engine {to}, past this build's engine {ENGINE_VERSION}")]
    Upgraded { to: String },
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
/// (except for `Tick`, which is not attributed), grantees, trainees, permit
/// holders and handover targets must be live; a `RevokeRole` target only needs to be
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
        // A trainee must be registered and live, as a grantee is.
        Command::RecordTraining { actor, .. } => ids.push((actor, Need::Live)),
        // Isolation, gas and withdrawal commands reference no actor but the
        // acting one (a withdrawal names a record, whose subject may since
        // have been erased).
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

/// A command evaluated on a clone of the state, not yet recorded.
struct Evaluated {
    next: SiteState,
    resolver: MemoryResolver,
    body: EventBody,
    guard_objection: Option<String>,
    refusal: Option<TrainingRefusal>,
    /// The training text to keep with the event (accepted commands only).
    text: Option<TextRow>,
}

/// A training text row written in the event's transaction.
enum TextRow {
    Certificate {
        record: String,
        actor: ActorId,
        text: SaltedText,
    },
    Withdrawal {
        record: String,
        actor: ActorId,
        text: SaltedText,
    },
}

impl TextRow {
    /// The row `text` makes for the event `body` (evaluated into `next`):
    /// only an accepted `RecordTraining` or `WithdrawTraining` whose logged
    /// hash is `text`'s keeps it. A refused command keeps no text.
    fn of(body: &EventBody, next: &SiteState, text: Option<TrainingText>) -> Option<TextRow> {
        match (body, text?) {
            (
                EventBody::TrainingRecorded {
                    actor,
                    certificate_sha256,
                    record: Some(record),
                    outcome: OutcomeDto::Ok,
                    ..
                },
                TrainingText::Certificate(text),
            ) if *certificate_sha256 == text.sha256 => Some(TextRow::Certificate {
                record: record.clone(),
                actor: ActorId::new(actor.as_str()),
                text,
            }),
            (
                EventBody::TrainingWithdrawn {
                    record,
                    reason_sha256,
                    outcome: OutcomeDto::Ok,
                    ..
                },
                TrainingText::WithdrawalReason(text),
            ) if *reason_sha256 == text.sha256 => {
                let subject = next
                    .runtime
                    .competency
                    .records()
                    .iter()
                    .find(|r| r.id.as_str() == record)?
                    .actor
                    .clone();
                // The store keeps only the hash when `subject` is erased
                // (read in the write transaction, see
                // `SiteWrite::put_training_withdrawal`).
                Some(TextRow::Withdrawal {
                    record: record.clone(),
                    actor: subject,
                    text,
                })
            }
            _ => None,
        }
    }

    async fn write(&self, write: &mut SiteWrite) -> Result<(), StoreError> {
        match self {
            TextRow::Certificate {
                record,
                actor,
                text,
            } => write.put_training_certificate(record, actor, text).await,
            TextRow::Withdrawal {
                record,
                actor,
                text,
            } => write.put_training_withdrawal(record, actor, text).await,
        }
    }
}

/// What one write recorded.
#[derive(Clone, Debug, PartialEq)]
pub struct Executed {
    pub seq: i64,
    pub body: EventBody,
    /// Events other instances recorded that this write applied first.
    pub caught_up: Vec<CaughtUp>,
    /// Set when the effects guard objected to a risk-reducing command that
    /// was recorded anyway (it is never refused): the guard's reason. The
    /// event may make a future breaking open of this site fail closed until
    /// it is repaired; operators must be told (the server logs it at error
    /// level).
    pub guard_objection: Option<String>,
    /// The details of a training refusal (role and courses), when the
    /// event's outcome is `TrainingNotCurrent` or `HolderTrainingNotCurrent`.
    pub refusal: Option<TrainingRefusal>,
}

/// An event recorded by another instance, applied by catch-up.
#[derive(Clone, Debug, PartialEq)]
pub struct CaughtUp {
    pub seq: i64,
    pub body: EventBody,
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
    /// Hash of the last applied event (the chain head the next event must
    /// link to).
    head_hash: String,
    /// Events applied by catch-up whose write then failed (or was discarded):
    /// not yet handed to the caller. Drained by the next success, by
    /// [`SiteService::catch_up`] and by [`SiteService::take_caught_up`].
    unreported: Vec<CaughtUp>,
    #[cfg(feature = "test-faults")]
    skip_catch_up: bool,
}

impl SiteService {
    /// Creates `site`. The `SiteCreated` body is checked with
    /// `SiteState::create_new` before anything is written.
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
        let state = SiteState::create_new(&body, &resolver)?;
        let first = store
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
            head_hash: first.hash,
            unreported: Vec::new(),
            #[cfg(feature = "test-faults")]
            skip_catch_up: false,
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
            head_hash: report.head_hash,
            unreported: Vec::new(),
            #[cfg(feature = "test-faults")]
            skip_catch_up: false,
        })
    }

    /// Executes `env` (caller-supplied time: CLI scenarios, tests) under the
    /// site lock and appends its event. `FutureTime` is checked against the
    /// database time, which is also what the event is recorded with.
    /// Rejected commands write nothing. See the module docs for conflicts
    /// and ambiguous appends.
    pub async fn execute(&mut self, env: CommandEnvelope) -> Result<Executed, ServiceError> {
        self.execute_with(env, None).await
    }

    /// [`SiteService::execute`] keeping `text` (the certificate of a
    /// `RecordTraining`, the reason of a `WithdrawTraining`, whose hash the
    /// command carries) in the erasable `training_texts` table, in the
    /// transaction that appends the event, when the command is accepted. A
    /// refused command, or one whose hash is not `text`'s, keeps nothing.
    pub async fn execute_with(
        &mut self,
        env: CommandEnvelope,
        text: Option<TrainingText>,
    ) -> Result<Executed, ServiceError> {
        let (mut write, now) = self.lock_and_catch_up().await?;
        let evaluated = self.evaluate(&mut write, now, env, text).await?;
        self.commit(write, evaluated, now).await
    }

    /// Executes `command` with `env.now` = the write transaction's database
    /// time.
    pub async fn execute_now(
        &mut self,
        actor: Option<ActorId>,
        command: Command,
    ) -> Result<Executed, ServiceError> {
        self.execute_now_with(actor, command, None).await
    }

    /// [`SiteService::execute_now`] keeping `text` as
    /// [`SiteService::execute_with`] does.
    pub async fn execute_now_with(
        &mut self,
        actor: Option<ActorId>,
        command: Command,
        text: Option<TrainingText>,
    ) -> Result<Executed, ServiceError> {
        let (mut write, now) = self.lock_and_catch_up().await?;
        let env = CommandEnvelope {
            actor,
            now,
            command,
        };
        let evaluated = self.evaluate(&mut write, now, env, text).await?;
        self.commit(write, evaluated, now).await
    }

    /// Executes `Command::Tick` (not attributed) at the database time. A tick
    /// which changed nothing — outcome `Ok`, no permit in `changed`, and
    /// every permit equal to its state before the tick (ignoring decision
    /// timestamps) — is discarded: nothing is appended, the state (including
    /// `seq` and `last_now`) is unchanged and `(None, caught_up)` is
    /// returned. Re-checks that reproduce the same decisions do not force
    /// recording. Replay stays exact: a discarded tick is neither applied
    /// live nor replayed, and it changed no permit and no activity.
    /// When a tick is recorded the caught-up events are in
    /// `Executed::caught_up` and the returned vec is empty.
    pub async fn execute_tick(
        &mut self,
    ) -> Result<(Option<Executed>, Vec<CaughtUp>), ServiceError> {
        self.tick(None).await
    }

    /// [`SiteService::execute_tick`] at a caller-supplied time (checked for
    /// `FutureTime` against the database time); for tests and tools.
    pub async fn execute_tick_at(
        &mut self,
        now: Timestamp,
    ) -> Result<(Option<Executed>, Vec<CaughtUp>), ServiceError> {
        self.tick(Some(now)).await
    }

    async fn tick(
        &mut self,
        at: Option<Timestamp>,
    ) -> Result<(Option<Executed>, Vec<CaughtUp>), ServiceError> {
        let (mut write, now) = self.lock_and_catch_up().await?;
        let env = CommandEnvelope {
            actor: None,
            now: at.unwrap_or(now),
            command: Command::Tick,
        };
        let evaluated = self.evaluate(&mut write, now, env, None).await?;
        if let EventBody::Ticked {
            changed, outcome, ..
        } = &evaluated.body
            && changed.is_empty()
            && *outcome == OutcomeDto::Ok
            && same_permits(&self.state.runtime.permits, &evaluated.next.runtime.permits)
        {
            return Ok((None, std::mem::take(&mut self.unreported)));
        }
        let executed = self.commit(write, evaluated, now).await?;
        Ok((Some(executed), Vec::new()))
    }

    /// Moves the site to this build's engine under the site lock, like a
    /// command: catches up first, then — if the site still needs an upgrade
    /// (`SiteState::needs_upgrade`) — records `EngineUpgraded` at the
    /// database time (every live permit is re-checked under the new
    /// engine) and commits. `Ok(None)` when nothing was written: another
    /// instance upgraded the site first (the catch-up applied it), or the
    /// site is on this engine already. Events that catch-up applied are then
    /// left for [`SiteService::take_caught_up`]; after a write they are in
    /// `Executed::caught_up`. Refused with `Upgraded` when the site was
    /// upgraded past this build.
    pub async fn upgrade(&mut self) -> Result<Option<Executed>, ServiceError> {
        let (write, now) = self.lock_and_catch_up().await?;
        if !self.state.needs_upgrade() {
            // Dropped, rolled back: nothing to write.
            drop(write);
            return Ok(None);
        }
        let mut next = self.state.clone();
        let body = next.upgrade(now, &self.resolver)?;
        let evaluated = Evaluated {
            next,
            resolver: self.resolver.clone(),
            body,
            guard_objection: None,
            refusal: None,
            text: None,
        };
        Ok(Some(self.commit(write, evaluated, now).await?))
    }

    /// Applies the events recorded after the in-memory head (pool read, no
    /// lock) and returns them, together with any events an earlier failed
    /// write applied but never reported. Every event is verified like
    /// `open` does; a failed check is an error and the state stays at the
    /// last verified event.
    pub async fn catch_up(&mut self) -> Result<Vec<CaughtUp>, ServiceError> {
        let events = self.store.events_after(&self.site, self.state.seq).await?;
        for event in events {
            let (body, missing) = self.verify_next(&event)?;
            let mut resolver = None;
            for pin in missing {
                let sources = self.store.pack_sources(&pin).await?;
                resolver
                    .get_or_insert_with(|| self.resolver.clone())
                    .0
                    .insert(pin, sources);
            }
            self.apply_caught_up(&event, body, resolver)?;
        }
        Ok(std::mem::take(&mut self.unreported))
    }

    /// Takes the events applied by catch-up during a write that then failed
    /// (so they were not in any `Executed`).
    pub fn take_caught_up(&mut self) -> Vec<CaughtUp> {
        std::mem::take(&mut self.unreported)
    }

    /// Verifies `event` as the next one after the head exactly like
    /// `open` (link, recomputed hash, schema, canonical payload, kind) and
    /// returns its body with the pack pins the resolver lacks.
    fn verify_next(&self, event: &StoredEvent) -> Result<(EventBody, Vec<PackPin>), ServiceError> {
        verify_link(&self.site, self.state.seq + 1, &self.head_hash, event)?;
        let body = verify_content(&self.site, event)?;
        // An upgrade past this build drains the site; any other `to` this
        // build does not know is corrupt or foreign and fails replay loudly.
        if let EventBody::EngineUpgraded { to, .. } = &body
            && engine_newer_than_running(to)
        {
            return Err(ServiceError::Upgraded { to: to.clone() });
        }
        let missing = new_pins(&body)
            .iter()
            .filter(|pin| !self.resolver.0.contains_key(*pin))
            .cloned()
            .collect();
        Ok((body, missing))
    }

    /// Applies one verified event on a clone; only a successful apply
    /// replaces the state (and `resolver`, when the event brought pins).
    fn apply_caught_up(
        &mut self,
        event: &StoredEvent,
        body: EventBody,
        resolver: Option<MemoryResolver>,
    ) -> Result<(), ServiceError> {
        let mut next = self.state.clone();
        next.apply(&body, resolver.as_ref().unwrap_or(&self.resolver))?;
        self.state = next;
        if let Some(resolver) = resolver {
            self.resolver = resolver;
        }
        self.head_hash.clone_from(&event.hash);
        self.unreported.push(CaughtUp {
            seq: event.seq,
            body,
        });
        Ok(())
    }

    /// Steps 1-3 of the write: the lock, catch-up (applied even if the
    /// command is then rejected) and the database time.
    async fn lock_and_catch_up(&mut self) -> Result<(SiteWrite, Timestamp), ServiceError> {
        let mut write = self.store.begin_site_write(&self.site).await?;
        #[cfg(feature = "test-faults")]
        let skip = std::mem::take(&mut self.skip_catch_up);
        #[cfg(not(feature = "test-faults"))]
        let skip = false;
        if !skip {
            let events = write.events_after(self.state.seq).await?;
            for event in events {
                let (body, missing) = self.verify_next(&event)?;
                let mut resolver = None;
                for pin in missing {
                    let sources = write.pack_sources(&pin).await?;
                    resolver
                        .get_or_insert_with(|| self.resolver.clone())
                        .0
                        .insert(pin, sources);
                }
                self.apply_caught_up(&event, body, resolver)?;
            }
        }
        let now = write.now().await?;
        Ok((write, now))
    }

    /// Steps 4-6: `FutureTime` against the database time `now` (a
    /// database-time command is never in the future), the pre-checks on the
    /// transaction, and evaluation on a clone of the state.
    async fn evaluate(
        &self,
        write: &mut SiteWrite,
        now: Timestamp,
        env: CommandEnvelope,
        text: Option<TrainingText>,
    ) -> Result<Evaluated, ServiceError> {
        if env.now > now + MAX_CLOCK_LEAD {
            return Err(CommandRejected::FutureTime {
                now: env.now,
                server: now,
            }
            .into());
        }
        require_actors(write, referenced_actors(&env)).await?;
        require_live_admin_left(write, &self.state, &env).await?;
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
        let mut next = self.state.clone();
        let explained = next.execute_explained(env, &resolver)?;
        let text = TextRow::of(&explained.body, &next, text);
        Ok(Evaluated {
            next,
            resolver,
            body: explained.body,
            guard_objection: explained.guard_objection,
            refusal: explained.refusal,
            text,
        })
    }

    /// Steps 7-9: appends the event after the current head and commits; on
    /// success the evaluated state replaces the state. On a sequence
    /// conflict the site is reloaded and `Conflict` returned. Any other
    /// append or commit error is ambiguous (the event may have been
    /// committed): the site is reloaded from the log and `OutcomeUnknown`
    /// returned. If that reload fails too the state stays at the old head —
    /// never ahead of the log — and the next write catches up.
    async fn commit(
        &mut self,
        mut write: SiteWrite,
        evaluated: Evaluated,
        recorded_at: Timestamp,
    ) -> Result<Executed, ServiceError> {
        let Evaluated {
            next,
            resolver,
            body,
            guard_objection,
            refusal,
            text,
        } = evaluated;
        let event = NewEvent {
            body: body.clone(),
            recorded_at,
        };
        // The event chains to the database's head hash: it must be the hash
        // of the last event this service verified, or the head row was
        // tampered with. Fail closed, nothing written.
        // (A head that is merely behind is the append's `SeqConflict`.)
        if write.head() == self.state.seq && write.head_hash() != self.head_hash {
            drop(write);
            return Err(ServiceError::Chain(ChainError::HashMismatch {
                seq: self.state.seq,
            }));
        }
        let result = match write
            .append(self.state.seq, std::slice::from_ref(&event))
            .await
        {
            Ok(stored) => {
                // The training text goes in with its event, or neither does.
                if let Some(row) = &text
                    && let Err(e) = row.write(&mut write).await
                {
                    // Not committed: rolled back, nothing recorded.
                    drop(write);
                    return Err(e.into());
                }
                write.commit().await.map(|()| stored)
            }
            Err(e) => {
                drop(write);
                Err(e)
            }
        };
        match result {
            Ok(stored) => {
                let seq = next.seq;
                self.state = next;
                self.resolver = resolver;
                if let Some(last) = stored.last() {
                    self.head_hash.clone_from(&last.hash);
                }
                Ok(Executed {
                    seq,
                    body,
                    caught_up: std::mem::take(&mut self.unreported),
                    guard_objection,
                    refusal,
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
        #[cfg(feature = "test-faults")]
        {
            reloaded.skip_catch_up = false;
        }
        *self = reloaded;
        Ok(())
    }

    /// **Test-only** (feature `test-faults`): the next write skips its
    /// catch-up, so it evaluates on a stale state and its append meets a
    /// sequence conflict — the defensive path that the site lock otherwise
    /// makes unreachable.
    #[cfg(feature = "test-faults")]
    pub fn skip_next_catch_up(&mut self) {
        self.skip_catch_up = true;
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
