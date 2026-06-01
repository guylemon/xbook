//! Module doc: user-visible messages must come from `Error::user_message()`, not from `Display`.

#[derive(Debug)]
pub enum DatabaseError {
    Sqlite(String),
    Migration { version: u32, message: String },
    Schema(String),
}

impl std::fmt::Display for DatabaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DatabaseError::Sqlite(err) => write!(f, "sqlite error: {err}"),
            DatabaseError::Migration { version, message } => {
                write!(f, "migration failed at version {version}: {message}")
            }
            DatabaseError::Schema(msg) => write!(f, "schema violation: {msg}"),
        }
    }
}

impl std::error::Error for DatabaseError {}

/// Authentication and OAuth flow failures.
#[derive(Debug)]
pub enum AuthError {
    CredentialsIo(std::io::Error),
    CredentialsInvalid(String),
    /// Malformed or empty redirect URL, missing authorization code, or OAuth denial.
    RedirectInvalid(String),
    /// CSRF `state` in the redirect URL does not match the expected session value.
    StateMismatch,
    /// HTTP transport failure (e.g. `ureq` connection or timeout error).
    Network(String),
    /// Token endpoint returned a non-2xx response or an unparseable 2xx body.
    TokenRejected {
        status: u16,
        message: String,
    },
    /// No stored credentials when required, or expired access token without a refresh token.
    RefreshUnavailable,
    Other(String),
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AuthError::CredentialsIo(err) => write!(f, "credentials io error: {err}"),
            AuthError::CredentialsInvalid(msg) => write!(f, "invalid credentials file: {msg}"),
            AuthError::RedirectInvalid(msg) => write!(f, "invalid redirect url: {msg}"),
            AuthError::StateMismatch => write!(f, "oauth state mismatch"),
            AuthError::Network(msg) => write!(f, "auth network error: {msg}"),
            AuthError::TokenRejected { status, message } => {
                write!(f, "token request failed ({status}): {message}")
            }
            AuthError::RefreshUnavailable => write!(f, "re-authentication required"),
            AuthError::Other(msg) => write!(f, "auth error: {msg}"),
        }
    }
}

impl std::error::Error for AuthError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            AuthError::CredentialsIo(err) => Some(err),
            _ => None,
        }
    }
}

/// X API v2 HTTP client failures.
///
/// ## Situation → variant mapping
///
/// | Situation | Variant |
/// |-----------|---------|
/// | Connection refused, timeout, TLS error (`ureq::Error`) | [`Transport`] |
/// | HTTP 401 | [`Unauthorized`] |
/// | HTTP 429 | [`RateLimited`] |
/// | HTTP 4xx/5xx other than 401/429 | [`HttpStatus`] |
/// | 2xx body fails JSON deserialize | [`Json`] |
/// | Unclassified | [`Other`] |
#[derive(Debug)]
pub enum ApiError {
    /// `ureq` transport failure or failure reading the response body.
    Transport(String),
    /// Non-success HTTP status from an X API endpoint (excluding 401 and 429; see dedicated variants).
    HttpStatus {
        status: u16,
        endpoint: String,
        message: String,
    },
    /// HTTP 429 Too Many Requests.
    RateLimited {
        endpoint: String,
        retry_after_secs: Option<u64>,
        limit: Option<u32>,
        remaining: Option<u32>,
        reset_at: Option<u64>,
    },
    /// HTTP 401 Unauthorized — access token invalid or revoked.
    Unauthorized { endpoint: String },
    /// Response body could not be deserialized as JSON.
    Json { endpoint: String, message: String },
    /// Unclassified API failure.
    Other(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::Transport(msg) => write!(f, "api transport error: {msg}"),
            ApiError::HttpStatus {
                status,
                endpoint,
                message,
            } => write!(f, "api request failed ({status} {endpoint}): {message}"),
            ApiError::RateLimited { endpoint, .. } => write!(f, "api rate limited ({endpoint})"),
            ApiError::Unauthorized { endpoint } => write!(f, "api unauthorized ({endpoint})"),
            ApiError::Json { endpoint, message } => {
                write!(f, "api response invalid ({endpoint}): {message}")
            }
            ApiError::Other(msg) => write!(f, "api error: {msg}"),
        }
    }
}

