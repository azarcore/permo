//! Canonical encoding: `serde_json::to_string` of [`EventBody`].
//!
//! Payload timestamps (`now`, `evaluated_at`, window bounds) keep full
//! precision; only the log's `recorded_at` is truncated to microseconds.

use crate::body::EventBody;

#[derive(Debug, thiserror::Error)]
pub enum EncodeError {
    #[error("event encoding: {0}")]
    Json(#[from] serde_json::Error),
    #[error("payload is not in canonical form")]
    NonCanonical,
}

/// Canonical text of an event body (field order fixed by declaration).
pub fn encode(body: &EventBody) -> Result<String, EncodeError> {
    Ok(serde_json::to_string(body)?)
}

/// Decodes a payload. Accepts only canonical text: the decoded body must
/// re-encode to exactly `payload`, otherwise `EncodeError::NonCanonical`
/// (unknown keys, missing optional keys and reordered keys are rejected).
pub fn decode(payload: &str) -> Result<EventBody, EncodeError> {
    let body: EventBody = serde_json::from_str(payload)?;
    if encode(&body)? != payload {
        return Err(EncodeError::NonCanonical);
    }
    Ok(body)
}
