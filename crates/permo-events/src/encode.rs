//! Canonical encoding: `serde_json::to_string` of [`EventBody`].

use crate::body::EventBody;

#[derive(Debug, thiserror::Error)]
#[error("event encoding: {0}")]
pub struct EncodeError(#[from] serde_json::Error);

/// Canonical text of an event body (field order fixed by declaration).
pub fn encode(body: &EventBody) -> Result<String, EncodeError> {
    Ok(serde_json::to_string(body)?)
}

pub fn decode(payload: &str) -> Result<EventBody, EncodeError> {
    Ok(serde_json::from_str(payload)?)
}
