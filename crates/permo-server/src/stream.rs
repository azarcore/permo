//! `GET /api/sites/{site}/stream?from=<seq>`: the resumable live event
//! stream (server-sent events).
//!
//! Each event is `id: <seq>`, `event: <kind>`, `data: <EventBody JSON>`; a
//! keep-alive comment goes out every 15 s.
//!
//! Delivery is gap-free and duplicate-free:
//! 1. The handler subscribes to the site's live broadcast **before** it
//!    reads anything, so every event recorded afterwards reaches the
//!    subscription.
//! 2. With `from`, the stored events with `seq > from` are replayed from the
//!    log page by page (an instance that is behind `from` catches up from
//!    the log first; `from` beyond the log is `422`); without it the stream
//!    starts live at the head seen right after subscribing.
//!    The live broadcast carries the events of **every** instance, each once
//!    and in seq order (the site's actor publishes what it catches up before
//!    its own event, see [`crate::actor`]).
//! 3. Live events with `seq` ≤ the last one sent are dropped (they were
//!    replayed — the seam). A live event further ahead than the next seq
//!    (an event recorded but never broadcast, e.g. when an actor failed
//!    between commit and publish) is preceded by the missing events, read
//!    from the log.
//!
//! A subscriber that falls behind the broadcast buffer (`Lagged(n)`) gets
//! `event: resync` with `data: {"missed": n, "last_seq": <last sent>}` and
//! the stream closes; it is never silently skipped forward. The client
//! reconnects with `from=<last_seq>`. When the site is quarantined, an open
//! stream gets `event: unavailable` with
//! `data: {"reason": "quarantined", "last_seq": <last sent>}` and closes
//! (new streams are refused with `503` until the site is released). When the
//! site is upgraded past this instance's engine, an open stream gets
//! `event: unavailable` with `data: {"reason": "upgraded", "last_seq": <last
//! sent>}` and closes; new streams are refused with `503 upgraded`. A
//! store failure mid-stream also ends the stream (logged). On **any**
//! disconnect the client reconnects with `from=<last received id>`, which
//! loses nothing; the `Last-Event-ID` header is not honoured.
//!
//! Authentication is the `Authorization` header only (a token in the URL
//! would end up in logs). Read access (at least one role at the site) is
//! checked when the stream is opened, i.e. on every reconnect, and the
//! stream closes when access is lost (SR-SRV-010):
//! - after delivering a `role_revoked` event naming the subscriber (live,
//!   replayed or gap-filled), a fresh snapshot is checked; holding no role
//!   at the site any more → `event: revoked` with
//!   `data: {"last_seq": <last sent>}`, then the end;
//! - every `stream_reauth_interval` (default 15 s) the stream's token is
//!   authenticated again; when it no longer authenticates (revoked token,
//!   disabled account, erased actor) → `event: revoked`, then the end.
//!
//! Both checks fail closed: when the snapshot or the store cannot answer,
//! the stream gets `event: unavailable` with
//! `data: {"reason": "auth_check_failed", "last_seq": <last sent>}` and
//! closes. The plaintext token is kept only in memory for these checks and
//! never logged. Streams end when the server begins shutting down.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use futures::stream::{self, Stream, StreamExt};
use permo_core::{ActorId, SiteId};
use permo_events::{EventBody, decode};
use permo_store::Store;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::watch;
use tokio::time::{Interval, MissedTickBehavior};
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::wrappers::errors::BroadcastStreamRecvError;

use crate::actor::LiveEvent;
use crate::auth::AuthenticatedToken;
use crate::error::ApiError;
use crate::registry::{SiteRegistry, SlotStatus};
use crate::routes::{ApiQuery, AppState, MinSeq, readable_at};
use crate::views::event_json;

/// Interval of the keep-alive comment.
const KEEP_ALIVE: Duration = Duration::from_secs(15);
/// Stored events read per page while replaying or filling a gap.
const PAGE: i64 = 500;

/// `GET /stream` query.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamQuery {
    /// Replay the stored events with `seq > from` first.
    pub from: Option<i64>,
}

