//! PKCE verifier/challenge generation, authorization URL construction, and redirect URL parsing.

use base64::{Engine as _, engine::general_purpose};
use rand::RngExt;
use sha2::{Digest, Sha256};

const PKCE_CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
const STATE_CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

/// Returns `(code_verifier, code_challenge)` using S256 method.
///
/// The verifier is 64 characters from the RFC 7636 unreserved set (`A-Za-z0-9-._~`).
/// The challenge is `base64url(SHA256(verifier))` without padding.
/// Verifier entropy is drawn from a cryptographically suitable RNG via `rand::rng()`.
///
/// This function is infallible and does not return [`crate::error::Result`].
///
/// # Panics
///
/// Panics if the system RNG cannot be initialized.
#[must_use]
pub fn generate_pkce_pair() -> (String, String) {
    let mut rng = rand::rng();
    let verifier: String = (0..64)
        .map(|_| {
            let idx = rng.random_range(0..PKCE_CHARSET.len());
            PKCE_CHARSET[idx] as char
        })
        .collect();

    let challenge = challenge_from_verifier(&verifier);
    (verifier, challenge)
}

/// Returns a 32-character alphanumeric CSRF state value.
///
/// State entropy is drawn from a cryptographically suitable RNG via `rand::rng()`.
///
/// This function is infallible and does not return [`crate::error::Result`].
///
/// # Panics
///
/// Panics if the system RNG cannot be initialized.
#[must_use]
pub fn generate_state() -> String {
    let mut rng = rand::rng();
    (0..32)
        .map(|_| {
            let idx = rng.random_range(0..STATE_CHARSET.len());
            STATE_CHARSET[idx] as char
        })
        .collect()
}

fn challenge_from_verifier(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    general_purpose::URL_SAFE_NO_PAD.encode(digest)
}

/// Builds the X OAuth 2.0 authorization URL with PKCE and CSRF parameters.
///
/// Query parameters include `response_type=code`, `client_id`, `redirect_uri`,
/// `scope`, `state`, `code_challenge`, and `code_challenge_method=S256`.
///
/// # Errors
///
/// Returns [`crate::error::AuthError::Other`] when the static authorize base URL
/// ([`crate::config::OAUTH_AUTHORIZE_URL`]) cannot be parsed.
pub fn build_authorize_url(
    config: &crate::config::Config,
    state: &str,
    code_challenge: &str,
) -> crate::error::Result<String> {
    build_authorize_url_with_base(
        crate::config::OAUTH_AUTHORIZE_URL,
        config,
        state,
        code_challenge,
    )
}

/// Shared implementation for [`build_authorize_url`].
///
/// `base_url` is parameterized so tests can inject an invalid URL to verify error
/// mapping without mutating [`crate::config::OAUTH_AUTHORIZE_URL`].
fn build_authorize_url_with_base(
    base_url: &str,
    config: &crate::config::Config,
    state: &str,
    code_challenge: &str,
) -> crate::error::Result<String> {
    let mut url = url::Url::parse(base_url).map_err(|err| {
        crate::error::AuthError::Other(format!("invalid oauth authorize url: {err}"))
    })?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("response_type", "code");
        pairs.append_pair("client_id", &config.client_id);
        pairs.append_pair("redirect_uri", &config.redirect_uri);
        pairs.append_pair("scope", &config.scopes);
        pairs.append_pair("state", state);
        pairs.append_pair("code_challenge", code_challenge);
        pairs.append_pair("code_challenge_method", "S256");
    }
    Ok(url.to_string())
}

/// Authorization code and CSRF `state` extracted from a pasted OAuth redirect URL.
///
/// Does not implement [`std::fmt::Debug`] to avoid leaking authorization codes in
/// debug output; match on [`crate::error::Result`] instead of calling [`Result::unwrap`].
pub struct RedirectParams {
    /// Authorization code to exchange at the token endpoint.
    pub code: String,
    /// CSRF `state` echoed by the authorization server (verified before exchange).
    pub state: String,
}

