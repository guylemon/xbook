//! Token response deserialization, conversion to [`StoredCredentials`], and
//! OAuth token endpoint HTTP exchange/refresh.

use std::collections::HashMap;

use chrono::{Duration, Utc};

use crate::auth::http_error::api_error_message;
use crate::config::Config;
use crate::error::{AuthError, Result};
use crate::storage::StoredCredentials;

/// HTTP `User-Agent` sent to OAuth and API endpoints.
pub const USER_AGENT: &str = "xbook/0.1";

/// OAuth token endpoint JSON response (see docs fixture shapes).
#[derive(serde::Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: u64,
    pub token_type: String,
    pub scope: Option<String>,
    /// Additional fields returned by the token endpoint (exact shape recording).
    #[serde(flatten)]
    pub extra: HashMap<String, serde_json::Value>,
}

impl std::fmt::Debug for TokenResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenResponse")
            .field("access_token", &"[redacted]")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[redacted]"),
            )
            .field("expires_in", &self.expires_in)
            .field("token_type", &self.token_type)
            .field("scope", &self.scope)
            .field("extra", &format!("[{} extra field(s)]", self.extra.len()))
            .finish()
    }
}

/// Seconds subtracted from `expires_in` when computing `expires_at` (clock skew buffer).
pub const EXPIRY_SKEW_SECS: i64 = 30;

/// Converts a token endpoint response into persisted [`StoredCredentials`].
///
/// `expires_at` is set to `Utc::now() + expires_in - EXPIRY_SKEW_SECS`.
/// When `expires_in` is less than `EXPIRY_SKEW_SECS`, the resulting `expires_at`
/// lies in the past (credentials are immediately expired); no error is returned.
///
/// When the response omits `refresh_token`, the stored credentials will have
/// `refresh_token: None`. For refresh flows where the authorization server may
/// omit a rotated refresh token, use [`token_to_stored_credentials_with_refresh`].
///
/// # Errors
///
/// Returns [`AuthError::TokenRejected`] with `status: 200` and message
/// `"missing access_token"` when `access_token` is empty or whitespace-only.
pub fn token_to_stored_credentials(token: TokenResponse) -> Result<StoredCredentials> {
    token_to_stored_credentials_with_refresh(token, None)
}

/// Converts a token endpoint response into persisted [`StoredCredentials`]
/// with rotation-safe refresh token handling.
///
/// `expires_at` is set to `Utc::now() + expires_in - EXPIRY_SKEW_SECS`.
/// When `expires_in` is less than `EXPIRY_SKEW_SECS`, the resulting `expires_at`
/// lies in the past (credentials are immediately expired); no error is returned.
///
/// Refresh token rotation (OAuth 2.0 best practice): when the response includes
/// a non-empty `refresh_token`, it replaces the previous value; when the response
/// omits `refresh_token` or returns an empty/whitespace-only value,
/// `previous_refresh_token` is retained so callers can continue refreshing
/// without forcing re-authentication.
///
/// # Errors
///
/// Returns [`AuthError::TokenRejected`] with `status: 200` and message
/// `"missing access_token"` when `access_token` is empty or whitespace-only.
pub fn token_to_stored_credentials_with_refresh(
    token: TokenResponse,
    previous_refresh_token: Option<String>,
) -> Result<StoredCredentials> {
    if token.access_token.trim().is_empty() {
        return Err(AuthError::TokenRejected {
            status: 200,
            message: "missing access_token".to_string(),
        }
        .into());
    }

    let expires_at =
        Utc::now() + Duration::seconds(token.expires_in.cast_signed() - EXPIRY_SKEW_SECS);
    let refresh_token = token
        .refresh_token
        .filter(|value| !value.trim().is_empty())
        .or(previous_refresh_token);

    Ok(StoredCredentials {
        access_token: token.access_token,
        refresh_token,
        expires_at,
    })
}

impl StoredCredentials {
    /// Returns whether the access token has expired.
    ///
    /// Credentials are considered expired when the current UTC time is at or past
    /// [`StoredCredentials::expires_at`].
    #[must_use]
    pub fn is_expired(&self) -> bool {
        Utc::now() >= self.expires_at
    }

    /// Returns whether the access token should be refreshed.
    ///
    /// Alias for [`Self::is_expired`].
    #[must_use]
    pub fn needs_refresh(&self) -> bool {
        self.is_expired()
    }
}

/// Exchanges an authorization code for tokens at the default X token endpoint.
///
/// POSTs `application/x-www-form-urlencoded` data with `grant_type`, `code`,
/// `redirect_uri`, `client_id`, and `code_verifier`. **`state` is not sent**
/// (PKCE authorization-code grant).
///
/// # Errors
///
/// - [`AuthError::Network`] when the HTTP transport fails (including failure to
///   read the response body).
/// - [`AuthError::TokenRejected`] when the token endpoint returns a non-2xx
///   status, returns a 2xx body that cannot be deserialized as [`TokenResponse`],
///   or returns a success payload with an empty `access_token`.
pub fn exchange_authorization_code(
    config: &Config,
    code: &str,
    code_verifier: &str,
) -> Result<TokenResponse> {
    #[cfg(test)]
    if let Some(url) = test_token_url_override() {
        return exchange_authorization_code_with_url(&url, config, code, code_verifier);
    }

    exchange_authorization_code_with_url(
        crate::config::OAUTH_TOKEN_URL,
        config,
        code,
        code_verifier,
    )
}

