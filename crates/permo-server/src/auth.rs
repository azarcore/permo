//! Token authentication: exactly one `Authorization: Bearer pm_…` header.
//! Tokens and passwords are never logged.

use axum::extract::FromRequestParts;
use axum::http::header;
use axum::http::request::Parts;
use permo_store::Principal;

use crate::error::ApiError;
use crate::routes::AppState;

/// Longest accepted token text; real tokens are `pm_` + 43 characters.
const MAX_TOKEN_LEN: usize = 128;

/// The caller, resolved from its API token. Rejects with `401`.
#[derive(Clone, Debug)]
pub struct Authenticated(pub Principal);

/// The token of a well-formed `Bearer` header value, if any: the scheme is
/// exactly `Bearer`, one space, then a `pm_` token with no whitespace.
fn bearer_token(value: &str) -> Option<&str> {
    let token = value.strip_prefix("Bearer ")?;
    let well_formed = token.starts_with("pm_")
        && token.len() <= MAX_TOKEN_LEN
        && token.bytes().all(|b| b.is_ascii_graphic());
    well_formed.then_some(token)
}

/// The caller and the plaintext token it authenticated with, for a live
/// stream that re-authenticates periodically. `Debug` never prints the
/// token.
pub struct AuthenticatedToken {
    pub principal: Principal,
    pub token: String,
}

impl std::fmt::Debug for AuthenticatedToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthenticatedToken")
            .field("principal", &self.principal)
            .field("token", &"<redacted>")
            .finish()
    }
}

/// Authenticates the request's single `Authorization` header.
async fn authenticate(parts: &Parts, state: &AppState) -> Result<AuthenticatedToken, ApiError> {
    let mut values = parts.headers.get_all(header::AUTHORIZATION).iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return Err(ApiError::Unauthorized);
    };
    let token = value
        .to_str()
        .ok()
        .and_then(bearer_token)
        .ok_or(ApiError::Unauthorized)?;
    match state.store.authenticate_token(token).await? {
        Some(principal) => Ok(AuthenticatedToken {
            principal,
            token: token.to_string(),
        }),
        None => Err(ApiError::Unauthorized),
    }
}

impl FromRequestParts<AppState> for Authenticated {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        Ok(Authenticated(authenticate(parts, state).await?.principal))
    }
}

impl FromRequestParts<AppState> for AuthenticatedToken {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        authenticate(parts, state).await
    }
}

#[cfg(test)]
mod tests {
    use super::bearer_token;

    #[test]
    fn bearer_parsing_is_exact() {
        assert_eq!(bearer_token("Bearer pm_abc"), Some("pm_abc"));
        for bad in [
            "bearer pm_abc",
            "Bearer  pm_abc",
            "Bearer pm_abc ",
            "Bearer pm_a c",
            "Bearer abc",
            "Bearer ",
            "Basic pm_abc",
            "pm_abc",
        ] {
            assert_eq!(bearer_token(bad), None, "{bad:?}");
        }
        assert_eq!(
            bearer_token(&format!("Bearer pm_{}", "a".repeat(200))),
            None
        );
    }
}
