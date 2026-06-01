//! Authenticated X API v2 HTTP client for `XBook`.
//!
//! This module provides a thin `ureq`-based client with bearer-token injection,
//! rate-limit header parsing, and endpoint helpers for users and bookmarks.
//! Backoff and retry timing are caller responsibilities; this module does not
//! sleep on HTTP 429.
//!
//! Designed headless-first: all HTTP access is testable with mock servers and
//! does not require a TUI or database.
//!
//! The API client receives a bearer access token at construction time; callers
//! obtain tokens via `AuthService::ensure_valid_credentials()`. This module
//! does not load configuration, refresh tokens, or write to the database.
//!
//! Failures map to `ApiError` variants and propagate via `crate::error::Result<T>`.
//! Error messages are sanitized; bearer tokens are never included in `Display`.

pub mod bookmarks;
pub mod client;
pub mod rate_limit;
pub mod users;

pub use bookmarks::{
    ApiAuthor, ApiTweet, BookmarkPage, BookmarkRequest, collect_bookmark_pages, get_bookmarks_page,
};
pub use client::{ApiResponse, XApiClient};
pub use rate_limit::{RateLimitInfo, parse_rate_limit_headers, parse_retry_after};
pub use users::{ApiUser, get_me};

#[cfg(test)]
pub(crate) mod test_support;
