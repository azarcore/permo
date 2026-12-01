//! Append-only, hash-chained event log.

use permo_core::{SiteId, Timestamp};
use permo_events::{EventBody, GENESIS_HASH, SCHEMA_VERSION, chain_hash, encode, truncate_micros};
use sqlx::{PgExecutor, Postgres, Row, Transaction};

use crate::{Store, StoreError};

/// One row of `events` as stored (`payload` is the canonical text).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredEvent {
    pub seq: i64,
    pub kind: String,
    pub schema_version: i32,
    pub recorded_at: Timestamp,
    pub payload: String,
    pub prev_hash: String,
    pub hash: String,
}

/// An event to append; `recorded_at` is truncated to microseconds on write.
#[derive(Clone, Debug, PartialEq)]
pub struct NewEvent {
    pub body: EventBody,
    pub recorded_at: Timestamp,
}

const SELECT_EVENTS: &str = "SELECT seq, kind, schema_version, recorded_at, payload, prev_hash, hash \
     FROM events WHERE site_id = $1 ORDER BY seq";

fn chained(
    site: &SiteId,
    seq: i64,
    prev_hash: &str,
    ev: &NewEvent,
) -> Result<StoredEvent, StoreError> {
    let kind = ev.body.kind().to_string();
    let payload = encode(&ev.body)?;
    let recorded_at = truncate_micros(ev.recorded_at);
    let hash = chain_hash(
        prev_hash,
        site.as_str(),
        seq,
        &kind,
        SCHEMA_VERSION,
        recorded_at,
        &payload,
    );
    Ok(StoredEvent {
        seq,
        kind,
        schema_version: SCHEMA_VERSION,
        recorded_at,
        payload,
        prev_hash: prev_hash.to_string(),
        hash,
    })
}

async fn insert(
    tx: &mut Transaction<'_, Postgres>,
    site: &SiteId,
    e: &StoredEvent,
) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO events (site_id, seq, kind, schema_version, recorded_at, payload, prev_hash, hash) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(site.as_str())
    .bind(e.seq)
    .bind(&e.kind)
    .bind(e.schema_version)
    .bind(e.recorded_at)
    .bind(&e.payload)
    .bind(&e.prev_hash)
    .bind(&e.hash)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Every event of `site`, ordered by `seq`, read through `ex`.
pub(crate) async fn fetch_events<'e>(
    ex: impl PgExecutor<'e>,
    site: &SiteId,
) -> Result<Vec<StoredEvent>, StoreError> {
    let rows = sqlx::query(SELECT_EVENTS)
        .bind(site.as_str())
        .fetch_all(ex)
        .await?;
    rows.iter().map(stored_from_row).collect()
}

pub(crate) fn stored_from_row(r: &sqlx::postgres::PgRow) -> Result<StoredEvent, StoreError> {
    Ok(StoredEvent {
        seq: r.try_get("seq")?,
        kind: r.try_get("kind")?,
        schema_version: r.try_get("schema_version")?,
        recorded_at: r.try_get("recorded_at")?,
        payload: r.try_get("payload")?,
        prev_hash: r.try_get("prev_hash")?,
        hash: r.try_get("hash")?,
    })
}

/// `(head_seq, head_hash)` of `site`, read through `ex`.
pub(crate) async fn fetch_head<'e>(
    ex: impl PgExecutor<'e>,
    site: &SiteId,
) -> Result<(i64, String), StoreError> {
    let row = sqlx::query("SELECT head_seq, head_hash FROM sites WHERE site_id = $1")
        .bind(site.as_str())
        .fetch_optional(ex)
        .await?
        .ok_or(StoreError::SiteNotFound)?;
    Ok((row.try_get("head_seq")?, row.try_get("head_hash")?))
}