/// Parses and validates a pasted OAuth redirect URL before token exchange.
///
/// Trims leading/trailing whitespace on `pasted`, parses it as a URL, and extracts
/// `code` and `state` query parameters. Verifies that `state` matches `expected_state`
/// to mitigate CSRF.
///
/// # Arguments
///
/// * `pasted` — User-supplied redirect URL copied from the browser address bar after
///   authorization; leading and trailing whitespace is trimmed before parsing.
/// * `expected_state` — CSRF session value from [`generate_state`] that must match the
///   `state` query parameter to prevent cross-site request forgery.
/// * `expected_redirect_uri` — Configured OAuth redirect URI; the pasted URL's scheme,
///   host, port, and path must match (query and fragment are ignored). Trailing slashes on
///   non-root paths are normalized before path comparison.
///
/// # Errors
///
/// Returns [`crate::error::AuthError::RedirectInvalid`] with these inner message strings:
/// - empty after trim → `"empty redirect url"`
/// - [`url::Url::parse`] failure → `"malformed redirect url: {err}"`
/// - origin/path mismatch → `"redirect url does not match configured redirect_uri"`
/// - non-empty URL userinfo → `"redirect url must not contain userinfo"`
/// - OAuth `error` query parameter present → `"oauth authorization denied"`
/// - missing `code` → `"missing authorization code"`
/// - missing `state` → `"missing state"`
/// - empty `code` → `"empty authorization code"`
///
/// Returns [`crate::error::AuthError::Other`] when `expected_redirect_uri` cannot be parsed.
///
/// Returns [`crate::error::AuthError::StateMismatch`] when the `state` query value
/// does not equal `expected_state` (display: `"oauth state mismatch"`). State comparison
/// uses standard equality (not constant-time); Phase G deferred as negligible risk for
/// local CLI redirect paste.
///
/// Raw authorization codes are never included in error messages.
#[must_use = "redirect URL must be validated before token exchange"]
pub fn parse_redirect_url(
    pasted: &str,
    expected_state: &str,
    expected_redirect_uri: &str,
) -> crate::error::Result<RedirectParams> {
    let trimmed = pasted.trim();
    if trimmed.is_empty() {
        return Err(crate::error::AuthError::RedirectInvalid("empty redirect url".into()).into());
    }

    let parsed = url::Url::parse(trimmed).map_err(|err| {
        crate::error::AuthError::RedirectInvalid(format!("malformed redirect url: {err}"))
    })?;

    validate_redirect_uri(&parsed, expected_redirect_uri)?;

    // Duplicate query keys are not expected in OAuth redirects; last value wins.
    let mut query: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();

    if query.contains_key("error") {
        return Err(
            crate::error::AuthError::RedirectInvalid("oauth authorization denied".into()).into(),
        );
    }

    let code = query.remove("code").ok_or_else(|| {
        crate::error::AuthError::RedirectInvalid("missing authorization code".into())
    })?;

    let state = query
        .remove("state")
        .ok_or_else(|| crate::error::AuthError::RedirectInvalid("missing state".into()))?;

    if state != expected_state {
        return Err(crate::error::AuthError::StateMismatch.into());
    }

    if code.is_empty() {
        return Err(
            crate::error::AuthError::RedirectInvalid("empty authorization code".into()).into(),
        );
    }

    Ok(RedirectParams { code, state })
}

const REDIRECT_URI_MISMATCH_MSG: &str = "redirect url does not match configured redirect_uri";
const REDIRECT_URI_USERINFO_MSG: &str = "redirect url must not contain userinfo";

fn validate_redirect_uri(
    parsed: &url::Url,
    expected_redirect_uri: &str,
) -> crate::error::Result<()> {
    if parsed.username() != "" || parsed.password().is_some() {
        return Err(
            crate::error::AuthError::RedirectInvalid(REDIRECT_URI_USERINFO_MSG.into()).into(),
        );
    }

    let expected = url::Url::parse(expected_redirect_uri).map_err(|err| {
        crate::error::AuthError::Other(format!("invalid configured redirect_uri: {err}"))
    })?;

    if parsed.scheme() != expected.scheme()
        || !hosts_match(parsed, &expected)
        || parsed.port_or_known_default() != expected.port_or_known_default()
        || normalize_redirect_path(parsed.path()) != normalize_redirect_path(expected.path())
    {
        return Err(
            crate::error::AuthError::RedirectInvalid(REDIRECT_URI_MISMATCH_MSG.into()).into(),
        );
    }

    Ok(())
}

