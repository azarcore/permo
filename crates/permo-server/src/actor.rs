//! The site actor: the one writer of a site *within this server instance*.
//!
//! Each open site is owned by exactly one actor task per instance: the only
//! code of the instance that calls [`SiteService::execute_now`] for that
//! site. Requests arrive over a bounded channel and are processed strictly
//! one at a time, in order. Other instances may write the same site: every
//! write runs under the site's advisory lock in the database, catches up on
//! the events other instances recorded, and takes its time from the database
//! clock (`execute_now`, [`SiteService::execute_tick`]) — callers never
//! choose the time. (`EventTime::Injected`, behind the `test-seams` feature, is the test-only exception.)
//!
//! Every event the actor learns of is published to the site's live
//! broadcast channel exactly once and in seq order: first the events other
//! instances recorded (caught up by a write, a tick, a
//! [`SiteRequest::CatchUp`] or a read asking for a minimum seq), then the
//! actor's own event. This holds after failed writes too: events a failed
//! write caught up are published even though the command was refused. When
//! the service reloads from the log (a sequence conflict, or an ambiguous
//! append whose outcome is unknown), every event the log gained is read back
//! and published, in order, before the caller is answered.
//!
//! The registry's listener asks for a catch-up ([`SiteHandle::request_catch_up`],
//! coalesced: one pending request however many notifications arrive) when another
//! instance announces a write (`NOTIFY`), so live streams of an instance
//! follow the writes of every instance within milliseconds. A read that
//! carries a minimum seq ([`SiteHandle::snapshot_at_least`]) catches up at
//! once when the actor is behind it.
//!
//! The actor runs one `Command::Tick` as soon as it starts (so expiries
//! that fell due while the site was not running are applied without
//! waiting for a request), then one per interval; a tick that changed
//! nothing is neither recorded nor published
//! ([`SiteService::execute_tick`]). Two instances ticking one site record
//! an expiry once: the second tick finds nothing left to change.
//!
//! A site recorded by an older engine is upgraded before anything else: when
//! the instance is not fenced and the site needs an upgrade
//! ([`SiteService::upgrade`]), the actor records `EngineUpgraded` first
//! (before its startup tick and before any request, retried by every tick
//! and request while it is still due) and publishes the event. A fenced
//! instance serves such a site read-only and upgrades nothing; it still
//! refuses every write.
//!
//! An actor whose catch-up meets an `EngineUpgraded` past its own engine
//! ([`ServiceError::Upgraded`]) does not apply it. It *drains*: it never
//! writes again, answers every request with [`ActorError::Upgraded`], skips
//! ticks and catch-ups, and signals [`SiteHandle::drained`] (the registry
//! reports the instance as draining and live streams end). Draining is not a
//! failure: the actor keeps running, nothing quarantines or restarts it.
//!
//! Each request (and each tick, and each catch-up) runs inside
//! `catch_unwind`: a panic answers the caller `ActorError::Stopped` and ends
//! the actor with `ActorExit::Failed` — its in-memory state may be
//! inconsistent, so it is never reused; the supervisor reopens the site from
//! the log. The command channel is closed before the panicked caller is
//! answered. A catch-up that fails (a broken chain, a store error) is logged
//! and leaves the state at the last verified event: later writes then fail
//! the same way (fail-closed).

use std::any::Any;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Duration;

use futures::FutureExt;
use permo_core::{ActorId, Clock, SiteId};
use permo_events::{Command, EventBody, SiteState, TrainingRefusal, decode};
#[cfg(feature = "test-seams")]
use permo_events::{CommandEnvelope, truncate_micros};
use permo_service::{CaughtUp, Executed, ServiceError, SiteService};
use permo_store::{StoreError, TrainingText};
use tokio::sync::{Notify, broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior};

/// How long [`SiteHandle`] waits for the actor's reply.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);

