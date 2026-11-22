//! Hash chain verification: recomputes every link from the stored columns.

use permo_core::SiteId;
use permo_events::{EventBody, GENESIS_HASH, chain_hash, decode};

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
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl Store {
    /// Verifies `site`'s chain: seq contiguous from 1, `prev_hash` links
    /// (genesis for seq 1), every `hash` recomputed from the stored columns,
    /// event 1 is `SiteCreated` for this site, and `sites` head equals the
    /// last event.
    pub async fn verify_chain(&self, site: &SiteId) -> Result<VerifyReport, ChainError> {
        let events = self.read_events(site).await?;
        let Some(last) = events.last() else {
            return Err(ChainError::Empty);
        };
        let mut prev = GENESIS_HASH;
        for (expected_seq, e) in (1_i64..).zip(&events) {
            if e.seq != expected_seq {
                return Err(ChainError::Gap {
                    expected_seq,
                    found_seq: e.seq,
                });
            }
            if e.prev_hash != prev {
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
            prev = &e.hash;
        }
        let first_ok = events
            .first()
            .and_then(|e| decode(&e.payload).ok())
            .is_some_and(
                |b| matches!(&b, EventBody::SiteCreated { site: s, .. } if s == site.as_str()),
            );
        if !first_ok {
            return Err(ChainError::NotSiteCreated);
        }
        let (head_seq, head_hash) = self.head(site).await?;
        if head_seq != last.seq || head_hash != last.hash {
            return Err(ChainError::HeadMismatch {
                head_seq,
                last_seq: last.seq,
            });
        }
        Ok(VerifyReport {
            events: events.len(),
            head_seq,
            head_hash,
        })
    }
}
