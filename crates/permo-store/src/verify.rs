//! Hash chain verification: recomputes every link from the stored columns.

use permo_core::SiteId;
use permo_events::{EventBody, GENESIS_HASH, SCHEMA_VERSION, chain_hash, decode};
use sqlx::{Postgres, Transaction};

use crate::events::{StoredEvent, fetch_events, fetch_head};
use crate::{Store, StoreError};

/// A successfully verified chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyReport {
    pub events: usize,
    pub head_seq: i64,
    pub head_hash: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ChainError {
    #[error("site has no events")]
    Empty,
    #[error("sequence gap: expected {expected_seq}, found {found_seq}")]
    Gap { expected_seq: i64, found_seq: i64 },
    #[error("event {seq}: prev_hash does not match the previous event's hash")]
    BrokenLink { seq: i64 },
    #[error("event {seq}: stored hash does not match its recomputed hash")]
    HashMismatch { seq: i64 },
    #[error("sites head is {head_seq} but the last event is {last_seq}")]
    HeadMismatch { head_seq: i64, last_seq: i64 },
    #[error("the first event is not a site_created for this site")]
    NotSiteCreated,
    #[error("event {seq}: schema version is not {SCHEMA_VERSION}")]
    UnsupportedSchema { seq: i64 },
    #[error("event {seq}: payload does not decode canonically")]
    Undecodable { seq: i64 },
    #[error("event {seq}: kind column does not match the payload's kind")]
    KindMismatch { seq: i64 },
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for ChainError {
    fn from(e: sqlx::Error) -> ChainError {
        ChainError::Store(e.into())
    }
}

impl Store {
    /// Verifies `site`'s chain (see [`verify_chain_in`]) in one
    /// `REPEATABLE READ READ ONLY` transaction, so the events and the head
    /// come from one snapshot even while other writers append.
    pub async fn verify_chain(&self, site: &SiteId) -> Result<VerifyReport, ChainError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await?;
        let report = verify_chain_in(&mut tx, site).await;
        tx.rollback().await?;
        report
    }

    /// [`Store::verify_chain`], also returning the decoded bodies of the
    /// verified events (from the same snapshot), for replay planning and
    /// re-execution by a caller that must not write.
    pub async fn verify_chain_bodies(
        &self,
        site: &SiteId,
    ) -> Result<(VerifyReport, Vec<EventBody>), ChainError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await?;
        let verified = verify_events_in(&mut tx, site).await;
        tx.rollback().await?;
        let (report, events) = verified?;
        let bodies = events
            .iter()
            .map(|e| verify_content(site, e))
            .collect::<Result<Vec<_>, _>>()?;
        Ok((report, bodies))
    }
}

/// Verifies `site`'s chain through `tx`: seq contiguous from 1, `prev_hash`
/// links (genesis for seq 1), every `hash` recomputed from the stored
/// columns, `sites` head equal to the last event; then every event has
/// schema version [`SCHEMA_VERSION`], a canonically decoding payload and a
/// `kind` column equal to the payload's kind, and event 1 is `SiteCreated`
/// for this site. `tx` should be a
/// `REPEATABLE READ` transaction, so both reads see one snapshot.
pub async fn verify_chain_in(
    tx: &mut Transaction<'_, Postgres>,
    site: &SiteId,
) -> Result<VerifyReport, ChainError> {
    verify_events_in(tx, site).await.map(|(report, _)| report)
}

/// [`verify_chain_in`], also returning the verified events.
async fn verify_events_in(
    tx: &mut Transaction<'_, Postgres>,
    site: &SiteId,
) -> Result<(VerifyReport, Vec<StoredEvent>), ChainError> {
    let events = fetch_events(&mut **tx, site).await?;
    let Some(last) = events.last() else {
        return Err(ChainError::Empty);
    };
    let mut prev = GENESIS_HASH;
    for (expected_seq, e) in (1_i64..).zip(&events) {
        verify_link(site, expected_seq, prev, e)?;
        prev = &e.hash;
    }
    let (head_seq, head_hash) = fetch_head(&mut **tx, site).await?;
    if head_seq != last.seq || head_hash != last.hash {
        return Err(ChainError::HeadMismatch {
            head_seq,
            last_seq: last.seq,
        });
    }
    // Content checks, after the structure: an intact chain whose events
    // cannot be read back is still unreplayable.
    for e in &events {
        verify_content(site, e)?;
    }
    let report = VerifyReport {
        events: events.len(),
        head_seq,
        head_hash,
    };
    Ok((report, events))
}

/// One link of the chain: `e.seq` is `expected_seq` (`Gap`), `e.prev_hash`
/// is `prev_hash` (`BrokenLink`) and `e.hash` is recomputed from the stored
/// columns (`HashMismatch`). Shared by [`verify_chain_in`] and by a service
/// catching up on events other instances recorded.
pub fn verify_link(
    site: &SiteId,
    expected_seq: i64,
    prev_hash: &str,
    e: &StoredEvent,
) -> Result<(), ChainError> {
    if e.seq != expected_seq {
        return Err(ChainError::Gap {
            expected_seq,
            found_seq: e.seq,
        });
    }
    if e.prev_hash != prev_hash {
        return Err(ChainError::BrokenLink { seq: e.seq });
    }
    let recomputed = chain_hash(
        &e.prev_hash,
        site.as_str(),
        e.seq,
        &e.kind,
        e.schema_version,
        e.recorded_at,
        &e.payload,
    );
    if e.hash != recomputed {
        return Err(ChainError::HashMismatch { seq: e.seq });
    }
    Ok(())
}

/// One event's content: schema version [`SCHEMA_VERSION`], a canonically
/// decoding payload, a `kind` column equal to the payload's kind, and (for
/// seq 1) a `SiteCreated` for this site. Returns the decoded body.
pub fn verify_content(site: &SiteId, e: &StoredEvent) -> Result<EventBody, ChainError> {
    if e.schema_version != SCHEMA_VERSION {
        return Err(ChainError::UnsupportedSchema { seq: e.seq });
    }
    let body = decode(&e.payload).map_err(|_| ChainError::Undecodable { seq: e.seq })?;
    if e.kind != body.kind() {
        return Err(ChainError::KindMismatch { seq: e.seq });
    }
    if e.seq == 1 && !matches!(&body, EventBody::SiteCreated { site: s, .. } if s == site.as_str())
    {
        return Err(ChainError::NotSiteCreated);
    }
    Ok(body)
}
