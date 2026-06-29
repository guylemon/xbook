//! Application configuration: XDG-style path resolution and OAuth environment loading.
//!
//! This module centralizes config/data directory paths and required OAuth settings
//! read from environment variables. Path logic follows Unix/XDG conventions only;
//! Windows-specific behavior is out of scope.

use std::path::{Path, PathBuf};

use crate::error::ConfigError;

pub const APP_NAME: &str = "xbook";
pub const ENV_CLIENT_ID: &str = "XBOOK_CLIENT_ID";
pub const ENV_REDIRECT_URI: &str = "XBOOK_REDIRECT_URI";
pub const ENV_SYNC_ON_STARTUP: &str = "XBOOK_SYNC_ON_STARTUP";
pub const OAUTH_AUTHORIZE_URL: &str = "https://x.com/i/oauth2/authorize";
pub const OAUTH_TOKEN_URL: &str = "https://api.x.com/2/oauth2/token";
pub const DEFAULT_SCOPES: &str = "bookmark.read users.read tweet.read offline.access";

/// Base URL for X API v2 (no trailing slash).
pub const API_BASE_URL: &str = "https://api.x.com";

/// Default `tweet.fields` for bookmark fetches (comma-separated, no spaces).
pub const BOOKMARK_TWEET_FIELDS: &str =
    "text,created_at,author_id,lang,public_metrics,referenced_tweets,entities";

/// Default `expansions` for bookmark fetches.
pub const BOOKMARK_EXPANSIONS: &str = "author_id";

/// Default `user.fields` for expanded authors in bookmark responses.
pub const BOOKMARK_USER_FIELDS: &str = "username,name,profile_image_url";

/// Default page size for bookmark requests (`max_results`).
pub const BOOKMARK_MAX_RESULTS: u8 = 100;

