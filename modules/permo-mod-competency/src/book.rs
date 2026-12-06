use std::collections::BTreeSet;

use chrono::{Days, Months, NaiveDate};
use permo_core::{ActorId, CourseId, Timestamp, TrainingRecordId};
use permo_pack::PackSet;

use crate::model::{CompetencyError, TrainingRecord, Withdrawal};

/// The `n` of record id `TR-<n>` (`None`, sorting first, for any other id:
/// a record id is always generated as `TR-<n>`).
fn record_number(id: &TrainingRecordId) -> Option<u64> {
    id.as_str().strip_prefix("TR-")?.parse().ok()
}

/// Training records of one site. Every method validates before it changes
/// anything. Signatures and roles are checked by the runtime.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompetencyBook {
    records: Vec<TrainingRecord>,
}

impl CompetencyBook {
    pub fn new() -> CompetencyBook {
        CompetencyBook::default()
    }

    /// Restores a book from recorded records, as given. Only for rebuilding
    /// a site from recorded effects or a checkpoint.
    pub fn from_parts(records: Vec<TrainingRecord>) -> CompetencyBook {
        CompetencyBook { records }
    }

    pub fn records(&self) -> &[TrainingRecord] {
        &self.records
    }

    /// Records `actor` passing `course`, as `TR-<n>`. `expires_on` defaults
    /// to the pass date plus the course's validity, less a day; an explicit
    /// date later than that default is refused. A course with no validity
    /// needs an explicit date. A pass dated after `now` is refused.
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        packs: &PackSet,
        actor: &ActorId,
        course: &CourseId,
        passed_on: NaiveDate,
        expires_on: Option<NaiveDate>,
        certificate_sha256: String,
        by: &ActorId,
        now: Timestamp,
    ) -> Result<&TrainingRecord, CompetencyError> {
        if actor == by {
            return Err(CompetencyError::SelfRecording);
        }
        let def = packs.course(course).ok_or(CompetencyError::UnknownCourse)?;
        if passed_on > now.date_naive() {
            return Err(CompetencyError::BadTrainingDates);
        }
        let default = match def.valid_for_months {
            Some(m) => Some(
                passed_on
                    .checked_add_months(Months::new(m))
                    .and_then(|d| d.checked_sub_days(Days::new(1)))
                    .ok_or(CompetencyError::BadTrainingDates)?,
            ),
            None => None,
        };
        let expires_on = match (expires_on, default) {
            (Some(e), Some(d)) if e > d => return Err(CompetencyError::BadTrainingDates),
            (Some(e), _) => e,
            (None, Some(d)) => d,
            (None, None) => return Err(CompetencyError::BadTrainingDates),
        };
        if expires_on <= passed_on {
            return Err(CompetencyError::BadTrainingDates);
        }
        let id = TrainingRecordId::new(format!("TR-{}", self.records.len() + 1));
        self.records.push(TrainingRecord {
            id,
            actor: actor.clone(),
            course: course.clone(),
            passed_on,
            expires_on,
            certificate_sha256,
            recorded_by: by.clone(),
            recorded_at: now,
            withdrawn: None,
        });
        self.records
            .last()
            .ok_or(CompetencyError::UnknownTrainingRecord)
    }

    /// Withdraws a record. Not by its own subject.
    pub fn withdraw(
        &mut self,
        id: &TrainingRecordId,
        reason_sha256: String,
        by: &ActorId,
        now: Timestamp,
    ) -> Result<&TrainingRecord, CompetencyError> {
        let rec = self
            .records
            .iter_mut()
            .find(|r| &r.id == id)
            .ok_or(CompetencyError::UnknownTrainingRecord)?;
        if &rec.actor == by {
            return Err(CompetencyError::SelfRecording);
        }
        if rec.withdrawn.is_some() {
            return Err(CompetencyError::AlreadyWithdrawn);
        }
        rec.withdrawn = Some(Withdrawal {
            by: by.clone(),
            at: now,
            reason_sha256,
        });
        Ok(rec)
    }

    /// The current record of `course` for `actor` that expires first (the
    /// one whose lapse matters first); ties go to the lower record number
    /// (`TR-9` before `TR-10`).
    pub fn current(
        &self,
        actor: &ActorId,
        course: &CourseId,
        now: Timestamp,
    ) -> Option<&TrainingRecord> {
        self.records
            .iter()
            .filter(|r| &r.actor == actor && &r.course == course && r.is_current(now))
            .min_by_key(|r| (r.expires_on, record_number(&r.id), &r.id))
    }

    /// The courses among `courses` that `actor` has no current record of.
    pub fn missing(
        &self,
        actor: &ActorId,
        courses: &BTreeSet<CourseId>,
        now: Timestamp,
    ) -> BTreeSet<CourseId> {
        courses
            .iter()
            .filter(|c| self.current(actor, c, now).is_none())
            .cloned()
            .collect()
    }
}
