//! The site registry: one supervised actor per open site.
//!
//! [`SiteRegistry::get`] returns the running actor of a site, or opens the
//! site from its log and spawns one. Each site has a slot guarded by its own
//! async mutex, so concurrent `get`s for one site spawn exactly one actor
//! while other sites proceed independently.
//!
//! Supervision: a watcher task awaits each actor. When the actor fails (a
//! panic caught inside it, or one that escaped), the watcher restarts it by
//! re-opening the site from the log — the log is the only truth, the dead
//! actor's memory is discarded. Restarts back off 100 ms, 200 ms, 400 ms …
//! (capped at 10 s); the fifth failure within 60 s (by the injected clock)
//! quarantines the site until [`SiteRegistry::release`]. `get` waits while a
//! restart is pending. A replay that panics while `get` opens an idle site
//! is caught (it never unwinds into the caller) and counts as a failure too.
//!
//! Other server instances may write the same sites. Nothing here assumes a
//! site is written only through its actor: the actor catches up on the
//! events other instances recorded (on every write, every tick, and on
//! [`SiteRegistry::catch_up`], which the `LISTEN` task calls for each
//! notification). A site created by another instance is announced by a
//! notification (and reconciled from the database whenever the listener
//! connects): it is opened here at once, or on the first request for it
//! ([`SiteRegistry::get`] opens it from the database; an unknown site is
//! never cached).
//!
//! The registry owns one live broadcast sender per site and hands a clone
//! to every actor incarnation, so subscribers survive restarts. Next to it,
//! each site has an availability signal ([`SiteRegistry::status`]): open
//! live streams end with an `unavailable` event when the site is
//! quarantined. Live streams also end when the server begins shutting down
//! ([`SiteRegistry::close_streams`]), so they never hold up a graceful
//! shutdown.
//!
//! A site upgraded past this instance's engine (see [`crate::actor`]) marks
//! its slot [`SlotStatus::Drained`]: open live streams end with
//! `unavailable` (`reason: "upgraded"`) and [`SiteRegistry::draining`] turns
//! `true`, which `/api/ready` reports. The actor keeps running; nothing is
//! quarantined or restarted for it.

use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::TimeDelta;
use futures::FutureExt;
use permo_core::{ActorId, Clock, SiteId, Timestamp};
use permo_events::PackPin;
use permo_service::{ServiceError, SiteService};
use permo_store::{ChainError, Store, StoreError};
use tokio::sync::{Mutex, Notify, broadcast, mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::actor::{
    ActorConfig, ActorExit, LiveEvent, SiteHandle, SiteRequest, StopToken, spawn_site_actor,
};

/// Delay before the first restart; doubled after each further failure.
const RESTART_BACKOFF: Duration = Duration::from_millis(100);
/// Longest delay between restarts.
const MAX_RESTART_BACKOFF: Duration = Duration::from_secs(10);
/// Failures within [`QUARANTINE_WINDOW`] that quarantine a site.
const QUARANTINE_FAILURES: usize = 5;
const QUARANTINE_WINDOW: TimeDelta = TimeDelta::seconds(60);

/// Whether a site can be served right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotStatus {
    Available,
    /// Out of service after repeated failures, until released.
    Quarantined,
    /// The site was upgraded past this instance's engine: the instance
    /// serves no request for it and never writes it again (it is draining;
    /// see [`SiteRegistry::draining`]). Never a failure, never released:
    /// only a newer instance serves the site.
    Drained,
}

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("unknown site")]
    UnknownSite,
    /// The site could not be opened (or created).
    #[error("cannot open the site: {0}")]
    Open(ServiceError),
    /// Opening the site (replaying its log) panicked. Counts as a failure
    /// toward quarantine.
    #[error("cannot open the site: replaying its log panicked")]
    OpenPanicked,
    /// The site failed repeatedly and is out of service until released.
    #[error("the site is quarantined after repeated failures")]
    Quarantined,
    /// The site was recorded by (or upgraded to) an engine newer than, or
    /// unknown to, this build: this instance never serves it (draining).
    #[error("the site was upgraded past this instance's engine")]
    Upgraded,
    /// The registry is shutting down; no actor is started any more.
    #[error("the server is shutting down")]
    Closed,
}