pub(crate) fn exchange_authorization_code_with_url(
    token_url: &str,
    config: &Config,
    code: &str,
    code_verifier: &str,
) -> Result<TokenResponse> {
    let form = [
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", config.redirect_uri.as_str()),
        ("client_id", config.client_id.as_str()),
        ("code_verifier", code_verifier),
    ];

    post_token_request(token_url, &form)
}

/// Refreshes an access token at the default X token endpoint.
///
/// POSTs `application/x-www-form-urlencoded` data with `grant_type`,
/// `refresh_token`, and `client_id`.
///
/// # Errors
///
/// - [`AuthError::Network`] when the HTTP transport fails (including failure to
///   read the response body).
/// - [`AuthError::TokenRejected`] when the token endpoint returns a non-2xx
///   status, returns a 2xx body that cannot be deserialized as [`TokenResponse`],
///   or returns a success payload with an empty `access_token`.
pub fn refresh_access_token(config: &Config, refresh_token: &str) -> Result<TokenResponse> {
    #[cfg(test)]
    if let Some(url) = test_token_url_override() {
        return refresh_access_token_with_url(&url, config, refresh_token);
    }

    refresh_access_token_with_url(crate::config::OAUTH_TOKEN_URL, config, refresh_token)
}

pub(crate) fn refresh_access_token_with_url(
    token_url: &str,
    config: &Config,
    refresh_token: &str,
) -> Result<TokenResponse> {
    let form = [
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("client_id", config.client_id.as_str()),
    ];

    post_token_request(token_url, &form)
}

fn post_token_request(token_url: &str, form: &[(&str, &str)]) -> Result<TokenResponse> {
    let mut response = ureq::post(token_url)
        .config()
        .http_status_as_error(false)
        .build()
        .header("Accept", "application/json")
        .header("User-Agent", USER_AGENT)
        .send_form(form.iter().copied())
        .map_err(|err| AuthError::Network(err.to_string()))?;

    let status = response.status().as_u16();
    let raw_body = response
        .body_mut()
        .read_to_string()
        .map_err(|err| AuthError::Network(err.to_string()))?;

    if !(200..300).contains(&status) {
        return Err(AuthError::TokenRejected {
            status,
            message: api_error_message(status, &raw_body),
        }
        .into());
    }

    let token: TokenResponse =
        serde_json::from_str(&raw_body).map_err(|err| AuthError::TokenRejected {
            status,
            message: err.to_string(),
        })?;

    if token.access_token.trim().is_empty() {
        return Err(AuthError::TokenRejected {
            status: 200,
            message: "missing access_token".to_string(),
        }
        .into());
    }

    Ok(token)
}

