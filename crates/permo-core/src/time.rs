use chrono::Duration;
use std::sync::{Mutex, PoisonError};

pub type Timestamp = chrono::DateTime<chrono::Utc>;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TimeError {
    #[error("time window end must be after start")]
    EndNotAfterStart,
}

/// Half-open window `[start, end)`; `end == None` means open-ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeWindow {
    pub start: Timestamp,
    pub end: Option<Timestamp>,
}

impl TimeWindow {
    pub fn new(start: Timestamp, end: Option<Timestamp>) -> Result<TimeWindow, TimeError> {
        match end {
            Some(e) if e <= start => Err(TimeError::EndNotAfterStart),
            _ => Ok(TimeWindow { start, end }),
        }
    }

    pub fn overlaps(&self, other: &TimeWindow) -> bool {
        let self_starts_before_other_ends = other.end.is_none_or(|e| self.start < e);
        let other_starts_before_self_ends = self.end.is_none_or(|e| other.start < e);
        self_starts_before_other_ends && other_starts_before_self_ends
    }

    pub fn contains(&self, t: Timestamp) -> bool {
        self.start <= t && self.end.is_none_or(|e| t < e)
    }

    pub fn has_ended_at(&self, now: Timestamp) -> bool {
        self.end.is_some_and(|e| e <= now)
    }
}

pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        chrono::Utc::now()
    }
}

#[derive(Debug)]
pub struct ManualClock(Mutex<Timestamp>);

impl ManualClock {
    pub fn new(start: Timestamp) -> Self {
        Self(Mutex::new(start))
    }

    pub fn set(&self, t: Timestamp) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = t;
    }

    pub fn advance(&self, d: Duration) {
        let mut guard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *guard += d;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Timestamp {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(s: &str) -> Timestamp {
        chrono::DateTime::parse_from_rfc3339(s)
            .unwrap()
            .with_timezone(&chrono::Utc)
    }
    fn tw(s: &str, e: Option<&str>) -> TimeWindow {
        TimeWindow::new(ts(s), e.map(ts)).unwrap()
    }

    #[test]
    fn time_window_half_open_boundaries() {
        let w1 = tw("2026-11-23T08:00:00Z", Some("2026-11-23T10:00:00Z"));
        let w2 = tw("2026-11-23T10:00:00Z", Some("2026-11-23T12:00:00Z"));
        let open = tw("2026-11-23T11:00:00Z", None);
        assert!(!w1.overlaps(&w2) && !w2.overlaps(&w1));
        assert!(w2.overlaps(&open) && open.overlaps(&w2));
        assert!(!w1.overlaps(&open));
        assert!(
            TimeWindow::new(ts("2026-11-23T10:00:00Z"), Some(ts("2026-11-23T10:00:00Z"))).is_err()
        );
    }
    #[test]
    fn window_has_ended_exactly_at_end() {
        let w = tw("2026-11-23T08:00:00Z", Some("2026-11-23T10:00:00Z"));
        assert!(w.has_ended_at(ts("2026-11-23T10:00:00Z")));
        assert!(!w.has_ended_at(ts("2026-11-23T09:59:59Z")));
    }
    #[test]
    fn contains_is_half_open() {
        let w = tw("2026-11-23T08:00:00Z", Some("2026-11-23T10:00:00Z"));
        assert!(w.contains(ts("2026-11-23T08:00:00Z")));
        assert!(!w.contains(ts("2026-11-23T10:00:00Z")));
        assert!(!w.contains(ts("2026-11-23T07:59:59Z")));
    }
    #[test]
    fn manual_clock_advances() {
        let c = ManualClock::new(ts("2026-11-23T08:00:00Z"));
        c.advance(chrono::Duration::minutes(90));
        assert_eq!(c.now(), ts("2026-11-23T09:30:00Z"));
        c.set(ts("2026-11-24T00:00:00Z"));
        assert_eq!(c.now(), ts("2026-11-24T00:00:00Z"));
    }
}
