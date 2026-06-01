//! Sync state key/value persistence.

use crate::error::{DatabaseError, Result};
use crate::persistence::db::Database;
use rusqlite::{OptionalExtension, params};

/// Bookmark pagination cursor stored in `sync_state`.
pub const KEY_LAST_SYNC_PAGINATION_TOKEN: &str = "last_sync_pagination_token";

/// ISO timestamp of the last successful sync stored in `sync_state`.
pub const KEY_LAST_SYNC_AT: &str = "last_sync_at";

/// Authenticated X user id from the last successful sync.
pub const KEY_AUTHENTICATED_USER_ID: &str = "authenticated_user_id";

/// Fetches a sync state value by `key`, or `None` when no row exists.
///
/// # Errors
///
/// Returns [`DatabaseError::Sqlite`] when the query fails.
pub fn get_sync_value(db: &Database, key: &str) -> Result<Option<String>> {
    let value = db
        .connection()
        .query_row(
            "SELECT value FROM sync_state WHERE key = ?1",
            params![key],
            |row| row.get("value"),
        )
        .optional()
        .map_err(|e| DatabaseError::Sqlite(e.to_string()))?;
    Ok(value)
}

/// Inserts or replaces a sync state value for `key`.
///
/// # Errors
///
/// Returns [`DatabaseError::Sqlite`] when the insert fails.
pub fn set_sync_value(db: &Database, key: &str, value: &str) -> Result<()> {
    db.connection()
        .execute(
            "INSERT OR REPLACE INTO sync_state (key, value) VALUES (?1, ?2)",
            params![key, value],
        )
        .map_err(|e| DatabaseError::Sqlite(e.to_string()))?;
    Ok(())
}

/// Removes a sync state row by `key` (no error when missing).
///
/// # Errors
///
/// Returns [`DatabaseError::Sqlite`] when the delete fails.
pub fn delete_sync_value(db: &Database, key: &str) -> Result<()> {
    db.connection()
        .execute("DELETE FROM sync_state WHERE key = ?1", params![key])
        .map_err(|e| DatabaseError::Sqlite(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::db::open_test_db;

    #[test]
    fn set_and_get_round_trip() {
        let (_dir, db) = open_test_db();

        set_sync_value(&db, KEY_LAST_SYNC_PAGINATION_TOKEN, "token-abc")
            .expect("set pagination token");
        set_sync_value(&db, KEY_LAST_SYNC_AT, "2024-01-15T12:00:00Z").expect("set last sync at");

        let token = get_sync_value(&db, KEY_LAST_SYNC_PAGINATION_TOKEN).expect("get token");
        assert_eq!(token, Some("token-abc".to_string()));

        let last_sync_at = get_sync_value(&db, KEY_LAST_SYNC_AT).expect("get last sync at");
        assert_eq!(last_sync_at, Some("2024-01-15T12:00:00Z".to_string()));
    }

    #[test]
    fn get_sync_value_missing_returns_none() {
        let (_dir, db) = open_test_db();

        let result = get_sync_value(&db, "nonexistent").expect("get sync value");
        assert_eq!(result, None);
    }

    #[test]
    fn set_sync_value_replaces_existing() {
        let (_dir, db) = open_test_db();

        set_sync_value(&db, KEY_LAST_SYNC_PAGINATION_TOKEN, "token-old")
            .expect("set original token");
        set_sync_value(&db, KEY_LAST_SYNC_PAGINATION_TOKEN, "token-new")
            .expect("set updated token");

        let retrieved =
            get_sync_value(&db, KEY_LAST_SYNC_PAGINATION_TOKEN).expect("get pagination token");
        assert_eq!(retrieved, Some("token-new".to_string()));
    }

    #[test]
    fn delete_sync_value_removes_row() {
        let (_dir, db) = open_test_db();

        set_sync_value(&db, KEY_LAST_SYNC_PAGINATION_TOKEN, "token-abc")
            .expect("set pagination token");

        delete_sync_value(&db, KEY_LAST_SYNC_PAGINATION_TOKEN).expect("delete sync value");

        let token = get_sync_value(&db, KEY_LAST_SYNC_PAGINATION_TOKEN).expect("get token");
        assert_eq!(token, None);
    }

    #[test]
    fn delete_sync_value_missing_key_is_ok() {
        let (_dir, db) = open_test_db();

        delete_sync_value(&db, "nonexistent").expect("delete missing key should succeed");
    }

    #[test]
    fn authenticated_user_id_constant_value() {
        assert_eq!(KEY_AUTHENTICATED_USER_ID, "authenticated_user_id");
    }
}