/// A request to a site actor.
pub enum SiteRequest {
    /// Execute `command` as `actor` at the server's current time.
    Execute {
        actor: Option<ActorId>,
        command: Command,
        /// The training text kept with the event, if the command is
        /// accepted ([`SiteService::execute_with`]).
        text: Option<Box<TrainingText>>,
        reply: oneshot::Sender<Result<Recorded, ActorError>>,
    },
    /// A copy of the current state. When `min_seq` is ahead of the actor's
    /// state it catches up from the log first (and answers
    /// `ActorError::BeyondHead` if the log does not reach it either).
    Snapshot {
        min_seq: Option<i64>,
        reply: oneshot::Sender<Result<SiteSnapshot, ActorError>>,
    },
    /// Applies the events other instances recorded and publishes them. Sent
    /// by the registry's listener; no reply.
    CatchUp,
    /// Ends the actor (`ActorExit::Shutdown`) after the requests queued
    /// before it; requests queued after it are dropped (`Stopped`). Only
    /// this crate (the registry's shutdown) can construct it.
    Stop(StopToken),
}

/// Makes [`SiteRequest::Stop`] constructible only inside this crate.
#[derive(Debug)]
pub struct StopToken(());

impl StopToken {
    pub(crate) fn new() -> StopToken {
        StopToken(())
    }
}

/// An executed, recorded command.
#[derive(Clone, Debug, PartialEq)]
pub struct Recorded {
    pub seq: i64,
    pub body: EventBody,
    /// The details of a training refusal (see `Executed::refusal`).
    pub refusal: Option<TrainingRefusal>,
}

/// A copy of a site's state, for read endpoints.
#[derive(Clone)]
pub struct SiteSnapshot {
    pub seq: i64,
    pub state: SiteState,
}

/// A recorded event, as published to live subscribers.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveEvent {
    pub site: SiteId,
    pub seq: i64,
    pub body: EventBody,
}

#[derive(Debug, thiserror::Error)]
pub enum ActorError {
    #[error(transparent)]
    Service(ServiceError),
    /// The actor stopped (or failed) while handling the request.
    #[error("the site actor stopped")]
    Stopped,
    /// A read asked for a minimum seq the log does not have: the site's last
    /// recorded event is `head`.
    #[error("the requested sequence number is beyond the last recorded event ({head})")]
    BeyondHead { head: i64 },
    /// The site was upgraded past this instance's engine: the actor is
    /// drained and answers every request with this.
    #[error("the site was upgraded past this instance's engine")]
    Upgraded,
}

#[derive(Debug, thiserror::Error)]
pub enum HandleError {
    /// The site's command channel is full; try again later.
    #[error("the site is busy")]
    Busy,
    /// The actor is not running.
    #[error("the site actor is not running")]
    Stopped,
    #[error(transparent)]
    Actor(ActorError),
    /// No reply within the reply timeout. The command may still execute.
    #[error("the site actor did not reply in time")]
    Timeout,
}

/// What the test hook tells the actor to do with a command.
#[derive(Clone, Debug)]
pub enum HookAction {
    Proceed,
    /// Sleep this long, then execute.
    Delay(Duration),
    /// Wait until the `Notify` is notified, then execute.
    Wait(Arc<Notify>),
    /// Panic inside the actor's unwind boundary.
    Panic,
}

/// **Test-only** hook, called with each `Execute` command before it runs.
pub type Hook = Arc<dyn Fn(&Command) -> HookAction + Send + Sync>;

/// Where an actor takes the time of a command from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EventTime {
    /// The database clock, read inside the site's locked write: one clock
    /// for every instance (production).
    #[default]
    Database,
    /// **Test-only** (feature `test-seams`): the actor's injected clock (`truncate_micros(now)`),
    /// so tests with a `ManualClock` control command times exactly. The
    /// recorded events are still written under the lock with catch-up.
    #[cfg(feature = "test-seams")]
    Injected,
}

#[derive(Clone)]
pub struct ActorConfig {
    /// Bound of the command channel (default 256).
    pub channel_capacity: usize,
    /// Bound of the live broadcast buffer (default 1024).
    pub broadcast_capacity: usize,
    /// Interval between ticks (default 30 s).
    pub tick_interval: Duration,
    /// **Test-only**: lets tests delay a command or make it panic. Always
    /// `None` in production.
    pub hook: Option<Hook>,
    /// Where command times come from (default: the database clock).
    pub event_time: EventTime,
    /// Longest a locked write (or tick) may take before the actor gives up
    /// on it (default 12 s, above the store's 4 s lock wait and below its
    /// 10 s idle/statement bounds plus a margin): the caller gets
    /// `OutcomeUnknown` and the actor is restarted from the log, so a write
    /// stuck on a dead connection never wedges the site.
    pub write_bound: Duration,
    /// When set, the instance lost its right to write (an old single-instance
    /// server took the instance lock): every write and tick is refused
    /// (fail-closed); reads still work.
    pub fence: Option<Arc<AtomicBool>>,
}