impl std::error::Error for ApiError {}

/// Terminal UI failures (crossterm / ratatui).
#[derive(Debug)]
pub enum UiError {
    /// Terminal initialization or mode change failed (raw mode, alternate screen, etc.).
    Terminal(String),
    /// Frame draw or backend flush failed.
    Render(String),
    /// Unclassified UI failure (retain for forward compatibility).
    Other(String),
}

impl std::fmt::Display for UiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UiError::Terminal(msg) => write!(f, "terminal error: {msg}"),
            UiError::Render(msg) => write!(f, "render error: {msg}"),
            UiError::Other(msg) => write!(f, "ui error: {msg}"),
        }
    }
}

impl std::error::Error for UiError {}

/// Bookmark sync orchestration failures (distinct from API/DB transport).
///
/// ## Situation → variant mapping
///
/// | Situation | Variant |
/// |-----------|---------|
/// | `user_id` empty after trimming | [`MissingUserId`] |
/// | Coordinator received `SyncCommand::Shutdown` mid-run | [`Cancelled`] |
/// | Unclassified | [`Other`] |
#[derive(Debug)]
pub enum SyncError {
    /// Authenticated user id is empty after trimming.
    MissingUserId,
    /// Operation was cancelled (coordinator shutdown).
    Cancelled,
    /// Unclassified sync orchestration failure (e.g. mapper serialization errors).
    Other(String),
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SyncError::MissingUserId => write!(f, "sync error: missing user id"),
            SyncError::Cancelled => write!(f, "sync cancelled"),
            SyncError::Other(msg) => write!(f, "sync error: {msg}"),
        }
    }
}

impl std::error::Error for SyncError {}

#[derive(Debug)]
pub enum Error {
    Auth(AuthError),
    Api(ApiError),
    Database(DatabaseError),
    Ui(UiError),
    Config(ConfigError),
    Sync(SyncError),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Auth(err) => err.fmt(f),
            Error::Api(err) => err.fmt(f),
            Error::Database(err) => err.fmt(f),
            Error::Ui(err) => err.fmt(f),
            Error::Config(err) => err.fmt(f),
            Error::Sync(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Auth(err) => err.source(),
            Error::Api(err) => err.source(),
            Error::Database(err) => err.source(),
            Error::Ui(err) => err.source(),
            Error::Config(err) => err.source(),
            Error::Sync(err) => err.source(),
        }
    }
}

impl Error {
    /// Returns a redacted message safe for structured logs.
    ///
    /// Uses [`Display`] as the base text, then applies [`crate::logging::redact_log_message`]
    /// so authorization codes and token material never appear in log output.
    #[must_use]
    pub fn log_message(&self) -> String {
        crate::logging::redact_log_message(&format!("{self}"))
    }

    #[must_use]
    pub fn user_message(&self) -> String {
        match self {
            Error::Config(err) => format!("Cannot start: {err}"),
            Error::Database(db @ DatabaseError::Migration { .. }) => {
                format!("Database setup failed: {db}")
            }
            Error::Database(_) => "A database error occurred.".to_string(),
            Error::Ui(_) => {
                "Could not display the interface. Check terminal size and try again.".to_string()
            }
            Error::Auth(_) | Error::Api(_) | Error::Sync(_) => {
                "An internal error occurred.".to_string()
            }
        }
    }

