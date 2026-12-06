//! The locked per-site write transaction (multi-instance design §5.1).
//!
//! [`Store::begin_site_write`] opens a transaction on the **writer pool**,
//! bounds lock waits (`lock_timeout` 4 s), takes the site's transaction-scoped
//! advisory lock and reads the head. Everything the caller then reads
//! ([`SiteWrite::events_after`], [`SiteWrite::now`], [`SiteWrite::actor`],
//! [`SiteWrite::pack_sources`]) runs on that same connection, so no pool
//! connection is needed while the lock is held. [`SiteWrite::append`] shares
//! the chain and `SeqConflict` logic with [`Store::append`] and queues a
//! `NOTIFY` that is delivered only if the transaction commits.

use permo_core::{ActorId, SiteId, Timestamp};
use permo_events::{PackPin, truncate_micros};
use permo_pack::PackSources;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};

use crate::actors::{ActorRecord, fetch_actor};
use crate::events::{NewEvent, StoredEvent, append_chained, fetch_events_after, lock_head};
use crate::packs::load_pack_sources;
use crate::{Store, StoreError};

/// The `NOTIFY` channel of recorded events; the payload is
/// `<site id> <new head seq>`.
pub const EVENTS_CHANNEL: &str = "permo_events";

/// First int4 of every site lock key ("PERM"). The two-int4 form is a
/// separate keyspace from the single-bigint keys of the instance guard and
/// the throttle, so they can never collide.
const SITE_LOCK_NAMESPACE: i32 = 0x5045_524D;

/// How long a write waits for the site lock; below the actor's 5 s reply
/// timeout so the store answers first.
const LOCK_TIMEOUT: &str = "4s";

/// A write transaction idle for longer than this is ended by the server
/// (its lock released): a frozen or partitioned instance cannot hold a site
/// for good.
pub const IDLE_IN_TRANSACTION_TIMEOUT: &str = "10s";

/// No single statement of a write may run longer than this.
pub const STATEMENT_TIMEOUT: &str = "10s";

/// SQLSTATE `lock_not_available`, raised when `lock_timeout` expires.
const LOCK_NOT_AVAILABLE: &str = "55P03";

/// Stable 32-bit hash of a site id (first four bytes of SHA-256). A
/// collision only serialises two sites; it is never unsafe.
fn site_hash(site: &SiteId) -> i32 {
    let digest = Sha256::digest(format!("permo-site:{}", site.as_str()).as_bytes());
    let mut b = [0u8; 4];
    b.copy_from_slice(digest.get(..4).unwrap_or(&[0; 4]));
    i32::from_be_bytes(b)
}

fn map_lock_error(e: sqlx::Error) -> StoreError {
    match &e {
        sqlx::Error::Database(db) if db.code().as_deref() == Some(LOCK_NOT_AVAILABLE) => {
            StoreError::LockTimeout
        }
        sqlx::Error::PoolTimedOut => StoreError::LockTimeout,
        _ => StoreError::Db(e),
    }
}

/// PostgreSQL rejects a `NOTIFY` payload of 8000 bytes or more.
const MAX_NOTIFY_PAYLOAD: usize = 8000;

/// The `NOTIFY` payload for a new head; fail-closed when it cannot be sent.
pub(crate) fn notify_payload(site: &SiteId, head: i64) -> Result<String, StoreError> {
    let payload = format!("{} {head}", site.as_str());
    if payload.len() >= MAX_NOTIFY_PAYLOAD {
        return Err(StoreError::NotifyTooLarge);
    }
    Ok(payload)
}

/// Parses an [`EVENTS_CHANNEL`] payload (`<site> <seq>`); the split is at the
/// last space, so site ids may contain spaces.
pub fn parse_notification(payload: &str) -> Option<(SiteId, i64)> {
    let (site, seq) = payload.rsplit_once(' ')?;
    if site.is_empty() {
        return None;
    }
    Some((SiteId::new(site), seq.parse().ok()?))
}

