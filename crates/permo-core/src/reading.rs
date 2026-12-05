//! Gas readings: non-negative fixed-point decimals with three places.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A gas reading in thousandths of its unit. Written and read as a plain
/// decimal string ("19.5", "0", "14.25"); never a float.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Reading(i64);

/// Why a reading text was refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("invalid reading {0:?}: want a non-negative decimal with at most three places")]
pub struct ReadingError(String);

impl Reading {
    /// The reading in thousandths.
    pub fn thousandths(self) -> i64 {
        self.0
    }

    /// Builds a reading from thousandths; `None` when negative.
    pub fn from_thousandths(v: i64) -> Option<Reading> {
        (v >= 0).then_some(Reading(v))
    }
}

impl FromStr for Reading {
    type Err = ReadingError;

    fn from_str(s: &str) -> Result<Self, ReadingError> {
        let bad = || ReadingError(s.to_string());
        let (whole, frac) = match s.split_once('.') {
            Some((w, f)) => (w, f),
            None => (s, ""),
        };
        let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
        if whole.is_empty() || !digits(whole) || !digits(frac) || frac.len() > 3 {
            return Err(bad());
        }
        if s.contains('.') && frac.is_empty() {
            return Err(bad());
        }
        let whole: i64 = whole.parse().map_err(|_| bad())?;
        let mut frac_v: i64 = if frac.is_empty() {
            0
        } else {
            frac.parse().map_err(|_| bad())?
        };
        for _ in frac.len()..3 {
            frac_v *= 10;
        }
        whole
            .checked_mul(1000)
            .and_then(|w| w.checked_add(frac_v))
            .map(Reading)
            .ok_or_else(bad)
    }
}

impl fmt::Display for Reading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (whole, frac) = (self.0 / 1000, self.0 % 1000);
        if frac == 0 {
            write!(f, "{whole}")
        } else {
            let text = format!("{frac:03}");
            write!(f, "{whole}.{}", text.trim_end_matches('0'))
        }
    }
}

impl Serialize for Reading {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Reading {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_parses_and_prints() {
        let r: Reading = "19.5".parse().unwrap();
        assert_eq!(r.thousandths(), 19500);
        assert_eq!(r.to_string(), "19.5");
        assert_eq!("0".parse::<Reading>().unwrap().to_string(), "0");
        assert_eq!("14.25".parse::<Reading>().unwrap().to_string(), "14.25");
        assert_eq!("10.000".parse::<Reading>().unwrap().to_string(), "10");
        assert_eq!("0.001".parse::<Reading>().unwrap().thousandths(), 1);
        for bad in [
            "-1",
            "1.2345",
            "1e3",
            "",
            "NaN",
            "inf",
            "+1",
            ".5",
            "1.",
            " 1",
            "1 ",
            "1,5",
            "99999999999999999999",
        ] {
            assert!(bad.parse::<Reading>().is_err(), "{bad:?} must be refused");
        }
        assert!("19.499".parse::<Reading>().unwrap() < "19.5".parse().unwrap());
        assert_eq!(serde_json::to_string(&r).unwrap(), "\"19.5\"");
        assert_eq!(serde_json::from_str::<Reading>("\"19.5\"").unwrap(), r);
        assert!(serde_json::from_str::<Reading>("19.5").is_err());
    }
}