/// Returns the env var value when set and non-empty after trimming whitespace.
/// Whitespace-only values are treated as unset; otherwise leading/trailing
/// whitespace is stripped from the returned string.
fn sync_on_startup_from_env() -> bool {
    match std::env::var(ENV_SYNC_ON_STARTUP) {
        Ok(value) => {
            let trimmed = value.trim();
            trimmed.eq_ignore_ascii_case("true") || trimmed == "1"
        }
        Err(_) => false,
    }
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name).ok().and_then(|value| {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

pub(crate) fn resolve_config_dir() -> crate::error::Result<PathBuf> {
    if let Some(xdg) = non_empty_env("XDG_CONFIG_HOME") {
        return Ok(PathBuf::from(xdg).join(APP_NAME));
    }
    if let Some(home) = non_empty_env("HOME") {
        return Ok(PathBuf::from(home).join(".config").join(APP_NAME));
    }
    Err(ConfigError::EnvVar { name: "HOME" }.into())
}

pub(crate) fn resolve_data_dir() -> crate::error::Result<PathBuf> {
    if let Some(xdg) = non_empty_env("XDG_DATA_HOME") {
        return Ok(PathBuf::from(xdg).join(APP_NAME));
    }
    if let Some(home) = non_empty_env("HOME") {
        return Ok(PathBuf::from(home)
            .join(".local")
            .join("share")
            .join(APP_NAME));
    }
    Err(ConfigError::EnvVar { name: "HOME" }.into())
}

pub(crate) fn ensure_directory(path: &Path) -> crate::error::Result<()> {
    std::fs::create_dir_all(path).map_err(|err| ConfigError::Io(err).into())
}

#[derive(Debug, Clone)]
pub struct Config {
    pub client_id: String,
    pub redirect_uri: String,
    pub scopes: String,
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    /// When true, TUI launch and post-auth queue incremental background sync (pre-R-403 behavior).
    pub sync_on_startup: bool,
}

impl Config {
    /// Loads configuration from required OAuth environment variables and XDG paths.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::EnvVar`] when a required environment variable is missing
    /// or empty, or when `HOME` is required for path resolution but unset. Returns
    /// [`ConfigError::Io`] when config or data directories cannot be created.
    pub fn load() -> crate::error::Result<Self> {
        let client_id = non_empty_env(ENV_CLIENT_ID).ok_or(ConfigError::EnvVar {
            name: ENV_CLIENT_ID,
        })?;
        let redirect_uri = non_empty_env(ENV_REDIRECT_URI).ok_or(ConfigError::EnvVar {
            name: ENV_REDIRECT_URI,
        })?;
        let config_dir = resolve_config_dir()?;
        let data_dir = resolve_data_dir()?;
        ensure_directory(&config_dir)?;
        ensure_directory(&data_dir)?;
        Ok(Self {
            client_id,
            redirect_uri,
            scopes: DEFAULT_SCOPES.to_string(),
            config_dir,
            data_dir,
            sync_on_startup: sync_on_startup_from_env(),
        })
    }

    #[must_use]
    pub fn credentials_path(&self) -> PathBuf {
        self.config_dir.join("credentials.json")
    }

    #[must_use]
    pub fn database_path(&self) -> PathBuf {
        self.data_dir.join("xbook.db")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{ConfigError, Error};
    use std::collections::HashSet;
    use std::sync::{Mutex, MutexGuard};

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct EnvGuard {
        _lock: MutexGuard<'static, ()>,
        vars: Vec<(&'static str, Option<String>)>,
    }

    impl EnvGuard {
        fn new() -> Self {
            Self {
                _lock: ENV_LOCK.lock().expect("env test lock"),
                vars: Vec::new(),
            }
        }

        fn set(&mut self, name: &'static str, value: Option<&str>) {
            let prior = std::env::var(name).ok();
            self.vars.push((name, prior));
            match value {
                Some(v) => unsafe { std::env::set_var(name, v) },
                None => unsafe { std::env::remove_var(name) },
            }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (name, prior) in self.vars.drain(..).rev() {
                match prior {
                    Some(v) => unsafe { std::env::set_var(name, v) },
                    None => unsafe { std::env::remove_var(name) },
                }
            }
        }
    }

    fn assert_home_env_error(result: crate::error::Result<PathBuf>) {
        match result {
            Err(Error::Config(ConfigError::EnvVar { name })) => assert_eq!(name, "HOME"),
            other => panic!("expected HOME env error, got {other:?}"),
        }
    }

    fn assert_env_var_error(result: crate::error::Result<Config>, expected_name: &'static str) {
        match result {
            Err(Error::Config(ConfigError::EnvVar { name })) => assert_eq!(name, expected_name),
            other => panic!("expected {expected_name} env error, got {other:?}"),
        }
    }

    #[test]
    fn resolve_config_dir_uses_xdg_config_home() {
        let mut guard = EnvGuard::new();
        guard.set("XDG_CONFIG_HOME", Some("/tmp/xdg-config"));
        guard.set("HOME", Some("/tmp/home"));

        let path = resolve_config_dir().expect("config dir");
        assert_eq!(path, PathBuf::from("/tmp/xdg-config/xbook"));
    }

    #[test]
    fn resolve_config_dir_falls_back_to_home() {
        let mut guard = EnvGuard::new();
        guard.set("XDG_CONFIG_HOME", None);
        guard.set("HOME", Some("/tmp/home"));

        let path = resolve_config_dir().expect("config dir");
        assert_eq!(path, PathBuf::from("/tmp/home/.config/xbook"));
    }

    #[test]
    fn resolve_config_dir_errors_when_home_missing() {
        let mut guard = EnvGuard::new();
        guard.set("XDG_CONFIG_HOME", None);
        guard.set("HOME", None);

        assert_home_env_error(resolve_config_dir());
    }

    #[test]
    fn resolve_config_dir_treats_whitespace_only_xdg_as_unset() {
        let mut guard = EnvGuard::new();
        guard.set("XDG_CONFIG_HOME", Some("   "));
        guard.set("HOME", Some("/tmp/home"));

        let path = resolve_config_dir().expect("config dir");
        assert_eq!(path, PathBuf::from("/tmp/home/.config/xbook"));
    }

    #[test]
    fn resolve_config_dir_treats_whitespace_only_home_as_unset() {
        let mut guard = EnvGuard::new();
        guard.set("XDG_CONFIG_HOME", None);
        guard.set("HOME", Some("  \t  "));

        assert_home_env_error(resolve_config_dir());
    }

    #[test]
    fn resolve_config_dir_trims_home_whitespace() {
        let mut guard = EnvGuard::new();
        guard.set("XDG_CONFIG_HOME", None);
        guard.set("HOME", Some(" /tmp/home "));

        let path = resolve_config_dir().expect("config dir");
        assert_eq!(path, PathBuf::from("/tmp/home/.config/xbook"));
    }

    #[test]
    fn resolve_data_dir_uses_xdg_data_home() {
        let mut guard = EnvGuard::new();
        guard.set("XDG_DATA_HOME", Some("/tmp/xdg-data"));
        guard.set("HOME", Some("/tmp/home"));

        let path = resolve_data_dir().expect("data dir");
        assert_eq!(path, PathBuf::from("/tmp/xdg-data/xbook"));
    }

    #[test]
    fn resolve_data_dir_falls_back_to_home() {
        let mut guard = EnvGuard::new();
        guard.set("XDG_DATA_HOME", None);
        guard.set("HOME", Some("/tmp/home"));

        let path = resolve_data_dir().expect("data dir");
        assert_eq!(path, PathBuf::from("/tmp/home/.local/share/xbook"));
    }

    #[test]
    fn resolve_data_dir_errors_when_home_missing() {
        let mut guard = EnvGuard::new();
        guard.set("XDG_DATA_HOME", None);
        guard.set("HOME", None);

        assert_home_env_error(resolve_data_dir());
    }

    #[test]
    fn resolve_data_dir_treats_whitespace_only_xdg_as_unset() {
        let mut guard = EnvGuard::new();
        guard.set("XDG_DATA_HOME", Some("   "));
        guard.set("HOME", Some("/tmp/home"));

        let path = resolve_data_dir().expect("data dir");
        assert_eq!(path, PathBuf::from("/tmp/home/.local/share/xbook"));
    }

    #[test]
    fn resolve_data_dir_treats_whitespace_only_home_as_unset() {
        let mut guard = EnvGuard::new();
        guard.set("XDG_DATA_HOME", None);
        guard.set("HOME", Some("  \t  "));

        assert_home_env_error(resolve_data_dir());
    }

    #[test]
    fn resolve_data_dir_trims_home_whitespace() {
        let mut guard = EnvGuard::new();
        guard.set("XDG_DATA_HOME", None);
        guard.set("HOME", Some(" /tmp/home "));

        let path = resolve_data_dir().expect("data dir");
        assert_eq!(path, PathBuf::from("/tmp/home/.local/share/xbook"));
    }

    #[test]
    fn ensure_directory_creates_directory() {
        let path = std::env::temp_dir().join(format!(
            "xbook-ensure-dir-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system time")
                .as_nanos()
        ));

        let _ = std::fs::remove_dir_all(&path);

        ensure_directory(&path).expect("ensure_directory should succeed");
        assert!(path.is_dir());

        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn load_errors_when_client_id_missing() {
        let mut guard = EnvGuard::new();
        guard.set(ENV_CLIENT_ID, None);
        guard.set(ENV_REDIRECT_URI, Some("http://localhost/callback"));

        assert_env_var_error(Config::load(), ENV_CLIENT_ID);
    }

    #[test]
    fn load_errors_when_redirect_uri_missing() {
        let mut guard = EnvGuard::new();
        guard.set(ENV_CLIENT_ID, Some("test-client-id"));
        guard.set(ENV_REDIRECT_URI, None);

        assert_env_var_error(Config::load(), ENV_REDIRECT_URI);
    }

    #[test]
    fn derived_paths_after_load() {
        let suffix = format!(
            "xbook-derived-paths-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system time")
                .as_nanos()
        );
        let config_root = std::env::temp_dir().join(format!("{suffix}-config"));
        let data_root = std::env::temp_dir().join(format!("{suffix}-data"));

        let mut guard = EnvGuard::new();
        guard.set(ENV_CLIENT_ID, Some("test-client-id"));
        guard.set(ENV_REDIRECT_URI, Some("http://localhost/callback"));
        guard.set(
            "XDG_CONFIG_HOME",
            Some(config_root.to_str().expect("utf-8 path")),
        );
        guard.set(
            "XDG_DATA_HOME",
            Some(data_root.to_str().expect("utf-8 path")),
        );
        guard.set("HOME", Some("/tmp/home"));

        let config = Config::load().expect("config should load");

        assert_eq!(config.scopes, DEFAULT_SCOPES);
        assert_eq!(
            config.credentials_path(),
            config.config_dir.join("credentials.json")
        );
        assert_eq!(config.database_path(), config.data_dir.join("xbook.db"));
        assert_eq!(
            config.credentials_path(),
            config_root.join(APP_NAME).join("credentials.json")
        );
        assert_eq!(
            config.database_path(),
            data_root.join(APP_NAME).join("xbook.db")
        );

        let _ = std::fs::remove_dir_all(&config_root);
        let _ = std::fs::remove_dir_all(&data_root);
    }

    #[test]
    fn api_constants_match_spec() {
        assert!(!API_BASE_URL.is_empty());
        assert_eq!(API_BASE_URL, "https://api.x.com");

        assert_eq!(
            BOOKMARK_TWEET_FIELDS,
            "text,created_at,author_id,lang,public_metrics,referenced_tweets,entities"
        );
        let tweet_fields: HashSet<&str> = BOOKMARK_TWEET_FIELDS.split(',').collect();
        for field in ["created_at", "author_id"] {
            assert!(
                tweet_fields.contains(field),
                "BOOKMARK_TWEET_FIELDS missing required field: {field}"
            );
        }

        assert!(!BOOKMARK_EXPANSIONS.is_empty());
        assert_eq!(BOOKMARK_EXPANSIONS, "author_id");

        assert!(!BOOKMARK_USER_FIELDS.is_empty());
        assert_eq!(BOOKMARK_USER_FIELDS, "username,name,profile_image_url");

        assert_eq!(BOOKMARK_MAX_RESULTS, 100);
    }

    #[test]
    fn sync_on_startup_defaults_false_when_unset() {
        let mut guard = EnvGuard::new();
        guard.set(ENV_SYNC_ON_STARTUP, None);

        assert!(!sync_on_startup_from_env());
    }

    #[test]
    fn sync_on_startup_defaults_false_when_whitespace_only() {
        let mut guard = EnvGuard::new();
        guard.set(ENV_SYNC_ON_STARTUP, Some("   \t  "));

        assert!(!sync_on_startup_from_env());
    }

    #[test]
    fn sync_on_startup_true_for_true_and_one() {
        let mut guard = EnvGuard::new();
        guard.set(ENV_SYNC_ON_STARTUP, Some("true"));
        assert!(sync_on_startup_from_env());

        guard.set(ENV_SYNC_ON_STARTUP, Some("TRUE"));
        assert!(sync_on_startup_from_env());

        guard.set(ENV_SYNC_ON_STARTUP, Some("1"));
        assert!(sync_on_startup_from_env());
    }

    #[test]
    fn sync_on_startup_false_for_other_values() {
        let mut guard = EnvGuard::new();
        for value in ["false", "0", "yes", "no", "garbage"] {
            guard.set(ENV_SYNC_ON_STARTUP, Some(value));
            assert!(!sync_on_startup_from_env(), "expected false for {value:?}");
        }
    }

    #[test]
    fn load_sets_sync_on_startup_from_env() {
        let suffix = format!(
            "xbook-sync-on-startup-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system time")
                .as_nanos()
        );
        let config_root = std::env::temp_dir().join(format!("{suffix}-config"));
        let data_root = std::env::temp_dir().join(format!("{suffix}-data"));

        let mut guard = EnvGuard::new();
        guard.set(ENV_CLIENT_ID, Some("test-client-id"));
        guard.set(ENV_REDIRECT_URI, Some("http://localhost/callback"));
        guard.set(ENV_SYNC_ON_STARTUP, Some("1"));
        guard.set(
            "XDG_CONFIG_HOME",
            Some(config_root.to_str().expect("utf-8 path")),
        );
        guard.set(
            "XDG_DATA_HOME",
            Some(data_root.to_str().expect("utf-8 path")),
        );
        guard.set("HOME", Some("/tmp/home"));

        let config = Config::load().expect("config should load");
        assert!(config.sync_on_startup);

        let _ = std::fs::remove_dir_all(&config_root);
        let _ = std::fs::remove_dir_all(&data_root);
    }

    #[test]
    fn default_scopes_contains_required_scopes() {
        let scopes: HashSet<&str> = DEFAULT_SCOPES.split_whitespace().collect();
        assert_eq!(
            scopes.len(),
            4,
            "DEFAULT_SCOPES should contain exactly 4 scopes"
        );
        for scope in [
            "bookmark.read",
            "users.read",
            "tweet.read",
            "offline.access",
        ] {
            assert!(
                scopes.contains(scope),
                "DEFAULT_SCOPES missing required scope: {scope}"
            );
        }
    }
}
