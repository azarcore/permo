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
//!    log page by page; without it the stream starts live at the head seen
//!    right after subscribing.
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
//! (new streams are refused with `503` until the site is released). A
//! store failure mid-stream also ends the stream (logged). On **any**
//! disconnect the client reconnects with `from=<last received id>`, which
//! loses nothing; the `Last-Event-ID` header is not honoured.
//!
//! Authentication is the `Authorization` header only (a token in the URL
//! would end up in logs). Read access (at least one role at the site) is
//! checked when the stream is opened, i.e. on every reconnect; a role
//! revoked while a stream is open does not end that stream (Plan 3b).
//! Streams end when the server begins shutting down.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use futures::stream::{self, Stream, StreamExt};
use permo_core::SiteId;
use permo_events::{EventBody, decode};
use permo_store::Store;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::watch;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::wrappers::errors::BroadcastStreamRecvError;

use crate::actor::LiveEvent;
use crate::auth::Authenticated;
use crate::error::ApiError;
use crate::registry::SlotStatus;
use crate::routes::{ApiQuery, AppState, readable};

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
    Authenticated(principal): Authenticated,
    Path(site): Path<SiteId>,
    ApiQuery(query): ApiQuery<StreamQuery>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiError> {
    if query.from.is_some_and(|from| from < 0) {
        return Err(ApiError::InvalidInput("from must be >= 0".into()));
    }
    // Subscribe first: everything recorded from here on is broadcast to us.
    let live = state.registry.get(&site).await?.subscribe();
    let status = state.registry.status(&site).await;
    let snapshot = readable(&state, &site, &principal).await?;
    let (last_sent, replaying) = match query.from {
        None => (snapshot.seq, false),
        Some(from) if from > snapshot.seq => {
            return Err(ApiError::InvalidInput(format!(
                "from is beyond the last recorded event ({})",
                snapshot.seq
            )));
        }
        Some(from) => (from, true),
    };
    let feed = Feed {
        store: state.store.clone(),
        site,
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

/// The state of one stream.
struct Feed {
    store: Store,
    site: SiteId,
    live: BroadcastStream<LiveEvent>,
    /// The site's availability: the stream ends when it is quarantined.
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
        let quarantined = async {
            let signalled = status
                .wait_for(|s| *s == SlotStatus::Quarantined)
                .await
                .is_ok();
            if !signalled {
                // The slot is gone (never for a running site): no signal.
                std::future::pending::<()>().await;
            }
        };
        let next = tokio::select! {
            biased;
            () = quarantined => {
                let data = json!({"reason": "quarantined", "last_seq": self.last_sent});
                self.queue
                    .push_back(Event::default().event("unavailable").data(data.to_string()));
                self.done = true;
                return Ok(());
            }
            next = self.live.next() => next,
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
        let count = page.len();
        for stored in page {
            if stored.seq != self.last_sent.saturating_add(1) {
                return Err(format!("stored event {} out of sequence", stored.seq));
            }
            let body = decode(&stored.payload)
                .map_err(|e| format!("event {} undecodable: {e}", stored.seq))?;
            self.push(stored.seq, &body)?;
        }
        Ok(count)
    }

    fn push(&mut self, seq: i64, body: &EventBody) -> Result<(), String> {
        let event = Event::default()
            .id(seq.to_string())
            .event(body.kind())
            .json_data(body)
            .map_err(|e| format!("event {seq} serialization: {e}"))?;
        self.queue.push_back(event);
        self.last_sent = seq;
        Ok(())
    }

    /// Queues the `resync` event and ends the feed.
    fn resync(&mut self, missed: u64) {
        let data = json!({"missed": missed, "last_seq": self.last_sent});
        self.queue
            .push_back(Event::default().event("resync").data(data.to_string()));
        self.done = true;
    }
}
