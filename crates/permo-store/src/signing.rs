//! Single-use signing tickets: short-lived proof that the caller just
//! re-entered their own password.
//!
//! Plaintext tickets are 32 OS-random bytes shown once as
//! `pst_<base64url>`; only their SHA-256 hex is stored. A ticket is bound to
//! one actor, valid for [`TICKET_TTL_SECS`] and consumed by one atomic
//! `UPDATE … RETURNING`.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Duration;
use permo_core::{ActorId, Timestamp};
use permo_events::truncate_micros;
use sqlx::Row;

use crate::accounts::{Principal, random_bytes, token_digest};
use crate::{Store, StoreError};

/// How long a signing ticket stays valid.
pub const TICKET_TTL_SECS: i64 = 120;

/// Proof of a consumed ticket: when the actor re-authenticated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reauth {
    pub at: Timestamp,
}

impl Store {
    /// Re-verifies the password of `principal.account` (bounded argon2 path)
    /// and issues a ticket for `principal.actor`. `None` on a wrong password,
    /// a disabled account or an erased actor. Returns the plaintext (shown
    /// once) and its expiry.
    pub async fn issue_signing_ticket(
        &self,
        principal: &Principal,
        password: &str,
        now: Timestamp,
    ) -> Result<Option<(String, Timestamp)>, StoreError> {
        self.issue_ticket(principal, password, Some(now)).await
    }

    /// [`Store::issue_signing_ticket`] stamped with the database clock
    /// (`issued_at` and `expires_at` in SQL): the server's setting, so a
    /// ticket compares correctly with command times (which are database
    /// time too) whichever instance issued or consumes it.
    pub async fn issue_signing_ticket_db(
        &self,
        principal: &Principal,
        password: &str,
    ) -> Result<Option<(String, Timestamp)>, StoreError> {
        self.issue_ticket(principal, password, None).await
    }

    async fn issue_ticket(
        &self,
        principal: &Principal,
        password: &str,
        now: Option<Timestamp>,
    ) -> Result<Option<(String, Timestamp)>, StoreError> {
        let Some(verified) = self
            .verify_account_password(&principal.account, password)
            .await?
        else {
            return Ok(None);
        };
        // Bind to the actor the verified account belongs to.
        if verified.actor != principal.actor {
            return Ok(None);
        }
        let bytes = random_bytes::<32>()?;
        let plaintext = format!("pst_{}", URL_SAFE_NO_PAD.encode(bytes));
        let id = format!("stk_{}", uuid::Uuid::new_v4().simple());
        let (issued_sql, expires_sql) = match now {
            Some(_) => ("$4", "$5"),
            None => (
                "date_trunc('microseconds', clock_timestamp())",
                "date_trunc('microseconds', clock_timestamp()) + make_interval(secs => $4::float8)",
            ),
        };
        let sql = format!(
            "INSERT INTO signing_tickets (ticket_id, ticket_hash, actor_id, issued_at, expires_at) \
             VALUES ($1, $2, $3, {issued_sql}, {expires_sql}) RETURNING expires_at"
        );
        let query = sqlx::query(&sql)
            .bind(id)
            .bind(token_digest(&plaintext))
            .bind(principal.actor.as_str());
        let query = match now {
            Some(now) => {
                let issued = truncate_micros(now);
                query
                    .bind(issued)
                    .bind(issued + Duration::seconds(TICKET_TTL_SECS))
            }
            None => query.bind(TICKET_TTL_SECS as f64),
        };
        let row = query.fetch_one(&self.pool).await?;
        Ok(Some((plaintext, row.try_get("expires_at")?)))
    }

    /// Atomically consumes a ticket: it must belong to `actor`, be unused and
    /// not expired at `now` (the expiry instant itself is too late). Any
    /// other case — unknown, used, expired, another actor's — is `None`.
    pub async fn consume_signing_ticket(
        &self,
        actor: &ActorId,
        plaintext: &str,
        now: Timestamp,
    ) -> Result<Option<Reauth>, StoreError> {
        let row = sqlx::query(
            "UPDATE signing_tickets SET used_at = $3 \
             WHERE ticket_hash = $1 AND actor_id = $2 AND used_at IS NULL AND expires_at > $3 \
             RETURNING issued_at",
        )
        .bind(token_digest(plaintext))
        .bind(actor.as_str())
        .bind(truncate_micros(now))
        .fetch_optional(&self.pool)
        .await?;
        Self::reauth(row)
    }

    /// [`Store::consume_signing_ticket`] judged at the database clock.
    pub async fn consume_signing_ticket_db(
        &self,
        actor: &ActorId,
        plaintext: &str,
    ) -> Result<Option<Reauth>, StoreError> {
        let row = sqlx::query(
            "UPDATE signing_tickets SET used_at = date_trunc('microseconds', clock_timestamp()) \
             WHERE ticket_hash = $1 AND actor_id = $2 AND used_at IS NULL \
               AND expires_at > clock_timestamp() \
             RETURNING issued_at",
        )
        .bind(token_digest(plaintext))
        .bind(actor.as_str())
        .fetch_optional(&self.pool)
        .await?;
        Self::reauth(row)
    }

    fn reauth(row: Option<sqlx::postgres::PgRow>) -> Result<Option<Reauth>, StoreError> {
        row.map(|r| {
            Ok(Reauth {
                at: r.try_get("issued_at")?,
            })
        })
        .transpose()
    }
}