/// `(head_seq, head_hash)` of `site` with its `sites` row locked
/// (`FOR UPDATE`) until the transaction ends; unknown → `SiteNotFound`.
pub(crate) async fn lock_head(
    tx: &mut Transaction<'_, Postgres>,
    site: &SiteId,
) -> Result<(i64, String), StoreError> {
    let row = sqlx::query("SELECT head_seq, head_hash FROM sites WHERE site_id = $1 FOR UPDATE")
        .bind(site.as_str())
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(StoreError::SiteNotFound)?;
    Ok((row.try_get("head_seq")?, row.try_get("head_hash")?))
}

/// The shared append: with the head `(head_seq, head_hash)` read under the
/// row lock, checks `expected_head` (`SeqConflict`, nothing written), inserts
/// the chained events and moves the head. Returns the stored events and the
/// new `(head_seq, head_hash)`.
pub(crate) async fn append_chained(
    tx: &mut Transaction<'_, Postgres>,
    site: &SiteId,
    head_seq: i64,
    head_hash: &str,
    expected_head: i64,
    events: &[NewEvent],
) -> Result<(Vec<StoredEvent>, (i64, String)), StoreError> {
    if head_seq != expected_head {
        return Err(StoreError::SeqConflict {
            expected: expected_head,
            actual: head_seq,
        });
    }
    let mut prev_hash = head_hash.to_string();
    let mut out = Vec::with_capacity(events.len());
    let mut seq = head_seq;
    for ev in events {
        seq += 1;
        let stored = chained(site, seq, &prev_hash, ev)?;
        insert(tx, site, &stored).await?;
        prev_hash.clone_from(&stored.hash);
        out.push(stored);
    }
    sqlx::query("UPDATE sites SET head_seq = $2, head_hash = $3 WHERE site_id = $1")
        .bind(site.as_str())
        .bind(seq)
        .bind(&prev_hash)
        .execute(&mut **tx)
        .await?;
    Ok((out, (seq, prev_hash)))
}

/// Events of `site` with `seq > after`, ordered, read through `ex`.
pub(crate) async fn fetch_events_after<'e>(
    ex: impl PgExecutor<'e>,
    site: &SiteId,
    after: i64,
) -> Result<Vec<StoredEvent>, StoreError> {
    let rows = sqlx::query(
        "SELECT seq, kind, schema_version, recorded_at, payload, prev_hash, hash \
         FROM events WHERE site_id = $1 AND seq > $2 ORDER BY seq",
    )
    .bind(site.as_str())
    .bind(after)
    .fetch_all(ex)
    .await?;
    rows.iter().map(stored_from_row).collect()
}

impl Store {
    /// Events of `site` with `seq > after`, ordered by `seq`.
    pub async fn events_after(
        &self,
        site: &SiteId,
        after: i64,
    ) -> Result<Vec<StoredEvent>, StoreError> {
        fetch_events_after(&self.pool, site, after).await
    }

    /// The database clock (`clock_timestamp()`), truncated to microseconds.
    pub async fn db_now(&self) -> Result<Timestamp, StoreError> {
        let (now,): (Timestamp,) = sqlx::query_as("SELECT clock_timestamp()")
            .fetch_one(&self.pool)
            .await?;
        Ok(truncate_micros(now))
    }

    /// Creates `site` with its first event (seq 1, genesis `prev_hash`).
    /// `first.body` must be `SiteCreated` naming this site.
    pub async fn create_site(
        &self,
        site: &SiteId,
        first: NewEvent,
    ) -> Result<StoredEvent, StoreError> {
        match &first.body {
            EventBody::SiteCreated { site: s, .. } if s == site.as_str() => {}
            _ => return Err(StoreError::NotSiteCreated),
        }
        let stored = chained(site, 1, GENESIS_HASH, &first)?;
        let mut tx = self.pool.begin().await?;
        let inserted = sqlx::query(
            "INSERT INTO sites (site_id, head_seq, head_hash, created_at) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (site_id) DO NOTHING",
        )
        .bind(site.as_str())
        .bind(stored.seq)
        .bind(&stored.hash)
        .bind(stored.recorded_at)
        .execute(&mut *tx)
        .await?;
        if inserted.rows_affected() == 0 {
            return Err(StoreError::SiteExists);
        }
        insert(&mut tx, site, &stored).await?;
        // Other instances learn of the new site (they open it on hearing).
        let payload = crate::write::notify_payload(site, stored.seq)?;
        sqlx::query("SELECT pg_notify($1, $2)")
            .bind(crate::write::EVENTS_CHANNEL)
            .bind(payload)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(stored)
    }

