//! The `LISTEN` task: learns of other instances' writes.
//!
//! One dedicated PostgreSQL connection (a direct one: never through a
//! transaction-pooling proxy; see `listen_database_url`) listens on
//! [`EVENTS_CHANNEL`]. Every writer sends `NOTIFY` with `<site> <head>` when
//! it commits events; each notification asks the registry to catch that
//! site's actor up ([`SiteRegistry::catch_up`], a no-op for a site not open
//! here), which applies the new events and publishes them to the site's live
//! streams.
//!
//! Notifications are best effort: none is delivered while the connection is
//! down. Whenever the connection is (re)established — including the first
//! time — every open site catches up ([`SiteRegistry::catch_up_all`]), so
//! nothing recorded in the meantime is lost. Reconnecting backs off from
//! 100 ms, doubling to 10 s. The task ends when [`Listener::stop`] is
//! called. Other backstops: every write and tick catches up under the site
//! lock, and live streams fill gaps from the log.

use std::time::Duration;

use permo_store::{EVENTS_CHANNEL, parse_notification};
use sqlx::postgres::PgListener;
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;

use crate::instance::wait_stop;
use crate::registry::SiteRegistry;

const MIN_BACKOFF: Duration = Duration::from_millis(100);
const MAX_BACKOFF: Duration = Duration::from_secs(10);
/// Longest a connection attempt may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// A running `LISTEN` task.
pub struct Listener {
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl Listener {
    /// Starts the task listening on `url`. The returned receiver completes
    /// when the first connection attempt has finished (connected, or failed
    /// and being retried), so a caller can order startup around it.
    pub fn start(url: String, registry: SiteRegistry) -> (Listener, oneshot::Receiver<()>) {
        let (stop, stopped) = watch::channel(false);
        let (ready_tx, ready_rx) = oneshot::channel();
        let task = tokio::spawn(run(url, registry, stopped, ready_tx));
        (Listener { stop, task }, ready_rx)
    }

    /// Stops the task and waits for it to end.
    pub async fn stop(self) {
        self.stop.send_replace(true);
        let _ = self.task.await;
    }
}

async fn connect(url: &str) -> Result<PgListener, String> {
    let attempt = async {
        let mut listener = PgListener::connect(url).await?;
        listener.listen(EVENTS_CHANNEL).await?;
        Ok::<_, sqlx::Error>(listener)
    };
    match tokio::time::timeout(CONNECT_TIMEOUT, attempt).await {
        Ok(Ok(listener)) => Ok(listener),
        // The URL (it may hold a password) is never printed.
        Ok(Err(error)) => Err(error.to_string()),
        Err(_) => Err("timed out".to_string()),
    }
}

async fn run(
    url: String,
    registry: SiteRegistry,
    mut stop: watch::Receiver<bool>,
    ready: oneshot::Sender<()>,
) {
    let mut ready = Some(ready);
    let mut backoff = MIN_BACKOFF;
    loop {
        let connected = tokio::select! {
            () = wait_stop(&mut stop) => return,
            connected = connect(&url) => connected,
        };
        let mut listener = match connected {
            Ok(listener) => listener,
            Err(error) => {
                tracing::warn!(%error, ?backoff, "cannot listen for other instances' writes; retrying");
                if let Some(ready) = ready.take() {
                    let _ = ready.send(());
                }
                tokio::select! {
                    () = wait_stop(&mut stop) => return,
                    () = tokio::time::sleep(backoff) => {}
                }
                backoff = backoff.saturating_mul(2).min(MAX_BACKOFF);
                continue;
            }
        };
        backoff = MIN_BACKOFF;
        tracing::info!("listening for other instances' writes");
        // Anything recorded while no connection was up (or before the first
        // one) is read now.
        registry.catch_up_all().await;
        if let Some(ready) = ready.take() {
            let _ = ready.send(());
        }
        loop {
            let next = tokio::select! {
                () = wait_stop(&mut stop) => return,
                next = listener.try_recv() => next,
            };
            match next {
                Ok(Some(notification)) => match parse_notification(notification.payload()) {
                    Some((site, head)) => registry.catch_up_to(&site, Some(head)).await,
                    None => {
                        // Unparsable: any site may have changed.
                        tracing::warn!("unparsable events notification; catching every site up");
                        registry.catch_up_all().await;
                    }
                },
                Ok(None) => {
                    tracing::warn!("the listen connection was lost; reconnecting");
                    break;
                }
                Err(error) => {
                    tracing::warn!(%error, "the listen connection failed; reconnecting");
                    break;
                }
            }
        }
        // The old connection is dropped here; the next round reconnects
        // after a short pause (failed attempts back off further).
        tokio::select! {
            () = wait_stop(&mut stop) => return,
            () = tokio::time::sleep(MIN_BACKOFF) => {}
        }
    }
}