#[cfg(test)]
std::thread_local! {
    static TEST_TOKEN_URL_OVERRIDE: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn test_token_url_override() -> Option<String> {
    TEST_TOKEN_URL_OVERRIDE.with(|slot| slot.borrow().clone())
}

#[cfg(test)]
#[allow(dead_code)]
struct TestTokenUrlGuard(Option<String>);

#[cfg(test)]
impl TestTokenUrlGuard {
    fn new(url: &str) -> Self {
        let url = url.to_string();
        TEST_TOKEN_URL_OVERRIDE.with(|slot| *slot.borrow_mut() = Some(url.clone()));
        Self(Some(url))
    }
}

#[cfg(test)]
impl Drop for TestTokenUrlGuard {
    fn drop(&mut self) {
        TEST_TOKEN_URL_OVERRIDE.with(|slot| *slot.borrow_mut() = None);
    }
}

#[cfg(test)]
pub(crate) fn with_test_token_url<R>(url: &str, f: impl FnOnce() -> R) -> R {
    let _guard = TestTokenUrlGuard::new(url);
    f()
}

#[cfg(test)]
mod tests {
    use std::thread;

    use chrono::DateTime;

    use super::*;
    use crate::auth::http_error::{HTTP_ERROR_BODY_MAX_LEN, sanitize_error_body};
    use crate::auth::test_support::sample_config;
    use crate::error::Error;
    use tiny_http::{Response as HttpResponse, Server, StatusCode as HttpStatusCode};

    const FIXTURE_TOKEN_JSON: &str = r#"{"token_type":"bearer","expires_in":7200,"access_token":"test-access-token-example","scope":"users.read tweet.read offline.access bookmark.read","refresh_token":"test-refresh-token-example"}"#;

    const FIXTURE_ACCESS_TOKEN: &str = "test-access-token-example";
    const FIXTURE_REFRESH_TOKEN: &str = "test-refresh-token-example";

    fn sample_token() -> TokenResponse {
        TokenResponse {
            access_token: "access-token-value".to_string(),
            refresh_token: Some("refresh-token-value".to_string()),
            expires_in: 7200,
            token_type: "bearer".to_string(),
            scope: None,
            extra: HashMap::new(),
        }
    }

    struct MockTokenServer {
        token_url: String,
        _handle: thread::JoinHandle<()>,
    }

    impl MockTokenServer {
        fn start<F>(handler: F) -> Self
        where
            F: Fn(tiny_http::Request) + Send + 'static,
        {
            let server = Server::http("127.0.0.1:0").expect("bind mock token server");
            let token_url = format!("http://{}", server.server_addr());

            let handle = thread::spawn(move || {
                for request in server.incoming_requests() {
                    handler(request);
                }
            });

            Self {
                token_url,
                _handle: handle,
            }
        }

        fn token_url(&self) -> &str {
            &self.token_url
        }
    }

    fn read_request_body(request: &mut tiny_http::Request) -> String {
        let mut body = String::new();
        std::io::Read::read_to_string(&mut request.as_reader(), &mut body)
            .expect("read mock request body");
        body
    }

    fn form_field_keys(body: &str) -> Vec<&str> {
        body.split('&')
            .map(|pair| pair.split('=').next().unwrap_or_default())
            .collect()
    }

    fn parse_form_body(body: &str) -> HashMap<String, String> {
        url::form_urlencoded::parse(body.as_bytes())
            .into_owned()
            .collect()
    }

    fn request_header_value(request: &tiny_http::Request, name: &str) -> Option<String> {
        request
            .headers()
            .iter()
            .find(|header| header.field.as_str().as_str().eq_ignore_ascii_case(name))
            .map(|header| header.value.as_str().to_string())
    }

    fn sample_stored_credentials(expires_at: DateTime<Utc>) -> StoredCredentials {
        StoredCredentials {
            access_token: "access-token".to_string(),
            refresh_token: Some("refresh-token".to_string()),
            expires_at,
        }
    }

    #[test]
    fn test_stored_credentials_is_expired_past_expires_at() {
        let creds = sample_stored_credentials(
            DateTime::parse_from_rfc3339("2020-01-01T00:00:00Z")
                .expect("parse past timestamp")
                .with_timezone(&Utc),
        );

        assert!(creds.is_expired());
        assert!(creds.needs_refresh());
    }

    #[test]
    fn test_stored_credentials_is_expired_future_expires_at() {
        let creds = sample_stored_credentials(
            DateTime::parse_from_rfc3339("2099-01-01T00:00:00Z")
                .expect("parse future timestamp")
                .with_timezone(&Utc),
        );

        assert!(!creds.is_expired());
        assert!(!creds.needs_refresh());
    }

    #[test]
    fn test_token_response_deserialize_fixture_raw_json() {
        let token: TokenResponse =
            serde_json::from_str(FIXTURE_TOKEN_JSON).expect("deserialize fixture");

        assert_eq!(token.access_token, FIXTURE_ACCESS_TOKEN);
        assert_eq!(token.refresh_token.as_deref(), Some(FIXTURE_REFRESH_TOKEN));
        assert_eq!(token.expires_in, 7200);
        assert_eq!(token.token_type, "bearer");
        assert_eq!(
            token.scope.as_deref(),
            Some("users.read tweet.read offline.access bookmark.read")
        );
        assert!(token.extra.is_empty());
    }

    #[test]
    fn test_token_response_deserialize_captures_unknown_fields_in_extra() {
        const JSON_WITH_EXTRA: &str = r#"{"token_type":"bearer","expires_in":7200,"access_token":"access-token-value","unknown_field":"secret-extra-value"}"#;

        let token: TokenResponse =
            serde_json::from_str(JSON_WITH_EXTRA).expect("deserialize with extra");

        assert_eq!(
            token.extra.get("unknown_field"),
            Some(&serde_json::Value::String("secret-extra-value".to_string()))
        );
    }

    #[test]
    fn test_token_response_deserialize_fails_on_missing_required_fields() {
        let err = serde_json::from_str::<TokenResponse>("{}").expect_err("empty object");
        assert!(err.to_string().contains("missing field"));

        let err =
            serde_json::from_str::<TokenResponse>(r#"{"token_type":"bearer","expires_in":7200}"#)
                .expect_err("missing access_token");
        assert!(err.to_string().contains("missing field"));
    }

    #[test]
    fn test_token_response_deserialize_fails_on_wrong_expires_in_type() {
        let err = serde_json::from_str::<TokenResponse>(
            r#"{"access_token":"tok","refresh_token":null,"expires_in":"not-a-number","token_type":"bearer"}"#,
        )
        .expect_err("wrong expires_in type");

        assert!(err.is_data());
    }

    #[test]
    fn test_token_response_deserialize_fails_on_malformed_json() {
        let err = serde_json::from_str::<TokenResponse>(r#"{"access_token":"#)
            .expect_err("malformed json");

        assert!(err.is_syntax() || err.is_eof());
    }

    #[test]
    fn test_token_to_stored_credentials_expires_at_with_skew() {
        let token: TokenResponse =
            serde_json::from_str(FIXTURE_TOKEN_JSON).expect("deserialize fixture");
        let before = Utc::now();
        let creds = token_to_stored_credentials(token).expect("convert token");
        let after = Utc::now();

        let expected_min = before + Duration::seconds(7200_i64 - EXPIRY_SKEW_SECS);
        let expected_max = after + Duration::seconds(7200_i64 - EXPIRY_SKEW_SECS);

        assert!(creds.expires_at >= expected_min);
        assert!(creds.expires_at <= expected_max);
        assert_eq!(creds.access_token, FIXTURE_ACCESS_TOKEN);
        assert_eq!(creds.refresh_token.as_deref(), Some(FIXTURE_REFRESH_TOKEN));
    }

    #[test]
    fn test_token_to_stored_credentials_short_expires_in_yields_past_expires_at() {
        for expires_in in [0_u64, 15] {
            let token = TokenResponse {
                expires_in,
                ..sample_token()
            };
            let before = Utc::now();
            let creds = token_to_stored_credentials(token).expect("convert token");
            let after = Utc::now();

            assert!(
                creds.expires_at <= before,
                "expires_in={expires_in}: expected expires_at <= before"
            );
            assert!(
                creds.expires_at <= after,
                "expires_in={expires_in}: expected expires_at <= after"
            );
        }
    }

    #[test]
    fn test_token_response_debug_redacts_tokens() {
        let token: TokenResponse =
            serde_json::from_str(FIXTURE_TOKEN_JSON).expect("deserialize fixture");
        let debug = format!("{token:?}");

        assert!(!debug.contains(FIXTURE_ACCESS_TOKEN));
        assert!(!debug.contains(FIXTURE_REFRESH_TOKEN));
        assert!(debug.contains("access_token"));
        assert!(debug.contains("[redacted]"));
        assert!(debug.contains("expires_in"));
        assert!(debug.contains("token_type"));
    }

    #[test]
    fn test_token_response_debug_redacts_extra_field_values() {
        const JSON_WITH_EXTRA: &str = r#"{"token_type":"bearer","expires_in":7200,"access_token":"access-token-value","unknown_field":"secret-extra-value"}"#;

        let token: TokenResponse =
            serde_json::from_str(JSON_WITH_EXTRA).expect("deserialize with extra");
        let debug = format!("{token:?}");

        assert!(!debug.contains("secret-extra-value"));
        assert!(debug.contains("extra"));
        assert!(debug.contains("[1 extra field(s)]"));
    }

    #[test]
    fn test_token_response_debug_with_none_refresh_token() {
        let token = TokenResponse {
            refresh_token: None,
            ..sample_token()
        };
        let debug = format!("{token:?}");

        assert!(!debug.contains("refresh-token-value"));
        assert!(debug.contains("refresh_token: None"));
        assert!(debug.contains("access_token"));
        assert!(debug.contains("[redacted]"));
    }

    #[test]
    fn test_token_to_stored_credentials_rejects_empty_access_token() {
        let token = TokenResponse {
            access_token: String::new(),
            ..sample_token()
        };

        let err = token_to_stored_credentials(token).expect_err("empty access_token should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 200);
                assert_eq!(message, "missing access_token");
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    #[test]
    fn test_token_to_stored_credentials_rejects_whitespace_only_access_token() {
        let token = TokenResponse {
            access_token: "   ".to_string(),
            ..sample_token()
        };

        let err =
            token_to_stored_credentials(token).expect_err("whitespace access_token should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 200);
                assert_eq!(message, "missing access_token");
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    #[test]
    fn test_exchange_authorization_code_success_parses_fixture_shaped_response() {
        let mock = MockTokenServer::start(|mut request| {
            assert_eq!(request.method(), &tiny_http::Method::Post);
            let body = read_request_body(&mut request);
            let keys = form_field_keys(&body);
            let fields = parse_form_body(&body);
            assert_eq!(
                keys,
                [
                    "grant_type",
                    "code",
                    "redirect_uri",
                    "client_id",
                    "code_verifier"
                ]
            );
            assert!(!keys.contains(&"state"));
            assert_eq!(
                fields.get("grant_type").map(String::as_str),
                Some("authorization_code")
            );
            assert_eq!(
                fields.get("code").map(String::as_str),
                Some("auth-code-123")
            );
            assert_eq!(
                fields.get("redirect_uri").map(String::as_str),
                Some("http://127.0.0.1")
            );
            assert_eq!(
                fields.get("client_id").map(String::as_str),
                Some("test-client-id")
            );
            assert_eq!(
                fields.get("code_verifier").map(String::as_str),
                Some("pkce-verifier-456")
            );
            assert_eq!(
                request_header_value(&request, "User-Agent").as_deref(),
                Some(USER_AGENT)
            );
            assert_eq!(
                request_header_value(&request, "Accept").as_deref(),
                Some("application/json")
            );
            assert_eq!(
                request_header_value(&request, "Content-Type").as_deref(),
                Some("application/x-www-form-urlencoded")
            );

            let response = HttpResponse::from_string(FIXTURE_TOKEN_JSON)
                .with_status_code(HttpStatusCode(200))
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                        .expect("content-type header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let token = exchange_authorization_code_with_url(
            mock.token_url(),
            &config,
            "auth-code-123",
            "pkce-verifier-456",
        )
        .expect("exchange should succeed");

        assert_eq!(token.access_token, FIXTURE_ACCESS_TOKEN);
        assert_eq!(token.refresh_token.as_deref(), Some(FIXTURE_REFRESH_TOKEN));
        assert_eq!(token.expires_in, 7200);
        assert_eq!(token.token_type, "bearer");
        assert_eq!(
            token.scope.as_deref(),
            Some("users.read tweet.read offline.access bookmark.read")
        );
        assert!(token.extra.is_empty());
    }

    #[test]
    fn test_exchange_authorization_code_public_api_success_via_test_url_override() {
        let mock = MockTokenServer::start(|mut request| {
            let _body = read_request_body(&mut request);
            let response = HttpResponse::from_string(FIXTURE_TOKEN_JSON)
                .with_status_code(HttpStatusCode(200))
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                        .expect("content-type header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let token = with_test_token_url(mock.token_url(), || {
            exchange_authorization_code(&config, "auth-code-123", "pkce-verifier-456")
        })
        .expect("public API exchange should succeed");

        assert_eq!(token.access_token, FIXTURE_ACCESS_TOKEN);
        assert_eq!(token.token_type, "bearer");
    }

    #[test]
    fn test_exchange_authorization_code_401_returns_token_rejected() {
        let mock = MockTokenServer::start(|mut request| {
            let _body = read_request_body(&mut request);
            let response = HttpResponse::from_string(r#"{"error":"invalid_grant"}"#)
                .with_status_code(HttpStatusCode(401))
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                        .expect("content-type header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let err = exchange_authorization_code_with_url(
            mock.token_url(),
            &config,
            "bad-code",
            "bad-verifier",
        )
        .expect_err("401 should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 401);
                assert_eq!(message, r#"{"error":"invalid_grant"}"#);
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    #[test]
    fn test_exchange_authorization_code_request_does_not_include_state_field() {
        let mock = MockTokenServer::start(|mut request| {
            let body = read_request_body(&mut request);
            let fields = parse_form_body(&body);
            assert!(!fields.contains_key("state"));

            let response = HttpResponse::from_string(FIXTURE_TOKEN_JSON)
                .with_status_code(HttpStatusCode(200))
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                        .expect("content-type header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        exchange_authorization_code_with_url(
            mock.token_url(),
            &config,
            "auth-code-123",
            "pkce-verifier-456",
        )
        .expect("exchange should succeed");
    }

    #[test]
    fn test_exchange_authorization_code_rejects_empty_access_token_in_success_body() {
        let mock = MockTokenServer::start(|mut request| {
            let _body = read_request_body(&mut request);
            let response = HttpResponse::from_string(
                r#"{"token_type":"bearer","expires_in":7200,"access_token":""}"#,
            )
            .with_status_code(HttpStatusCode(200))
            .with_header(
                tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                    .expect("content-type header"),
            );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let err = exchange_authorization_code_with_url(
            mock.token_url(),
            &config,
            "auth-code-123",
            "pkce-verifier-456",
        )
        .expect_err("empty access_token should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 200);
                assert_eq!(message, "missing access_token");
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    #[test]
    fn test_exchange_authorization_code_network_error_returns_network() {
        let config = sample_config();
        let err = exchange_authorization_code_with_url(
            "http://127.0.0.1:1",
            &config,
            "auth-code-123",
            "pkce-verifier-456",
        )
        .expect_err("closed port should fail with network error");

        match err {
            Error::Auth(AuthError::Network(message)) => {
                assert!(!message.is_empty());
            }
            other => panic!("expected Network, got {other:?}"),
        }
    }

    #[test]
    fn test_exchange_authorization_code_public_api_network_error_returns_network() {
        let config = sample_config();
        let err = with_test_token_url("http://127.0.0.1:1", || {
            exchange_authorization_code(&config, "auth-code-123", "pkce-verifier-456")
        })
        .expect_err("public API should surface network errors");

        match err {
            Error::Auth(AuthError::Network(message)) => {
                assert!(!message.is_empty());
            }
            other => panic!("expected Network, got {other:?}"),
        }
    }

    #[test]
    fn test_exchange_authorization_code_401_redacts_tokens_in_error_message() {
        const SECRET_ACCESS: &str = "super-secret-access-token-value";
        const SECRET_REFRESH: &str = "super-secret-refresh-token-value";

        let mock = MockTokenServer::start(|mut request| {
            let _body = read_request_body(&mut request);
            let body = format!(
                r#"{{"error":"invalid_grant","access_token":"{SECRET_ACCESS}","refresh_token":"{SECRET_REFRESH}"}}"#
            );
            let response = HttpResponse::from_string(body)
                .with_status_code(HttpStatusCode(401))
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                        .expect("content-type header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let err = exchange_authorization_code_with_url(
            mock.token_url(),
            &config,
            "bad-code",
            "bad-verifier",
        )
        .expect_err("401 should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 401);
                assert!(!message.contains(SECRET_ACCESS));
                assert!(!message.contains(SECRET_REFRESH));
                assert!(message.contains(r#""error":"invalid_grant""#));
                assert!(message.contains(r#""access_token":"[redacted]""#));
                assert!(message.contains(r#""refresh_token":"[redacted]""#));
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    #[test]
    fn test_exchange_authorization_code_truncates_large_non_2xx_body() {
        let padding: String = (0..600)
            .map(|index| char::from(b'a' + u8::try_from(index % 26).expect("mod 26")))
            .collect();
        let body = format!(r#"{{"error":"bad_request","detail":"{padding}"}}"#);
        let sanitized = sanitize_error_body(&body);

        let mock = MockTokenServer::start(move |mut request| {
            let _body = read_request_body(&mut request);
            let response = HttpResponse::from_string(body.clone())
                .with_status_code(HttpStatusCode(400))
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                        .expect("content-type header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let err = exchange_authorization_code_with_url(
            mock.token_url(),
            &config,
            "auth-code-123",
            "pkce-verifier-456",
        )
        .expect_err("400 should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 400);
                assert_eq!(message.len(), HTTP_ERROR_BODY_MAX_LEN + 3);
                assert!(message.ends_with("..."));
                assert_eq!(
                    &message[..HTTP_ERROR_BODY_MAX_LEN],
                    &sanitized[..HTTP_ERROR_BODY_MAX_LEN]
                );
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    #[test]
    fn test_exchange_authorization_code_empty_non_2xx_body_uses_status_text() {
        let mock = MockTokenServer::start(|mut request| {
            let _body = read_request_body(&mut request);
            let response = HttpResponse::empty(HttpStatusCode(500));
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let err = exchange_authorization_code_with_url(
            mock.token_url(),
            &config,
            "auth-code-123",
            "pkce-verifier-456",
        )
        .expect_err("500 should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 500);
                assert_eq!(message, "Internal Server Error");
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    #[test]
    fn test_exchange_authorization_code_rejects_whitespace_only_access_token_in_success_body() {
        let mock = MockTokenServer::start(|mut request| {
            let _body = read_request_body(&mut request);
            let response = HttpResponse::from_string(
                r#"{"token_type":"bearer","expires_in":7200,"access_token":"   "}"#,
            )
            .with_status_code(HttpStatusCode(200))
            .with_header(
                tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                    .expect("content-type header"),
            );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let err = exchange_authorization_code_with_url(
            mock.token_url(),
            &config,
            "auth-code-123",
            "pkce-verifier-456",
        )
        .expect_err("whitespace access_token should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 200);
                assert_eq!(message, "missing access_token");
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    #[test]
    fn test_exchange_authorization_code_malformed_json_returns_token_rejected() {
        let mock = MockTokenServer::start(|mut request| {
            let _body = read_request_body(&mut request);
            let response = HttpResponse::from_string("not-json")
                .with_status_code(HttpStatusCode(200))
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"text/plain"[..])
                        .expect("content-type header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let err = exchange_authorization_code_with_url(
            mock.token_url(),
            &config,
            "auth-code-123",
            "pkce-verifier-456",
        )
        .expect_err("malformed JSON should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 200);
                assert!(message.contains("expected ident"));
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    const REFRESH_SUCCESS_JSON: &str = r#"{"token_type":"bearer","expires_in":7200,"access_token":"new-access-token-after-refresh","scope":"users.read tweet.read offline.access bookmark.read"}"#;
    const NEW_ACCESS_TOKEN: &str = "new-access-token-after-refresh";
    const PREVIOUS_REFRESH_TOKEN: &str = "previous-refresh-token-value";
    const ROTATED_REFRESH_TOKEN: &str = "rotated-refresh-token-value";

    #[test]
    fn test_token_to_stored_credentials_with_refresh_preserves_previous_when_omitted() {
        let token = TokenResponse {
            access_token: "new-access-token".to_string(),
            refresh_token: None,
            ..sample_token()
        };

        let creds = token_to_stored_credentials_with_refresh(
            token,
            Some(PREVIOUS_REFRESH_TOKEN.to_string()),
        )
        .expect("convert token with preserved refresh");

        assert_eq!(creds.access_token, "new-access-token");
        assert_eq!(creds.refresh_token.as_deref(), Some(PREVIOUS_REFRESH_TOKEN));
    }

    #[test]
    fn test_token_to_stored_credentials_with_refresh_uses_new_refresh_when_present() {
        let token = TokenResponse {
            access_token: "new-access-token".to_string(),
            refresh_token: Some(ROTATED_REFRESH_TOKEN.to_string()),
            ..sample_token()
        };

        let creds = token_to_stored_credentials_with_refresh(
            token,
            Some(PREVIOUS_REFRESH_TOKEN.to_string()),
        )
        .expect("convert token with rotated refresh");

        assert_eq!(creds.access_token, "new-access-token");
        assert_eq!(creds.refresh_token.as_deref(), Some(ROTATED_REFRESH_TOKEN));
    }

    #[test]
    fn test_token_to_stored_credentials_with_refresh_preserves_previous_when_empty_string() {
        let token = TokenResponse {
            access_token: "new-access-token".to_string(),
            refresh_token: Some(String::new()),
            ..sample_token()
        };

        let creds = token_to_stored_credentials_with_refresh(
            token,
            Some(PREVIOUS_REFRESH_TOKEN.to_string()),
        )
        .expect("convert token with empty refresh string");

        assert_eq!(creds.access_token, "new-access-token");
        assert_eq!(creds.refresh_token.as_deref(), Some(PREVIOUS_REFRESH_TOKEN));
    }

    #[test]
    fn test_token_to_stored_credentials_with_refresh_preserves_previous_when_whitespace_only() {
        let token = TokenResponse {
            access_token: "new-access-token".to_string(),
            refresh_token: Some("   ".to_string()),
            ..sample_token()
        };

        let creds = token_to_stored_credentials_with_refresh(
            token,
            Some(PREVIOUS_REFRESH_TOKEN.to_string()),
        )
        .expect("convert token with whitespace refresh");

        assert_eq!(creds.access_token, "new-access-token");
        assert_eq!(creds.refresh_token.as_deref(), Some(PREVIOUS_REFRESH_TOKEN));
    }

    #[test]
    fn test_token_to_stored_credentials_with_refresh_rejects_empty_access_token() {
        let token = TokenResponse {
            access_token: String::new(),
            refresh_token: None,
            ..sample_token()
        };

        let err = token_to_stored_credentials_with_refresh(
            token,
            Some(PREVIOUS_REFRESH_TOKEN.to_string()),
        )
        .expect_err("empty access_token should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 200);
                assert_eq!(message, "missing access_token");
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    #[test]
    fn test_refresh_access_token_success_parses_new_access_token() {
        let mock = MockTokenServer::start(|mut request| {
            assert_eq!(request.method(), &tiny_http::Method::Post);
            let body = read_request_body(&mut request);
            let keys = form_field_keys(&body);
            let fields = parse_form_body(&body);
            assert_eq!(keys, ["grant_type", "refresh_token", "client_id"]);
            assert_eq!(
                fields.get("grant_type").map(String::as_str),
                Some("refresh_token")
            );
            assert_eq!(
                fields.get("refresh_token").map(String::as_str),
                Some(PREVIOUS_REFRESH_TOKEN)
            );
            assert_eq!(
                fields.get("client_id").map(String::as_str),
                Some("test-client-id")
            );
            assert_eq!(
                request_header_value(&request, "User-Agent").as_deref(),
                Some(USER_AGENT)
            );
            assert_eq!(
                request_header_value(&request, "Accept").as_deref(),
                Some("application/json")
            );
            assert_eq!(
                request_header_value(&request, "Content-Type").as_deref(),
                Some("application/x-www-form-urlencoded")
            );

            let response = HttpResponse::from_string(REFRESH_SUCCESS_JSON)
                .with_status_code(HttpStatusCode(200))
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                        .expect("content-type header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let token =
            refresh_access_token_with_url(mock.token_url(), &config, PREVIOUS_REFRESH_TOKEN)
                .expect("refresh should succeed");

        assert_eq!(token.access_token, NEW_ACCESS_TOKEN);
        assert_eq!(token.refresh_token, None);
        assert_eq!(token.expires_in, 7200);
        assert_eq!(token.token_type, "bearer");
        assert_eq!(
            token.scope.as_deref(),
            Some("users.read tweet.read offline.access bookmark.read")
        );
    }

    #[test]
    fn test_refresh_access_token_public_api_success_via_test_url_override() {
        let mock = MockTokenServer::start(|mut request| {
            let _body = read_request_body(&mut request);
            let response = HttpResponse::from_string(REFRESH_SUCCESS_JSON)
                .with_status_code(HttpStatusCode(200))
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                        .expect("content-type header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let token = with_test_token_url(mock.token_url(), || {
            refresh_access_token(&config, PREVIOUS_REFRESH_TOKEN)
        })
        .expect("public API refresh should succeed");

        assert_eq!(token.access_token, NEW_ACCESS_TOKEN);
        assert_eq!(token.token_type, "bearer");
    }

    const REFRESH_SUCCESS_WITH_ROTATED_JSON: &str = r#"{"token_type":"bearer","expires_in":7200,"access_token":"new-access-token-after-refresh","scope":"users.read tweet.read offline.access bookmark.read","refresh_token":"rotated-refresh-token-value"}"#;

    #[test]
    fn test_refresh_access_token_rotation_uses_new_refresh_in_stored_credentials() {
        let mock = MockTokenServer::start(|mut request| {
            let _body = read_request_body(&mut request);
            let response = HttpResponse::from_string(REFRESH_SUCCESS_WITH_ROTATED_JSON)
                .with_status_code(HttpStatusCode(200))
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                        .expect("content-type header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let token =
            refresh_access_token_with_url(mock.token_url(), &config, PREVIOUS_REFRESH_TOKEN)
                .expect("refresh should succeed");

        let creds = token_to_stored_credentials_with_refresh(
            token,
            Some(PREVIOUS_REFRESH_TOKEN.to_string()),
        )
        .expect("convert refreshed token");

        assert_eq!(creds.access_token, NEW_ACCESS_TOKEN);
        assert_eq!(creds.refresh_token.as_deref(), Some(ROTATED_REFRESH_TOKEN));
    }

    #[test]
    fn test_refresh_access_token_rotation_preserves_previous_refresh_in_stored_credentials() {
        let mock = MockTokenServer::start(|mut request| {
            let _body = read_request_body(&mut request);
            let response = HttpResponse::from_string(REFRESH_SUCCESS_JSON)
                .with_status_code(HttpStatusCode(200))
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                        .expect("content-type header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let token =
            refresh_access_token_with_url(mock.token_url(), &config, PREVIOUS_REFRESH_TOKEN)
                .expect("refresh should succeed");

        let creds = token_to_stored_credentials_with_refresh(
            token,
            Some(PREVIOUS_REFRESH_TOKEN.to_string()),
        )
        .expect("convert refreshed token");

        assert_eq!(creds.access_token, NEW_ACCESS_TOKEN);
        assert_eq!(creds.refresh_token.as_deref(), Some(PREVIOUS_REFRESH_TOKEN));
    }

    #[test]
    fn test_refresh_access_token_401_returns_token_rejected() {
        let mock = MockTokenServer::start(|mut request| {
            let _body = read_request_body(&mut request);
            let response = HttpResponse::from_string(r#"{"error":"invalid_grant"}"#)
                .with_status_code(HttpStatusCode(401))
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                        .expect("content-type header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let err = refresh_access_token_with_url(mock.token_url(), &config, "expired-refresh-token")
            .expect_err("401 should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 401);
                assert_eq!(message, r#"{"error":"invalid_grant"}"#);
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    #[test]
    fn test_refresh_access_token_401_redacts_tokens_in_error_message() {
        const SECRET_ACCESS: &str = "super-secret-access-token-value";
        const SECRET_REFRESH: &str = "super-secret-refresh-token-value";

        let mock = MockTokenServer::start(|mut request| {
            let _body = read_request_body(&mut request);
            let body = format!(
                r#"{{"error":"invalid_grant","access_token":"{SECRET_ACCESS}","refresh_token":"{SECRET_REFRESH}"}}"#
            );
            let response = HttpResponse::from_string(body)
                .with_status_code(HttpStatusCode(401))
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                        .expect("content-type header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let err = refresh_access_token_with_url(mock.token_url(), &config, "expired-refresh-token")
            .expect_err("401 should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 401);
                assert!(!message.contains(SECRET_ACCESS));
                assert!(!message.contains(SECRET_REFRESH));
                assert!(message.contains(r#""error":"invalid_grant""#));
                assert!(message.contains(r#""access_token":"[redacted]""#));
                assert!(message.contains(r#""refresh_token":"[redacted]""#));
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    #[test]
    fn test_refresh_access_token_network_error_returns_network() {
        let config = sample_config();
        let err =
            refresh_access_token_with_url("http://127.0.0.1:1", &config, PREVIOUS_REFRESH_TOKEN)
                .expect_err("closed port should fail with network error");

        match err {
            Error::Auth(AuthError::Network(message)) => {
                assert!(!message.is_empty());
            }
            other => panic!("expected Network, got {other:?}"),
        }
    }

    #[test]
    fn test_refresh_access_token_rejects_empty_access_token_in_success_body() {
        let mock = MockTokenServer::start(|mut request| {
            let _body = read_request_body(&mut request);
            let response = HttpResponse::from_string(
                r#"{"token_type":"bearer","expires_in":7200,"access_token":""}"#,
            )
            .with_status_code(HttpStatusCode(200))
            .with_header(
                tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                    .expect("content-type header"),
            );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let err = refresh_access_token_with_url(mock.token_url(), &config, PREVIOUS_REFRESH_TOKEN)
            .expect_err("empty access_token should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 200);
                assert_eq!(message, "missing access_token");
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    #[test]
    fn test_refresh_access_token_rejects_whitespace_only_access_token_in_success_body() {
        let mock = MockTokenServer::start(|mut request| {
            let _body = read_request_body(&mut request);
            let response = HttpResponse::from_string(
                r#"{"token_type":"bearer","expires_in":7200,"access_token":"   "}"#,
            )
            .with_status_code(HttpStatusCode(200))
            .with_header(
                tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                    .expect("content-type header"),
            );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let err = refresh_access_token_with_url(mock.token_url(), &config, PREVIOUS_REFRESH_TOKEN)
            .expect_err("whitespace access_token should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 200);
                assert_eq!(message, "missing access_token");
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    #[test]
    fn test_refresh_access_token_malformed_json_returns_token_rejected() {
        let mock = MockTokenServer::start(|mut request| {
            let _body = read_request_body(&mut request);
            let response = HttpResponse::from_string("not-json")
                .with_status_code(HttpStatusCode(200))
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"text/plain"[..])
                        .expect("content-type header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let err = refresh_access_token_with_url(mock.token_url(), &config, PREVIOUS_REFRESH_TOKEN)
            .expect_err("malformed JSON should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 200);
                assert!(message.contains("expected ident"));
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    #[test]
    fn test_refresh_access_token_truncates_large_non_2xx_body() {
        let padding: String = (0..600)
            .map(|index| char::from(b'a' + u8::try_from(index % 26).expect("mod 26")))
            .collect();
        let body = format!(r#"{{"error":"bad_request","detail":"{padding}"}}"#);
        let sanitized = sanitize_error_body(&body);

        let mock = MockTokenServer::start(move |mut request| {
            let _body = read_request_body(&mut request);
            let response = HttpResponse::from_string(body.clone())
                .with_status_code(HttpStatusCode(400))
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                        .expect("content-type header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let err = refresh_access_token_with_url(mock.token_url(), &config, PREVIOUS_REFRESH_TOKEN)
            .expect_err("400 should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 400);
                assert_eq!(message.len(), HTTP_ERROR_BODY_MAX_LEN + 3);
                assert!(message.ends_with("..."));
                assert_eq!(
                    &message[..HTTP_ERROR_BODY_MAX_LEN],
                    &sanitized[..HTTP_ERROR_BODY_MAX_LEN]
                );
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    #[test]
    fn test_refresh_access_token_empty_non_2xx_body_uses_status_text() {
        let mock = MockTokenServer::start(|mut request| {
            let _body = read_request_body(&mut request);
            let response = HttpResponse::empty(HttpStatusCode(500));
            request.respond(response).expect("respond to mock request");
        });

        let config = sample_config();
        let err = refresh_access_token_with_url(mock.token_url(), &config, PREVIOUS_REFRESH_TOKEN)
            .expect_err("500 should fail");

        match err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(status, 500);
                assert_eq!(message, "Internal Server Error");
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
    }

    #[test]
    fn test_refresh_access_token_public_api_network_error_returns_network() {
        let config = sample_config();
        let err = with_test_token_url("http://127.0.0.1:1", || {
            refresh_access_token(&config, PREVIOUS_REFRESH_TOKEN)
        })
        .expect_err("public API should surface network errors");

        match err {
            Error::Auth(AuthError::Network(message)) => {
                assert!(!message.is_empty());
            }
            other => panic!("expected Network, got {other:?}"),
        }
    }

    #[test]
    fn test_with_test_token_url_clears_override_on_panic() {
        thread::spawn(|| {
            let panic_result = std::panic::catch_unwind(|| {
                with_test_token_url("http://stale.example.com/token", || {
                    assert_eq!(
                        test_token_url_override().as_deref(),
                        Some("http://stale.example.com/token")
                    );
                    panic!("simulated test failure");
                });
            });
            assert!(panic_result.is_err());
            assert!(test_token_url_override().is_none());

            with_test_token_url("http://fresh.example.com/token", || {
                assert_eq!(
                    test_token_url_override().as_deref(),
                    Some("http://fresh.example.com/token")
                );
            });
            assert!(test_token_url_override().is_none());
        })
        .join()
        .expect("panic-safety test thread should complete");
    }
}
