//! Accounts (login handles + argon2id password hashes) and API tokens.
//!
//! Plaintext tokens are 32 OS-random bytes shown once as `pm_<base64url>`;
//! only their SHA-256 hex is stored. Usernames are login handles, not names,
//! and never appear in events.

use std::sync::OnceLock;

use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use permo_core::{ActorId, Timestamp};
use permo_events::truncate_micros;
use rand::TryRngCore;
use rand::rngs::OsRng;
use sha2::{Digest, Sha256};
use sqlx::Row;

use crate::{Store, StoreError};

const MIN_PASSWORD_CHARS: usize = 12;

macro_rules! string_id {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            pub fn new(s: impl Into<String>) -> Self {
                Self(s.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}

string_id!(
    /// Opaque account id, `acc_<uuid simple>`.
    AccountId
);
string_id!(
    /// Opaque API token id, `tok_<uuid simple>` (not the secret).
    TokenId
);

/// An authenticated caller: the account and the actor it acts as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Principal {
    pub account: AccountId,
    pub actor: ActorId,
}

fn random_bytes<const N: usize>() -> Result<[u8; N], StoreError> {
    let mut buf = [0u8; N];
    OsRng
        .try_fill_bytes(&mut buf)
        .map_err(|e| StoreError::Crypto(format!("os rng: {e}")))?;
    Ok(buf)
}

fn hash_password(password: &str) -> Result<String, StoreError> {
    let salt_bytes = random_bytes::<16>()?;
    let salt = SaltString::encode_b64(&salt_bytes)
        .map_err(|e| StoreError::Crypto(format!("salt: {e}")))?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| StoreError::Crypto(format!("argon2: {e}")))
}

