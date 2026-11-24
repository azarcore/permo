//! The lifecycle of one server instance among several sharing a database:
//! its identity, the clock and engine-version checks that gate startup, and
//! the heartbeat that tells the others it is alive.
//!
//! Recorded time never depends on an instance's clock (it comes from the
//! database inside the site's locked write). The instance clock still
//! decides token and signing-ticket expiry, throttle windows and quarantine
//! windows, so an instance whose clock is more than 30 s from the
//! database's refuses to start (SR-SRV-016), and warns above 2 s; the check
//! repeats hourly and then only warns.
//!
//! Instances of different engine versions never run together: a starting
//! instance refuses when a live peer (seen within 30 s) runs another
//! version. Upgrades are "stop every instance, then start".

use std::sync::Arc;
use std::time::Duration;

use anyhow::bail;
use chrono::TimeDelta;
use permo_core::Clock;
use permo_events::ENGINE_VERSION;
use permo_store::{Store, StoreError};
use rand::TryRngCore;
use rand::rngs::OsRng;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior};

/// How often an instance refreshes its row in the `instances` table.
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(10);
/// A peer seen within this many seconds is alive.
pub const LIVE_WITHIN_SECS: i64 = 30;
/// How often the clock check repeats while running.
pub const CLOCK_CHECK_INTERVAL: Duration = Duration::from_secs(3600);
/// Skew above which the clock check warns.
pub const CLOCK_WARN: TimeDelta = TimeDelta::seconds(2);
/// Skew above which an instance refuses to start.
pub const CLOCK_REFUSE: TimeDelta = TimeDelta::seconds(30);

/// What the clock check says about a skew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skew {
    Fine,
    /// More than 2 s.
    Warn,
    /// More than 30 s.
    Refuse,
}

/// Classifies `skew` (the instance clock minus the database clock).
pub fn judge_skew(skew: TimeDelta) -> Skew {
    let skew = skew.abs();
    if skew > CLOCK_REFUSE {
        Skew::Refuse
    } else if skew > CLOCK_WARN {
        Skew::Warn
    } else {
        Skew::Fine
    }
}

/// How far `clock` runs ahead of the database clock (negative: behind),
/// measured around one round trip.
pub async fn clock_skew(store: &Store, clock: &dyn Clock) -> Result<TimeDelta, StoreError> {
    let before = clock.now();
    let database = store.db_now().await?;
    let after = clock.now();
    let local = before + (after - before) / 2;
    Ok(local - database)
}

/// The startup clock check: `Err` when the skew is above 30 s, a warning
/// above 2 s.
pub async fn check_clock_at_startup(store: &Store, clock: &dyn Clock) -> anyhow::Result<()> {
    let skew = clock_skew(store, clock).await?;
    match judge_skew(skew) {
        Skew::Fine => Ok(()),
        Skew::Warn => {
            tracing::warn!(
                skew_ms = skew.num_milliseconds(),
                "this instance's clock differs from the database's"
            );
            Ok(())
        }
        Skew::Refuse => bail!(
            "this instance's clock differs from the database's by {} s (limit 30 s); \
             fix the clock (NTP) before starting: token, ticket and throttle times depend on it",
            skew.num_seconds()
        ),
    }
}

/// Registers this instance, atomically with the engine-version check:
/// refuses when a live peer runs another engine version.
pub async fn register_checked(store: &Store, instance: &str) -> anyhow::Result<()> {
    if let Some(peer) = store
        .register_instance_if_compatible(instance, ENGINE_VERSION, LIVE_WITHIN_SECS)
        .await?
    {
        bail!(
            "instance {} runs engine version {}, this build runs {ENGINE_VERSION}; \
             instances of different engine versions never run together: \
             stop every instance, then start them all on one version",
            peer.instance,
            peer.engine_version
        );
    }
    Ok(())
}

/// A fresh instance id: 16 random hex characters (from the OS), then the
/// host name.
pub fn new_instance_id() -> anyhow::Result<String> {
    let mut bytes = [0u8; 8];
    OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|e| anyhow::anyhow!("os rng: {e}"))?;
    let random: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("{random}-{}", hostname()))
}

/// The host name from the environment or the OS's files; `unknown` when none
/// is found. Reduced to a short identifier-safe string.
fn hostname() -> String {
    let raw = ["HOSTNAME", "HOST"]
        .iter()
        .find_map(|var| std::env::var(var).ok().filter(|v| !v.trim().is_empty()))
        .or_else(|| {
            ["/proc/sys/kernel/hostname", "/etc/hostname"]
                .iter()
                .find_map(|path| {
                    std::fs::read_to_string(path)
                        .ok()
                        .filter(|v| !v.trim().is_empty())
                })
        })
        .unwrap_or_else(|| "unknown".to_string());
    raw.trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(63)
        .collect()
}

/// Completes when `stop` turns `true` or its sender is gone.
pub(crate) async fn wait_stop(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|stopped| *stopped).await;
}

/// Registers this instance and runs its background upkeep: the heartbeat
/// every 10 s and, with `clock_check`, the hourly clock check (warning
/// only). Stops when `stop` turns `true` (or its sender is dropped).
pub fn spawn_upkeep(
    store: Store,
    clock: Arc<dyn Clock>,
    instance: String,
    clock_check: bool,
    mut stop: watch::Receiver<bool>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut heartbeat =
            tokio::time::interval_at(Instant::now() + HEARTBEAT_INTERVAL, HEARTBEAT_INTERVAL);
        heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut hourly =
            tokio::time::interval_at(Instant::now() + CLOCK_CHECK_INTERVAL, CLOCK_CHECK_INTERVAL);
        hourly.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                () = wait_stop(&mut stop) => return,
                _ = heartbeat.tick() => {
                    if let Err(error) = store.heartbeat_instance(&instance).await {
                        tracing::warn!(%error, "instance heartbeat failed");
                    }
                }
                _ = hourly.tick(), if clock_check => {
                    match clock_skew(&store, clock.as_ref()).await {
                        Ok(skew) if judge_skew(skew) != Skew::Fine => {
                            tracing::warn!(
                                skew_ms = skew.num_milliseconds(),
                                "this instance's clock differs from the database's"
                            );
                        }
                        Ok(_) => {}
                        Err(error) => tracing::warn!(%error, "clock check failed"),
                    }
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skew_thresholds() {
        let secs = |n: i64| TimeDelta::seconds(n);
        assert_eq!(judge_skew(TimeDelta::zero()), Skew::Fine);
        assert_eq!(judge_skew(secs(2)), Skew::Fine);
        assert_eq!(judge_skew(secs(3)), Skew::Warn);
        assert_eq!(judge_skew(secs(-3)), Skew::Warn);
        assert_eq!(judge_skew(secs(30)), Skew::Warn);
        assert_eq!(judge_skew(secs(31)), Skew::Refuse);
        assert_eq!(judge_skew(secs(-31)), Skew::Refuse);
    }

    #[test]
    fn instance_id_is_random_hex_and_host() {
        let id = new_instance_id().unwrap();
        let (random, host) = id.split_once('-').unwrap();
        assert_eq!(random.len(), 16);
        assert!(random.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(!host.is_empty());
        assert_ne!(id, new_instance_id().unwrap());
    }
}