/// The open sites of this server. Cheap to clone.
#[derive(Clone)]
pub struct SiteRegistry {
    inner: Arc<Inner>,
}

struct Inner {
    store: Store,
    clock: Arc<dyn Clock>,
    cfg: ActorConfig,
    slots: Mutex<BTreeMap<SiteId, Arc<Slot>>>,
    /// One supervisor per started actor (restarts stay in the same task).
    watchers: Mutex<Vec<(SiteId, JoinHandle<()>)>>,
    closed: AtomicBool,
    /// Sites being opened in the background after a notification.
    opening: std::sync::Mutex<std::collections::BTreeSet<SiteId>>,
    /// Becomes `true` when live streams must end.
    streams_closing: watch::Sender<bool>,
}

struct Slot {
    site: SiteId,
    /// Shared by every actor incarnation of the site.
    live: broadcast::Sender<LiveEvent>,
    /// Set with every change into or out of `Phase::Quarantined`, and when
    /// the actor drains.
    status: Arc<watch::Sender<SlotStatus>>,
    state: Mutex<SlotState>,
    /// Signalled (under the state lock) whenever the phase changes.
    changed: Notify,
    /// A task is waiting for the state lock to send a catch-up.
    catch_up_waiting: AtomicBool,
}

struct SlotState {
    phase: Phase,
    /// Failure times within the quarantine window.
    failures: VecDeque<Timestamp>,
    /// The slot was dropped from the map (unknown site); look it up again.
    removed: bool,
}

enum Phase {
    /// No actor; the next `get` opens the site.
    Idle,
    Running(SiteHandle),
    /// The actor failed; the supervisor restarts it after a back-off.
    Restarting,
    Quarantined,
    /// The log was recorded by an engine newer than (or unknown to) this
    /// build: opening it is refused for good. Terminal; never a failure.
    Drained,
}

impl SiteRegistry {
    pub fn new(store: Store, clock: Arc<dyn Clock>, cfg: ActorConfig) -> SiteRegistry {
        SiteRegistry {
            inner: Arc::new(Inner {
                store,
                clock,
                cfg,
                slots: Mutex::new(BTreeMap::new()),
                watchers: Mutex::new(Vec::new()),
                closed: AtomicBool::new(false),
                opening: std::sync::Mutex::new(std::collections::BTreeSet::new()),
                streams_closing: watch::Sender::new(false),
            }),
        }
    }

