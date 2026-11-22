//! The view log: advisory verdict-map requests, outside the event chain.

use permo_core::{ActorId, SiteId, Timestamp, WorkTypeId};
use permo_events::truncate_micros;

use crate::{Store, StoreError};

impl Store {
    /// Records that `actor` requested a verdict map of `site` for
    /// `work_type` over the window. Returns the row id. Never touches the
    /// event chain.
    pub async fn log_view(
        &self,
        site: &SiteId,
        actor: &ActorId,
        work_type: &WorkTypeId,
        window_start: Timestamp,
        window_end: Option<Timestamp>,
        requested_at: Timestamp,
    ) -> Result<i64, StoreError> {
        let (id,): (i64,) = sqlx::query_as(
            "INSERT INTO view_log (site_id, actor_id, work_type, window_start, window_end, requested_at) \
             VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
        )
        .bind(site.as_str())
        .bind(actor.as_str())
        .bind(work_type.as_str())
        .bind(truncate_micros(window_start))
        .bind(window_end.map(truncate_micros))
        .bind(truncate_micros(requested_at))
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }
}