impl Default for ActorConfig {
    fn default() -> ActorConfig {
        ActorConfig {
            channel_capacity: 256,
            broadcast_capacity: 1024,
            tick_interval: Duration::from_secs(30),
            hook: None,
            event_time: EventTime::Database,
            write_bound: Duration::from_secs(12),
            fence: None,
        }
    }
}

impl ActorConfig {
    /// **Test-only** (feature `test-seams`): the defaults with
    /// `EventTime::Injected`.
    #[cfg(feature = "test-seams")]
    pub fn with_injected_time() -> ActorConfig {
        ActorConfig {
            event_time: EventTime::Injected,
            ..ActorConfig::default()
        }
    }
}

/// Why an actor task ended.
#[derive(Debug, PartialEq, Eq)]
pub enum ActorExit {
    /// Every handle was dropped, or `SiteRequest::Stop` was received.
    Shutdown,
    /// A request or tick panicked; the message is the panic payload.
    Failed(String),
}

/// A cheap, cloneable handle to a site actor.
#[derive(Clone, Debug)]
pub struct SiteHandle {
    pub site: SiteId,
    pub tx: mpsc::Sender<SiteRequest>,
    pub live: broadcast::Sender<LiveEvent>,
    /// A catch-up is wanted and not started yet; shared with the actor,
    /// which clears it when it starts one. Coalesces notification floods.
    catch_up_pending: Arc<AtomicBool>,
    /// The seq of the last event the actor published (its head): a catch-up
    /// announced for a head at or below it is skipped.
    seen: Arc<AtomicI64>,
    /// Turns `true` once the actor drains (the site was upgraded past this
    /// instance's engine); never turns back.
    drained: watch::Receiver<bool>,
}

impl SiteHandle {
    /// Whether the actor drained: the site was upgraded past this instance's
    /// engine, so every request answers [`ActorError::Upgraded`].
    pub fn is_drained(&self) -> bool {
        *self.drained.borrow()
    }

    /// Signals when the actor drains (see [`SiteHandle::is_drained`]).
    pub fn drained(&self) -> watch::Receiver<bool> {
        self.drained.clone()
    }

    /// Executes `command` as `actor`. Never waits for channel space: a full
    /// channel answers `Busy`. The reply is awaited at most 5 s (`Timeout`;
    /// the command may still execute). Dropping the returned future does not
    /// cancel a command already queued.
    pub async fn execute(
        &self,
        actor: Option<ActorId>,
        command: Command,
    ) -> Result<Recorded, HandleError> {
        self.execute_with(actor, command, None).await
    }

    /// [`SiteHandle::execute`], keeping `text` with the event when the
    /// command is accepted, in the same transaction
    /// ([`SiteService::execute_with`]).
    pub async fn execute_with(
        &self,
        actor: Option<ActorId>,
        command: Command,
        text: Option<TrainingText>,
    ) -> Result<Recorded, HandleError> {
        let (reply, rx) = oneshot::channel();
        self.send(SiteRequest::Execute {
            actor,
            command,
            text: text.map(Box::new),
            reply,
        })?;
        Self::wait(rx).await?.map_err(HandleError::Actor)
    }

    /// A copy of the site state after every request queued before it.
    pub async fn snapshot(&self) -> Result<SiteSnapshot, HandleError> {
        self.snapshot_at_least(None).await
    }

    /// [`SiteHandle::snapshot`], but when the actor's state is behind
    /// `min_seq` it first catches up from the log (a read after a write that
    /// another instance acknowledged). `HandleError::Actor(BeyondHead)` when
    /// the log does not have `min_seq` either.
    pub async fn snapshot_at_least(
        &self,
        min_seq: Option<i64>,
    ) -> Result<SiteSnapshot, HandleError> {
        let (reply, rx) = oneshot::channel();
        self.send(SiteRequest::Snapshot { min_seq, reply })?;
        Self::wait(rx).await?.map_err(HandleError::Actor)
    }