    /// The running actor of `site`, opening the site from its log if needed.
    /// Waits while a restart is pending.
    pub async fn get(&self, site: &SiteId) -> Result<SiteHandle, RegistryError> {
        let mut slot = self.inner.slot(site).await;
        loop {
            let mut st = slot.state.lock().await;
            if st.removed {
                drop(st);
                slot = self.inner.slot(site).await;
                continue;
            }
            // Checked under the slot lock: after `shutdown` has set it, no
            // actor is started (the old one may still be draining).
            if self.inner.closed.load(Ordering::SeqCst) {
                return Err(RegistryError::Closed);
            }
            match &st.phase {
                Phase::Running(handle) if !handle.tx.is_closed() => return Ok(handle.clone()),
                Phase::Quarantined => return Err(RegistryError::Quarantined),
                Phase::Drained => return Err(RegistryError::Upgraded),
                // A closed handle: the actor has failed and its watcher is
                // about to take over. Wait for the next phase.
                Phase::Running(_) | Phase::Restarting => {
                    let changed = slot.changed.notified();
                    drop(st);
                    changed.await;
                }
                Phase::Idle => {
                    // A panicking replay must not unwind into the caller
                    // (at startup that would stop the whole server).
                    let opened = AssertUnwindSafe(SiteService::open(
                        self.inner.store.clone(),
                        self.inner.clock.clone(),
                        site.clone(),
                    ))
                    .catch_unwind()
                    .await;
                    return match opened {
                        Ok(Ok(service)) => Ok(self.inner.start(&slot, &mut st, service).await),
                        Ok(Err(e)) if is_unknown_site(&e) => {
                            if st.failures.is_empty() {
                                st.removed = true;
                                self.inner.forget(&slot).await;
                            }
                            Err(RegistryError::UnknownSite)
                        }
                        Ok(Err(e)) => match opened_past_this_engine(&e) {
                            Some(engine) => {
                                self.inner.drain_slot(&slot, &mut st, engine);
                                Err(RegistryError::Upgraded)
                            }
                            None => {
                                if let ServiceError::Replay(
                                    permo_events::ReplayError::UnknownEngine { recorded },
                                ) = &e
                                {
                                    tracing::error!(
                                        site = %site,
                                        recorded_engine = %recorded,
                                        running_engine = permo_events::ENGINE_VERSION,
                                        "the site's log names an engine version that is not a \
                                         newer one than this build's; refusing to open it"
                                    );
                                }
                                Err(RegistryError::Open(e))
                            }
                        },
                        Err(_) => {
                            tracing::error!(site = %site, "opening the site panicked");
                            if self.inner.note_failure(&slot, &mut st) {
                                Err(RegistryError::Quarantined)
                            } else {
                                Err(RegistryError::OpenPanicked)
                            }
                        }
                    };
                }
            }
        }
    }

    /// Creates `site` (see [`SiteService::create`]) and spawns its actor.
    pub async fn create_site(
        &self,
        site: SiteId,
        site_model_toml: String,
        vocabulary_toml: String,
        packs: Vec<PackPin>,
        admins: Vec<ActorId>,
    ) -> Result<SiteHandle, RegistryError> {
        let mut slot = self.inner.slot(&site).await;
        let mut st = slot.state.lock().await;
        while st.removed {
            drop(st);
            slot = self.inner.slot(&site).await;
            st = slot.state.lock().await;
        }
        if self.inner.closed.load(Ordering::SeqCst) {
            return Err(RegistryError::Closed);
        }
        // An existing site is refused by the store (`SiteExists`).
        let service = SiteService::create(
            self.inner.store.clone(),
            self.inner.clock.clone(),
            site,
            site_model_toml,
            vocabulary_toml,
            packs,
            admins,
        )
        .await
        .map_err(RegistryError::Open)?;
        Ok(self.inner.start(&slot, &mut st, service).await)
    }

    /// Takes `site` out of quarantine (and forgets its failures); the next
    /// `get` opens it from the log. Returns whether it was quarantined.
    pub async fn release(&self, site: &SiteId) -> bool {
        let slot = self.inner.slot(site).await;
        let mut st = slot.state.lock().await;
        st.failures.clear();
        if matches!(st.phase, Phase::Quarantined) {
            tracing::info!(site = %site, "site released from quarantine");
            st.phase = Phase::Idle;
            slot.status.send_replace(SlotStatus::Available);
            slot.changed.notify_waiters();
            return true;
        }
        false
    }

    /// The availability signal of `site` (created with its slot).
    pub async fn status(&self, site: &SiteId) -> watch::Receiver<SlotStatus> {
        self.inner.slot(site).await.status.subscribe()
    }

    /// Whether any site is upgraded past this instance's engine (its actor
    /// drained): the instance should receive no traffic any more
    /// (`/api/ready` answers `503 draining`).
    pub async fn draining(&self) -> bool {
        let slots: Vec<Arc<Slot>> = self.inner.slots.lock().await.values().cloned().collect();
        slots
            .iter()
            .any(|slot| *slot.status.borrow() == SlotStatus::Drained)
    }

