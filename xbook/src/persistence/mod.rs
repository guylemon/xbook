//! `SQLite` persistence layer for `XBook`.
//!
//! This module owns all `SQLite` access: opening the database, running versioned
//! migrations, and exposing repository modules for users, bookmarks, and sync
//! state. Business logic lives outside these repositories; persistence code is
//! limited to data access and schema management.
//!
//! Callers pass the database path (e.g. from `Config::database_path()`); this
//! module does not load configuration.

mod db;
mod users;
mod bookmarks;
mod sync_state;

pub use bookmarks::{
    BookmarkRecord, BookmarkSortOrder, bookmark_exists, count_bookmarks, get_bookmark,
    list_bookmarks, upsert_bookmark,
};
pub use db::Database;

#[cfg(test)]
pub(crate) use db::open_test_db;
pub use sync_state::{
    KEY_AUTHENTICATED_USER_ID, KEY_LAST_SYNC_AT, KEY_LAST_SYNC_PAGINATION_TOKEN, delete_sync_value,
    get_sync_value, set_sync_value,
};
pub use users::{UserRecord, get_user, upsert_user};