    /// Returns `true` when the caller should start a new browser OAuth flow.
    ///
    /// `true` for [`AuthError::StateMismatch`], [`AuthError::RefreshUnavailable`],
    /// [`AuthError::TokenRejected`] with HTTP status 401 or 403 only, and
    /// [`ApiError::Unauthorized`].
    /// All other variants (including other `TokenRejected` statuses, redirect parse
    /// failures, network errors, credential file errors, and other API errors) return
    /// `false`.
    #[must_use]
    pub fn needs_reauth(&self) -> bool {
        match self {
            Error::Auth(auth) => match auth {
                AuthError::StateMismatch | AuthError::RefreshUnavailable => true,
                AuthError::TokenRejected { status, .. } => *status == 401 || *status == 403,
                AuthError::CredentialsIo(_)
                | AuthError::CredentialsInvalid(_)
                | AuthError::RedirectInvalid(_)
                | AuthError::Network(_)
                | AuthError::Other(_) => false,
            },
            Error::Api(api) => match api {
                ApiError::Unauthorized { .. } => true,
                ApiError::Transport(_)
                | ApiError::HttpStatus { .. }
                | ApiError::RateLimited { .. }
                | ApiError::Json { .. }
                | ApiError::Other(_) => false,
            },
            Error::Database(_) | Error::Ui(_) | Error::Config(_) | Error::Sync(_) => false,
        }
    }