    /// The handle of `site`'s actor if it is running now. Never opens the
    /// site (nor creates its slot).
    pub async fn running(&self, site: &SiteId) -> Option<SiteHandle> {
        let slot = self.inner.slots.lock().await.get(site).cloned()?;
        let st = slot.state.lock().await;
        match &st.phase {
            Phase::Running(handle) if !handle.tx.is_closed() => Some(handle.clone()),
            _ => None,
        }
    }

    /// The handles of every site whose actor is running now. Never opens a
    /// site. Ordered by site id.
    pub async fn running_sites(&self) -> Vec<SiteHandle> {
        let slots: Vec<Arc<Slot>> = self.inner.slots.lock().await.values().cloned().collect();
        let mut out = Vec::new();
        for slot in slots {
            let st = slot.state.lock().await;
            if let Phase::Running(handle) = &st.phase
                && !handle.tx.is_closed()
            {
                out.push(handle.clone());
            }
        }
        out
    }

    /// Reacts to another instance's write to `site` (the `LISTEN` task calls
    /// this for every notification, so it never waits on a site):
    /// - the site is running here: its actor is asked to apply and publish
    ///   the new events (requests coalesce, see
    ///   [`SiteHandle::request_catch_up`]);
    /// - the site is not known here (another instance created it) or sits
    ///   idle after a failed open: it is opened in the background, from the
    ///   log (a failed open is retried only on the next notification);
    /// - it is being opened or restarted, or quarantined: nothing (the open
    ///   reads the log; quarantine is released explicitly).
    pub async fn catch_up(&self, site: &SiteId) {
        self.catch_up_to(site, None).await;
    }

    /// [`SiteRegistry::catch_up`] for a write announced up to `head`: a
    /// running actor that already has `head` (its own write's notification)
    /// is left alone, with no log read.
    pub async fn catch_up_to(&self, site: &SiteId, head: Option<i64>) {
        let slot = self.inner.slots.lock().await.get(site).cloned();
        match slot {
            Some(slot) => self.catch_up_slot(slot, true, head),
            None => self.open_in_background(site.clone()),
        }
    }

    /// [`SiteRegistry::catch_up`] for every running site that is behind the
    /// database (one query for all heads; an idle slot is not retried), and
    /// a reconciliation with it: every site in it that this instance does
    /// not know yet is opened (after the `LISTEN` connection was lost or
    /// established: notifications, including a site's creation, may have
    /// been missed).
    pub async fn catch_up_all(&self) {
        match self.inner.store.site_heads().await {
            Ok(heads) => {
                for (site, head) in heads {
                    let slot = self.inner.slots.lock().await.get(&site).cloned();
                    match slot {
                        Some(slot) => self.catch_up_slot(slot, false, Some(head)),
                        None => self.open_in_background(site),
                    }
                }
            }
            Err(error) => {
                tracing::warn!(%error, "cannot read the site heads; catching every site up");
                let slots: Vec<Arc<Slot>> =
                    self.inner.slots.lock().await.values().cloned().collect();
                for slot in slots {
                    self.catch_up_slot(slot, false, None);
                }
            }
        }
    }

    fn catch_up_slot(&self, slot: Arc<Slot>, open_idle: bool, head: Option<i64>) {
        if let Ok(st) = slot.state.try_lock() {
            self.react(&slot, &st.phase, open_idle, head);
            return;
        }
        // Busy (being opened or restarted): wait for it in one task per
        // slot, however many notifications arrive meanwhile.
        if slot.catch_up_waiting.swap(true, Ordering::AcqRel) {
            return;
        }
        let registry = self.clone();
        tokio::spawn(async move {
            let st = slot.state.lock().await;
            slot.catch_up_waiting.store(false, Ordering::Release);
            // Notifications that arrived meanwhile are coalesced: ask for
            // everything, whatever head the first one announced.
            registry.react(&slot, &st.phase, open_idle, None);
        });
    }

