//! Authenticated X API v2 HTTP client (`XApiClient`) and shared error mapping.

use crate::api::rate_limit::{RateLimitInfo, parse_rate_limit_headers, parse_retry_after};
use crate::auth::api_error_message;
use crate::auth::token::USER_AGENT;
use crate::config::API_BASE_URL;
use crate::error::{ApiError, Result};

/// Authenticated X API v2 HTTP client.
pub struct XApiClient {
    access_token: String,
    base_url: String,
}

#[cfg(test)]
thread_local! {
    static TEST_API_BASE_URL_OVERRIDE: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
struct TestApiBaseUrlGuard;

#[cfg(test)]
impl TestApiBaseUrlGuard {
    fn new(url: &str) -> Self {
        TEST_API_BASE_URL_OVERRIDE.with(|slot| *slot.borrow_mut() = Some(url.to_string()));
        Self
    }
}

#[cfg(test)]
impl Drop for TestApiBaseUrlGuard {
    fn drop(&mut self) {
        TEST_API_BASE_URL_OVERRIDE.with(|slot| *slot.borrow_mut() = None);
    }
}

#[cfg(test)]
fn test_api_base_url_override() -> Option<String> {
    TEST_API_BASE_URL_OVERRIDE.with(|slot| slot.borrow().clone())
}

/// Runs `f` while [`XApiClient::new`] uses `url` as the API base (tests only).
#[cfg(test)]
pub(crate) fn with_test_api_base_url<R>(url: &str, f: impl FnOnce() -> R) -> R {
    let _guard = TestApiBaseUrlGuard::new(url);
    f()
}

impl XApiClient {
    /// Creates a client using [`crate::config::API_BASE_URL`].
    pub fn new(access_token: impl Into<String>) -> Self {
        #[cfg(test)]
        if let Some(url) = TEST_API_BASE_URL_OVERRIDE.with(|slot| slot.borrow().clone()) {
            return Self::with_base_url(access_token, url);
        }
        Self::with_base_url(access_token, API_BASE_URL)
    }

    /// Test seam: custom base URL (e.g. `http://127.0.0.1:PORT`).
    ///
    /// `base_url` must not include a trailing slash (matches [`crate::config::API_BASE_URL`]).
    /// A trailing slash is stripped before joining with `path`.
    pub fn with_base_url(access_token: impl Into<String>, base_url: impl Into<String>) -> Self {
        Self {
            access_token: access_token.into(),
            base_url: base_url.into(),
        }
    }

    /// Performs an authenticated GET with query parameters.
    ///
    /// Sets `Authorization: Bearer {token}`, `Accept: application/json`,
    /// `User-Agent: {USER_AGENT}`. Uses `http_status_as_error(false)`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::Transport`] on connection failures. Body-read failures map to
    /// [`ApiError::Transport`] for most statuses, but HTTP 401 and 429 still return
    /// [`ApiError::Unauthorized`] and [`ApiError::RateLimited`] respectively so callers
    /// retain status-specific handling (e.g. [`crate::error::Error::needs_reauth`]).
    /// HTTP 401 maps to [`ApiError::Unauthorized`]; 429 to [`ApiError::RateLimited`]
    /// (with parsed rate-limit headers when present); other non-2xx statuses to
    /// [`ApiError::HttpStatus`] with a sanitized response body message.
    pub fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<ApiResponse> {
        let url = build_url(&self.base_url, path);
        let mut request = ureq::get(&url)
            .config()
            .http_status_as_error(false)
            .build()
            .header("Accept", "application/json")
            .header("User-Agent", USER_AGENT)
            .header("Authorization", &format!("Bearer {}", self.access_token));

        for &(key, value) in query {
            request = request.query(key, value);
        }

        let mut response = request
            .call()
            .map_err(|err| ApiError::Transport(err.to_string()))?;

        let status = response.status().as_u16();
        let rate_limit = parse_rate_limit_headers(&response);
        let retry_after_secs = parse_retry_after(&response);
        let endpoint = path.to_string();

        let body = match response.body_mut().read_to_string() {
            Ok(body) => body,
            Err(err) => {
                return Err(map_status_error(
                    status,
                    endpoint,
                    &rate_limit,
                    retry_after_secs,
                    None,
                    Some(err.to_string()),
                )
                .into());
            }
        };

        if (200..300).contains(&status) {
            return Ok(ApiResponse {
                status,
                endpoint,
                body,
                rate_limit,
                retry_after_secs,
            });
        }

        Err(map_status_error(
            status,
            endpoint,
            &rate_limit,
            retry_after_secs,
            Some(&body),
            None,
        )
        .into())
    }
}

fn build_url(base_url: &str, path: &str) -> String {
    format!("{}{}", base_url.trim_end_matches('/'), path)
}

fn map_status_error(
    status: u16,
    endpoint: String,
    rate_limit: &RateLimitInfo,
    retry_after_secs: Option<u64>,
    body: Option<&str>,
    body_read_error: Option<String>,
) -> ApiError {
    match status {
        401 => ApiError::Unauthorized { endpoint },
        429 => ApiError::RateLimited {
            endpoint,
            retry_after_secs,
            limit: rate_limit.limit,
            remaining: rate_limit.remaining,
            reset_at: rate_limit.reset_at,
        },
        code if !(200..300).contains(&code) => ApiError::HttpStatus {
            status: code,
            endpoint,
            message: api_error_message(code, body.unwrap_or_default()),
        },
        _ => ApiError::Transport(
            body_read_error.unwrap_or_else(|| format!("unexpected status {status}")),
        ),
    }
}

/// Raw HTTP result before endpoint-specific JSON parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiResponse {
    pub status: u16,
    pub endpoint: String,
    pub body: String,
    pub rate_limit: RateLimitInfo,
    pub retry_after_secs: Option<u64>,
}

