//! The erasable texts of training records (competency design §5.2, ruling
//! C9): a record's certificate reference and its withdrawal reason. The
//! event log carries only `sha256(salt ‖ text)` (64 lowercase hex), where
//! `salt` is 16 random bytes (hex) drawn for that one text and kept here
//! with it. Erasing the record's subject nulls both texts and both salts,
//! so the logged hash can no longer be checked against a guessed
//! certificate number.
//!
//! Rows are written only through a [`SiteWrite`], in the transaction that
//! appends the training event, and only for an accepted command: a refused
//! command leaves no text behind, and an event is never without its text
//! (unless erased).

use std::collections::BTreeMap;

use permo_core::{ActorId, SiteId};
use permo_events::text_hash;
use sqlx::Row;

use crate::accounts::random_bytes;
use crate::write::SiteWrite;
use crate::{Store, StoreError};

/// A text with its fresh random salt and the hash the event carries.
#[derive(Clone, PartialEq, Eq)]
pub struct SaltedText {
    pub text: String,
    /// 32 lowercase hex characters (16 OS-random bytes).
    pub salt: String,
    /// `sha256(salt ‖ text)`, 64 lowercase hex characters.
    pub sha256: String,
}

impl std::fmt::Debug for SaltedText {
    // The text is personal data: never in logs or panics.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SaltedText")
            .field("sha256", &self.sha256)
            .finish_non_exhaustive()
    }
}

impl SaltedText {
    /// `text` with a fresh salt from the OS random source.
    pub fn new(text: &str) -> Result<SaltedText, StoreError> {
        let salt = hex::encode(random_bytes::<16>()?);
        Ok(SaltedText::with_salt(text, salt))
    }

    /// `text` with the given salt (for checking a stored text).
    pub fn with_salt(text: &str, salt: String) -> SaltedText {
        let sha256 = salted_hash(&salt, text);
        SaltedText {
            text: text.to_string(),
            salt,
            sha256,
        }
    }
}

/// `sha256(salt ‖ text)` as lowercase hex.
pub fn salted_hash(salt: &str, text: &str) -> String {
    text_hash(&format!("{salt}{text}"))
}

/// A training text to keep with the event that carries its hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrainingText {
    /// The certificate reference of a `RecordTraining`.
    Certificate(SaltedText),
    /// The reason of a `WithdrawTraining`.
    WithdrawalReason(SaltedText),
}

impl TrainingText {
    pub fn salted(&self) -> &SaltedText {
        match self {
            TrainingText::Certificate(s) | TrainingText::WithdrawalReason(s) => s,
        }
    }
}

/// The stored texts of one record. Each text and salt is `None` once the
/// subject is erased (and a text not given yet, e.g. no withdrawal).
#[derive(Clone, PartialEq, Eq)]
pub struct TrainingTexts {
    /// The record's subject.
    pub actor: ActorId,
    pub certificate: Option<String>,
    pub certificate_salt: Option<String>,
    pub withdrawal_reason: Option<String>,
    pub reason_salt: Option<String>,
}

impl std::fmt::Debug for TrainingTexts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrainingTexts")
            .field("actor", &self.actor)
            .field("certificate", &self.certificate.as_ref().map(|_| ".."))
            .field(
                "withdrawal_reason",
                &self.withdrawal_reason.as_ref().map(|_| ".."),
            )
            .finish_non_exhaustive()
    }
}

impl SiteWrite {
    /// Keeps the certificate text of record `record` (subject `actor`) of
    /// this site, in the write's transaction.
    pub async fn put_training_certificate(
        &mut self,
        record: &str,
        actor: &ActorId,
        certificate: &SaltedText,
    ) -> Result<(), StoreError> {
        let site = self.site().clone();
        sqlx::query(
            "INSERT INTO training_texts \
             (site_id, record_id, actor_id, certificate, certificate_salt) \
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(site.as_str())
        .bind(record)
        .bind(actor.as_str())
        .bind(&certificate.text)
        .bind(&certificate.salt)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Keeps the withdrawal reason of record `record` (subject `actor`) of
    /// this site, in the write's transaction (a row is created for a record
    /// that has none). When the subject is already erased only the event's
    /// hash is kept: no reason text and no salt, as erasure would have left
    /// them. The subject's row is read `FOR SHARE`, so an erasure running
    /// at the same time either finishes first (and is seen here) or waits
    /// for this write and then nulls the row.
    pub async fn put_training_withdrawal(
        &mut self,
        record: &str,
        actor: &ActorId,
        reason: &SaltedText,
    ) -> Result<(), StoreError> {
        let site = self.site().clone();
        let erased: Option<bool> = sqlx::query_scalar(
            "SELECT erased_at IS NOT NULL FROM actors WHERE actor_id = $1 FOR SHARE",
        )
        .bind(actor.as_str())
        .fetch_optional(self.conn())
        .await?;
        let (text, salt) = if erased.unwrap_or(false) {
            (None, None)
        } else {
            (Some(&reason.text), Some(&reason.salt))
        };
        sqlx::query(
            "INSERT INTO training_texts \
             (site_id, record_id, actor_id, withdrawal_reason, reason_salt) \
             VALUES ($1, $2, $3, $4, $5) \
             ON CONFLICT (site_id, record_id) DO UPDATE \
             SET withdrawal_reason = EXCLUDED.withdrawal_reason, \
                 reason_salt = EXCLUDED.reason_salt",
        )
        .bind(site.as_str())
        .bind(record)
        .bind(actor.as_str())
        .bind(text)
        .bind(salt)
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

impl Store {
    /// The stored texts of every training record of `site` that has a row,
    /// by record id.
    pub async fn training_texts(
        &self,
        site: &SiteId,
    ) -> Result<BTreeMap<String, TrainingTexts>, StoreError> {
        let rows = sqlx::query(
            "SELECT record_id, actor_id, certificate, certificate_salt, \
             withdrawal_reason, reason_salt FROM training_texts WHERE site_id = $1",
        )
        .bind(site.as_str())
        .fetch_all(&self.pool)
        .await?;
        let mut out = BTreeMap::new();
        for row in rows {
            let record: String = row.try_get("record_id")?;
            let actor: String = row.try_get("actor_id")?;
            out.insert(
                record,
                TrainingTexts {
                    actor: ActorId::new(actor),
                    certificate: row.try_get("certificate")?,
                    certificate_salt: row.try_get("certificate_salt")?,
                    withdrawal_reason: row.try_get("withdrawal_reason")?,
                    reason_salt: row.try_get("reason_salt")?,
                },
            );
        }
        Ok(out)
    }
}