/// An open, locked write transaction on one site. Dropping it without
/// [`SiteWrite::commit`] rolls everything back (and sends no notification).
#[derive(Debug)]
pub struct SiteWrite {
    tx: Transaction<'static, Postgres>,
    site: SiteId,
    head_seq: i64,
    head_hash: String,
    appended: bool,
    #[cfg(feature = "test-faults")]
    fail_after_commit: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Store {
    /// Starts a locked write on `site`: `BEGIN`, `SET LOCAL lock_timeout`,
    /// the site's advisory transaction lock, then the head (the `sites` row
    /// is locked too, so it also excludes a plain [`Store::append`]).
    /// A lock timeout → `LockTimeout`; unknown site → `SiteNotFound`.
    pub async fn begin_site_write(&self, site: &SiteId) -> Result<SiteWrite, StoreError> {
        // No connection within the pool's acquire timeout: the writers are
        // saturated; the caller is told to retry like for a lock timeout.
        let mut tx = self.writer.begin().await.map_err(map_lock_error)?;
        // A frozen or partitioned writer must not hold the site lock for
        // good: the server ends a transaction that sits idle, or a statement
        // that runs, for longer than these bounds (releasing the lock).
        for setting in [
            format!("SET LOCAL lock_timeout = '{LOCK_TIMEOUT}'"),
            format!(
                "SET LOCAL idle_in_transaction_session_timeout = '{IDLE_IN_TRANSACTION_TIMEOUT}'"
            ),
            format!("SET LOCAL statement_timeout = '{STATEMENT_TIMEOUT}'"),
        ] {
            sqlx::query(&setting).execute(&mut *tx).await?;
        }
        sqlx::query("SELECT pg_advisory_xact_lock($1, $2)")
            .bind(SITE_LOCK_NAMESPACE)
            .bind(site_hash(site))
            .execute(&mut *tx)
            .await
            .map_err(map_lock_error)?;
        let (head_seq, head_hash) = lock_head(&mut tx, site).await.map_err(|e| match e {
            StoreError::Db(e) => map_lock_error(e),
            other => other,
        })?;
        Ok(SiteWrite {
            tx,
            site: site.clone(),
            head_seq,
            head_hash,
            appended: false,
            #[cfg(feature = "test-faults")]
            fail_after_commit: self.fail_after_commit.clone(),
        })
    }
}

impl SiteWrite {
    /// The head `seq` as of the lock (moved by [`SiteWrite::append`]).
    pub fn head(&self) -> i64 {
        self.head_seq
    }

    /// The head hash as of the lock (what `sites.head_hash` says).
    pub fn head_hash(&self) -> &str {
        &self.head_hash
    }

    /// The site this write locks.
    pub fn site(&self) -> &SiteId {
        &self.site
    }

    /// The transaction's connection, for side rows written with the events
    /// (see `training`).
    pub(crate) fn conn(&mut self) -> &mut sqlx::PgConnection {
        &mut self.tx
    }

    /// Events of this site with `seq > seq`, read in the transaction.
    pub async fn events_after(&mut self, seq: i64) -> Result<Vec<StoredEvent>, StoreError> {
        fetch_events_after(&mut *self.tx, &self.site, seq).await
    }

    /// The database clock in this transaction, truncated to microseconds.
    pub async fn now(&mut self) -> Result<Timestamp, StoreError> {
        let (now,): (Timestamp,) = sqlx::query_as("SELECT clock_timestamp()")
            .fetch_one(&mut *self.tx)
            .await?;
        Ok(truncate_micros(now))
    }

    /// [`Store::actor`] on the transaction's connection.
    pub async fn actor(&mut self, id: &ActorId) -> Result<Option<ActorRecord>, StoreError> {
        fetch_actor(&mut *self.tx, id).await
    }

    /// [`Store::pack_sources`] on the transaction's connection.
    pub async fn pack_sources(&mut self, pin: &PackPin) -> Result<PackSources, StoreError> {
        load_pack_sources(&mut self.tx, pin).await
    }

    /// Appends `events` after `expected_head` with the same chain and
    /// `SeqConflict` rules as [`Store::append`], and queues
    /// `NOTIFY permo_events, '<site> <new head>'` (delivered on commit).
    pub async fn append(
        &mut self,
        expected_head: i64,
        events: &[NewEvent],
    ) -> Result<Vec<StoredEvent>, StoreError> {
        #[cfg(feature = "test-faults")]
        if crate::faults::contains(&crate::faults::HANG_ON_APPEND, &self.site) {
            std::future::pending::<()>().await;
        }
        // Checked before anything is written.
        notify_payload(
            &self.site,
            self.head_seq.saturating_add(events.len() as i64),
        )?;
        let (out, (head_seq, head_hash)) = append_chained(
            &mut self.tx,
            &self.site,
            self.head_seq,
            &self.head_hash,
            expected_head,
            events,
        )
        .await?;
        if !out.is_empty() {
            sqlx::query("SELECT pg_notify($1, $2)")
                .bind(EVENTS_CHANNEL)
                .bind(notify_payload(&self.site, head_seq)?)
                .execute(&mut *self.tx)
                .await?;
            self.appended = true;
        }
        self.head_seq = head_seq;
        self.head_hash = head_hash;
        Ok(out)
    }

    /// Commits (releasing the site lock and delivering the notification).
    pub async fn commit(self) -> Result<(), StoreError> {
        self.tx.commit().await?;
        #[cfg(feature = "test-faults")]
        if self.appended
            && self
                .fail_after_commit
                .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            return Err(StoreError::Db(sqlx::Error::Io(std::io::Error::new(
                std::io::ErrorKind::ConnectionReset,
                "injected fault: connection lost after COMMIT",
            ))));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_notify_payload_is_refused() {
        assert_eq!(notify_payload(&SiteId::new("a"), 5).unwrap(), "a 5");
        let long = SiteId::new("x".repeat(8000));
        assert!(matches!(
            notify_payload(&long, 1),
            Err(StoreError::NotifyTooLarge)
        ));
    }
}
