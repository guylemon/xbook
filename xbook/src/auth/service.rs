//! `AuthService` orchestration: start/complete auth, proactive refresh, and logout.

use crate::auth::pkce::{
    build_authorize_url, generate_pkce_pair, generate_state, parse_redirect_url,
};
use crate::auth::token::{
    exchange_authorization_code, refresh_access_token, token_to_stored_credentials,
    token_to_stored_credentials_with_refresh,
};
use crate::config::Config;
use crate::error::{AuthError, Result};
use crate::storage::{CredentialStore, StoredCredentials};

/// In-progress OAuth session returned by [`AuthService::start_auth`].
#[derive(Clone)]
pub struct AuthSession {
    pub authorize_url: String,
    pub state: String,
    code_verifier: String,
}

impl std::fmt::Debug for AuthSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthSession")
            .field("authorize_url", &self.authorize_url)
            .field("state", &self.state)
            .field("code_verifier", &"[redacted]")
            .finish()
    }
}

#[cfg(test)]
thread_local! {
    static FORCE_START_AUTH_FAIL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
struct ForceStartAuthFailGuard;

#[cfg(test)]
impl ForceStartAuthFailGuard {
    fn new() -> Self {
        FORCE_START_AUTH_FAIL.with(|flag| flag.set(true));
        Self
    }
}

#[cfg(test)]
impl Drop for ForceStartAuthFailGuard {
    fn drop(&mut self) {
        FORCE_START_AUTH_FAIL.with(|flag| flag.set(false));
    }
}

/// Runs `f` while [`AuthService::start_auth`] returns a simulated failure (tests only).
#[cfg(test)]
pub(crate) fn with_force_start_auth_fail<R>(f: impl FnOnce() -> R) -> R {
    let _guard = ForceStartAuthFailGuard::new();
    f()
}

/// Orchestrates PKCE OAuth flows against a [`CredentialStore`].
pub struct AuthService<S: CredentialStore> {
    config: Config,
    store: S,
}

impl<S: CredentialStore> AuthService<S> {
    /// Stores dependencies without performing I/O.
    #[must_use]
    pub fn new(config: Config, store: S) -> Self {
        Self { config, store }
    }

    #[must_use]
    pub(crate) fn sync_on_startup(&self) -> bool {
        self.config.sync_on_startup
    }

    /// Generates PKCE parameters and returns a browser-openable authorization URL.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::AuthError::Other`] when the authorization URL cannot be built.
    pub fn start_auth(&self) -> Result<AuthSession> {
        #[cfg(test)]
        if FORCE_START_AUTH_FAIL.with(std::cell::Cell::get) {
            return Err(AuthError::Other("simulated start_auth failure".into()).into());
        }

        let (code_verifier, code_challenge) = generate_pkce_pair();
        let state = generate_state();
        let authorize_url = build_authorize_url(&self.config, &state, &code_challenge)?;

        Ok(AuthSession {
            authorize_url,
            state,
            code_verifier,
        })
    }

    /// Validates the pasted redirect URL, exchanges the code for tokens, and persists credentials.
    ///
    /// # Errors
    ///
    /// Propagates redirect parsing, token exchange, conversion, and store I/O errors.
    pub fn complete_auth(
        &self,
        session: &AuthSession,
        redirect_url: &str,
    ) -> Result<StoredCredentials> {
        let params = parse_redirect_url(redirect_url, &session.state, &self.config.redirect_uri)?;
        let token =
            exchange_authorization_code(&self.config, &params.code, &session.code_verifier)?;
        let creds = token_to_stored_credentials(token)?;
        self.store.save(&creds)?;
        Ok(creds)
    }

    /// Loads stored credentials, or `None` when absent.
    ///
    /// # Errors
    ///
    /// Propagates credential store I/O and JSON parse errors.
    pub fn load_credentials(&self) -> Result<Option<StoredCredentials>> {
        self.store.load()
    }

    /// Clears stored credentials.
    ///
    /// # Errors
    ///
    /// Propagates credential store I/O errors.
    pub fn logout(&self) -> Result<()> {
        self.store.clear()
    }

    /// Returns usable credentials, refreshing proactively when expired.
    ///
    /// Order of operations: [`CredentialStore::load`] → optional
    /// [`refresh_access_token`] → [`token_to_stored_credentials_with_refresh`] →
    /// [`CredentialStore::save`].
    ///
    /// When refresh fails with HTTP 401 or 403, callers should start a new OAuth
    /// flow (check [`crate::error::Error::needs_reauth`]). Stored credentials are
    /// not automatically cleared in Phase 1; stale credentials may remain on disk
    /// until the user completes re-auth or calls [`AuthService::logout`].
    ///
    /// If refresh succeeds but [`CredentialStore::save`] fails, the new tokens exist
    /// only in memory and are lost on return. The on-disk refresh token may already
    /// be invalidated server-side when the provider rotates refresh tokens. Callers
    /// should treat save failures after a successful refresh as requiring a new OAuth
    /// flow; [`crate::error::Error::needs_reauth`] may be `false` for pure I/O errors,
    /// so operators may need to start browser re-auth manually.
    ///
    /// `XBook` does not acquire a cross-process lock on the credentials file in Phase 1.
    /// Running two `xbook` processes that refresh simultaneously may race on
    /// refresh-token rotation; avoid concurrent auth/refresh against the same
    /// credentials file.
    ///
    /// Phase 2 may add atomic credential writes in `storage/credentials.rs`.
    ///
    /// # Errors
    ///
    /// Returns [`AuthError::RefreshUnavailable`] when no credentials are stored,
    /// or when credentials are expired without a refresh token. Propagates refresh
    /// and store I/O errors otherwise. When refresh succeeds but [`CredentialStore::save`]
    /// returns [`AuthError::CredentialsIo`], new tokens exist only in memory and
    /// [`crate::error::Error::needs_reauth`] is `false`; callers must start browser
    /// re-auth manually (see hazard note above).
    pub fn ensure_valid_credentials(&self) -> Result<StoredCredentials> {
        let creds = self.store.load()?.ok_or(AuthError::RefreshUnavailable)?;

        if !creds.is_expired() {
            return Ok(creds);
        }

        let refresh_token = creds
            .refresh_token
            .as_deref()
            .ok_or(AuthError::RefreshUnavailable)?;

        let token = refresh_access_token(&self.config, refresh_token)?;
        let refreshed =
            token_to_stored_credentials_with_refresh(token, creds.refresh_token.clone())?;
        self.store.save(&refreshed)?;
        Ok(refreshed)
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use chrono::Utc;
    use tiny_http::{Response as HttpResponse, Server, StatusCode as HttpStatusCode};
    use url::Url;

    use super::*;
    use crate::auth::test_support::{sample_config, temp_store};
    use crate::auth::token::with_test_token_url;
    use crate::config::DEFAULT_SCOPES;
    use crate::error::Error;
    use crate::storage::FileCredentialStore;

    const FIXTURE_TOKEN_JSON: &str = r#"{"token_type":"bearer","expires_in":7200,"access_token":"test-access-token-example","scope":"users.read tweet.read offline.access bookmark.read","refresh_token":"test-refresh-token-example"}"#;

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

        fn start_success() -> Self {
            Self::start(|mut request| {
                let mut body = String::new();
                let _ = std::io::Read::read_to_string(&mut request.as_reader(), &mut body);
                let response = HttpResponse::from_string(FIXTURE_TOKEN_JSON)
                    .with_status_code(HttpStatusCode(200))
                    .with_header(
                        tiny_http::Header::from_bytes(
                            &b"Content-Type"[..],
                            &b"application/json"[..],
                        )
                        .expect("content-type header"),
                    );
                let _ = request.respond(response);
            })
        }

        fn token_url(&self) -> &str {
            &self.token_url
        }
    }

    #[test]
    fn test_auth_session_debug_redacts_code_verifier() {
        let config = sample_config();
        let (_temp, store) = temp_store();
        let service = AuthService::new(config, store);
        let session = service.start_auth().expect("start auth");
        let debug = format!("{session:?}");

        assert!(debug.contains("authorize_url"));
        assert!(debug.contains(&session.state));
        assert!(debug.contains("code_verifier"));
        assert!(debug.contains("[redacted]"));
    }

    #[test]
    fn test_auth_service_new_stores_dependencies() {
        let config = sample_config();
        let (_temp, store) = temp_store();
        let _service = AuthService::new(config, store);
    }

    #[test]
    fn test_start_auth_returns_authorize_url_and_state() {
        let config = sample_config();
        let (_temp, store) = temp_store();
        let service = AuthService::new(config.clone(), store);

        let session = service.start_auth().expect("start auth");

        assert!(
            session
                .authorize_url
                .starts_with("https://x.com/i/oauth2/authorize")
        );
        assert_eq!(session.state.len(), 32);

        let url = Url::parse(&session.authorize_url).expect("parse authorize url");
        let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(query.get("response_type").map(String::as_str), Some("code"));
        assert_eq!(
            query.get("client_id").map(String::as_str),
            Some("test-client-id")
        );
        assert_eq!(
            query.get("redirect_uri").map(String::as_str),
            Some("http://127.0.0.1")
        );
        assert_eq!(
            query.get("state").map(String::as_str),
            Some(session.state.as_str())
        );
        assert_eq!(
            query.get("code_challenge_method").map(String::as_str),
            Some("S256")
        );
        assert!(query.contains_key("code_challenge"));
        assert_eq!(query.get("scope").map(String::as_str), Some(DEFAULT_SCOPES));
    }

    #[test]
    fn test_complete_auth_persists_credentials() {
        let config = sample_config();
        let (_temp, store) = temp_store();
        let cred_path = store.path().to_path_buf();
        let service = AuthService::new(config, store);
        let session = service.start_auth().expect("start auth");

        let mock = MockTokenServer::start_success();
        let redirect_url = format!(
            "http://127.0.0.1?code=test-auth-code&state={}",
            session.state
        );

        let creds = with_test_token_url(mock.token_url(), || {
            service
                .complete_auth(&session, &redirect_url)
                .expect("complete auth")
        });

        assert!(!creds.access_token.is_empty());
        assert!(creds.refresh_token.is_some());
        assert!(creds.expires_at > Utc::now());

        let contents = std::fs::read_to_string(cred_path).expect("credentials file on disk");
        let loaded: StoredCredentials =
            serde_json::from_str(&contents).expect("parse persisted credentials");
        assert_eq!(loaded, creds);
    }

    fn expired_credentials() -> StoredCredentials {
        StoredCredentials {
            access_token: "expired-access".to_string(),
            refresh_token: Some("refresh-token-value".to_string()),
            expires_at: chrono::DateTime::parse_from_rfc3339("2020-01-01T00:00:00Z")
                .expect("parse past timestamp")
                .with_timezone(&Utc),
        }
    }

    #[test]
    fn test_load_credentials_delegates_to_store() {
        let config = sample_config();
        let (_temp, store) = temp_store();
        let service = AuthService::new(config, store);

        assert!(service.load_credentials().expect("load").is_none());
    }

    #[test]
    fn test_logout_clears_credentials() {
        let config = sample_config();
        let (_temp, store) = temp_store();
        store.save(&expired_credentials()).expect("seed creds");
        let service = AuthService::new(config, store);

        service.logout().expect("logout");
        assert!(service.load_credentials().expect("load").is_none());
    }

    #[test]
    fn test_ensure_valid_credentials_returns_fresh_without_refresh() {
        let config = sample_config();
        let (_temp, store) = temp_store();
        let creds = StoredCredentials {
            access_token: "valid-access".to_string(),
            refresh_token: Some("refresh-token".to_string()),
            expires_at: chrono::DateTime::parse_from_rfc3339("2099-01-01T00:00:00Z")
                .expect("parse future timestamp")
                .with_timezone(&Utc),
        };
        store.save(&creds).expect("seed creds");
        let service = AuthService::new(config, store);

        let result = service.ensure_valid_credentials().expect("ensure valid");
        assert_eq!(result, creds);
    }

    #[test]
    fn test_ensure_valid_credentials_refreshes_expired() {
        let config = sample_config();
        let (_temp, store) = temp_store();
        store.save(&expired_credentials()).expect("seed creds");
        let service = AuthService::new(config, store);

        let mock = MockTokenServer::start_success();
        let refreshed = with_test_token_url(mock.token_url(), || {
            service.ensure_valid_credentials().expect("refresh expired")
        });

        assert!(!refreshed.access_token.is_empty());
        assert!(refreshed.refresh_token.is_some());
        assert!(refreshed.expires_at > Utc::now());

        let loaded = service
            .load_credentials()
            .expect("load")
            .expect("persisted");
        assert_eq!(loaded, refreshed);
    }

    #[test]
    fn test_ensure_valid_credentials_refresh_unavailable_without_creds() {
        let config = sample_config();
        let (_temp, store) = temp_store();
        let service = AuthService::new(config, store);

        let err = service
            .ensure_valid_credentials()
            .expect_err("missing creds");
        assert!(matches!(err, Error::Auth(AuthError::RefreshUnavailable)));
    }

    #[test]
    fn test_ensure_valid_credentials_refresh_401_returns_token_rejected_and_needs_reauth() {
        let config = sample_config();
        let (_temp, store) = temp_store();
        let cred_path = store.path().to_path_buf();
        let seeded = expired_credentials();
        store.save(&seeded).expect("seed expired creds");
        let service = AuthService::new(config, store);

        let mock = MockTokenServer::start(|mut request| {
            let mut body = String::new();
            let _ = std::io::Read::read_to_string(&mut request.as_reader(), &mut body);
            let response = HttpResponse::from_string(r#"{"error":"invalid_grant"}"#)
                .with_status_code(HttpStatusCode(401))
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                        .expect("content-type header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let err = with_test_token_url(mock.token_url(), || {
            service
                .ensure_valid_credentials()
                .expect_err("refresh 401 should fail")
        });

        match &err {
            Error::Auth(AuthError::TokenRejected { status, message }) => {
                assert_eq!(*status, 401);
                assert_eq!(message, r#"{"error":"invalid_grant"}"#);
            }
            other => panic!("expected TokenRejected, got {other:?}"),
        }
        assert!(err.needs_reauth());

        assert!(
            cred_path.exists(),
            "stale credentials file should remain on disk"
        );
        let contents = std::fs::read_to_string(&cred_path).expect("read stale credentials");
        let loaded: StoredCredentials =
            serde_json::from_str(&contents).expect("parse stale credentials");
        assert_eq!(loaded, seeded);
    }

    struct FailingSaveStore {
        inner: FileCredentialStore,
        fail_save: bool,
    }

    impl CredentialStore for FailingSaveStore {
        fn load(&self) -> Result<Option<StoredCredentials>> {
            self.inner.load()
        }

        fn save(&self, creds: &StoredCredentials) -> Result<()> {
            if self.fail_save {
                return Err(AuthError::CredentialsIo(std::io::Error::other(
                    "simulated save failure",
                ))
                .into());
            }
            self.inner.save(creds)
        }

        fn clear(&self) -> Result<()> {
            self.inner.clear()
        }
    }

    #[test]
    fn test_ensure_valid_credentials_save_failure_after_refresh() {
        let config = sample_config();
        let (_temp, inner) = temp_store();
        inner
            .save(&expired_credentials())
            .expect("seed expired creds");
        let store = FailingSaveStore {
            inner,
            fail_save: true,
        };
        let service = AuthService::new(config, store);

        let mock = MockTokenServer::start_success();
        let err = with_test_token_url(mock.token_url(), || {
            service
                .ensure_valid_credentials()
                .expect_err("save failure after refresh should propagate")
        });

        assert!(matches!(err, Error::Auth(AuthError::CredentialsIo(_))));
        assert!(
            !err.needs_reauth(),
            "save I/O failure after refresh does not set needs_reauth; callers must handle manually"
        );
    }

    #[test]
    fn test_ensure_valid_credentials_refresh_unavailable_without_refresh_token() {
        let config = sample_config();
        let (_temp, store) = temp_store();
        let creds = StoredCredentials {
            access_token: "expired-access".to_string(),
            refresh_token: None,
            expires_at: chrono::DateTime::parse_from_rfc3339("2020-01-01T00:00:00Z")
                .expect("parse past timestamp")
                .with_timezone(&Utc),
        };
        store.save(&creds).expect("seed creds");
        let service = AuthService::new(config, store);

        let err = service
            .ensure_valid_credentials()
            .expect_err("expired without refresh");
        assert!(matches!(err, Error::Auth(AuthError::RefreshUnavailable)));
    }
}