    fn react(&self, slot: &Slot, phase: &Phase, open_idle: bool, head: Option<i64>) {
        match phase {
            Phase::Running(handle) => handle.request_catch_up_to(head),
            Phase::Idle if open_idle => self.open_in_background(slot.site.clone()),
            Phase::Idle => {}
            Phase::Restarting | Phase::Quarantined | Phase::Drained => {}
        }
    }

    /// Opens `site` in a task of its own (at most one per site at a time).
    fn open_in_background(&self, site: SiteId) {
        if self.inner.closed.load(Ordering::SeqCst) {
            return;
        }
        let first = self
            .inner
            .opening
            .lock()
            .map(|mut set| set.insert(site.clone()))
            .unwrap_or(false);
        if !first {
            return;
        }
        let registry = self.clone();
        tokio::spawn(async move {
            if let Err(error) = registry.get(&site).await {
                tracing::warn!(site = %site, %error, "cannot open a site another instance wrote");
            }
            if let Ok(mut set) = registry.inner.opening.lock() {
                set.remove(&site);
            }
        });
    }

    /// Where command times come from (also what signing tickets follow).
    pub fn event_time(&self) -> crate::actor::EventTime {
        self.inner.cfg.event_time
    }

    /// Ends every live stream (now and from now on). Called when the server
    /// begins shutting down; [`SiteRegistry::shutdown`] calls it too.
    pub fn close_streams(&self) {
        self.inner.streams_closing.send_replace(true);
    }

    /// Completes once [`SiteRegistry::close_streams`] has been called.
    pub fn streams_closing(&self) -> impl Future<Output = ()> + Send + use<> {
        let mut closing = self.inner.streams_closing.subscribe();
        async move {
            // An error means the registry is gone: end the stream too.
            let _ = closing.wait_for(|closing| *closing).await;
        }
    }

    /// Stops every actor gracefully: each finishes the requests queued
    /// before the stop and exits; handles still held by callers then answer
    /// `Stopped`. No restarts happen after this is called; returns when
    /// every actor and watcher has ended.
    pub async fn shutdown(&self) {
        self.stop_all(None).await;
    }

    /// [`SiteRegistry::shutdown`], waiting at most `limit`: returns the
    /// sites whose actors had not ended by then (they are abandoned, left
    /// to end on their own or with the process).
    pub async fn shutdown_within(&self, limit: Duration) -> Vec<SiteId> {
        self.stop_all(Instant::now().checked_add(limit)).await
    }

    async fn stop_all(&self, deadline: Option<Instant>) -> Vec<SiteId> {
        async fn until<F: Future>(deadline: Option<Instant>, f: F) -> Option<F::Output> {
            match deadline {
                Some(deadline) => tokio::time::timeout_at(deadline, f).await.ok(),
                None => Some(f.await),
            }
        }
        self.inner.closed.store(true, Ordering::SeqCst);
        self.close_streams();
        let slots: Vec<Arc<Slot>> = self.inner.slots.lock().await.values().cloned().collect();
        for slot in slots {
            let running = {
                let mut st = slot.state.lock().await;
                let phase = std::mem::replace(&mut st.phase, Phase::Idle);
                slot.changed.notify_waiters();
                match phase {
                    Phase::Running(handle) => Some(handle),
                    // Keep the quarantine visible.
                    Phase::Quarantined | Phase::Drained => {
                        st.phase = phase;
                        None
                    }
                    Phase::Idle | Phase::Restarting => None,
                }
            };
            if let Some(handle) = running {
                // Waits for channel space (until the deadline); a closed
                // channel means the actor has already ended.
                let stop = handle.tx.send(SiteRequest::Stop(StopToken::new()));
                let _ = until(deadline, stop).await;
            }
        }
        let watchers = std::mem::take(&mut *self.inner.watchers.lock().await);
        let mut abandoned = Vec::new();
        for (site, watcher) in watchers {
            if until(deadline, watcher).await.is_none() {
                abandoned.push(site);
            }
        }
        abandoned
    }
}