#[cfg(test)]
mod tests {
    use tiny_http::{Header, Response as HttpResponse, StatusCode as HttpStatusCode};

    use super::*;
    use crate::api::rate_limit::RateLimitInfo;
    use crate::api::test_support::{
        json_content_type_header, mock_api_server, request_header_value, sample_access_token,
    };
    use crate::error::Error;

    const SUCCESS_JSON: &str = r#"{"data":{"id":"123"}}"#;

    #[test]
    fn get_success_returns_api_response() {
        let mock = mock_api_server(|request| {
            assert_eq!(
                request_header_value(&request, "Accept").as_deref(),
                Some("application/json")
            );
            assert_eq!(
                request_header_value(&request, "User-Agent").as_deref(),
                Some(USER_AGENT)
            );
            assert_eq!(
                request_header_value(&request, "Authorization").as_deref(),
                Some("Bearer test-access-token")
            );
            assert!(request.url().contains("user.fields=profile_image_url"));

            let response = HttpResponse::from_string(SUCCESS_JSON)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header())
                .with_header(
                    Header::from_bytes(&b"x-rate-limit-limit"[..], &b"300"[..])
                        .expect("rate limit header"),
                )
                .with_header(
                    Header::from_bytes(&b"x-rate-limit-remaining"[..], &b"299"[..])
                        .expect("remaining header"),
                )
                .with_header(
                    Header::from_bytes(&b"x-rate-limit-reset"[..], &b"1710000000"[..])
                        .expect("reset header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let response = client
            .get("/2/users/me", &[("user.fields", "profile_image_url")])
            .expect("200 should succeed");

        assert_eq!(response.status, 200);
        assert_eq!(response.endpoint, "/2/users/me");
        assert_eq!(response.body, SUCCESS_JSON);
        assert_eq!(
            response.rate_limit,
            RateLimitInfo {
                limit: Some(300),
                remaining: Some(299),
                reset_at: Some(1_710_000_000),
            }
        );
        assert_eq!(response.retry_after_secs, None);
    }

    #[test]
    fn with_base_url_strips_trailing_slash() {
        let mock = mock_api_server(|request| {
            assert!(request.url().contains("/2/users/me"));
            assert!(!request.url().contains("//2/users/me"));

            let response = HttpResponse::from_string(SUCCESS_JSON)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        let base_url = format!("{}/", mock.base_url());
        let client = XApiClient::with_base_url(sample_access_token(), base_url);
        let response = client.get("/2/users/me", &[]).expect("200 should succeed");
        assert_eq!(response.status, 200);
    }

    #[test]
    fn get_transport_failure_returns_transport() {
        let client = XApiClient::with_base_url(sample_access_token(), "http://127.0.0.1:1");
        let err = client
            .get("/2/users/me", &[])
            .expect_err("closed port should fail");

        match err {
            Error::Api(ApiError::Transport(message)) => assert!(!message.is_empty()),
            other => panic!("expected Transport, got {other:?}"),
        }
    }

    #[test]
    fn get_401_returns_unauthorized() {
        const BEARER_TOKEN: &str = "super-secret-bearer-sent-in-authorization-header";

        let mock = mock_api_server(|request| {
            let response = HttpResponse::from_string(r#"{"title":"Unauthorized"}"#)
                .with_status_code(HttpStatusCode(401))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(BEARER_TOKEN, mock.base_url());
        let err = client.get("/2/users/me", &[]).expect_err("401 should fail");

        match &err {
            Error::Api(ApiError::Unauthorized { endpoint }) => {
                assert_eq!(endpoint, "/2/users/me");
            }
            other => panic!("expected Unauthorized, got {other:?}"),
        }
        assert!(err.needs_reauth());

        let display = err.to_string();
        assert!(!display.contains(BEARER_TOKEN));
    }

    #[test]
    fn get_429_returns_rate_limited_with_headers() {
        let mock = mock_api_server(|request| {
            let response = HttpResponse::from_string(r#"{"title":"Too Many Requests"}"#)
                .with_status_code(HttpStatusCode(429))
                .with_header(json_content_type_header())
                .with_header(
                    Header::from_bytes(&b"x-rate-limit-limit"[..], &b"100"[..])
                        .expect("rate limit header"),
                )
                .with_header(
                    Header::from_bytes(&b"x-rate-limit-remaining"[..], &b"0"[..])
                        .expect("remaining header"),
                )
                .with_header(
                    Header::from_bytes(&b"x-rate-limit-reset"[..], &b"1710000123"[..])
                        .expect("reset header"),
                )
                .with_header(
                    Header::from_bytes(&b"Retry-After"[..], &b"60"[..])
                        .expect("retry-after header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let err = client
            .get("/2/users/1/bookmarks", &[])
            .expect_err("429 should fail");

        match &err {
            Error::Api(ApiError::RateLimited {
                endpoint,
                retry_after_secs,
                limit,
                remaining,
                reset_at,
            }) => {
                assert_eq!(endpoint, "/2/users/1/bookmarks");
                assert_eq!(*retry_after_secs, Some(60));
                assert_eq!(*limit, Some(100));
                assert_eq!(*remaining, Some(0));
                assert_eq!(*reset_at, Some(1_710_000_123));
            }
            other => panic!("expected RateLimited, got {other:?}"),
        }
        assert!(!err.needs_reauth());
        assert!(!err.to_string().contains(sample_access_token()));
    }

    #[test]
    fn get_429_returns_rate_limited_without_headers() {
        let mock = mock_api_server(|request| {
            let response = HttpResponse::from_string(r#"{"title":"Too Many Requests"}"#)
                .with_status_code(HttpStatusCode(429))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let err = client
            .get("/2/users/1/bookmarks", &[])
            .expect_err("429 should fail");

        match &err {
            Error::Api(ApiError::RateLimited {
                endpoint,
                retry_after_secs,
                limit,
                remaining,
                reset_at,
            }) => {
                assert_eq!(endpoint, "/2/users/1/bookmarks");
                assert_eq!(*retry_after_secs, None);
                assert_eq!(*limit, None);
                assert_eq!(*remaining, None);
                assert_eq!(*reset_at, None);
            }
            other => panic!("expected RateLimited, got {other:?}"),
        }
    }

    #[test]
    fn get_500_returns_http_status_with_sanitized_body() {
        const SECRET_ACCESS: &str = "super-secret-access-token-in-error-body";

        let mock = mock_api_server(|request| {
            let response_body =
                format!(r#"{{"error":"internal","access_token":"{SECRET_ACCESS}"}}"#);
            let response = HttpResponse::from_string(response_body)
                .with_status_code(HttpStatusCode(500))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let err = client.get("/2/users/me", &[]).expect_err("500 should fail");

        match &err {
            Error::Api(ApiError::HttpStatus {
                status,
                endpoint,
                message,
            }) => {
                assert_eq!(*status, 500);
                assert_eq!(endpoint, "/2/users/me");
                assert!(!message.contains(SECRET_ACCESS));
                assert!(message.contains(r#""access_token":"[redacted]""#));
            }
            other => panic!("expected HttpStatus, got {other:?}"),
        }
        assert!(!err.needs_reauth());
    }

    #[test]
    fn test_with_test_api_base_url_clears_override_on_panic() {
        use std::thread;

        thread::spawn(|| {
            let panic_result = std::panic::catch_unwind(|| {
                with_test_api_base_url("http://stale.example.com", || {
                    assert_eq!(
                        test_api_base_url_override().as_deref(),
                        Some("http://stale.example.com")
                    );
                    panic!("simulated test failure");
                });
            });
            assert!(panic_result.is_err());
            assert!(test_api_base_url_override().is_none());

            with_test_api_base_url("http://fresh.example.com", || {
                assert_eq!(
                    test_api_base_url_override().as_deref(),
                    Some("http://fresh.example.com")
                );
            });
            assert!(test_api_base_url_override().is_none());
        })
        .join()
        .expect("panic-safety test thread should complete");
    }
}
