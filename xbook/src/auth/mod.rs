//! OAuth 2.0 authentication for `XBook`.
//!
//! This module owns the Authorization Code + PKCE flow and token lifecycle:
//! PKCE verifier/challenge generation, authorization URL construction, redirect
//! URL parsing, token exchange/refresh, and high-level auth orchestration via
//! `AuthService`.
//!
//! Designed headless-first: flows are testable without a TUI, using terminal
//! redirect URL paste rather than a localhost callback server.
//!
//! Callers pass a loaded `Config` and a `CredentialStore` implementation; this
//! module does not load configuration or resolve credential paths.
//!
//! Failures map to `AuthError` variants and propagate via `crate::error::Result<T>`.
//!
//! Phase 1 does not acquire a cross-process lock on the credentials file. Running
//! two `xbook` processes that refresh simultaneously may race on refresh-token
//! rotation; operators should avoid concurrent auth/refresh against the same
//! credentials file.

mod http_error;

pub(crate) use http_error::api_error_message;
#[cfg(test)]
pub(crate) mod test_support;
pub mod pkce;
pub mod service;
pub mod token;

pub use crate::storage::StoredCredentials;
pub use pkce::{build_authorize_url, generate_pkce_pair, generate_state, parse_redirect_url};
pub use service::{AuthService, AuthSession};
pub use token::{
    EXPIRY_SKEW_SECS, TokenResponse, exchange_authorization_code, refresh_access_token,
};
