//! Hash-chain primitives. All hashes are lowercase hex SHA-256.

use chrono::{SecondsFormat, SubsecRound};
use permo_core::Timestamp;
use permo_pack::PackSources;
use sha2::{Digest, Sha256};

pub fn text_hash(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

/// SHA-256 over, for each `(name, content)` in key order: `name`, `0x00`,
/// decimal byte length of `content`, `0x00`, `content`.
pub fn content_hash(sources: &PackSources) -> String {
    let mut h = Sha256::new();
    for (name, content) in sources {
        h.update(name.as_bytes());
        h.update([0u8]);
        h.update(content.len().to_string().as_bytes());
        h.update([0u8]);
        h.update(content.as_bytes());
    }
    hex::encode(h.finalize())
}

/// Truncates to microsecond precision (what the log stores and hashes).
pub fn truncate_micros(t: Timestamp) -> Timestamp {
    t.trunc_subsecs(6)
}

/// Hash of one chained event: SHA-256 of the UTF-8 bytes of
/// `"{prev_hash}\n{site}\n{seq}\n{kind}\n{schema_version}\n{recorded_at}\n{payload}"`
/// with `recorded_at` as RFC 3339, microseconds, `Z`.
pub fn chain_hash(
    prev_hash: &str,
    site: &str,
    seq: i64,
    kind: &str,
    schema_version: i32,
    recorded_at: Timestamp,
    payload: &str,
) -> String {
    let at = recorded_at.to_rfc3339_opts(SecondsFormat::Micros, true);
    text_hash(&format!(
        "{prev_hash}\n{site}\n{seq}\n{kind}\n{schema_version}\n{at}\n{payload}"
    ))
}
