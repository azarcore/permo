//! The `instances` table: which server processes share this database.

use permo_core::Timestamp;
use sqlx::Row;

use crate::{Store, StoreError};

/// Advisory lock key serialising instance registration ("PERMI").
const INSTANCES_LOCK_KEY: i64 = 0x0050_4552_4D49;

/// One registered server instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceRow {
    pub instance: String,
    pub engine_version: String,
    pub last_seen: Timestamp,
}

impl Store {
    /// Registers (or re-registers) `instance` with its build's engine
    /// version; `started_at` and `last_seen` are the database's `now()`.
    pub async fn register_instance(
        &self,
        instance: &str,
        engine_version: &str,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO instances (instance, engine_version, started_at, last_seen) \
             VALUES ($1, $2, now(), now()) \
             ON CONFLICT (instance) DO UPDATE SET \
             engine_version = EXCLUDED.engine_version, started_at = now(), last_seen = now()",
        )
        .bind(instance)
        .bind(engine_version)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Registers `instance` unless a peer seen within `within_secs` runs
    /// another engine version; then nothing is written and that peer is
    /// returned. The check and the registration are one transaction under a
    /// transaction-scoped advisory lock, so two instances of different
    /// versions starting at once cannot both pass.
    pub async fn register_instance_if_compatible(
        &self,
        instance: &str,
        engine_version: &str,
        within_secs: i64,
    ) -> Result<Option<InstanceRow>, StoreError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(INSTANCES_LOCK_KEY)
            .execute(&mut *tx)
            .await?;
        let peer = sqlx::query(
            "SELECT instance, engine_version, last_seen FROM instances \
             WHERE last_seen > now() - ($1::bigint::float8 * interval '1 second') \
               AND engine_version <> $2 AND instance <> $3 \
             ORDER BY instance LIMIT 1",
        )
        .bind(within_secs)
        .bind(engine_version)
        .bind(instance)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(r) = peer {
            return Ok(Some(InstanceRow {
                instance: r.try_get("instance")?,
                engine_version: r.try_get("engine_version")?,
                last_seen: r.try_get("last_seen")?,
            }));
        }
        sqlx::query(
            "INSERT INTO instances (instance, engine_version, started_at, last_seen) \
             VALUES ($1, $2, now(), now()) \
             ON CONFLICT (instance) DO UPDATE SET \
             engine_version = EXCLUDED.engine_version, started_at = now(), last_seen = now()",
        )
        .bind(instance)
        .bind(engine_version)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(None)
    }

    /// Refreshes `last_seen` to the database's `now()`. An unknown instance
    /// is not an error (nothing is updated).
    pub async fn heartbeat_instance(&self, instance: &str) -> Result<(), StoreError> {
        sqlx::query("UPDATE instances SET last_seen = now() WHERE instance = $1")
            .bind(instance)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Instances seen within the last `within_secs` seconds (database
    /// time), ordered by name.
    pub async fn live_instances(&self, within_secs: i64) -> Result<Vec<InstanceRow>, StoreError> {
        let rows = sqlx::query(
            "SELECT instance, engine_version, last_seen FROM instances \
             WHERE last_seen > now() - ($1::bigint::float8 * interval '1 second') \
             ORDER BY instance",
        )
        .bind(within_secs)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|r| {
                Ok(InstanceRow {
                    instance: r.try_get("instance")?,
                    engine_version: r.try_get("engine_version")?,
                    last_seen: r.try_get("last_seen")?,
                })
            })
            .collect()
    }

    /// Removes `instance` (graceful shutdown); unknown is not an error.
    pub async fn deregister_instance(&self, instance: &str) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM instances WHERE instance = $1")
            .bind(instance)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