impl Inner {
    /// The slot of `site`, created if missing.
    async fn slot(&self, site: &SiteId) -> Arc<Slot> {
        let mut slots = self.slots.lock().await;
        slots
            .entry(site.clone())
            .or_insert_with(|| {
                let (live, _) = broadcast::channel(self.cfg.broadcast_capacity.max(1));
                Arc::new(Slot {
                    site: site.clone(),
                    live,
                    status: Arc::new(watch::Sender::new(SlotStatus::Available)),
                    state: Mutex::new(SlotState {
                        phase: Phase::Idle,
                        failures: VecDeque::new(),
                        removed: false,
                    }),
                    changed: Notify::new(),
                    catch_up_waiting: AtomicBool::new(false),
                })
            })
            .clone()
    }

    /// Drops `slot` from the map. The caller holds its state lock and has
    /// marked it removed.
    async fn forget(&self, slot: &Arc<Slot>) {
        let mut slots = self.slots.lock().await;
        if slots.get(&slot.site).is_some_and(|s| Arc::ptr_eq(s, slot)) {
            slots.remove(&slot.site);
        }
    }

    /// Spawns the actor for `service` and its watcher. The caller holds the
    /// slot's state lock. No await between spawning the actor and recording
    /// its watcher, so a cancelled caller cannot lose the watcher.
    async fn start(
        self: &Arc<Self>,
        slot: &Arc<Slot>,
        st: &mut SlotState,
        service: SiteService,
    ) -> SiteHandle {
        let mut watchers = self.watchers.lock().await;
        let (handle, join) = self.spawn(slot, st, service);
        let own = handle.tx.downgrade();
        watchers.retain(|(_, w)| !w.is_finished());
        watchers.push((
            slot.site.clone(),
            tokio::spawn(supervise(self.clone(), slot.clone(), join, own)),
        ));
        handle
    }

    fn spawn(
        &self,
        slot: &Slot,
        st: &mut SlotState,
        service: SiteService,
    ) -> (SiteHandle, JoinHandle<ActorExit>) {
        let (handle, join) = spawn_site_actor(
            service,
            self.clock.clone(),
            self.cfg.clone(),
            slot.live.clone(),
        );
        st.phase = Phase::Running(handle.clone());
        slot.changed.notify_waiters();
        // The actor drains (the site was upgraded past this instance): the
        // slot's status follows, for the streams and for readiness.
        let mut drained = handle.drained();
        let status = slot.status.clone();
        tokio::spawn(async move {
            // An error: the actor ended without draining.
            if drained.wait_for(|drained| *drained).await.is_ok() {
                status.send_replace(SlotStatus::Drained);
            }
        });
        (handle, join)
    }

    /// Puts `slot` in the terminal drained phase (the caller holds its state
    /// lock): its log needs a newer engine than this build's. Not a
    /// failure: nothing is counted toward quarantine.
    fn drain_slot(&self, slot: &Slot, st: &mut SlotState, engine: &str) {
        tracing::error!(
            site = %slot.site,
            recorded_engine = %engine,
            running_engine = permo_events::ENGINE_VERSION,
            "the site's log was recorded by a newer engine than this instance's; \
             draining it (readiness reports draining)"
        );
        st.phase = Phase::Drained;
        slot.status.send_replace(SlotStatus::Drained);
        slot.changed.notify_waiters();
    }

    /// Records one failure of `slot` (the caller holds its state lock); the
    /// fifth within the window quarantines the site. Returns whether it is
    /// now quarantined.
    fn note_failure(&self, slot: &Slot, st: &mut SlotState) -> bool {
        let now = self.clock.now();
        st.failures.retain(|t| now - *t < QUARANTINE_WINDOW);
        st.failures.push_back(now);
        if st.failures.len() < QUARANTINE_FAILURES {
            return false;
        }
        tracing::error!(site = %slot.site, failures = st.failures.len(), "site quarantined");
        st.phase = Phase::Quarantined;
        slot.status.send_replace(SlotStatus::Quarantined);
        slot.changed.notify_waiters();
        true
    }

