//! Login and re-authentication throttling, kept in the database
//! (`login_attempts`).
//!
//! An attempt is blocked while the username **or** the client IP bucket has
//! at least [`MAX_FAILURES`] failures within the last [`WINDOW_MINUTES`]
//! minutes. The username's count only covers failures after that username's
//! last success (a success clears it; it never clears an IP bucket's count,
//! so an attacker's own login cannot reset their counter). IPv4 addresses
//! are bucketed per address, IPv6 by /64 (IPv4-mapped IPv6 as IPv4).
//!
//! **Atomic admission.** [`Store::begin_login`] takes transaction-scoped
//! advisory locks (username first, then IP bucket: a fixed order, so no
//! deadlock), re-checks the counters, and inserts a *pending* attempt row
//! that counts as a failure, all before any password hashing. Concurrent
//! attempts therefore serialise on the locks and see each other's pending
//! rows: at most [`MAX_FAILURES`] guesses per key are admitted per window
//! however many requests race. [`Store::finish_login`] flips the row to a
//! success. An attempt that never finishes (crash, cancelled request) stays
//! a failure. Blocked attempts are not recorded, so they never extend a
//! block. Nothing here hashes a password.
//!
//! **Purge.** Admission deletes that username's and IP bucket's rows older
//! than the window (they no longer count), so the table holds about one
//! window of activity per active key. Rows of keys that are never seen again
//! remain (residual; a periodic delete could remove them).
//!
//! **Hazards (accepted).**
//! - *Username lockout:* anyone can send five wrong passwords for a victim's
//!   username and keep them locked out for as long as they repeat it (from
//!   several IPs, indefinitely). That also blocks the victim's signing
//!   tickets, which are keyed by username.
//! - *Login-activity oracle:* a 429 reveals that someone failed recently for
//!   that username (known or not: the answer is identical, but a blocked
//!   username shows other failed attempts).
//! - Behind a proxy all clients share the proxy's address.

use chrono::Duration;
use permo_core::Timestamp;
use permo_events::truncate_micros;
use sha2::{Digest, Sha256};
use sqlx::PgConnection;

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

/// A recorded, pending attempt; settle it with [`Store::finish_login`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoginAttempt(i64);

fn key(username: &str) -> String {
    username.chars().take(MAX_USERNAME_CHARS).collect()
}

/// The counter bucket of a peer address: IPv4 per address, IPv6 by /64;
/// anything unparsable (including [`UNKNOWN_IP`]) is [`UNKNOWN_IP`].
fn ip_bucket(ip: &str) -> String {
    use std::net::IpAddr;
    match ip.parse::<IpAddr>().map(|a| a.to_canonical()) {
        Ok(IpAddr::V4(v4)) => v4.to_string(),
        Ok(IpAddr::V6(v6)) => {
            let s = v6.segments();
            format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
        }
        Err(_) => UNKNOWN_IP.to_string(),
    }
}

/// Advisory-lock key of a throttle key.
fn lock_key(kind: &str, value: &str) -> i64 {
    let digest = Sha256::digest(format!("permo-throttle:{kind}:{value}").as_bytes());
    let mut b = [0u8; 8];
    b.copy_from_slice(digest.get(..8).unwrap_or(&[0; 8]));
    i64::from_be_bytes(b)
}

/// The release time of the block on one key: the `MAX_FAILURES`-th most
/// recent counted failure, plus the window.
async fn release_of(
    conn: &mut PgConnection,
    sql: &str,
    key: &str,
    since: Timestamp,
) -> Result<Option<Timestamp>, StoreError> {
    let t: Option<Timestamp> = sqlx::query_scalar(sql)
        .bind(key)
        .bind(since)
        .bind(MAX_FAILURES - 1)
        .fetch_optional(&mut *conn)
        .await?;
    Ok(t.map(|t| t + Duration::minutes(WINDOW_MINUTES)))
}

impl Store {
    /// Admits (or refuses) an attempt by `username` from `ip` at `now`,
    /// atomically. `Ok(Ok(attempt))`: a pending failure row now exists;
    /// verify the password, then call [`Store::finish_login`].
    /// `Ok(Err(retry_after))`: blocked until the failure count drops below
    /// the limit; nothing is recorded.
    pub async fn begin_login(
        &self,
        username: &str,
        ip: &str,
        now: Timestamp,
    ) -> Result<Result<LoginAttempt, Duration>, StoreError> {
        let now = truncate_micros(now);
        let since = now - Duration::minutes(WINDOW_MINUTES);
        let username = key(username);
        let bucket = ip_bucket(ip);
        let known_ip = bucket != UNKNOWN_IP;

        let mut tx = self.pool.begin().await?;
        // Fixed order: username, then IP bucket.
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(lock_key("user", &username))
            .execute(&mut *tx)
            .await?;
        if known_ip {
            sqlx::query("SELECT pg_advisory_xact_lock($1)")
                .bind(lock_key("ip", &bucket))
                .execute(&mut *tx)
                .await?;
        }
        // Rows outside the window no longer count.
        sqlx::query("DELETE FROM login_attempts WHERE username = $1 AND attempted_at <= $2")
            .bind(&username)
            .bind(since)
            .execute(&mut *tx)
            .await?;
        if known_ip {
            sqlx::query("DELETE FROM login_attempts WHERE ip = $1 AND attempted_at <= $2")
                .bind(&bucket)
                .bind(since)
                .execute(&mut *tx)
                .await?;
        }
        let by_user = release_of(
            &mut tx,
            "SELECT attempted_at FROM login_attempts \
             WHERE username = $1 AND NOT success AND attempted_at > $2 \
               AND id > COALESCE((SELECT MAX(id) FROM login_attempts \
                                  WHERE username = $1 AND success), 0) \
             ORDER BY attempted_at DESC, id DESC OFFSET $3 LIMIT 1",
            &username,
            since,
        )
        .await?;
        let by_ip = if known_ip {
            release_of(
                &mut tx,
                "SELECT attempted_at FROM login_attempts \
                 WHERE ip = $1 AND NOT success AND attempted_at > $2 \
                 ORDER BY attempted_at DESC, id DESC OFFSET $3 LIMIT 1",
                &bucket,
                since,
            )
            .await?
        } else {
            None
        };
        if let Some(release) = [by_user, by_ip].into_iter().flatten().max() {
            tx.rollback().await?;
            return Ok(Err((release - now).max(Duration::milliseconds(1))));
        }
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO login_attempts (username, ip, attempted_at, success) \
             VALUES ($1, $2, $3, false) RETURNING id",
        )
        .bind(&username)
        .bind(&bucket)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Ok(LoginAttempt(id)))
    }

    /// Settles an admitted attempt: `success` marks it a success (clearing
    /// the username's earlier failures); otherwise it stays a failure.
    pub async fn finish_login(
        &self,
        attempt: LoginAttempt,
        success: bool,
    ) -> Result<(), StoreError> {
        if success {
            sqlx::query("UPDATE login_attempts SET success = true WHERE id = $1")
                .bind(attempt.0)
                .execute(&self.pool)
                .await?;
        }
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
