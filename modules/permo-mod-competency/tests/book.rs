#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use std::collections::BTreeSet;
use std::path::Path;

use chrono::{NaiveDate, TimeZone, Utc};
use permo_core::{ActorId, CourseId, Timestamp, TrainingRecordId};
use permo_mod_competency::{CompetencyBook, CompetencyError};
use permo_pack::{PackSet, load_pack, load_vocabulary};

fn packs() -> PackSet {
    let vocab = load_vocabulary(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../packs/_vocabulary/hazards.toml"
    )))
    .unwrap();
    let pack = load_pack(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../packs/facility-maintenance"
    )))
    .unwrap();
    PackSet::new(vec![pack], &vocab, vec![]).unwrap()
}

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}
fn at(y: i32, m: u32, day: u32, h: u32, mi: u32, s: u32) -> Timestamp {
    Utc.with_ymd_and_hms(y, m, day, h, mi, s).unwrap()
}
fn a(s: &str) -> ActorId {
    ActorId::new(s)
}
fn c(s: &str) -> CourseId {
    CourseId::new(s)
}

#[test]
fn record_defaults_expiry_from_course() {
    let mut book = CompetencyBook::new();
    let now = at(2026, 3, 5, 9, 0, 0);
    let r = book
        .record(
            &packs(),
            &a("ann"),
            &c("gas-testing"),
            d(2026, 3, 4),
            None,
            "h".into(),
            &a("boss"),
            now,
        )
        .unwrap();
    assert_eq!(r.id, TrainingRecordId::new("TR-1"));
    assert_eq!(r.expires_on, d(2029, 3, 3));
    let r2 = book
        .record(
            &packs(),
            &a("ann"),
            &c("fire-watch"),
            d(2026, 3, 4),
            None,
            "h".into(),
            &a("boss"),
            now,
        )
        .unwrap();
    assert_eq!(r2.id, TrainingRecordId::new("TR-2"));
    assert_eq!(book.records().len(), 2);
}

#[test]
fn explicit_expiry_after_default_refused() {
    let mut book = CompetencyBook::new();
    let now = at(2026, 3, 5, 9, 0, 0);
    let p = packs();
    let go = |book: &mut CompetencyBook, course: &str, e| {
        book.record(
            &p,
            &a("ann"),
            &c(course),
            d(2026, 3, 4),
            e,
            "h".into(),
            &a("boss"),
            now,
        )
        .map(|r| r.expires_on)
    };
    assert_eq!(
        go(&mut book, "gas-testing", Some(d(2029, 3, 4))),
        Err(CompetencyError::BadTrainingDates)
    );
    assert_eq!(
        go(&mut book, "gas-testing", Some(d(2029, 3, 3))),
        Ok(d(2029, 3, 3))
    );
    // earlier is fine; before the pass is not
    assert_eq!(
        go(&mut book, "gas-testing", Some(d(2027, 1, 1))),
        Ok(d(2027, 1, 1))
    );
    assert_eq!(
        go(&mut book, "gas-testing", Some(d(2026, 3, 3))),
        Err(CompetencyError::BadTrainingDates)
    );
    // expiring on the pass day itself is refused too
    assert_eq!(
        go(&mut book, "gas-testing", Some(d(2026, 3, 4))),
        Err(CompetencyError::BadTrainingDates)
    );
    assert_eq!(
        go(&mut book, "nope", None),
        Err(CompetencyError::UnknownCourse)
    );
    assert_eq!(book.records().len(), 2);
}

#[test]
fn future_pass_refused() {
    let mut book = CompetencyBook::new();
    let now = at(2026, 3, 5, 9, 0, 0);
    let p = packs();
    let go = |book: &mut CompetencyBook, day| {
        book.record(
            &p,
            &a("ann"),
            &c("gas-testing"),
            day,
            None,
            "h".into(),
            &a("boss"),
            now,
        )
        .map(|_| ())
    };
    assert_eq!(
        go(&mut book, d(2026, 3, 6)),
        Err(CompetencyError::BadTrainingDates)
    );
    assert_eq!(go(&mut book, d(2026, 3, 5)), Ok(()));
}

#[test]
fn self_recording_refused() {
    let mut book = CompetencyBook::new();
    let now = at(2026, 3, 5, 9, 0, 0);
    let p = packs();
    assert_eq!(
        book.record(
            &p,
            &a("ann"),
            &c("gas-testing"),
            d(2026, 3, 4),
            None,
            "h".into(),
            &a("ann"),
            now
        )
        .map(|_| ()),
        Err(CompetencyError::SelfRecording)
    );
    assert!(book.records().is_empty());
    book.record(
        &p,
        &a("ann"),
        &c("gas-testing"),
        d(2026, 3, 4),
        None,
        "h".into(),
        &a("boss"),
        now,
    )
    .unwrap();
    let id = TrainingRecordId::new("TR-1");
    assert_eq!(
        book.withdraw(&id, "r".into(), &a("ann"), now).map(|_| ()),
        Err(CompetencyError::SelfRecording)
    );
    assert!(book.records()[0].withdrawn.is_none());
}