/// Strips a single trailing slash from non-root paths so `/callback/` matches `/callback`.
fn normalize_redirect_path(path: &str) -> &str {
    if path.len() > 1 && path.ends_with('/') {
        &path[..path.len() - 1]
    } else {
        path
    }
}

fn hosts_match(parsed: &url::Url, expected: &url::Url) -> bool {
    match (parsed.host(), expected.host()) {
        (Some(url::Host::Domain(parsed_host)), Some(url::Host::Domain(expected_host))) => {
            parsed_host.eq_ignore_ascii_case(expected_host)
        }
        (Some(parsed_host), Some(expected_host)) => parsed_host == expected_host,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::test_support::sample_config;
    use crate::config::{Config, DEFAULT_SCOPES};
    use crate::error::{AuthError, Error};

    const SAMPLE_ITERATIONS: usize = 64;
    const TEST_REDIRECT_URI: &str = "http://127.0.0.1";

    fn is_pkce_charset(s: &str) -> bool {
        s.chars()
            .all(|c| c.is_ascii() && PKCE_CHARSET.contains(&(c as u8)))
    }

    fn is_state_charset(s: &str) -> bool {
        s.chars()
            .all(|c| c.is_ascii() && STATE_CHARSET.contains(&(c as u8)))
    }

    fn assert_s256_challenge_format(challenge: &str) {
        assert_eq!(challenge.len(), 43);
        assert!(!challenge.contains('='));
    }

    #[test]
    fn generate_pkce_pair_verifier_length_is_64() {
        for _ in 0..SAMPLE_ITERATIONS {
            let (verifier, _) = generate_pkce_pair();
            assert_eq!(verifier.len(), 64);
        }
    }

    #[test]
    fn generate_pkce_pair_verifier_uses_unreserved_charset() {
        for _ in 0..SAMPLE_ITERATIONS {
            let (verifier, _) = generate_pkce_pair();
            assert!(is_pkce_charset(&verifier));
        }
    }

    #[test]
    fn generate_pkce_pair_challenge_matches_verifier() {
        let (verifier, challenge) = generate_pkce_pair();
        assert_eq!(challenge, challenge_from_verifier(&verifier));
        assert_s256_challenge_format(&challenge);
    }

    #[test]
    fn challenge_known_vector_for_fixed_verifier() {
        let verifier = "A".repeat(64);
        let challenge = challenge_from_verifier(&verifier);
        assert_eq!(challenge, "1T7aemN8mcx_tWbZbp-hCb8VxHhBCj9etNTE4mzQgfY");
        assert_s256_challenge_format(&challenge);
    }

    #[test]
    fn generate_state_length_is_32() {
        for _ in 0..SAMPLE_ITERATIONS {
            let state = generate_state();
            assert_eq!(state.len(), 32);
        }
    }

    #[test]
    fn generate_state_uses_alphanumeric_charset() {
        for _ in 0..SAMPLE_ITERATIONS {
            let state = generate_state();
            assert!(is_state_charset(&state));
        }
    }

    #[test]
    fn build_authorize_url_includes_required_query_params() {
        let config = sample_config();
        let state = "test-state-value-32chars00000000";
        let code_challenge = "test-challenge-value";

        let url_str = build_authorize_url(&config, state, code_challenge).expect("authorize url");
        let parsed = url::Url::parse(&url_str).expect("parsed authorize url");

        assert_eq!(parsed.scheme(), "https");
        assert_eq!(parsed.host_str(), Some("x.com"));
        assert_eq!(
            parsed.path(),
            "/i/oauth2/authorize",
            "authorize path should match X OAuth endpoint"
        );

        let query: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();

        assert_eq!(
            query.len(),
            7,
            "authorize URL should contain exactly seven query params"
        );

        assert_eq!(query.get("response_type").map(String::as_str), Some("code"));
        assert_eq!(
            query.get("client_id").map(String::as_str),
            Some("test-client-id")
        );
        assert_eq!(
            query.get("redirect_uri").map(String::as_str),
            Some("http://127.0.0.1")
        );
        assert_eq!(query.get("scope").map(String::as_str), Some(DEFAULT_SCOPES));
        assert_eq!(query.get("state").map(String::as_str), Some(state));
        assert_eq!(
            query.get("code_challenge").map(String::as_str),
            Some(code_challenge)
        );
        assert_eq!(
            query.get("code_challenge_method").map(String::as_str),
            Some("S256")
        );
    }

    #[test]
    fn build_authorize_url_percent_encodes_reserved_characters() {
        let config = Config {
            client_id: "client&id".to_string(),
            redirect_uri: "http://127.0.0.1/cb?x=1&y=2".to_string(),
            scopes: DEFAULT_SCOPES.to_string(),
            config_dir: std::path::PathBuf::from("/tmp/xbook-test/config"),
            data_dir: std::path::PathBuf::from("/tmp/xbook-test/data"),
            sync_on_startup: false,
        };
        let state = "state&val=1%2";
        let code_challenge = "challenge with spaces";

        let url_str = build_authorize_url(&config, state, code_challenge).expect("authorize url");

        assert!(
            url_str.contains("%26"),
            "raw URL should percent-encode ampersands: {url_str}"
        );
        assert!(
            url_str.contains("%3D"),
            "raw URL should percent-encode equals signs: {url_str}"
        );
        assert!(
            url_str.contains("%25"),
            "raw URL should percent-encode percent signs: {url_str}"
        );
        assert!(
            url_str.contains("%20") || url_str.contains('+'),
            "raw URL should encode spaces as %20 or +: {url_str}"
        );

        let parsed = url::Url::parse(&url_str).expect("parsed authorize url");
        let query: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();

        assert_eq!(
            query.get("client_id").map(String::as_str),
            Some("client&id")
        );
        assert_eq!(
            query.get("redirect_uri").map(String::as_str),
            Some("http://127.0.0.1/cb?x=1&y=2")
        );
        assert_eq!(query.get("state").map(String::as_str), Some(state));
        assert_eq!(
            query.get("code_challenge").map(String::as_str),
            Some(code_challenge)
        );
    }

    #[test]
    fn oauth_authorize_url_constant_parses_via_public_api() {
        let config = sample_config();
        build_authorize_url(&config, "state", "challenge")
            .expect("OAUTH_AUTHORIZE_URL must parse via build_authorize_url");
    }

    #[test]
    fn build_authorize_url_returns_other_on_invalid_base_url() {
        let config = sample_config();
        // Invalid base URL injected via test seam; public API uses a valid constant.
        let result = build_authorize_url_with_base("://invalid", &config, "state", "challenge");

        match result {
            Err(Error::Auth(AuthError::Other(message))) => {
                assert!(message.contains("invalid oauth authorize url"));
            }
            other => panic!("expected AuthError::Other, got {other:?}"),
        }
    }

    fn assert_redirect_invalid(result: crate::error::Result<RedirectParams>, expected_msg: &str) {
        match result {
            Err(Error::Auth(AuthError::RedirectInvalid(message))) => {
                assert_eq!(message, expected_msg);
            }
            Ok(_) => panic!("expected AuthError::RedirectInvalid, got Ok"),
            Err(other) => panic!("expected AuthError::RedirectInvalid, got {other:?}"),
        }
    }

    #[test]
    fn parse_redirect_url_happy_path() {
        let result = parse_redirect_url(
            "http://127.0.0.1?code=abc&state=xyz",
            "xyz",
            TEST_REDIRECT_URI,
        );
        let params = result.expect("redirect params");
        assert_eq!(params.code, "abc");
        assert_eq!(params.state, "xyz");
    }

    #[test]
    fn parse_redirect_url_trims_whitespace() {
        let result = parse_redirect_url(
            "  http://127.0.0.1?code=abc&state=xyz  \n",
            "xyz",
            TEST_REDIRECT_URI,
        );
        let params = result.expect("redirect params");
        assert_eq!(params.code, "abc");
        assert_eq!(params.state, "xyz");
    }

    #[test]
    fn parse_redirect_url_state_mismatch() {
        let result = parse_redirect_url(
            "http://127.0.0.1?code=abc&state=wrong",
            "xyz",
            TEST_REDIRECT_URI,
        );

        match result {
            Err(Error::Auth(AuthError::StateMismatch)) => {}
            Ok(_) => panic!("expected AuthError::StateMismatch, got Ok"),
            Err(other) => panic!("expected AuthError::StateMismatch, got {other:?}"),
        }
        assert_eq!(
            format!("{}", Error::Auth(AuthError::StateMismatch)),
            "oauth state mismatch"
        );
    }

    #[test]
    fn parse_redirect_url_missing_code() {
        assert_redirect_invalid(
            parse_redirect_url("http://127.0.0.1?state=xyz", "xyz", TEST_REDIRECT_URI),
            "missing authorization code",
        );
    }

    #[test]
    fn parse_redirect_url_missing_state() {
        assert_redirect_invalid(
            parse_redirect_url("http://127.0.0.1?code=abc", "xyz", TEST_REDIRECT_URI),
            "missing state",
        );
    }

    #[test]
    fn parse_redirect_url_oauth_error_param() {
        let result = parse_redirect_url(
            "http://127.0.0.1?error=access_denied&error_description=user+canceled",
            "xyz",
            TEST_REDIRECT_URI,
        );

        match result {
            Err(ref err @ Error::Auth(AuthError::RedirectInvalid(ref message))) => {
                assert_eq!(message, "oauth authorization denied");
                assert!(
                    !message.contains("access_denied"),
                    "inner message must not echo OAuth error query values"
                );
                let display = format!("{err}");
                assert_eq!(display, "invalid redirect url: oauth authorization denied");
                assert!(
                    !display.contains("access_denied"),
                    "Display must not echo OAuth error query values"
                );
                assert!(
                    !display.contains("user"),
                    "Display must not echo error_description query values"
                );
            }
            Ok(_) => panic!("expected AuthError::RedirectInvalid, got Ok"),
            Err(other) => panic!("expected AuthError::RedirectInvalid, got {other:?}"),
        }
    }

    #[test]
    fn parse_redirect_url_oauth_error_takes_precedence_over_code() {
        let secret_code = "super-secret-auth-code";
        let result = parse_redirect_url(
            &format!("http://127.0.0.1?error=access_denied&code={secret_code}&state=xyz"),
            "xyz",
            TEST_REDIRECT_URI,
        );

        match result {
            Err(ref err @ Error::Auth(AuthError::RedirectInvalid(ref message))) => {
                assert_eq!(message, "oauth authorization denied");
                let display = format!("{err}");
                assert_eq!(display, "invalid redirect url: oauth authorization denied");
                assert!(
                    !display.contains(secret_code),
                    "Display must not leak authorization code on OAuth denial"
                );
                let debug = format!("{err:?}");
                assert!(
                    !debug.contains(secret_code),
                    "Debug must not leak authorization code on OAuth denial"
                );
            }
            Ok(_) => panic!("expected AuthError::RedirectInvalid, got Ok"),
            Err(other) => panic!("expected AuthError::RedirectInvalid, got {other:?}"),
        }
    }

    #[test]
    fn parse_redirect_url_empty_pasted() {
        assert_redirect_invalid(
            parse_redirect_url("", "xyz", TEST_REDIRECT_URI),
            "empty redirect url",
        );
        assert_redirect_invalid(
            parse_redirect_url("   \t\n", "xyz", TEST_REDIRECT_URI),
            "empty redirect url",
        );
    }

    #[test]
    fn parse_redirect_url_empty_code() {
        assert_redirect_invalid(
            parse_redirect_url("http://127.0.0.1?code=&state=xyz", "xyz", TEST_REDIRECT_URI),
            "empty authorization code",
        );
    }

    #[test]
    fn parse_redirect_url_parse_failure() {
        let result = parse_redirect_url("not a url", "xyz", TEST_REDIRECT_URI);

        match result {
            Err(ref err @ Error::Auth(AuthError::RedirectInvalid(ref message))) => {
                assert_eq!(
                    message,
                    "malformed redirect url: relative URL without a base"
                );
                assert_eq!(
                    format!("{err}"),
                    "invalid redirect url: malformed redirect url: relative URL without a base"
                );
            }
            Ok(_) => panic!("expected AuthError::RedirectInvalid, got Ok"),
            Err(other) => panic!("expected AuthError::RedirectInvalid, got {other:?}"),
        }
    }

    #[test]
    fn parse_redirect_url_errors_never_contain_code() {
        let secret_code = "super-secret-auth-code";
        let url = format!("http://127.0.0.1?code={secret_code}&state=wrong");

        let mismatch = parse_redirect_url(&url, "expected", TEST_REDIRECT_URI);
        match mismatch {
            Err(err) => {
                let display = format!("{err}");
                assert_eq!(display, "oauth state mismatch");
                assert!(
                    !display.contains(secret_code),
                    "Display must not leak authorization code"
                );
                let debug = format!("{err:?}");
                assert!(
                    !debug.contains(secret_code),
                    "Debug must not leak authorization code"
                );
            }
            Ok(_) => panic!("expected state mismatch error"),
        }

        let missing_state = parse_redirect_url(
            &format!("http://127.0.0.1?code={secret_code}"),
            "expected",
            TEST_REDIRECT_URI,
        );
        match missing_state {
            Err(err) => {
                let display = format!("{err}");
                assert_eq!(display, "invalid redirect url: missing state");
                assert!(
                    !display.contains(secret_code),
                    "Display must not leak authorization code"
                );
                let debug = format!("{err:?}");
                assert!(
                    !debug.contains(secret_code),
                    "Debug must not leak authorization code"
                );
            }
            Ok(_) => panic!("expected missing state error"),
        }
    }

    #[test]
    fn parse_redirect_url_host_mismatch() {
        assert_redirect_invalid(
            parse_redirect_url(
                "http://evil.example?code=abc&state=xyz",
                "xyz",
                TEST_REDIRECT_URI,
            ),
            REDIRECT_URI_MISMATCH_MSG,
        );
    }

    #[test]
    fn parse_redirect_url_port_mismatch() {
        assert_redirect_invalid(
            parse_redirect_url(
                "http://127.0.0.1:9?code=abc&state=xyz",
                "xyz",
                TEST_REDIRECT_URI,
            ),
            REDIRECT_URI_MISMATCH_MSG,
        );
    }

    #[test]
    fn parse_redirect_url_path_mismatch() {
        assert_redirect_invalid(
            parse_redirect_url(
                "http://127.0.0.1/callback?code=abc&state=xyz",
                "xyz",
                TEST_REDIRECT_URI,
            ),
            REDIRECT_URI_MISMATCH_MSG,
        );
    }

    #[test]
    fn parse_redirect_url_default_port_equivalence() {
        let result = parse_redirect_url(
            "http://127.0.0.1:80?code=abc&state=xyz",
            "xyz",
            TEST_REDIRECT_URI,
        );
        let params = result.expect("default port 80 should match implicit port");
        assert_eq!(params.code, "abc");
        assert_eq!(params.state, "xyz");
    }

    #[test]
    fn parse_redirect_url_trailing_slash_path_equivalence() {
        let result = parse_redirect_url(
            "http://127.0.0.1/callback/?code=abc&state=xyz",
            "xyz",
            "http://127.0.0.1/callback",
        );
        let params = result.expect("trailing slash should match path without slash");
        assert_eq!(params.code, "abc");
        assert_eq!(params.state, "xyz");
    }

    #[test]
    fn parse_redirect_url_userinfo_rejected() {
        assert_redirect_invalid(
            parse_redirect_url(
                "http://evil@127.0.0.1?code=abc&state=xyz",
                "xyz",
                TEST_REDIRECT_URI,
            ),
            REDIRECT_URI_USERINFO_MSG,
        );
        assert_redirect_invalid(
            parse_redirect_url(
                "http://user:pass@127.0.0.1?code=abc&state=xyz",
                "xyz",
                TEST_REDIRECT_URI,
            ),
            REDIRECT_URI_USERINFO_MSG,
        );
    }
}
