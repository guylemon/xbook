//! Bookmark sync engine for `XBook`.
//!
//! Orchestrates authenticated bookmark fetches from the API and `SQLite` persistence.
//! Designed headless-first: sync is testable without a TUI, exposes a headless
//! `xbook sync` CLI entry point, and does not load configuration internally.
//! Callers obtain tokens via `AuthService::ensure_valid_credentials()`, open the
//! database via `Database::open_and_migrate`, then supply the `Database`,
//! `XApiClient`, and authenticated user id to `SyncEngine`.
//!
//! Submodules handle API-to-record mapping, incremental early-stop logic,
//! rate-limit backoff around page fetches, the core sync loop, and background
//! coordination for CLI and TUI callers.
//!
//! Failures map to `SyncError` variants (Phase B) and propagate via
//! `crate::error::Result<T>`.

mod backoff;
mod coordinator;
mod engine;
mod incremental;
mod mapper;
mod types;

pub use coordinator::{SyncCommand, SyncCoordinator, SyncEvent};
pub use engine::SyncEngine;
pub use incremental::{
    INCREMENTAL_STOP_CONSECUTIVE_PAGES, resolve_sync_mode, should_stop_incremental,
    update_consecutive_all_known,
};
pub use types::{PageKnownStats, SyncApiStats, SyncMode, SyncResult};