#[test]
fn training_current_through_its_expiry_day() {
    let mut book = CompetencyBook::new();
    let p = packs();
    book.record(
        &p,
        &a("ann"),
        &c("gas-testing"),
        d(2026, 1, 1),
        Some(d(2026, 12, 6)),
        "h".into(),
        &a("boss"),
        at(2026, 1, 1, 9, 0, 0),
    )
    .unwrap();
    let cur = |t| book.current(&a("ann"), &c("gas-testing"), t).is_some();
    assert!(cur(at(2026, 12, 6, 23, 59, 59)));
    assert!(!cur(at(2026, 12, 7, 0, 0, 0)));
    // from the pass day, not before
    assert!(cur(at(2026, 1, 1, 0, 0, 0)));
    assert!(!cur(at(2025, 12, 31, 23, 59, 59)));
    // other people and courses are not covered
    assert!(
        book.current(&a("bob"), &c("gas-testing"), at(2026, 2, 1, 0, 0, 0))
            .is_none()
    );
    assert!(
        book.current(&a("ann"), &c("fire-watch"), at(2026, 2, 1, 0, 0, 0))
            .is_none()
    );
}

#[test]
fn renewal_and_withdrawal_overlap() {
    let mut book = CompetencyBook::new();
    let p = packs();
    let course = c("gas-testing");
    // old record, expired by the time of the new one
    book.record(
        &p,
        &a("ann"),
        &course,
        d(2020, 1, 1),
        None,
        "h".into(),
        &a("boss"),
        at(2020, 1, 1, 9, 0, 0),
    )
    .unwrap();
    let now = at(2026, 5, 1, 9, 0, 0);
    book.record(
        &p,
        &a("ann"),
        &course,
        d(2026, 4, 1),
        None,
        "h".into(),
        &a("boss"),
        now,
    )
    .unwrap();
    assert_eq!(
        book.current(&a("ann"), &course, now).unwrap().id,
        TrainingRecordId::new("TR-2")
    );
    book.withdraw(&TrainingRecordId::new("TR-2"), "r".into(), &a("boss"), now)
        .unwrap();
    assert!(book.current(&a("ann"), &course, now).is_none());
    let want: BTreeSet<_> = [course.clone(), c("fire-watch")].into();
    assert_eq!(book.missing(&a("ann"), &want, now), want);
    assert_eq!(
        book.withdraw(&TrainingRecordId::new("TR-2"), "r".into(), &a("boss"), now)
            .map(|_| ()),
        Err(CompetencyError::AlreadyWithdrawn)
    );
}

#[test]
fn current_is_earliest_expiring_with_id_tiebreak() {
    let mut book = CompetencyBook::new();
    let p = packs();
    let now = at(2026, 5, 1, 9, 0, 0);
    let course = c("gas-testing");
    for (pass, exp) in [
        (d(2026, 4, 1), d(2027, 1, 1)),
        (d(2026, 4, 2), d(2026, 12, 1)),
        (d(2026, 4, 3), d(2026, 12, 1)),
    ] {
        book.record(
            &p,
            &a("ann"),
            &course,
            pass,
            Some(exp),
            "h".into(),
            &a("boss"),
            now,
        )
        .unwrap();
    }
    assert_eq!(
        book.current(&a("ann"), &course, now).unwrap().id,
        TrainingRecordId::new("TR-2")
    );
}

/// Ties go to the lower record number, not the lower string: TR-9 comes
/// before TR-10.
#[test]
fn current_tiebreak_is_numeric() {
    let mut book = CompetencyBook::new();
    let p = packs();
    let now = at(2026, 5, 1, 9, 0, 0);
    let course = c("gas-testing");
    for i in 1..=10 {
        let who = if i >= 9 { "ann" } else { "bob" };
        book.record(
            &p,
            &a(who),
            &course,
            d(2026, 4, 1),
            Some(d(2026, 12, 1)),
            "h".into(),
            &a("boss"),
            now,
        )
        .unwrap();
    }
    assert_eq!(
        book.current(&a("ann"), &course, now).unwrap().id,
        TrainingRecordId::new("TR-9")
    );
}

#[test]
fn withdraw_unknown_refused() {
    let mut book = CompetencyBook::new();
    assert_eq!(
        book.withdraw(
            &TrainingRecordId::new("TR-9"),
            "r".into(),
            &a("boss"),
            at(2026, 1, 1, 0, 0, 0)
        )
        .map(|_| ()),
        Err(CompetencyError::UnknownTrainingRecord)
    );
}
