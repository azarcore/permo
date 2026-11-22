//! Login and re-authentication throttling, kept in the database
//! (`login_attempts`).
//!
//! An attempt is blocked while the username **or** the client IP has at
//! least [`MAX_FAILURES`] failures within the last [`WINDOW_MINUTES`]
//! minutes. The username's count only covers failures after that username's
//! last success (a success clears it; it never clears an IP's count, so an
//! attacker's own login cannot reset their counter). Blocked attempts are
//! not recorded, so they never extend a block. Nothing here hashes a
//! password: callers check first and run argon2 only when allowed.

use chrono::Duration;
use permo_core::Timestamp;
use permo_events::truncate_micros;

use crate::accounts::AccountId;
use crate::{Store, StoreError};

/// Failures within the window that block further attempts.
pub const MAX_FAILURES: i64 = 5;
/// Length of the failure window, and of a block.
pub const WINDOW_MINUTES: i64 = 15;
/// Stand-in for a connection without a known peer address; it is recorded
/// but never counted as a shared IP (that would block every such client).
pub const UNKNOWN_IP: &str = "unknown";
/// Longest username stored (characters); an attacker chooses the text.
const MAX_USERNAME_CHARS: usize = 256;

fn key(username: &str) -> String {
    username.chars().take(MAX_USERNAME_CHARS).collect()
}

impl Store {
    /// `Ok(Ok(()))` when an attempt by `username` from `ip` may proceed at
    /// `now`; `Ok(Err(retry_after))` while blocked (the time until the
    /// failure count drops below the limit).
    pub async fn login_allowed(
        &self,
        username: &str,
        ip: &str,
        now: Timestamp,
    ) -> Result<Result<(), Duration>, StoreError> {
        let since = truncate_micros(now) - Duration::minutes(WINDOW_MINUTES);
        let username = key(username);
        // The MAX_FAILURES-th most recent failure in the window: the block
        // lasts until it leaves the window.
        let by_user: Option<Timestamp> = sqlx::query_scalar(
            "SELECT attempted_at FROM login_attempts \
             WHERE username = $1 AND NOT success AND attempted_at > $2 \
               AND id > COALESCE((SELECT MAX(id) FROM login_attempts \
                                  WHERE username = $1 AND success), 0) \
             ORDER BY attempted_at DESC, id DESC OFFSET $3 LIMIT 1",
        )
        .bind(&username)
        .bind(since)
        .bind(MAX_FAILURES - 1)
        .fetch_optional(&self.pool)
        .await?;
        let by_ip: Option<Timestamp> = if ip == UNKNOWN_IP {
            None
        } else {
            sqlx::query_scalar(
                "SELECT attempted_at FROM login_attempts \
                 WHERE ip = $1 AND NOT success AND attempted_at > $2 \
                 ORDER BY attempted_at DESC, id DESC OFFSET $3 LIMIT 1",
            )
            .bind(ip)
            .bind(since)
            .bind(MAX_FAILURES - 1)
            .fetch_optional(&self.pool)
            .await?
        };
        let release = [by_user, by_ip]
            .into_iter()
            .flatten()
            .map(|t| t + Duration::minutes(WINDOW_MINUTES))
            .max();
        Ok(match release {
            None => Ok(()),
            Some(release) => Err((release - truncate_micros(now)).max(Duration::seconds(1))),
        })
    }

    /// Records the outcome of an attempt (only for attempts that were
    /// allowed to proceed).
    pub async fn record_login(
        &self,
        username: &str,
        ip: &str,
        success: bool,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO login_attempts (username, ip, attempted_at, success) \
             VALUES ($1, $2, $3, $4)",
        )
        .bind(key(username))
        .bind(ip)
        .bind(truncate_micros(now))
        .bind(success)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The login name of an account (for keying throttle counters when the
    /// caller is identified by a token).
    pub async fn username_of(&self, account: &AccountId) -> Result<Option<String>, StoreError> {
        Ok(
            sqlx::query_scalar("SELECT username FROM accounts WHERE account_id = $1")
                .bind(account.as_str())
                .fetch_optional(&self.pool)
                .await?,
        )
    }
}
