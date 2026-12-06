//! Actors: the only mutable table and the only place personal data lives.
//! Events reference actors by opaque id; erasure nulls the PII columns.

use std::collections::BTreeMap;

use permo_core::{ActorId, Timestamp};
use permo_events::truncate_micros;
use sqlx::Row;

use crate::{Store, StoreError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActorRecord {
    pub id: ActorId,
    pub display_name: Option<String>,
    pub contact: Option<String>,
    pub created_at: Timestamp,
    pub erased_at: Option<Timestamp>,
}

/// The record of actor `id`, read through `ex`.
pub(crate) async fn fetch_actor<'e>(
    ex: impl sqlx::PgExecutor<'e>,
    id: &ActorId,
) -> Result<Option<ActorRecord>, StoreError> {
    let row = sqlx::query(
        "SELECT display_name, contact, created_at, erased_at FROM actors WHERE actor_id = $1",
    )
    .bind(id.as_str())
    .fetch_optional(ex)
    .await?;
    row.map(|r| {
        Ok(ActorRecord {
            id: id.clone(),
            display_name: r.try_get("display_name")?,
            contact: r.try_get("contact")?,
            created_at: r.try_get("created_at")?,
            erased_at: r.try_get("erased_at")?,
        })
    })
    .transpose()
}

impl Store {
    /// Registers an actor with id `act_<uuid v4 simple>`.
    pub async fn create_actor(
        &self,
        display_name: Option<&str>,
        contact: Option<&str>,
        now: Timestamp,
    ) -> Result<ActorId, StoreError> {
        let id = ActorId::new(format!("act_{}", uuid::Uuid::new_v4().simple()));
        sqlx::query(
            "INSERT INTO actors (actor_id, display_name, contact, created_at) VALUES ($1, $2, $3, $4)",
        )
        .bind(id.as_str())
        .bind(display_name)
        .bind(contact)
        .bind(truncate_micros(now))
        .execute(&self.pool)
        .await?;
        Ok(id)
    }

    pub async fn actor(&self, id: &ActorId) -> Result<Option<ActorRecord>, StoreError> {
        fetch_actor(&self.pool, id).await
    }

    /// The display name of each of `ids`, in one query. Every requested id
    /// is in the map; the name is `None` for an actor without one, an
    /// erased actor or an unknown id.
    pub async fn actor_names(
        &self,
        ids: &[ActorId],
    ) -> Result<BTreeMap<ActorId, Option<String>>, StoreError> {
        let mut names: BTreeMap<ActorId, Option<String>> =
            ids.iter().map(|id| (id.clone(), None)).collect();
        if ids.is_empty() {
            return Ok(names);
        }
        let wanted: Vec<&str> = ids.iter().map(ActorId::as_str).collect();
        let rows = sqlx::query(
            "SELECT actor_id, display_name FROM actors \
             WHERE actor_id = ANY($1) AND erased_at IS NULL",
        )
        .bind(&wanted)
        .fetch_all(&self.pool)
        .await?;
        for row in rows {
            let id: String = row.try_get("actor_id")?;
            let name: Option<String> = row.try_get("display_name")?;
            names.insert(ActorId::new(id), name);
        }
        Ok(names)
    }

    /// Clears the actor's name and contact and records `erased_at` (the first
    /// erasure time is kept on repeat). In the same transaction the texts
    /// (and salts) of the actor's training records are nulled, the actor's
    /// account is disabled and all its tokens revoked. Unknown id →
    /// `ActorNotFound`.
    pub async fn erase_actor(&self, id: &ActorId, now: Timestamp) -> Result<(), StoreError> {
        let now = truncate_micros(now);
        let mut tx = self.pool.begin().await?;
        let done = sqlx::query(
            "UPDATE actors SET display_name = NULL, contact = NULL, \
             erased_at = COALESCE(erased_at, $2) WHERE actor_id = $1",
        )
        .bind(id.as_str())
        .bind(now)
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            return Err(StoreError::ActorNotFound);
        }
        // The texts of the actor's training records, and their salts: the
        // logged hashes can no longer be checked against a guess.
        sqlx::query(
            "UPDATE training_texts SET certificate = NULL, certificate_salt = NULL, \
             withdrawal_reason = NULL, reason_salt = NULL WHERE actor_id = $1",
        )
        .bind(id.as_str())
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE accounts SET disabled_at = COALESCE(disabled_at, $2) WHERE actor_id = $1",
        )
        .bind(id.as_str())
        .bind(now)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE api_tokens SET revoked_at = COALESCE(revoked_at, $2) \
             WHERE account_id IN (SELECT account_id FROM accounts WHERE actor_id = $1)",
        )
        .bind(id.as_str())
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}
