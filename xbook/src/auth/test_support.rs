//! Shared test fixtures for the `auth` module.

use crate::config::{Config, DEFAULT_SCOPES};
use crate::storage::FileCredentialStore;

pub fn sample_config() -> Config {
    Config {
        client_id: "test-client-id".to_string(),
        redirect_uri: "http://127.0.0.1".to_string(),
        scopes: DEFAULT_SCOPES.to_string(),
        config_dir: std::path::PathBuf::from("/tmp/xbook-test/config"),
        data_dir: std::path::PathBuf::from("/tmp/xbook-test/data"),
        sync_on_startup: false,
    }
}

pub fn sample_config_with_sync_on_startup() -> Config {
    let mut config = sample_config();
    config.sync_on_startup = true;
    config
}

pub fn temp_store() -> (tempfile::TempDir, FileCredentialStore) {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let store = FileCredentialStore::new(temp_dir.path().join("credentials.json"));
    (temp_dir, store)
}
