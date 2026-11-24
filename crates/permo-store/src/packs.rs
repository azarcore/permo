//! Immutable published packs (spec §8.2).

use std::collections::{BTreeMap, BTreeSet};

use permo_core::Timestamp;
use permo_events::{EventBody, MemoryResolver, OutcomeDto, PackPin, content_hash, truncate_micros};
use permo_pack::{PackSources, load_pack_from_sources};
use sqlx::{PgConnection, Row};

use crate::{Store, StoreError};

impl Store {
    /// Publishes a pack under the id and version from its `pack.toml` (the
    /// pack must load). Re-publishing identical content returns the same pin;
    /// different content under an existing id/version → `PackImmutable`.
    /// `published_at` is `now` (injected clock).
    pub async fn publish_pack(
        &self,
        sources: &PackSources,
        now: Timestamp,
    ) -> Result<PackPin, StoreError> {
        let pack = load_pack_from_sources(sources)?;
        let pin = PackPin {
            id: pack.manifest.id.clone(),
            version: pack.manifest.version.to_string(),
            content_hash: content_hash(sources),
        };
        let mut tx = self.pool.begin().await?;
        let inserted = sqlx::query(
            "INSERT INTO pack_versions (pack_id, version, content_hash, published_at) \
             VALUES ($1, $2, $3, $4) ON CONFLICT (pack_id, version) DO NOTHING",
        )
        .bind(&pin.id)
        .bind(&pin.version)
        .bind(&pin.content_hash)
        .bind(truncate_micros(now))
        .execute(&mut *tx)
        .await?;
        if inserted.rows_affected() == 0 {
            let stored: String = sqlx::query(
                "SELECT content_hash FROM pack_versions WHERE pack_id = $1 AND version = $2",
            )
            .bind(&pin.id)
            .bind(&pin.version)
            .fetch_one(&mut *tx)
            .await?
            .try_get("content_hash")?;
            return if stored == pin.content_hash {
                Ok(pin)
            } else {
                Err(StoreError::PackImmutable {
                    id: pin.id,
                    version: pin.version,
                })
            };
        }
        for (name, content) in sources {
            sqlx::query(
                "INSERT INTO pack_files (pack_id, version, file_name, content) VALUES ($1, $2, $3, $4)",
            )
            .bind(&pin.id)
            .bind(&pin.version)
            .bind(name)
            .bind(content)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(pin)
    }

    /// The pin (with the stored content hash) of a published `id@version`;
    /// unknown → `PackNotFound`.
    pub async fn pack_pin(&self, id: &str, version: &str) -> Result<PackPin, StoreError> {
        let row = sqlx::query(
            "SELECT content_hash FROM pack_versions WHERE pack_id = $1 AND version = $2",
        )
        .bind(id)
        .bind(version)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| StoreError::PackNotFound {
            id: id.to_string(),
            version: version.to_string(),
        })?;
        Ok(PackPin {
            id: id.to_string(),
            version: version.to_string(),
            content_hash: row.try_get("content_hash")?,
        })
    }

    /// The stored sources of `pin`. A pin whose `content_hash` differs from
    /// the stored hash names content never published under that id@version:
    /// `PackNotFound` (a wrong pin, not tampering). Stored files whose
    /// recomputed hash no longer matches the stored hash → `PackHashMismatch`
    /// (altered rows are never handed out).
    pub async fn pack_sources(&self, pin: &PackPin) -> Result<PackSources, StoreError> {
        let mut conn = self.pool.acquire().await?;
        load_pack_sources(&mut conn, pin).await
    }

    /// A resolver holding every pack pinned by the `SiteCreated` body and
    /// the `PacksActivated` bodies of `bodies` whose outcome is not
    /// `Forbidden`. A forbidden activation's outcome does not depend on its
    /// packs (replay does not resolve them), so its pins are never loaded.
    /// Every other recorded activation was resolved, hash-checked and loaded
    /// when it was executed, and replay resolves it again before checking
    /// its signature and role: its sources are needed to reproduce the
    /// outcome (`Ok`, a deterministic failure such as `InvalidPack`) and
    /// also when the outcome is a signature error (`SignatureRequired`,
    /// `StatementMismatch`, `ReauthenticationStale`), which does not depend
    /// on them.
    pub async fn resolver_for(&self, bodies: &[EventBody]) -> Result<MemoryResolver, StoreError> {
        let pins: BTreeSet<&PackPin> = bodies
            .iter()
            .flat_map(|b| match b {
                EventBody::SiteCreated { packs, .. } => packs.as_slice(),
                EventBody::PacksActivated { packs, outcome, .. }
                    if !matches!(outcome, OutcomeDto::Error { error } if error == "Forbidden") =>
                {
                    packs.as_slice()
                }
                _ => &[],
            })
            .collect();
        let mut map = BTreeMap::new();
        for pin in pins {
            map.insert(pin.clone(), self.pack_sources(pin).await?);
        }
        Ok(MemoryResolver(map))
    }
}

/// [`Store::pack_sources`] on one connection (a pool connection or a
/// transaction's).
pub(crate) async fn load_pack_sources(
    conn: &mut PgConnection,
    pin: &PackPin,
) -> Result<PackSources, StoreError> {
    let not_found = || StoreError::PackNotFound {
        id: pin.id.clone(),
        version: pin.version.clone(),
    };
    let stored: String =
        sqlx::query("SELECT content_hash FROM pack_versions WHERE pack_id = $1 AND version = $2")
            .bind(&pin.id)
            .bind(&pin.version)
            .fetch_optional(&mut *conn)
            .await?
            .ok_or_else(not_found)?
            .try_get("content_hash")?;
    if stored != pin.content_hash {
        return Err(not_found());
    }
    let rows = sqlx::query(
        "SELECT file_name, content FROM pack_files WHERE pack_id = $1 AND version = $2",
    )
    .bind(&pin.id)
    .bind(&pin.version)
    .fetch_all(&mut *conn)
    .await?;
    let mut sources = PackSources::new();
    for r in &rows {
        sources.insert(r.try_get("file_name")?, r.try_get("content")?);
    }
    let actual = content_hash(&sources);
    if actual != stored {
        return Err(StoreError::PackHashMismatch {
            id: pin.id.clone(),
            version: pin.version.clone(),
        });
    }
    Ok(sources)
}