/// Verifies against a stored PHC string; malformed hashes never verify.
fn password_matches(password: &str, phc: &str) -> bool {
    match PasswordHash::new(phc) {
        Ok(parsed) => Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

/// A fixed argon2id hash verified when the username is unknown, so a miss
/// costs about as much as a wrong password.
fn dummy_hash() -> Option<&'static str> {
    static DUMMY: OnceLock<Option<String>> = OnceLock::new();
    DUMMY
        .get_or_init(|| hash_password("permo-dummy-password-for-timing").ok())
        .as_deref()
}

fn token_digest(plaintext: &str) -> String {
    hex::encode(Sha256::digest(plaintext.as_bytes()))
}

impl Store {
    /// Creates a login for an existing, non-erased actor. Passwords shorter
    /// than 12 characters → `WeakPassword`; unknown or erased actor →
    /// `ActorNotFound`.
    pub async fn create_account(
        &self,
        actor: &ActorId,
        username: &str,
        password: &str,
        now: Timestamp,
    ) -> Result<AccountId, StoreError> {
        if password.chars().count() < MIN_PASSWORD_CHARS {
            return Err(StoreError::WeakPassword);
        }
        let mut tx = self.pool.begin().await?;
        // Lock the actor row so a concurrent erasure cannot slip between the
        // check and the insert.
        let row = sqlx::query("SELECT erased_at FROM actors WHERE actor_id = $1 FOR UPDATE")
            .bind(actor.as_str())
            .fetch_optional(&mut *tx)
            .await?;
        let erased: Option<Option<Timestamp>> = row.map(|r| r.try_get("erased_at")).transpose()?;
        match erased {
            Some(None) => {}
            _ => return Err(StoreError::ActorNotFound),
        }
        let hash = hash_password(password)?;
        let id = AccountId::new(format!("acc_{}", uuid::Uuid::new_v4().simple()));
        sqlx::query(
            "INSERT INTO accounts (account_id, actor_id, username, password_hash, created_at) \
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(id.as_str())
        .bind(actor.as_str())
        .bind(username)
        .bind(hash)
        .bind(truncate_micros(now))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Checks a login. Unknown user, wrong password, disabled account and
    /// erased actor all answer `None`; an unknown user still pays for an
    /// argon2 verification.
    pub async fn verify_password(
        &self,
        username: &str,
        password: &str,
    ) -> Result<Option<Principal>, StoreError> {
        let row = sqlx::query(
            "SELECT a.account_id, a.actor_id, a.password_hash, a.disabled_at, p.erased_at \
             FROM accounts a JOIN actors p ON p.actor_id = a.actor_id \
             WHERE a.username = $1",
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            if let Some(dummy) = dummy_hash() {
                let _ = password_matches(password, dummy);
            }
            return Ok(None);
        };
        let phc: String = row.try_get("password_hash")?;
        let ok = password_matches(password, &phc);
        let disabled: Option<Timestamp> = row.try_get("disabled_at")?;
        let erased: Option<Timestamp> = row.try_get("erased_at")?;
        if !ok || disabled.is_some() || erased.is_some() {
            return Ok(None);
        }
        Ok(Some(Principal {
            account: AccountId::new(row.try_get::<String, _>("account_id")?),
            actor: ActorId::new(row.try_get::<String, _>("actor_id")?),
        }))
    }

    /// Issues a token; the plaintext (`pm_<base64url>`) is returned once and
    /// only its SHA-256 hex is stored.
    pub async fn issue_token(
        &self,
        account: &AccountId,
        label: &str,
        now: Timestamp,
    ) -> Result<(TokenId, String), StoreError> {
        let bytes = random_bytes::<32>()?;
        let plaintext = format!("pm_{}", URL_SAFE_NO_PAD.encode(bytes));
        let id = TokenId::new(format!("tok_{}", uuid::Uuid::new_v4().simple()));
        sqlx::query(
            "INSERT INTO api_tokens (token_id, account_id, token_hash, label, created_at) \
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(id.as_str())
        .bind(account.as_str())
        .bind(token_digest(&plaintext))
        .bind(label)
        .bind(truncate_micros(now))
        .execute(&self.pool)
        .await?;
        Ok((id, plaintext))
    }

    /// Resolves a token to its principal: the token must not be revoked, the
    /// account not disabled and the actor not erased.
    pub async fn authenticate_token(
        &self,
        plaintext: &str,
    ) -> Result<Option<Principal>, StoreError> {
        let row = sqlx::query(
            "SELECT a.account_id, a.actor_id \
             FROM api_tokens t \
             JOIN accounts a ON a.account_id = t.account_id \
             JOIN actors p ON p.actor_id = a.actor_id \
             WHERE t.token_hash = $1 AND t.revoked_at IS NULL \
               AND a.disabled_at IS NULL AND p.erased_at IS NULL",
        )
        .bind(token_digest(plaintext))
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| {
            Ok(Principal {
                account: AccountId::new(r.try_get::<String, _>("account_id")?),
                actor: ActorId::new(r.try_get::<String, _>("actor_id")?),
            })
        })
        .transpose()
    }

    /// Revokes a token (first revocation time is kept). Unknown id →
    /// `TokenNotFound`.
    pub async fn revoke_token(&self, token: &TokenId, now: Timestamp) -> Result<(), StoreError> {
        let done = sqlx::query(
            "UPDATE api_tokens SET revoked_at = COALESCE(revoked_at, $2) WHERE token_id = $1",
        )
        .bind(token.as_str())
        .bind(truncate_micros(now))
        .execute(&self.pool)
        .await?;
        if done.rows_affected() == 0 {
            return Err(StoreError::TokenNotFound);
        }
        Ok(())
    }

    /// Disables an account (first time kept). Its tokens stop authenticating
    /// at once. Unknown id → `AccountNotFound`.
    pub async fn disable_account(
        &self,
        account: &AccountId,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        let done = sqlx::query(
            "UPDATE accounts SET disabled_at = COALESCE(disabled_at, $2) WHERE account_id = $1",
        )
        .bind(account.as_str())
        .bind(truncate_micros(now))
        .execute(&self.pool)
        .await?;
        if done.rows_affected() == 0 {
            return Err(StoreError::AccountNotFound);
        }
        Ok(())
    }
}