    /// After the actor whose channel is `own` failed: back off, then reopen
    /// the site from the log. Returns the new actor, or `None` once the site
    /// is quarantined, released, taken over by someone else, or the registry
    /// is shut down. A panic while reopening counts as a failure.
    async fn restart(&self, slot: &Slot, own: &Own) -> Option<(JoinHandle<ActorExit>, Own)> {
        let mut first = true;
        loop {
            let delay = {
                let mut st = slot.state.lock().await;
                // The slot must still belong to the failed actor (first
                // round) or to this restart (later rounds).
                let ours = if first {
                    holds(&st, own)
                } else {
                    matches!(st.phase, Phase::Restarting)
                };
                first = false;
                if !ours {
                    return None;
                }
                if self.closed.load(Ordering::SeqCst) {
                    st.phase = Phase::Idle;
                    slot.changed.notify_waiters();
                    return None;
                }
                if self.note_failure(slot, &mut st) {
                    return None;
                }
                st.phase = Phase::Restarting;
                slot.changed.notify_waiters();
                backoff(st.failures.len())
            };
            tokio::time::sleep(delay).await;
            let mut st = slot.state.lock().await;
            if !matches!(st.phase, Phase::Restarting) {
                return None;
            }
            if self.closed.load(Ordering::SeqCst) {
                st.phase = Phase::Idle;
                slot.changed.notify_waiters();
                return None;
            }
            let opened = AssertUnwindSafe(SiteService::open(
                self.store.clone(),
                self.clock.clone(),
                slot.site.clone(),
            ))
            .catch_unwind()
            .await;
            match opened {
                Ok(Ok(service)) => {
                    tracing::info!(site = %slot.site, "site actor restarted from the log");
                    let (handle, join) = self.spawn(slot, &mut st, service);
                    return Some((join, handle.tx.downgrade()));
                }
                // Both count as another failure (the phase stays
                // `Restarting` for the next round).
                // Upgraded past this build meanwhile: terminal, no failure.
                Ok(Err(error)) if opened_past_this_engine(&error).is_some() => {
                    let engine = opened_past_this_engine(&error).unwrap_or_default();
                    self.drain_slot(slot, &mut st, engine);
                    return None;
                }
                Ok(Err(error)) => {
                    tracing::error!(site = %slot.site, %error, "reopening the site failed");
                }
                Err(_) => {
                    tracing::error!(site = %slot.site, "reopening the site panicked");
                }
            }
        }
    }
}

/// Identifies one actor incarnation by its channel, without keeping it open.
type Own = mpsc::WeakSender<SiteRequest>;

/// Whether the slot's running actor is the one whose channel is `own`.
fn holds(st: &SlotState, own: &Own) -> bool {
    match &st.phase {
        Phase::Running(handle) => own.upgrade().is_some_and(|tx| tx.same_channel(&handle.tx)),
        _ => false,
    }
}

/// Watches one site's actors until a clean exit, quarantine or shutdown.
async fn supervise(
    inner: Arc<Inner>,
    slot: Arc<Slot>,
    mut join: JoinHandle<ActorExit>,
    mut own: Own,
) {
    loop {
        let message = match (&mut join).await {
            Ok(ActorExit::Shutdown) => {
                // A stop the registry did not send: free the slot so the
                // next `get` reopens the site.
                let mut st = slot.state.lock().await;
                if !inner.closed.load(Ordering::SeqCst) && holds(&st, &own) {
                    tracing::warn!(site = %slot.site, "site actor stopped outside shutdown");
                    st.phase = Phase::Idle;
                    slot.changed.notify_waiters();
                }
                return;
            }
            Ok(ActorExit::Failed(message)) => message,
            Err(error) => error.to_string(),
        };
        tracing::error!(site = %slot.site, %message, "site actor failed; restarting from the log");
        match inner.restart(&slot, &own).await {
            Some((next, next_own)) => {
                join = next;
                own = next_own;
            }
            None => return,
        }
    }
}

