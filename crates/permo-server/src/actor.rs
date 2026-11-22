//! The single-writer site actor.
//!
//! Each open site is owned by exactly one actor task: the only code that
//! calls [`SiteService::execute`] for that site. Requests arrive over a
//! bounded channel and are processed strictly one at a time, in order; the
//! actor stamps every command with the server clock
//! (`truncate_micros(clock.now())`) — callers never choose the time.
//!
//! Every recorded event is published to the site's live broadcast channel.
//! An interval drives `Command::Tick`; a tick that changed nothing is
//! neither recorded nor published ([`SiteService::execute_tick`]).
//!
//! Each request (and each tick) runs inside `catch_unwind`: a panic answers
//! the caller `ActorError::Stopped` and ends the actor with
//! `ActorExit::Failed` — its in-memory state may be inconsistent, so it is
//! never reused; the supervisor reopens the site from the log. The command
//! channel is closed before the panicked caller is answered.

use std::any::Any;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;

use futures::FutureExt;
use permo_core::{ActorId, Clock, SiteId};
use permo_events::{Command, CommandEnvelope, EventBody, SiteState, truncate_micros};
use permo_service::{ServiceError, SiteService};
use tokio::sync::{broadcast, mpsc, oneshot};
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
        reply: oneshot::Sender<Result<Recorded, ActorError>>,
    },
    /// A copy of the current state.
    Snapshot {
        reply: oneshot::Sender<SiteSnapshot>,
    },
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookAction {
    Proceed,
    /// Sleep this long, then execute.
    Delay(Duration),
    /// Panic inside the actor's unwind boundary.
    Panic,
}

/// **Test-only** hook, called with each `Execute` command before it runs.
pub type Hook = Arc<dyn Fn(&Command) -> HookAction + Send + Sync>;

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
}

impl Default for ActorConfig {
    fn default() -> ActorConfig {
        ActorConfig {
            channel_capacity: 256,
            broadcast_capacity: 1024,
            tick_interval: Duration::from_secs(30),
            hook: None,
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
}

impl SiteHandle {
    /// Executes `command` as `actor`. Never waits for channel space: a full
    /// channel answers `Busy`. The reply is awaited at most 5 s (`Timeout`;
    /// the command may still execute). Dropping the returned future does not
    /// cancel a command already queued.
    pub async fn execute(
        &self,
        actor: Option<ActorId>,
        command: Command,
    ) -> Result<Recorded, HandleError> {
        let (reply, rx) = oneshot::channel();
        self.send(SiteRequest::Execute {
            actor,
            command,
            reply,
        })?;
        Self::wait(rx).await?.map_err(HandleError::Actor)
    }

    /// A copy of the site state after every request queued before it.
    pub async fn snapshot(&self) -> Result<SiteSnapshot, HandleError> {
        let (reply, rx) = oneshot::channel();
        self.send(SiteRequest::Snapshot { reply })?;
        Self::wait(rx).await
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
    // Created here, not in the task, so the first tick is due one period
    // after spawning (not after the task first runs).
    let mut ticker = tokio::time::interval_at(Instant::now() + period, period);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let handle = SiteHandle {
        site: service.site().clone(),
        tx,
        live: live.clone(),
    };
    let actor = Actor {
        service,
        clock,
        live,
        hook: cfg.hook,
    };
    let join = tokio::spawn(actor.run(rx, ticker));
    (handle, join)
}

struct Actor {
    service: SiteService,
    clock: Arc<dyn Clock>,
    live: broadcast::Sender<LiveEvent>,
    hook: Option<Hook>,
}

impl Actor {
    async fn run(
        mut self,
        mut rx: mpsc::Receiver<SiteRequest>,
        mut ticker: tokio::time::Interval,
    ) -> ActorExit {
        loop {
            // Unbiased: neither a request flood nor ticks starve the other.
            let step = tokio::select! {
                request = rx.recv() => match request {
                    None | Some(SiteRequest::Stop(_)) => return ActorExit::Shutdown,
                    Some(request) => self.handle(request, &mut rx).await,
                },
                _ = ticker.tick() => self.tick().await,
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
        match request {
            SiteRequest::Execute {
                actor,
                command,
                reply,
            } => {
                let outcome = AssertUnwindSafe(self.execute(actor, command))
                    .catch_unwind()
                    .await;
                match outcome {
                    Ok(result) => {
                        // The caller may have gone away; the command is
                        // recorded regardless.
                        let _ = reply.send(result.map_err(ActorError::Service));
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
            SiteRequest::Snapshot { reply } => {
                let snapshot = std::panic::catch_unwind(AssertUnwindSafe(|| SiteSnapshot {
                    seq: self.service.state().seq,
                    state: self.service.state().clone(),
                }));
                match snapshot {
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
            // Handled by `run`.
            SiteRequest::Stop(_) => Ok(()),
        }
    }

    async fn execute(
        &mut self,
        actor: Option<ActorId>,
        command: Command,
    ) -> Result<Recorded, ServiceError> {
        if let Some(hook) = &self.hook {
            match hook(&command) {
                HookAction::Proceed => {}
                HookAction::Delay(d) => tokio::time::sleep(d).await,
                // Test-only (the hook is `None` in production): simulates a
                // bug inside command execution, within the unwind boundary.
                #[allow(clippy::panic)]
                HookAction::Panic => std::panic::panic_any("site actor test hook panic"),
            }
        }
        let env = CommandEnvelope {
            actor,
            now: truncate_micros(self.clock.now()),
            command,
        };
        let body = match self.service.execute(env.clone()).await {
            // Cannot happen with a single writer; the service has reloaded,
            // so retry once.
            Err(ServiceError::Conflict) => self.service.execute(env).await?,
            result => result?,
        };
        Ok(self.publish(body))
    }

    /// Runs one tick; only a tick that changed something is recorded and
    /// published. Errors are logged; `Err` (a panic message) ends the actor.
    async fn tick(&mut self) -> Result<(), String> {
        let now = truncate_micros(self.clock.now());
        let outcome = AssertUnwindSafe(self.service.execute_tick(now))
            .catch_unwind()
            .await
            .map_err(|payload| panic_message(payload.as_ref()))?;
        match outcome {
            Ok(Some(body)) => {
                self.publish(body);
            }
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(site = %self.service.site(), %error, "tick failed");
            }
        }
        Ok(())
    }

    /// Publishes a just-recorded event (no subscribers is fine).
    fn publish(&self, body: EventBody) -> Recorded {
        let seq = self.service.state().seq;
        let _ = self.live.send(LiveEvent {
            site: self.service.site().clone(),
            seq,
            body: body.clone(),
        });
        Recorded { seq, body }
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
