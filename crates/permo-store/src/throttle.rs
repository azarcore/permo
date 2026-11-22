//! Login and re-authentication throttling, kept in the database
//! (`login_attempts`).
//!
//! Two independent kinds of attempt (column `kind`, ruling S19):
//!
//! - **Login** (`POST /api/auth/token`, [`Store::begin_login`]): blocked while
//!   the username **or** the client IP bucket has at least [`MAX_FAILURES`]
//!   login failures within the last [`WINDOW_MINUTES`] minutes.
//! - **Re-authentication** (`POST /api/auth/signing-ticket`,
//!   [`Store::begin_reauth`]): the caller already holds a valid token, so it
//!   is blocked only while that account has at least [`MAX_FAILURES`]
//!   re-authentication failures within the window. Anonymous login failures
//!   and the IP bucket never block it, and its failures never count toward
//!   the username's (or the IP bucket's) login lockout.
//!
//! A key's count only covers failures after that key's last success of the
//! same kind (a success clears it; it never clears an IP bucket's count, so
//! an attacker's own login cannot reset their counter). IPv4 addresses are
//! bucketed per address, IPv6 by /64 (IPv4-mapped IPv6 as IPv4); the `ip`
//! column stores the bucket, not the raw address.
//!
//! **Atomic admission.** Admission takes transaction-scoped advisory locks
//! (in a namespace per kind; for logins username first, then IP bucket: a
//! fixed order, so no deadlock), re-checks the counters, and inserts a
//! *pending* attempt row that counts as a failure, all before any password
//! hashing. Concurrent attempts therefore serialise on the locks and see
//! each other's pending rows: at most [`MAX_FAILURES`] guesses per key are
//! admitted per window however many requests race. [`Store::finish_login`]
//! flips the row to a success. An attempt that never finishes (crash,
//! cancelled request) stays a failure. Blocked attempts are not recorded, so
//! they never extend a block. Nothing here hashes a password.
//!
//! **Purge.** Admission deletes that key's rows of its kind older than the
//! window (they no longer count), so the table holds about one window of
//! activity per active key. Rows of keys that are never seen again remain
//! (residual; a periodic delete could remove them).
//!
//! **Hazards (accepted).**
//! - *Username lockout:* anyone can send five wrong passwords for a victim's
//!   username and keep the victim's *login* locked out for as long as they
//!   repeat it (from several IPs, indefinitely). It no longer blocks the
//!   victim's signing tickets (stop-work and override signing), which are
//!   throttled per account apart from logins.
//! - *Re-authentication guesses:* a stolen token's holder gets
//!   [`MAX_FAILURES`] password guesses per window per account.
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

/// The kind of an attempt (column `kind`); each kind has its own counters
/// and advisory-lock namespace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Login,
    Reauth,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Login => "login",
            Kind::Reauth => "reauth",
        }
    }

    /// Advisory-lock namespace of the per-username counter.
    fn user_lock(self) -> &'static str {
        match self {
            Kind::Login => "user",
            Kind::Reauth => "reauth-user",
        }
    }
}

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
    kind: &str,
    sql: &str,
    key: &str,
    since: Timestamp,
) -> Result<Option<Timestamp>, StoreError> {
    let t: Option<Timestamp> = sqlx::query_scalar(sql)
        .bind(key)
        .bind(since)
        .bind(MAX_FAILURES - 1)
        .bind(kind)
        .fetch_optional(&mut *conn)
        .await?;
    Ok(t.map(|t| t + Duration::minutes(WINDOW_MINUTES)))
}

impl Store {
    /// Admits (or refuses) a login attempt by `username` from `ip` at
    /// `now`, atomically. `Ok(Ok(attempt))`: a pending failure row now
    /// exists; verify the password, then call [`Store::finish_login`].
    /// `Ok(Err(retry_after))`: blocked until the failure count drops below
    /// the limit; nothing is recorded.
    pub async fn begin_login(
        &self,
        username: &str,
        ip: &str,
        now: Timestamp,
    ) -> Result<Result<LoginAttempt, Duration>, StoreError> {
        self.begin_attempt(Kind::Login, username, ip, now).await
    }

    /// Admits (or refuses) a re-authentication attempt for the account
    /// whose login name is `username`, like [`Store::begin_login`] but
    /// counted per account only, apart from logins: `ip` is recorded (as
    /// its bucket) but neither checked nor counted.
    pub async fn begin_reauth(
        &self,
        username: &str,
        ip: &str,
        now: Timestamp,
    ) -> Result<Result<LoginAttempt, Duration>, StoreError> {
        self.begin_attempt(Kind::Reauth, username, ip, now).await
    }

    async fn begin_attempt(
        &self,
        kind: Kind,
        username: &str,
        ip: &str,
        now: Timestamp,
    ) -> Result<Result<LoginAttempt, Duration>, StoreError> {
        let now = truncate_micros(now);
        let since = now - Duration::minutes(WINDOW_MINUTES);
        let username = key(username);
        let bucket = ip_bucket(ip);
        // Only logins count per IP bucket, and never the unknown one.
        let ip_counted = kind == Kind::Login && bucket != UNKNOWN_IP;
        let k = kind.as_str();

        let mut tx = self.pool.begin().await?;
        // Fixed order: username, then IP bucket.
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(lock_key(kind.user_lock(), &username))
            .execute(&mut *tx)
            .await?;
        if ip_counted {
            sqlx::query("SELECT pg_advisory_xact_lock($1)")
                .bind(lock_key("ip", &bucket))
                .execute(&mut *tx)
                .await?;
        }
        // Rows outside the window no longer count.
        sqlx::query(
            "DELETE FROM login_attempts \
             WHERE kind = $1 AND username = $2 AND attempted_at <= $3",
        )
        .bind(k)
        .bind(&username)
        .bind(since)
        .execute(&mut *tx)
        .await?;
        if ip_counted {
            sqlx::query(
                "DELETE FROM login_attempts \
                 WHERE kind = 'login' AND ip = $1 AND attempted_at <= $2",
            )
            .bind(&bucket)
            .bind(since)
            .execute(&mut *tx)
            .await?;
        }
        let by_user = release_of(
            &mut tx,
            k,
            "SELECT attempted_at FROM login_attempts \
             WHERE kind = $4 AND username = $1 AND NOT success AND attempted_at > $2 \
               AND id > COALESCE((SELECT MAX(id) FROM login_attempts \
                                  WHERE kind = $4 AND username = $1 AND success), 0) \
             ORDER BY attempted_at DESC, id DESC OFFSET $3 LIMIT 1",
            &username,
            since,
        )
        .await?;
        let by_ip = if ip_counted {
            release_of(
                &mut tx,
                k,
                "SELECT attempted_at FROM login_attempts \
                 WHERE kind = $4 AND ip = $1 AND NOT success AND attempted_at > $2 \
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
            "INSERT INTO login_attempts (username, ip, attempted_at, success, kind) \
             VALUES ($1, $2, $3, false, $4) RETURNING id",
        )
        .bind(&username)
        .bind(&bucket)
        .bind(now)
        .bind(k)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Ok(LoginAttempt(id)))
    }

    /// Settles an admitted attempt (of either kind): `success` marks it a
    /// success (clearing the key's earlier failures of that kind); otherwise
    /// it stays a failure.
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