/// 100 ms after the first failure, doubling, capped at 10 s.
fn backoff(failures: usize) -> Duration {
    let doublings = u32::try_from(failures.saturating_sub(1))
        .unwrap_or(u32::MAX)
        .min(16);
    RESTART_BACKOFF
        .checked_mul(1 << doublings)
        .map_or(MAX_RESTART_BACKOFF, |d| d.min(MAX_RESTART_BACKOFF))
}

/// The recorded engine, when opening the site failed because its log names
/// an engine *newer than this build's* (a `SiteCreated` or an
/// `EngineUpgraded` by a newer build): the same "past this engine" as the
/// running actor's drain (`ServiceError::Upgraded`). A corrupt, made-up,
/// unparseable or older version is not that: it stays a loud open error
/// and never takes the instance out of rotation.
///
/// Assumption: the newer build's events still decode under this schema (an
/// event with fields this build does not know fails as a chain error, not
/// as this, and stays a refusal).
fn opened_past_this_engine(e: &ServiceError) -> Option<&str> {
    match e {
        ServiceError::Replay(permo_events::ReplayError::UnknownEngine { recorded })
            if permo_events::engine_newer_than_running(recorded) =>
        {
            Some(recorded)
        }
        _ => None,
    }
}

pub(crate) fn is_unknown_site(e: &ServiceError) -> bool {
    matches!(
        e,
        ServiceError::Chain(ChainError::Empty)
            | ServiceError::Chain(ChainError::Store(StoreError::SiteNotFound))
            | ServiceError::Store(StoreError::SiteNotFound)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_and_caps() {
        let ms = |n| backoff(n).as_millis();
        assert_eq!(
            [ms(1), ms(2), ms(3), ms(4), ms(5)],
            [100, 200, 400, 800, 1600]
        );
        assert_eq!(ms(8), 10_000);
        assert_eq!(ms(usize::MAX), 10_000);
    }

    async fn demo_registry(pool: sqlx::PgPool) -> (SiteRegistry, SiteHandle) {
        let at = chrono::DateTime::parse_from_rfc3339("2026-11-23T06:00:00Z")
            .unwrap()
            .to_utc();
        sqlx::query(
            "INSERT INTO actors (actor_id, display_name, created_at) VALUES ('root', 'root', $1)",
        )
        .bind(at)
        .execute(&pool)
        .await
        .unwrap();
        let store = Store::from_pool(pool);
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        let pin = store
            .publish_pack(
                &permo_pack::read_pack_sources(std::path::Path::new(&format!(
                    "{root}/packs/facility-maintenance"
                )))
                .unwrap(),
                at,
            )
            .await
            .unwrap();
        let clock = Arc::new(permo_core::ManualClock::new(at));
        let registry = SiteRegistry::new(store, clock, ActorConfig::default());
        let handle = registry
            .create_site(
                SiteId::new("demo"),
                std::fs::read_to_string(format!("{root}/scenarios/sites/demo-building.toml"))
                    .unwrap(),
                std::fs::read_to_string(format!("{root}/packs/_vocabulary/hazards.toml")).unwrap(),
                vec![pin],
                vec![ActorId::new("root")],
            )
            .await
            .unwrap();
        (registry, handle)
    }

    /// A `Stop` the registry did not send leaves the slot reusable: the next
    /// `get` reopens the site instead of waiting forever.
    #[sqlx::test(migrations = "../permo-store/migrations")]
    async fn stray_stop_does_not_wedge_the_slot(pool: sqlx::PgPool) {
        let (registry, handle) = demo_registry(pool).await;
        handle
            .tx
            .send(SiteRequest::Stop(StopToken::new()))
            .await
            .unwrap();
        let reopened = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let h = registry.get(&SiteId::new("demo")).await.unwrap();
                if !h.tx.same_channel(&handle.tx) {
                    return h;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("get wedged after a stray Stop");
        assert_eq!(reopened.snapshot().await.unwrap().seq, 1);
        registry.shutdown().await;
    }
}