    /// Appends `events` after `expected_head` in one transaction. The sites
    /// row is locked (`FOR UPDATE`), so concurrent writers serialise; a stale
    /// `expected_head` yields `SeqConflict` and writes nothing.
    pub async fn append(
        &self,
        site: &SiteId,
        expected_head: i64,
        events: &[NewEvent],
    ) -> Result<Vec<StoredEvent>, StoreError> {
        #[cfg(feature = "test-faults")]
        if crate::faults::contains(&crate::faults::HANG_ON_APPEND, site) {
            std::future::pending::<()>().await;
        }
        let mut tx = self.pool.begin().await?;
        let (head_seq, head_hash) = lock_head(&mut tx, site).await?;
        let (out, _) =
            append_chained(&mut tx, site, head_seq, &head_hash, expected_head, events).await?;
        tx.commit().await?;
        #[cfg(feature = "test-faults")]
        if self
            .fail_after_commit
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            return Err(StoreError::Db(sqlx::Error::Io(std::io::Error::new(
                std::io::ErrorKind::ConnectionReset,
                "injected fault: connection lost after COMMIT",
            ))));
        }
        Ok(out)
    }

    /// Every event of `site`, ordered by `seq` (empty for an unknown site).
    pub async fn read_events(&self, site: &SiteId) -> Result<Vec<StoredEvent>, StoreError> {
        #[cfg(feature = "test-faults")]
        #[allow(clippy::panic)]
        if crate::faults::contains(&crate::faults::PANIC_ON_READ, site) {
            panic!("injected fault: reading the events of {site} panicked");
        }
        fetch_events(&self.pool, site).await
    }

    /// Up to `limit` events of `site` with `seq >= from`, ordered by `seq`.
    pub async fn read_events_page(
        &self,
        site: &SiteId,
        from: i64,
        limit: i64,
    ) -> Result<Vec<StoredEvent>, StoreError> {
        let rows = sqlx::query(
            "SELECT seq, kind, schema_version, recorded_at, payload, prev_hash, hash \
             FROM events WHERE site_id = $1 AND seq >= $2 ORDER BY seq LIMIT $3",
        )
        .bind(site.as_str())
        .bind(from)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(stored_from_row).collect()
    }

    /// `(head_seq, head_hash)` of `site`.
    pub async fn head(&self, site: &SiteId) -> Result<(i64, String), StoreError> {
        fetch_head(&self.pool, site).await
    }

    /// All site ids, ordered.
    /// Every site with its head seq, in site-id order.
    pub async fn site_heads(&self) -> Result<Vec<(SiteId, i64)>, StoreError> {
        let rows: Vec<(String, i64)> =
            sqlx::query_as("SELECT site_id, head_seq FROM sites ORDER BY site_id")
                .fetch_all(&self.pool)
                .await?;
        Ok(rows
            .into_iter()
            .map(|(site, head)| (SiteId::new(site), head))
            .collect())
    }

    pub async fn list_sites(&self) -> Result<Vec<SiteId>, StoreError> {
        let rows = sqlx::query("SELECT site_id FROM sites ORDER BY site_id")
            .fetch_all(&self.pool)
            .await?;
        rows.iter()
            .map(|r| Ok(SiteId::new(r.try_get::<String, _>("site_id")?)))
            .collect()
    }
}
