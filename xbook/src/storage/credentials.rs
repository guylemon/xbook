//! On-disk credential document shape and `CredentialStore` abstraction.
//!
//! Persists OAuth tokens as pretty-printed JSON. On Unix, saved files are
//! chmodded to `0600` (best-effort; a failed `chmod` does not fail `save`).
//! Writes are non-atomic (direct overwrite) — acceptable for a single-user tool.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

use crate::error::{AuthError, Result};

/// Persisted OAuth credential document (on-disk JSON shape).
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoredCredentials {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: DateTime<Utc>,
}

impl std::fmt::Debug for StoredCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredCredentials")
            .field("access_token", &"[redacted]")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[redacted]"),
            )
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// Abstraction over credential load/save/clear operations.
pub trait CredentialStore {
    /// Loads stored credentials, or `None` when the backing file is absent.
    ///
    /// # Errors
    ///
    /// Returns [`AuthError::CredentialsIo`] on read failure or
    /// [`AuthError::CredentialsInvalid`] when the path is not a regular file or
    /// the file contains invalid JSON.
    fn load(&self) -> Result<Option<StoredCredentials>>;

    /// Persists credentials to the backing store.
    ///
    /// # Errors
    ///
    /// Returns [`AuthError::CredentialsIo`] on filesystem failure or
    /// [`AuthError::CredentialsInvalid`] when serialization fails.
    fn save(&self, creds: &StoredCredentials) -> Result<()>;

    /// Removes stored credentials from the backing store.
    ///
    /// Returns `Ok(())` if credentials are already absent.
    ///
    /// # Errors
    ///
    /// Returns [`AuthError::CredentialsIo`] when file removal fails.
    fn clear(&self) -> Result<()>;
}

/// File-backed credential store writing JSON to a caller-supplied path.
#[derive(Debug, Clone)]
pub struct FileCredentialStore {
    path: PathBuf,
}

impl FileCredentialStore {
    /// Stores `path` without touching the filesystem.
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Returns the configured credentials file path (for tests and logging).
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl CredentialStore for FileCredentialStore {
    fn load(&self) -> Result<Option<StoredCredentials>> {
        match std::fs::metadata(&self.path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(AuthError::CredentialsIo(err).into()),
            Ok(metadata) if !metadata.is_file() => {
                return Err(AuthError::CredentialsInvalid(
                    "credentials path is not a file".to_string(),
                )
                .into());
            }
            Ok(_) => {}
        }

        let contents = match std::fs::read_to_string(&self.path) {
            Ok(contents) => contents,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(AuthError::CredentialsIo(err).into()),
        };

        let creds = serde_json::from_str(&contents)
            .map_err(|err| AuthError::CredentialsInvalid(err.to_string()))?;

        Ok(Some(creds))
    }

    fn save(&self, creds: &StoredCredentials) -> Result<()> {
        // Non-atomic write: direct overwrite is sufficient for v1.
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(AuthError::CredentialsIo)?;
        }

        let json = serde_json::to_string_pretty(creds)
            .map_err(|err| AuthError::CredentialsInvalid(err.to_string()))?;

        std::fs::write(&self.path, json).map_err(AuthError::CredentialsIo)?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            if let Ok(metadata) = std::fs::metadata(&self.path) {
                let mut perms = metadata.permissions();
                perms.set_mode(0o600);
                let _ = std::fs::set_permissions(&self.path, perms);
            }
        }