    #[must_use]
    pub fn is_fatal(&self) -> bool {
        match self {
            Error::Config(_) => true,
            Error::Database(db) => match db {
                DatabaseError::Migration { .. } => true,
                DatabaseError::Sqlite(msg) => {
                    // Sqlite messages prefixed with "open:" indicate failure to open
                    // the database; until rusqlite errors are mapped directly, callers
                    // use this convention to mark open failures as fatal.
                    msg.starts_with("open:")
                }
                DatabaseError::Schema(_) => false,
            },
            Error::Auth(_) | Error::Api(_) | Error::Sync(_) => false,
            Error::Ui(ui) => match ui {
                // Terminal init failures at startup are fatal; render errors during the
                // loop are non-fatal so the caller may exit gracefully.
                UiError::Terminal(_) => true,
                UiError::Render(_) | UiError::Other(_) => false,
            },
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum ConfigError {
    EnvVar { name: &'static str },
    Path(String),
    Io(std::io::Error),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::EnvVar { name } => write!(f, "missing environment variable: {name}"),
            ConfigError::Path(path) => write!(f, "invalid path: {path}"),
            ConfigError::Io(err) => write!(f, "io error: {err}"),
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ConfigError::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<ConfigError> for Error {
    fn from(err: ConfigError) -> Self {
        Error::Config(err)
    }
}

impl From<DatabaseError> for Error {
    fn from(err: DatabaseError) -> Self {
        Error::Database(err)
    }
}

impl From<AuthError> for Error {
    fn from(err: AuthError) -> Self {
        Error::Auth(err)
    }
}

impl From<ApiError> for Error {
    fn from(err: ApiError) -> Self {
        Error::Api(err)
    }
}

impl From<UiError> for Error {
    fn from(err: UiError) -> Self {
        Error::Ui(err)
    }
}

impl From<SyncError> for Error {
    fn from(err: SyncError) -> Self {
        Error::Sync(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error as StdError;

    #[test]
    fn test_config_error_io_source() {
        let io_err = std::io::Error::other("test error");
        let config_err = ConfigError::Io(io_err);
        assert!(StdError::source(&config_err).is_some());
    }

    #[test]
    fn test_database_error_migration_display() {
        let err = DatabaseError::Migration {
            version: 1,
            message: "x".into(),
        };
        assert!(format!("{err}").contains('1'));
    }

    #[test]
    fn test_config_env_user_message_contains_cannot_start() {
        let err = Error::from(ConfigError::EnvVar { name: "HOME" });
        let msg = err.user_message();
        assert!(msg.contains("Cannot start"));
    }

    #[test]
    fn test_config_env_user_message_is_safe() {
        let err = Error::from(ConfigError::EnvVar { name: "HOME" });
        let msg = err.user_message();
        assert!(!msg.is_empty());
        assert!(!msg.contains("stack backtrace"));
        assert!(!msg.contains("panicked at"));
        assert!(!msg.contains("RUST_BACKTRACE"));
    }

    #[test]
    fn test_config_error_is_fatal() {
        let err = Error::from(ConfigError::EnvVar { name: "HOME" });
        assert!(err.is_fatal());
    }

    #[test]
    fn test_credentials_io_source() {
        let io_err = std::io::Error::other("credentials read failed");
        let auth_err = AuthError::CredentialsIo(io_err);
        assert!(StdError::source(&auth_err).is_some());
    }

    #[test]
    fn test_credentials_error_display() {
        let io_err = AuthError::CredentialsIo(std::io::Error::other("read failed"));
        assert_eq!(format!("{io_err}"), "credentials io error: read failed");

        let invalid_err = AuthError::CredentialsInvalid("bad json".into());
        assert_eq!(
            format!("{invalid_err}"),
            "invalid credentials file: bad json"
        );
    }

    #[test]
    fn test_auth_error_oauth_flow_display() {
        let redirect_err = AuthError::RedirectInvalid("empty redirect url".into());
        assert_eq!(
            format!("{redirect_err}"),
            "invalid redirect url: empty redirect url"
        );

        let state_err = AuthError::StateMismatch;
        assert_eq!(format!("{state_err}"), "oauth state mismatch");

        let network_err = AuthError::Network("connection refused".into());
        assert_eq!(
            format!("{network_err}"),
            "auth network error: connection refused"
        );

        let token_err = AuthError::TokenRejected {
            status: 401,
            message: "invalid_grant".into(),
        };
        assert_eq!(
            format!("{token_err}"),
            "token request failed (401): invalid_grant"
        );

        let refresh_err = AuthError::RefreshUnavailable;
        assert_eq!(format!("{refresh_err}"), "re-authentication required");
    }

    #[test]
    fn test_auth_error_oauth_flow_source() {
        let redirect_err = AuthError::RedirectInvalid("bad url".into());
        assert!(StdError::source(&redirect_err).is_none());

        let state_err = AuthError::StateMismatch;
        assert!(StdError::source(&state_err).is_none());

        let network_err = AuthError::Network("timeout".into());
        assert!(StdError::source(&network_err).is_none());

        let token_err = AuthError::TokenRejected {
            status: 403,
            message: "forbidden".into(),
        };
        assert!(StdError::source(&token_err).is_none());

        let refresh_err = AuthError::RefreshUnavailable;
        assert!(StdError::source(&refresh_err).is_none());
    }

    #[test]
    fn test_needs_reauth_true_for_recoverable_auth_failures() {
        assert!(Error::from(AuthError::StateMismatch).needs_reauth());
        assert!(Error::from(AuthError::RefreshUnavailable).needs_reauth());
        assert!(
            Error::from(AuthError::TokenRejected {
                status: 401,
                message: "unauthorized".into(),
            })
            .needs_reauth()
        );
        assert!(
            Error::from(AuthError::TokenRejected {
                status: 403,
                message: "forbidden".into(),
            })
            .needs_reauth()
        );
    }

    #[test]
    fn test_needs_reauth_false_for_non_reauth_auth_failures() {
        assert!(!Error::from(AuthError::RedirectInvalid("bad url".into())).needs_reauth());
        assert!(!Error::from(AuthError::Network("timeout".into())).needs_reauth());
        assert!(!Error::from(AuthError::CredentialsInvalid("bad json".into())).needs_reauth());
        assert!(
            !Error::from(AuthError::CredentialsIo(std::io::Error::other(
                "read failed"
            )))
            .needs_reauth()
        );
        assert!(!Error::from(AuthError::Other("misc".into())).needs_reauth());
        assert!(
            !Error::from(AuthError::TokenRejected {
                status: 400,
                message: "bad request".into(),
            })
            .needs_reauth()
        );
        assert!(
            !Error::from(AuthError::TokenRejected {
                status: 500,
                message: "server error".into(),
            })
            .needs_reauth()
        );
        assert!(
            !Error::from(AuthError::TokenRejected {
                status: 200,
                message: "missing access_token".into(),
            })
            .needs_reauth()
        );
    }

    #[test]
    fn test_api_error_display() {
        let transport = ApiError::Transport("connection refused".into());
        assert_eq!(
            format!("{transport}"),
            "api transport error: connection refused"
        );

        let http_status = ApiError::HttpStatus {
            status: 500,
            endpoint: "/2/users/me".into(),
            message: "internal error".into(),
        };
        assert_eq!(
            format!("{http_status}"),
            "api request failed (500 /2/users/me): internal error"
        );

        let rate_limited = ApiError::RateLimited {
            endpoint: "/2/users/1/bookmarks".into(),
            retry_after_secs: Some(60),
            limit: Some(100),
            remaining: Some(0),
            reset_at: Some(1_700_000_000),
        };
        assert_eq!(
            format!("{rate_limited}"),
            "api rate limited (/2/users/1/bookmarks)"
        );

        let unauthorized = ApiError::Unauthorized {
            endpoint: "/2/users/me".into(),
        };
        assert_eq!(format!("{unauthorized}"), "api unauthorized (/2/users/me)");

        let json = ApiError::Json {
            endpoint: "/2/users/me".into(),
            message: "missing data".into(),
        };
        assert_eq!(
            format!("{json}"),
            "api response invalid (/2/users/me): missing data"
        );

        let other = ApiError::Other("misc".into());
        assert_eq!(format!("{other}"), "api error: misc");
    }

    #[test]
    fn test_needs_reauth_true_for_api_unauthorized() {
        assert!(
            Error::from(ApiError::Unauthorized {
                endpoint: "/2/users/me".into(),
            })
            .needs_reauth()
        );
    }

    #[test]
    fn test_needs_reauth_false_for_non_reauth_api_errors() {
        assert!(!Error::from(ApiError::Transport("timeout".into())).needs_reauth());
        assert!(
            !Error::from(ApiError::HttpStatus {
                status: 500,
                endpoint: "/2/users/me".into(),
                message: "server error".into(),
            })
            .needs_reauth()
        );
        assert!(
            !Error::from(ApiError::RateLimited {
                endpoint: "/2/users/1/bookmarks".into(),
                retry_after_secs: Some(60),
                limit: Some(100),
                remaining: Some(0),
                reset_at: Some(1_700_000_000),
            })
            .needs_reauth()
        );
        assert!(
            !Error::from(ApiError::Json {
                endpoint: "/2/users/me".into(),
                message: "missing data".into(),
            })
            .needs_reauth()
        );
        assert!(!Error::from(ApiError::Other("api".into())).needs_reauth());
    }

    #[test]
    fn test_needs_reauth_false_for_non_auth_errors() {
        assert!(!Error::from(ConfigError::EnvVar { name: "HOME" }).needs_reauth());
        assert!(!Error::from(DatabaseError::Sqlite("query failed".into())).needs_reauth());
        assert!(!Error::from(UiError::Other("ui".into())).needs_reauth());
        assert!(!Error::from(SyncError::Cancelled).needs_reauth());
    }

    #[test]
    fn test_api_error_user_message_is_generic() {
        let cases = [
            Error::from(ApiError::Unauthorized {
                endpoint: "/2/users/me".into(),
            }),
            Error::from(ApiError::HttpStatus {
                status: 500,
                endpoint: "/2/users/me".into(),
                message: "internal server error".into(),
            }),
            Error::from(ApiError::Json {
                endpoint: "/2/users/me".into(),
                message: "missing data".into(),
            }),
        ];

        for err in cases {
            let msg = err.user_message();
            assert_eq!(msg, "An internal error occurred.");
            assert!(!msg.contains("/2/users/me"));
            assert!(!msg.contains("internal server error"));
            assert!(!msg.contains("missing data"));
        }
    }

    #[test]
    fn test_error_log_message_never_contains_forbidden_substrings() {
        const FORBIDDEN: &[&str] = &["code=", "access_token", "refresh_token"];

        let cases = [
            Error::from(AuthError::RedirectInvalid(
                "http://127.0.0.1?code=abc123&state=xyz".into(),
            )),
            Error::from(AuthError::TokenRejected {
                status: 400,
                message: r#"{"access_token":"secret-a","refresh_token":"secret-r"}"#.into(),
            }),
            Error::from(ApiError::Unauthorized {
                endpoint: "/2/users/me".into(),
            }),
            Error::from(SyncError::Other("checkpoint failed".into())),
        ];

        for err in cases {
            let msg = err.log_message();
            for forbidden in FORBIDDEN {
                assert!(
                    !msg.contains(forbidden),
                    "log_message for {err:?} contained forbidden substring {forbidden:?}: {msg}"
                );
            }
        }
    }

    #[test]
    fn test_auth_error_user_message_is_generic() {
        let cases = [
            Error::from(AuthError::TokenRejected {
                status: 401,
                message: "secret details".into(),
            }),
            Error::from(AuthError::RedirectInvalid(
                "http://evil?code=abc123&state=xyz".into(),
            )),
            Error::from(AuthError::Network(
                "connection to token endpoint failed".into(),
            )),
        ];

        for err in cases {
            let msg = err.user_message();
            assert_eq!(msg, "An internal error occurred.");
            assert!(!msg.contains("secret"));
            assert!(!msg.contains("abc123"));
            assert!(!msg.contains("token endpoint"));
            assert!(!msg.contains("401"));
        }
    }

    #[test]
    fn test_error_display_delegation() {
        assert_eq!(
            format!("{}", super::Error::Auth(AuthError::Other("a".into()))),
            "auth error: a"
        );
        assert_eq!(
            format!("{}", super::Error::Auth(AuthError::StateMismatch)),
            "oauth state mismatch"
        );
        assert_eq!(
            format!("{}", super::Error::Api(ApiError::Other("b".into()))),
            "api error: b"
        );
        assert_eq!(
            format!(
                "{}",
                super::Error::Database(DatabaseError::Sqlite("c".into()))
            ),
            "sqlite error: c"
        );
        assert_eq!(
            format!("{}", super::Error::Ui(UiError::Other("d".into()))),
            "ui error: d"
        );
        assert_eq!(
            format!("{}", super::Error::Config(ConfigError::Path("e".into()))),
            "invalid path: e"
        );
        assert_eq!(
            format!("{}", super::Error::Sync(SyncError::MissingUserId)),
            "sync error: missing user id"
        );
        assert_eq!(
            format!("{}", super::Error::Sync(SyncError::Cancelled)),
            "sync cancelled"
        );
        assert_eq!(
            format!(
                "{}",
                super::Error::Sync(SyncError::Other("checkpoint".into()))
            ),
            "sync error: checkpoint"
        );
    }

    #[test]
    fn test_sync_error_display() {
        assert_eq!(
            format!("{}", SyncError::MissingUserId),
            "sync error: missing user id"
        );
        assert_eq!(format!("{}", SyncError::Cancelled), "sync cancelled");
        assert_eq!(
            format!("{}", SyncError::Other("serialize tweet".into())),
            "sync error: serialize tweet"
        );
    }

    #[test]
    fn test_sync_error_source() {
        assert!(StdError::source(&SyncError::MissingUserId).is_none());
        assert!(StdError::source(&SyncError::Cancelled).is_none());
        assert!(StdError::source(&SyncError::Other("misc".into())).is_none());
        assert!(StdError::source(&Error::from(SyncError::Other("misc".into()))).is_none());
    }

    #[test]
    fn test_sync_error_from_conversion() {
        let err: Error = SyncError::MissingUserId.into();
        assert!(matches!(err, Error::Sync(SyncError::MissingUserId)));
        assert_eq!(format!("{err}"), "sync error: missing user id");

        let err: Error = SyncError::Cancelled.into();
        assert!(matches!(err, Error::Sync(SyncError::Cancelled)));
        assert_eq!(format!("{err}"), "sync cancelled");

        let err: Error = SyncError::Other("serialize tweet: bad json".into()).into();
        assert!(matches!(
            err,
            Error::Sync(SyncError::Other(ref msg)) if msg == "serialize tweet: bad json"
        ));
        assert_eq!(format!("{err}"), "sync error: serialize tweet: bad json");
    }

    #[test]
    fn test_sync_error_user_message_is_generic() {
        let cases = [
            Error::from(SyncError::MissingUserId),
            Error::from(SyncError::Cancelled),
            Error::from(SyncError::Other("serialize tweet: bad json".into())),
        ];

        for err in cases {
            let msg = err.user_message();
            assert_eq!(msg, "An internal error occurred.");
            assert!(!msg.contains("missing user id"));
            assert!(!msg.contains("cancelled"));
            assert!(!msg.contains("serialize tweet"));
        }
    }

    #[test]
    fn test_sync_error_needs_reauth_false() {
        assert!(!Error::from(SyncError::MissingUserId).needs_reauth());
        assert!(!Error::from(SyncError::Cancelled).needs_reauth());
        assert!(!Error::from(SyncError::Other("misc".into())).needs_reauth());
    }

    #[test]
    fn test_sync_error_is_fatal_false() {
        assert!(!Error::from(SyncError::MissingUserId).is_fatal());
        assert!(!Error::from(SyncError::Cancelled).is_fatal());
        assert!(!Error::from(SyncError::Other("misc".into())).is_fatal());
    }

    #[test]
    fn test_ui_error_display() {
        let terminal = UiError::Terminal("raw mode failed".into());
        assert_eq!(format!("{terminal}"), "terminal error: raw mode failed");

        let render = UiError::Render("flush failed".into());
        assert_eq!(format!("{render}"), "render error: flush failed");

        let other = UiError::Other("misc".into());
        assert_eq!(format!("{other}"), "ui error: misc");
    }

    #[test]
    fn test_ui_error_user_message() {
        let cases = [
            Error::from(UiError::Terminal("raw mode failed".into())),
            Error::from(UiError::Render("flush failed".into())),
            Error::from(UiError::Other("misc".into())),
        ];

        for err in cases {
            let msg = err.user_message();
            assert_eq!(
                msg,
                "Could not display the interface. Check terminal size and try again."
            );
            assert!(!msg.contains("raw mode"));
            assert!(!msg.contains("flush"));
            assert!(!msg.contains("misc"));
        }
    }

    #[test]
    fn test_ui_error_is_fatal() {
        assert!(Error::from(UiError::Terminal("init failed".into())).is_fatal());
        assert!(!Error::from(UiError::Render("draw failed".into())).is_fatal());
        assert!(!Error::from(UiError::Other("misc".into())).is_fatal());
    }

    #[test]
    fn test_ui_error_render_vs_terminal_contract() {
        let terminal_err = Error::from(UiError::Terminal("init failed".into()));
        let render_err = Error::from(UiError::Render("draw failed".into()));

        assert!(terminal_err.is_fatal());
        assert!(!render_err.is_fatal());

        let safe_message = "Could not display the interface. Check terminal size and try again.";
        assert_eq!(terminal_err.user_message(), safe_message);
        assert_eq!(render_err.user_message(), safe_message);

        assert!(format!("{render_err}").contains("draw failed"));
        assert!(!render_err.user_message().contains("draw failed"));
    }

    #[test]
    fn test_ui_error_needs_reauth_false() {
        assert!(!Error::from(UiError::Terminal("init".into())).needs_reauth());
        assert!(!Error::from(UiError::Render("draw".into())).needs_reauth());
        assert!(!Error::from(UiError::Other("misc".into())).needs_reauth());
    }
}