    /// Asks the actor to catch up, without waiting. Requests coalesce: while
    /// one is pending (not started yet) further ones add nothing, so a flood
    /// of notifications costs one catch-up and no task. When the command
    /// channel is full the wake-up is skipped on purpose: the flag stays
    /// set and the actor checks it after every request it handles.
    pub fn request_catch_up(&self) {
        self.request_catch_up_to(None);
    }

    /// [`SiteHandle::request_catch_up`] for a write announced up to `head`:
    /// nothing to do when the actor already has it (the notification of its
    /// own write, for one).
    pub fn request_catch_up_to(&self, head: Option<i64>) {
        if head.is_some_and(|head| self.seen.load(Ordering::Acquire) >= head) {
            return;
        }
        if !self.catch_up_pending.swap(true, Ordering::AcqRel) {
            // Full or closed: see above (a closed actor needs nothing).
            let _ = self.tx.try_send(SiteRequest::CatchUp);
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<LiveEvent> {
        self.live.subscribe()
    }

    fn send(&self, request: SiteRequest) -> Result<(), HandleError> {
        self.tx.try_send(request).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => HandleError::Busy,
            mpsc::error::TrySendError::Closed(_) => HandleError::Stopped,
        })
    }

    async fn wait<T>(rx: oneshot::Receiver<T>) -> Result<T, HandleError> {
        match tokio::time::timeout(REPLY_TIMEOUT, rx).await {
            Err(_) => Err(HandleError::Timeout),
            Ok(Err(_)) => Err(HandleError::Stopped),
            Ok(Ok(value)) => Ok(value),
        }
    }
}

/// Spawns the actor owning `service`. `clock` must be the service's clock.
/// The caller owns `live`, so subscribers can outlive one actor instance.
/// A zero capacity or interval is raised to the smallest valid value.
pub fn spawn_site_actor(
    service: SiteService,
    clock: Arc<dyn Clock>,
    cfg: ActorConfig,
    live: broadcast::Sender<LiveEvent>,
) -> (SiteHandle, JoinHandle<ActorExit>) {
    let (tx, rx) = mpsc::channel(cfg.channel_capacity.max(1));
    let period = cfg.tick_interval.max(Duration::from_millis(1));
    // The startup tick runs when the task starts; created here, not in the
    // task, so the first interval tick is due one period after spawning.
    let mut ticker = tokio::time::interval_at(Instant::now() + period, period);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let catch_up_pending = Arc::new(AtomicBool::new(false));
    let seen = Arc::new(AtomicI64::new(service.state().seq));
    let (drain_tx, drained) = watch::channel(false);
    let handle = SiteHandle {
        site: service.site().clone(),
        tx,
        live: live.clone(),
        catch_up_pending: catch_up_pending.clone(),
        seen: seen.clone(),
        drained,
    };
    let actor = Actor {
        published: service.state().seq,
        service,
        clock,
        live,
        hook: cfg.hook,
        event_time: cfg.event_time,
        catch_up_pending,
        seen,
        write_bound: cfg.write_bound,
        fence: cfg.fence,
        failed: None,
        drain_tx,
    };
    let join = tokio::spawn(actor.run(rx, ticker));
    (handle, join)
}

struct Actor {
    service: SiteService,
    /// Used only by `EventTime::Injected`.
    #[cfg_attr(not(feature = "test-seams"), allow(dead_code))]
    clock: Arc<dyn Clock>,
    live: broadcast::Sender<LiveEvent>,
    hook: Option<Hook>,
    event_time: EventTime,
    /// See `SiteHandle::catch_up_pending`.
    catch_up_pending: Arc<AtomicBool>,
    /// Seq of the last event published to `live` (the head when the actor
    /// started): nothing at or below it is published again.
    published: i64,
    /// Mirrors `published` for the handle (see `SiteHandle::seen`).
    seen: Arc<AtomicI64>,
    write_bound: Duration,
    fence: Option<Arc<AtomicBool>>,
    /// Set when a write exceeded `write_bound`: the actor ends (failed)
    /// after answering, so the supervisor reopens the site from the log.
    failed: Option<String>,
    /// Set (and signalled) once the actor drains: the site was upgraded past
    /// this instance's engine. See the module docs.
    drain_tx: watch::Sender<bool>,
}