        Ok(())
    }

    fn clear(&self) -> Result<()> {
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(AuthError::CredentialsIo(err).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;

    fn sample_credentials() -> StoredCredentials {
        StoredCredentials {
            access_token: "access-token-value".to_string(),
            refresh_token: Some("refresh-token-value".to_string()),
            expires_at: DateTime::parse_from_rfc3339("2026-01-01T12:00:00Z")
                .expect("parse fixture expires_at")
                .with_timezone(&Utc),
        }
    }

    fn temp_store() -> (tempfile::TempDir, FileCredentialStore) {
        let temp_dir = tempfile::tempdir().expect("create temp dir");
        let store = FileCredentialStore::new(temp_dir.path().join("credentials.json"));
        (temp_dir, store)
    }

    #[test]
    fn test_stored_credentials_json_round_trip_with_refresh_token() {
        let creds = sample_credentials();
        let json = serde_json::to_string(&creds).expect("serialize");
        let parsed: StoredCredentials = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed, creds);
    }

    #[test]
    fn test_stored_credentials_json_round_trip_without_refresh_token() {
        let creds = StoredCredentials {
            refresh_token: None,
            ..sample_credentials()
        };
        let json = serde_json::to_string(&creds).expect("serialize");
        let parsed: StoredCredentials = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed, creds);
    }

    #[test]
    fn test_save_writes_expected_json() {
        let (_temp_dir, store) = temp_store();
        let creds = sample_credentials();

        store.save(&creds).expect("save");

        assert!(store.path().exists());
        let contents = std::fs::read_to_string(store.path()).expect("read file");
        assert!(contents.contains('\n'));
        assert_eq!(
            contents,
            serde_json::to_string_pretty(&creds).expect("pretty json")
        );
        let parsed: StoredCredentials = serde_json::from_str(&contents).expect("parse json");
        assert_eq!(parsed, creds);
    }

    #[test]
    fn test_save_creates_missing_parent_directories() {
        let temp_dir = tempfile::tempdir().expect("create temp dir");
        let store = FileCredentialStore::new(temp_dir.path().join("nested/credentials.json"));
        let creds = sample_credentials();

        store.save(&creds).expect("save");

        assert!(store.path().exists());
    }

    #[test]
    fn test_load_fixture_example_json() {
        const FIXTURE_JSON: &str = r#"{
  "access_token": "test-access-token-example",
  "refresh_token": "test-refresh-token-example",
  "expires_at": "2026-01-01T12:00:00Z"
}"#;
        let expected_expires_at = DateTime::parse_from_rfc3339("2026-01-01T12:00:00Z")
            .expect("parse fixture expires_at")
            .with_timezone(&Utc);

        let creds: StoredCredentials = serde_json::from_str(FIXTURE_JSON).expect("deserialize fixture");

        assert_eq!(
            creds.access_token,
            "test-access-token-example"
        );
        assert_eq!(
            creds.refresh_token.as_deref(),
            Some(
                "test-refresh-token-example"
            )
        );
        assert_eq!(creds.expires_at, expected_expires_at);

        let (_temp_dir, store) = temp_store();
        std::fs::write(store.path(), FIXTURE_JSON).expect("write fixture json");

        let loaded = store.load().expect("load fixture file from disk");
        let loaded = loaded.expect("fixture credentials present");

        assert_eq!(
            loaded.access_token,
            "test-access-token-example"
        );
        assert_eq!(
            loaded.refresh_token.as_deref(),
            Some(
                "test-refresh-token-example"
            )
        );
        assert_eq!(loaded.expires_at, expected_expires_at);
    }

    #[cfg(unix)]
    #[test]
    fn test_save_sets_unix_permissions_0600() {
        use std::os::unix::fs::PermissionsExt;

        let (_temp_dir, store) = temp_store();
        let creds = sample_credentials();

        store.save(&creds).expect("save");

        let metadata = std::fs::metadata(store.path()).expect("metadata");
        let mode = metadata.permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn test_load_round_trip_after_save() {
        let (_temp_dir, store) = temp_store();
        let creds = sample_credentials();

        store.save(&creds).expect("save");
        let loaded = store.load().expect("load");

        assert_eq!(loaded, Some(creds));
    }

    #[test]
    fn test_load_missing_file_returns_none() {
        let (_temp_dir, store) = temp_store();

        let loaded = store.load().expect("load");

        assert_eq!(loaded, None);
    }

    #[test]
    fn test_load_invalid_json_returns_credentials_invalid() {
        const DUMMY_TOKEN: &str = "leaked-access-token-abc123";

        let (_temp_dir, store) = temp_store();

        std::fs::write(
            store.path(),
            format!(r#"{{"access_token":"{DUMMY_TOKEN}","refresh_token": "#),
        )
        .expect("write malformed json");

        let err = store.load().expect_err("load should fail");
        assert!(matches!(err, Error::Auth(AuthError::CredentialsInvalid(_))));
        let display = format!("{err}");
        assert!(!display.contains(DUMMY_TOKEN));
    }

    #[test]
    fn test_load_directory_path_returns_credentials_invalid() {
        let temp_dir = tempfile::tempdir().expect("create temp dir");
        let dir_path = temp_dir.path().join("credentials.json");
        std::fs::create_dir_all(&dir_path).expect("create directory at credentials path");
        let store = FileCredentialStore::new(dir_path);

        let err = store.load().expect_err("load should fail");
        assert!(matches!(err, Error::Auth(AuthError::CredentialsInvalid(_))));
    }

    #[test]
    fn test_stored_credentials_debug_redacts_tokens() {
        let creds = sample_credentials();
        let debug = format!("{creds:?}");

        assert!(!debug.contains(&creds.access_token));
        assert!(!debug.contains(creds.refresh_token.as_ref().expect("refresh token")));
        assert!(debug.contains("access_token"));
        assert!(debug.contains("[redacted]"));
    }

    #[test]
    fn test_clear_after_save_removes_file() {
        let (_temp_dir, store) = temp_store();
        let creds = sample_credentials();

        store.save(&creds).expect("save");
        store.clear().expect("clear");

        assert!(!store.path().exists());
        assert_eq!(store.load().expect("load"), None);
    }

    #[test]
    fn test_clear_when_absent_is_no_op() {
        let (_temp_dir, store) = temp_store();

        store.clear().expect("clear absent");
        store.clear().expect("clear absent again");
    }
}
