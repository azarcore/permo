use chrono::NaiveDate;
use permo_core::{ActorId, CourseId, Timestamp, TrainingRecordId};

/// A training record taken back by someone other than its subject.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Withdrawal {
    pub by: ActorId,
    pub at: Timestamp,
    /// Hex SHA-256 of the reason text (the text itself is erasable).
    pub reason_sha256: String,
}

/// One course passed by one person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrainingRecord {
    pub id: TrainingRecordId,
    pub actor: ActorId,
    pub course: CourseId,
    pub passed_on: NaiveDate,
    /// The last day the training counts.
    pub expires_on: NaiveDate,
    /// Hex SHA-256 of the certificate text (the text itself is erasable).
    pub certificate_sha256: String,
    pub recorded_by: ActorId,
    pub recorded_at: Timestamp,
    pub withdrawn: Option<Withdrawal>,
}

impl TrainingRecord {
    /// Current through the whole of its expiry day (UTC), from its pass
    /// day, and not withdrawn.
    pub fn is_current(&self, now: Timestamp) -> bool {
        let day = now.date_naive();
        self.withdrawn.is_none() && self.passed_on <= day && day <= self.expires_on
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CompetencyError {
    #[error("unknown course")]
    UnknownCourse,
    #[error("bad training dates")]
    BadTrainingDates,
    #[error("training cannot be recorded or withdrawn by its own subject")]
    SelfRecording,
    #[error("unknown training record")]
    UnknownTrainingRecord,
    #[error("training record already withdrawn")]
    AlreadyWithdrawn,
}