/// `GET /api/sites/{site}/stream`.
pub async fn stream(
    State(state): State<AppState>,
    AuthenticatedToken { principal, token }: AuthenticatedToken,
    Path(site): Path<SiteId>,
    ApiQuery(query): ApiQuery<StreamQuery>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiError> {
    if query.from.is_some_and(|from| from < 0) {
        return Err(ApiError::InvalidInput("from must be >= 0".into()));
    }
    // Subscribe first: everything recorded from here on is broadcast to us.
    let live = state.registry.get(&site).await?.subscribe();
    let status = state.registry.status(&site).await;
    // A `from` this instance has not seen yet (the client read it from
    // another instance) makes the actor catch up from the log first; `422`
    // when the log does not reach it either.
    let snapshot = readable_at(&state, &site, &principal, MinSeq(query.from)).await?;
    let (last_sent, replaying) = match query.from {
        None => (snapshot.seq, false),
        Some(from) => (from, true),
    };
    let period = state.config.stream_reauth_interval;
    let mut reauth = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
    reauth.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let feed = Feed {
        store: state.store.clone(),
        registry: state.registry.clone(),
        site,
        actor: principal.actor,
        token,
        reauth,
        check_roles: false,
        live: BroadcastStream::new(live),
        status,
        last_sent,
        replaying,
        held: None,
        queue: VecDeque::new(),
        done: false,
    };
    let events = stream::unfold(feed, |mut feed| async move {
        let event = feed.next().await?;
        Some((Ok(event), feed))
    })
    .take_until(state.registry.streams_closing());
    Ok(Sse::new(events).keep_alive(KeepAlive::new().interval(KEEP_ALIVE)))
}

/// What woke a live feed.
enum Wake {
    /// The site's slot left `Available`: quarantined or drained.
    Unavailable(SlotStatus),
    Reauth,
    /// Boxed: a live event is much larger than the other variants.
    Live(Box<Option<Result<LiveEvent, BroadcastStreamRecvError>>>),
}

/// The state of one stream. Not `Debug`: it holds the plaintext token.
struct Feed {
    store: Store,
    registry: SiteRegistry,
    site: SiteId,
    /// The subscriber.
    actor: ActorId,
    /// The subscriber's plaintext token, re-authenticated on `reauth`.
    /// Never logged.
    token: String,
    /// Ticks every `stream_reauth_interval`.
    reauth: Interval,
    /// A `role_revoked` naming the subscriber was queued: check its roles
    /// before anything further is queued.
    check_roles: bool,
    live: BroadcastStream<LiveEvent>,
    /// The site's availability: the stream ends when it is quarantined or
    /// drained (upgraded past this instance).
    status: watch::Receiver<SlotStatus>,
    /// Seq of the last event queued for sending.
    last_sent: i64,
    /// Still replaying stored events after `from`.
    replaying: bool,
    /// A live event waiting for the gap before it to be filled.
    held: Option<LiveEvent>,
    /// Events ready to send (at most one page).
    queue: VecDeque<Event>,
    /// Nothing follows the queued events.
    done: bool,
}

impl Feed {
    /// The next event to send; `None` ends the stream.
    async fn next(&mut self) -> Option<Event> {
        loop {
            if let Some(event) = self.queue.pop_front() {
                return Some(event);
            }
            if self.done {
                return None;
            }
            if let Err(error) = self.step().await {
                tracing::warn!(site = %self.site, %error, "live stream ended");
                self.done = true;
            }
        }
    }

    /// Queues the next events, or marks the feed done.
    async fn step(&mut self) -> Result<(), String> {
        if self.check_roles {
            self.check_roles = false;
            let member = match self.registry.get(&self.site).await {
                Ok(handle) => handle
                    .snapshot()
                    .await
                    .map(|s| !s.state.roles.roles_of(&self.actor).is_empty())
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            match member {
                Ok(true) => {}
                Ok(false) => self.revoked(),
                Err(error) => {
                    tracing::warn!(site = %self.site, %error, "live stream role check failed");
                    self.auth_check_failed();
                }
            }
            return Ok(());
        }
        if self.replaying {
            if self.fill(i64::MAX).await? == 0 {
                self.replaying = false;
            }
            return Ok(());
        }
        if let Some(held) = self.held.take() {
            let before = held.seq.saturating_sub(1);
            if self.last_sent < before {
                if self.fill(before).await? == 0 {
                    // The log does not have them either: never skip.
                    let missed = before.saturating_sub(self.last_sent);
                    self.resync(u64::try_from(missed).unwrap_or(u64::MAX));
                } else {
                    self.held = Some(held);
                }
                return Ok(());
            }
            return self.push(held.seq, &held.body);
        }
        let status = &mut self.status;
        let unavailable = async {
            let signalled = status
                .wait_for(|s| *s != SlotStatus::Available)
                .await
                .map(|s| *s);
            match signalled {
                Ok(s) => s,
                // The slot is gone (never for a running site): no signal.
                Err(_) => std::future::pending::<SlotStatus>().await,
            }
        };
        let wake = tokio::select! {
            biased;
            s = unavailable => Wake::Unavailable(s),
            _ = self.reauth.tick() => Wake::Reauth,
            next = self.live.next() => Wake::Live(Box::new(next)),
        };
        let next = match wake {
            Wake::Unavailable(status) => {
                // `Available` never wakes this (the wait is for anything else).
                let reason = match status {
                    SlotStatus::Drained => "upgraded",
                    SlotStatus::Quarantined => "quarantined",
                    SlotStatus::Available => return Ok(()),
                };
                let data = json!({"reason": reason, "last_seq": self.last_sent});
                self.queue
                    .push_back(Event::default().event("unavailable").data(data.to_string()));
                self.done = true;
                return Ok(());
            }
            Wake::Reauth => {
                match self.store.authenticate_token(&self.token).await {
                    Ok(Some(principal)) if principal.actor == self.actor => {}
                    Ok(_) => self.revoked(),
                    Err(error) => {
                        tracing::warn!(site = %self.site, %error, "live stream re-authentication failed");
                        self.auth_check_failed();
                    }
                }
                return Ok(());
            }
            Wake::Live(next) => *next,
        };
        match next {
            // The site's broadcast sender is gone: nothing more will come.
            None => self.done = true,
            Some(Err(BroadcastStreamRecvError::Lagged(missed))) => self.resync(missed),
            Some(Ok(event)) => {
                if event.seq == self.last_sent.saturating_add(1) {
                    self.push(event.seq, &event.body)?;
                } else if event.seq > self.last_sent {
                    self.held = Some(event);
                }
                // Otherwise already sent (replayed): the seam.
            }
        }
        Ok(())
    }

    /// Queues one page of stored events after `last_sent`, up to `until`;
    /// returns how many.
    async fn fill(&mut self, until: i64) -> Result<usize, String> {
        let limit = PAGE.min(until.saturating_sub(self.last_sent));
        let page = self
            .store
            .read_events_page(&self.site, self.last_sent.saturating_add(1), limit)
            .await
            .map_err(|e| format!("reading events: {e}"))?;
        let mut count = 0;
        for stored in page {
            if stored.seq != self.last_sent.saturating_add(1) {
                return Err(format!("stored event {} out of sequence", stored.seq));
            }
            let body = decode(&stored.payload)
                .map_err(|e| format!("event {} undecodable: {e}", stored.seq))?;
            self.push(stored.seq, &body)?;
            count += 1;
            if self.check_roles {
                // Nothing after the revocation is queued before the check;
                // the rest of the page is read again if access remains.
                break;
            }
        }
        Ok(count)
    }

    fn push(&mut self, seq: i64, body: &EventBody) -> Result<(), String> {
        let data = event_json(body).map_err(|e| format!("event {seq} serialization: {e}"))?;
        let event = Event::default()
            .id(seq.to_string())
            .event(body.kind())
            .data(data.to_string());
        self.queue.push_back(event);
        self.last_sent = seq;
        if let EventBody::RoleRevoked { actor, .. } = body
            && actor.as_str() == self.actor.as_str()
        {
            self.check_roles = true;
        }
        Ok(())
    }

    /// Queues the `revoked` event and ends the feed.
    fn revoked(&mut self) {
        let data = json!({"last_seq": self.last_sent});
        self.queue
            .push_back(Event::default().event("revoked").data(data.to_string()));
        self.done = true;
    }

    /// Queues `unavailable` (`auth_check_failed`) and ends the feed: an
    /// access check that cannot be answered fails closed.
    fn auth_check_failed(&mut self) {
        let data = json!({"reason": "auth_check_failed", "last_seq": self.last_sent});
        self.queue
            .push_back(Event::default().event("unavailable").data(data.to_string()));
        self.done = true;
    }

    /// Queues the `resync` event and ends the feed.
    fn resync(&mut self, missed: u64) {
        let data = json!({"missed": missed, "last_seq": self.last_sent});
        self.queue
            .push_back(Event::default().event("resync").data(data.to_string()));
        self.done = true;
    }
}
