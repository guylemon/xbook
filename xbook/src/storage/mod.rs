//! Credential file I/O for `XBook`.
//!
//! This module owns on-disk credential persistence: the JSON document shape,
//! a `CredentialStore` abstraction, and a file-backed implementation with
//! restrictive Unix permissions (`0600`). Windows ACL APIs are not implemented;
//! credentials rely on filesystem permissions only where supported.
//!
//! Callers pass the credentials file path (e.g. from `Config::credentials_path()`);
//! this module does not load configuration.

pub mod credentials;

pub use credentials::{CredentialStore, FileCredentialStore, StoredCredentials};
