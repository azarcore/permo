//! The `instances` table: which server processes share this database.

use permo_core::Timestamp;
use permo_events::{MIN_ROLLING_VERSION, engine_known, engine_order};
use sqlx::Row;

use crate::{Store, StoreError};

/// Advisory lock key serialising instance registration ("PERMI").
const INSTANCES_LOCK_KEY: i64 = 0x0050_4552_4D49;

/// Whether a live peer on `engine_version` may run beside this build
/// (SR-SRV-017): its version is in this build's engine history and at least
/// [`MIN_ROLLING_VERSION`], the oldest build that understands
/// `engine_upgraded` events and drains when a site is upgraded past it.
/// Anything else (a version this build does not know, or an older one) is
/// refused. A known version between the minimum and this build's own may
/// run: this build upgrades sites, and the older instance drains.
pub fn peer_may_run(engine_version: &str) -> bool {
    engine_known(engine_version)
        && engine_order(engine_version, MIN_ROLLING_VERSION)
            .is_some_and(|order| order != std::cmp::Ordering::Less)
}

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

    /// Registers `instance` unless a live peer (seen within `within_secs`)
    /// runs an engine version that [`peer_may_run`] refuses; then nothing is
    /// written and that peer is returned. The check and the registration are
    /// one transaction under a transaction-scoped advisory lock, so two
    /// instances starting at once cannot both pass.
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
        let peers = sqlx::query(
            "SELECT instance, engine_version, last_seen FROM instances \
             WHERE last_seen > now() - ($1::bigint::float8 * interval '1 second') \
               AND instance <> $2 \
             ORDER BY instance",
        )
        .bind(within_secs)
        .bind(instance)
        .fetch_all(&mut *tx)
        .await?;
        for r in peers {
            let peer = InstanceRow {
                instance: r.try_get("instance")?,
                engine_version: r.try_get("engine_version")?,
                last_seen: r.try_get("last_seen")?,
            };
            if !peer_may_run(&peer.engine_version) {
                return Ok(Some(peer));
            }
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