/// What a service error is to the caller of the actor.
fn actor_error(error: ServiceError) -> ActorError {
    match error {
        ServiceError::Upgraded { .. } => ActorError::Upgraded,
        other => ActorError::Service(other),
    }
}

impl Actor {
    fn drained(&self) -> bool {
        *self.drain_tx.borrow()
    }

    /// Starts draining when `error` says the site was upgraded past this
    /// instance's engine (once). Draining never stops the actor.
    fn note_drain(&mut self, error: &ServiceError) {
        if let ServiceError::Upgraded { to } = error
            && !self.drained()
        {
            tracing::warn!(
                site = %self.service.site(),
                engine = %to,
                "the site was upgraded past this instance's engine; draining it (this instance \
                 serves no request for it and never writes it again)"
            );
            self.drain_tx.send_replace(true);
        }
    }

    /// Answers a request of a drained actor.
    fn refuse_drained(request: SiteRequest) {
        match request {
            SiteRequest::Execute { reply, .. } => {
                let _ = reply.send(Err(ActorError::Upgraded));
            }
            SiteRequest::Snapshot { reply, .. } => {
                let _ = reply.send(Err(ActorError::Upgraded));
            }
            SiteRequest::CatchUp | SiteRequest::Stop(_) => {}
        }
    }

    /// Records `EngineUpgraded` when the site needs it and this instance may
    /// write: not drained, not fenced (a fenced instance serves the site
    /// read-only and its writes stay refused). Does nothing otherwise. The
    /// event is published, the events the locked write caught up first.
    async fn upgrade_if_needed(&mut self) -> Result<(), ServiceError> {
        if self.drained() || !self.service.state().needs_upgrade() || self.check_fence().is_err() {
            return Ok(());
        }
        let before = self.service.state().seq;
        let service = &mut self.service;
        let result = match tokio::time::timeout(self.write_bound, service.upgrade()).await {
            Ok(result) => result,
            Err(_) => Err(self.write_timed_out()),
        };
        match result {
            Ok(Some(executed)) => {
                if let EventBody::EngineUpgraded { from, to, .. } = &executed.body {
                    tracing::info!(site = %self.service.site(), %from, %to, seq = executed.seq, "site upgraded");
                }
                self.emit_all(executed.caught_up);
                self.emit(executed.seq, executed.body);
                Ok(())
            }
            // Another instance upgraded it first: the catch-up applied it.
            Ok(None) => {
                let caught = self.service.take_caught_up();
                self.emit_all(caught);
                Ok(())
            }
            Err(error) => {
                if !matches!(error, ServiceError::Upgraded { .. }) {
                    tracing::error!(
                        site = %self.service.site(),
                        %error,
                        "upgrade failed; the site stays on its old engine and refuses commands"
                    );
                }
                self.settle_failure(before, &error).await;
                Err(error)
            }
        }
    }

    /// The effects guard objected to a risk-reducing command that was
    /// recorded anyway (it is never refused): operators must know, because a
    /// future breaking open of this site may fail closed until repaired.
    fn note_guard_objection(&self, executed: &Executed) {
        if let Some(reason) = &executed.guard_objection {
            tracing::error!(
                site = %self.service.site(),
                seq = executed.seq,
                %reason,
                "effects guard objected to a risk-reducing command; recorded anyway \
                 (a future breaking engine may fail to open this site until it is repaired)"
            );
        }
    }

    /// `Err` when this instance may not write (see `ActorConfig::fence`).
    fn check_fence(&self) -> Result<(), ServiceError> {
        match &self.fence {
            Some(fence) if fence.load(Ordering::SeqCst) => {
                Err(ServiceError::Store(StoreError::InstanceLocked))
            }
            _ => Ok(()),
        }
    }

    /// A locked write exceeded `write_bound`: the caller gets
    /// `OutcomeUnknown` and the actor ends after answering (see `failed`),
    /// so the supervisor reopens the site from the log. Dropping the write
    /// rolled its transaction back (or the server ends it, when its
    /// connection is dead).
    fn write_timed_out(&mut self) -> ServiceError {
        let message = format!("a write exceeded {:?}", self.write_bound);
        tracing::error!(site = %self.service.site(), "{message}; restarting the site from the log");
        self.failed = Some(message);
        ServiceError::OutcomeUnknown(StoreError::Db(sqlx::Error::Io(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "write timed out",
        ))))
    }

    async fn run(
        mut self,
        mut rx: mpsc::Receiver<SiteRequest>,
        mut ticker: tokio::time::Interval,
    ) -> ActorExit {
        // The startup tick: applies whatever fell due while the site was not
        // running (e.g. the server was down) before any request is served.
        if let Err(message) = self.tick().await {
            rx.close();
            tracing::error!(site = %self.service.site(), %message, "site actor failed");
            return ActorExit::Failed(message);
        }
        loop {
            // Unbiased: neither a request flood nor ticks starve the other.
            let step = tokio::select! {
                request = rx.recv() => match request {
                    None | Some(SiteRequest::Stop(_)) => return ActorExit::Shutdown,
                    Some(request) => self.handle(request, &mut rx).await,
                },
                _ = ticker.tick() => self.tick().await,
            };
            // A write that exceeded its bound ends the actor (answered).
            let step = match (step, self.failed.take()) {
                (Ok(()), Some(message)) => Err(message),
                (step, _) => step,
            };
            // Requests that could not be queued (channel full) wait here.
            let step = match step {
                Ok(()) => self.catch_up_if_requested(&mut rx).await,
                err => err,
            };
            if let Err(message) = step {
                // Queued requests are dropped (their callers see `Stopped`).
                rx.close();
                tracing::error!(site = %self.service.site(), %message, "site actor failed");
                return ActorExit::Failed(message);
            }
        }
    }

    /// Processes one request; `Err` (a panic message) ends the actor.
    async fn handle(
        &mut self,
        request: SiteRequest,
        rx: &mut mpsc::Receiver<SiteRequest>,
    ) -> Result<(), String> {
        if self.drained() {
            Self::refuse_drained(request);
            return Ok(());
        }
        match request {
            SiteRequest::Execute {
                actor,
                command,
                text,
                reply,
            } => {
                let outcome = AssertUnwindSafe(self.execute(actor, command, text.map(|t| *t)))
                    .catch_unwind()
                    .await;
                match outcome {
                    Ok(result) => {
                        // The caller may have gone away; the command is
                        // recorded regardless.
                        let _ = reply.send(result.map_err(actor_error));
                        Ok(())
                    }
                    Err(payload) => {
                        // Closed before replying: once the caller sees
                        // `Stopped`, every handle to this actor reports
                        // closed, so the registry never hands it out again.
                        rx.close();
                        let _ = reply.send(Err(ActorError::Stopped));
                        Err(panic_message(payload.as_ref()))
                    }
                }
            }
            SiteRequest::Snapshot { min_seq, reply } => {
                let outcome = AssertUnwindSafe(self.snapshot(min_seq))
                    .catch_unwind()
                    .await;
                match outcome {
                    Ok(snapshot) => {
                        let _ = reply.send(snapshot);
                        Ok(())
                    }
                    Err(payload) => {
                        // As for `Execute`: closed before the caller learns
                        // (from the dropped reply) that the actor stopped.
                        rx.close();
                        drop(reply);
                        Err(panic_message(payload.as_ref()))
                    }
                }
            }
            SiteRequest::CatchUp => self.catch_up_if_requested(rx).await,
            // Handled by `run`.
            SiteRequest::Stop(_) => Ok(()),
        }
    }

    /// Catches up when a catch-up is pending (and clears the flag first, so
    /// a request arriving meanwhile is not lost). `Err` (a panic message)
    /// ends the actor; a failed catch-up is logged inside (fail-closed).
    async fn catch_up_if_requested(
        &mut self,
        rx: &mut mpsc::Receiver<SiteRequest>,
    ) -> Result<(), String> {
        if !self.catch_up_pending.swap(false, Ordering::AcqRel) || self.drained() {
            return Ok(());
        }
        match AssertUnwindSafe(self.catch_up()).catch_unwind().await {
            Ok(_) => Ok(()),
            Err(payload) => {
                rx.close();
                Err(panic_message(payload.as_ref()))
            }
        }
    }

    /// A copy of the state; behind `min_seq` it catches up first.
    async fn snapshot(&mut self, min_seq: Option<i64>) -> Result<SiteSnapshot, ActorError> {
        if let Some(min) = min_seq
            && min > self.service.state().seq
        {
            self.catch_up().await.map_err(actor_error)?;
            let head = self.service.state().seq;
            if min > head {
                return Err(ActorError::BeyondHead { head });
            }
        }
        Ok(SiteSnapshot {
            seq: self.service.state().seq,
            state: self.service.state().clone(),
        })
    }

    /// Applies and publishes the events other instances recorded. A failure
    /// is logged (the state stays at the last verified event, which is
    /// published) and returned.
    async fn catch_up(&mut self) -> Result<(), ServiceError> {
        if self.drained() {
            return Ok(());
        }
        match self.service.catch_up().await {
            Ok(events) => {
                self.emit_all(events);
                Ok(())
            }
            Err(error) => {
                if matches!(error, ServiceError::Upgraded { .. }) {
                    // Not a failure: see `note_drain`.
                    self.note_drain(&error);
                } else {
                    tracing::error!(site = %self.service.site(), %error, "catching up failed");
                }
                let applied = self.service.take_caught_up();
                self.emit_all(applied);
                Err(error)
            }
        }
    }

    async fn execute(
        &mut self,
        actor: Option<ActorId>,
        command: Command,
        text: Option<TrainingText>,
    ) -> Result<Recorded, ServiceError> {
        if let Some(hook) = &self.hook {
            match hook(&command) {
                HookAction::Proceed => {}
                HookAction::Delay(d) => tokio::time::sleep(d).await,
                HookAction::Wait(notify) => notify.notified().await,
                // Test-only (the hook is `None` in production): simulates a
                // bug inside command execution, within the unwind boundary.
                #[allow(clippy::panic)]
                HookAction::Panic => std::panic::panic_any("site actor test hook panic"),
            }
        }
        // A site still on an older engine is upgraded before it serves.
        self.upgrade_if_needed().await?;
        let before = self.service.state().seq;
        let first = self
            .run_command(actor.clone(), command.clone(), text.clone())
            .await;
        match self.settle(before, first).await {
            // The service was stale — an earlier ambiguous append whose
            // reload failed, or another writer that slipped past the lock
            // (a bug). It has reloaded and nothing was executed, so retry
            // once.
            Err(ServiceError::Conflict) => {
                let before = self.service.state().seq;
                let retry = self.run_command(actor, command, text).await;
                self.settle(before, retry).await
            }
            result => result,
        }
    }

    /// Runs `command` under the site lock, timed per [`EventTime`].
    async fn run_command(
        &mut self,
        actor: Option<ActorId>,
        command: Command,
        text: Option<TrainingText>,
    ) -> Result<Executed, ServiceError> {
        self.check_fence()?;
        let event_time = self.event_time;
        #[cfg(feature = "test-seams")]
        let now = truncate_micros(self.clock.now());
        let service = &mut self.service;
        let write = async move {
            match event_time {
                EventTime::Database => service.execute_now_with(actor, command, text).await,
                #[cfg(feature = "test-seams")]
                EventTime::Injected => {
                    let env = CommandEnvelope {
                        actor,
                        now,
                        command,
                    };
                    service.execute_with(env, text).await
                }
            }
        };
        // `bounded` needs `&mut self` while `write` borrows the service:
        // run the timeout here.
        match tokio::time::timeout(self.write_bound, write).await {
            Ok(result) => result,
            Err(_) => Err(self.write_timed_out()),
        }
    }

    /// Publishes what a write made known — the events it caught up, then its
    /// own — whether it succeeded or not, and returns its result.
    async fn settle(
        &mut self,
        before: i64,
        result: Result<Executed, ServiceError>,
    ) -> Result<Recorded, ServiceError> {
        match result {
            Ok(executed) => {
                self.note_guard_objection(&executed);
                self.emit_all(executed.caught_up);
                self.emit(executed.seq, executed.body.clone());
                Ok(Recorded {
                    seq: executed.seq,
                    body: executed.body,
                    refusal: executed.refusal,
                })
            }
            Err(error) => {
                self.settle_failure(before, &error).await;
                Err(error)
            }
        }
    }

    /// After a write that failed: publishes the events it caught up before
    /// failing, or — when the service reloaded from the log — everything the
    /// log gained.
    async fn settle_failure(&mut self, before: i64, error: &ServiceError) {
        self.note_drain(error);
        let caught = self.service.take_caught_up();
        if matches!(
            error,
            ServiceError::Conflict | ServiceError::OutcomeUnknown(_)
        ) {
            if let ServiceError::OutcomeUnknown(error) = error {
                tracing::error!(site = %self.service.site(), %error, "append outcome unknown; reloaded from the log");
            }
            // The log read covers the caught-up events too; when it fails,
            // what the failed write caught up is still published.
            if !self.publish_reloaded(before).await {
                self.emit_all(caught);
            }
        } else {
            self.emit_all(caught);
        }
    }

    /// Runs one tick; only a tick that changed something is recorded and
    /// published. Errors are logged; `Err` (a panic message) ends the actor.
    async fn tick(&mut self) -> Result<(), String> {
        if self.drained() {
            return Ok(());
        }
        let outcome = AssertUnwindSafe(async {
            // The startup tick upgrades an old site before anything else.
            self.upgrade_if_needed().await?;
            let before = self.service.state().seq;
            let fenced = self.check_fence();
            let event_time = self.event_time;
            #[cfg(feature = "test-seams")]
            let now = truncate_micros(self.clock.now());
            let service = &mut self.service;
            let write = async move {
                fenced?;
                match event_time {
                    EventTime::Database => service.execute_tick().await,
                    #[cfg(feature = "test-seams")]
                    EventTime::Injected => service.execute_tick_at(now).await,
                }
            };
            let result = match tokio::time::timeout(self.write_bound, write).await {
                Ok(result) => result,
                Err(_) => Err(self.write_timed_out()),
            };
            match result {
                Ok((executed, caught_up)) => {
                    self.emit_all(caught_up);
                    if let Some(executed) = executed {
                        self.note_guard_objection(&executed);
                        self.emit_all(executed.caught_up);
                        self.emit(executed.seq, executed.body);
                    }
                    Ok(())
                }
                Err(error) => {
                    self.settle_failure(before, &error).await;
                    Err(error)
                }
            }
        })
        .catch_unwind()
        .await
        .map_err(|payload| panic_message(payload.as_ref()))?;
        if let Err(error) = outcome
            && !matches!(error, ServiceError::Upgraded { .. })
        {
            tracing::warn!(site = %self.service.site(), %error, "tick failed");
        }
        Ok(())
    }

    /// After a call that made the service reload from the log (`Conflict`,
    /// `OutcomeUnknown`): publishes every event with a seq in
    /// `(before, new head]`, in order, read back from the log. A read
    /// failure is logged; live streams then fill the gap from the log when
    /// the next event arrives. Returns whether the whole range was published.
    async fn publish_reloaded(&mut self, before: i64) -> bool {
        let head = self.service.state().seq;
        let mut next = before.saturating_add(1);
        while next <= head {
            let limit = head.saturating_sub(next).saturating_add(1).min(500);
            let page = match self
                .service
                .store()
                .read_events_page(self.service.site(), next, limit)
                .await
            {
                Ok(page) if !page.is_empty() => page,
                Ok(_) => {
                    tracing::error!(site = %self.service.site(), seq = next, "reloaded event missing from the log");
                    return false;
                }
                Err(error) => {
                    tracing::error!(site = %self.service.site(), %error, "cannot read back reloaded events");
                    return false;
                }
            };
            for stored in page {
                if stored.seq != next || stored.seq > head {
                    return false;
                }
                let body = match decode(&stored.payload) {
                    Ok(body) => body,
                    Err(error) => {
                        tracing::error!(site = %self.service.site(), seq = stored.seq, %error, "reloaded event undecodable");
                        return false;
                    }
                };
                self.emit(stored.seq, body);
                next = next.saturating_add(1);
            }
        }
        true
    }

    fn emit_all(&mut self, events: Vec<CaughtUp>) {
        for event in events {
            self.emit(event.seq, event.body);
        }
    }

    /// Publishes one event unless it (or a later one) already went out, so
    /// no subscriber ever sees a duplicate or an out-of-order event from
    /// this actor (no subscribers is fine).
    fn emit(&mut self, seq: i64, body: EventBody) {
        if seq <= self.published {
            return;
        }
        self.published = seq;
        self.seen.store(seq, Ordering::Release);
        let _ = self.live.send(LiveEvent {
            site: self.service.site().clone(),
            seq,
            body,
        });
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic with a non-string payload".to_string()
    }
}
