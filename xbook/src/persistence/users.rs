//! User record persistence.

use crate::error::{DatabaseError, Result};
use crate::persistence::db::Database;
use rusqlite::{OptionalExtension, params};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRecord {
    pub id: String,
    pub username: Option<String>,
    pub name: Option<String>,
    pub profile_image_url: Option<String>,
    pub fetched_at: Option<String>,
}

/// Inserts or replaces a user row keyed by `id`.
///
/// # Errors
///
/// Returns [`DatabaseError::Sqlite`] when the insert fails.
pub fn upsert_user(db: &Database, user: &UserRecord) -> Result<()> {
    db.connection()
        .execute(
            "INSERT OR REPLACE INTO users (id, username, name, profile_image_url, fetched_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                user.id,
                user.username,
                user.name,
                user.profile_image_url,
                user.fetched_at,
            ],
        )
        .map_err(|e| DatabaseError::Sqlite(e.to_string()))?;
    Ok(())
}

/// Fetches a user by `id`, or `None` when no row exists.
///
/// # Errors
///
/// Returns [`DatabaseError::Sqlite`] when the query fails.
pub fn get_user(db: &Database, id: &str) -> Result<Option<UserRecord>> {
    let user = db
        .connection()
        .query_row(
            "SELECT id, username, name, profile_image_url, fetched_at
             FROM users WHERE id = ?1",
            params![id],
            |row| {
                Ok(UserRecord {
                    id: row.get("id")?,
                    username: row.get("username")?,
                    name: row.get("name")?,
                    profile_image_url: row.get("profile_image_url")?,
                    fetched_at: row.get("fetched_at")?,
                })
            },
        )
        .optional()
        .map_err(|e| DatabaseError::Sqlite(e.to_string()))?;
    Ok(user)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::db::open_test_db;

    fn sample_user() -> UserRecord {
        UserRecord {
            id: "user123".to_string(),
            username: Some("alice".to_string()),
            name: Some("Alice Example".to_string()),
            profile_image_url: Some("https://example.com/avatar.jpg".to_string()),
            fetched_at: Some("2024-01-15T12:00:00Z".to_string()),
        }
    }

    #[test]
    fn upsert_and_get_round_trip() {
        let (_dir, db) = open_test_db();
        let user = sample_user();

        upsert_user(&db, &user).expect("upsert user");

        let retrieved = get_user(&db, "user123").expect("get user");
        assert_eq!(retrieved, Some(user));
    }

    #[test]
    fn upsert_and_get_with_null_optionals() {
        let (_dir, db) = open_test_db();
        let user = UserRecord {
            id: "user456".to_string(),
            username: None,
            name: None,
            profile_image_url: None,
            fetched_at: None,
        };

        upsert_user(&db, &user).expect("upsert user");

        let retrieved = get_user(&db, "user456").expect("get user");
        assert_eq!(retrieved, Some(user));
    }

    #[test]
    fn get_user_missing_returns_none() {
        let (_dir, db) = open_test_db();

        let result = get_user(&db, "nonexistent").expect("get user");
        assert_eq!(result, None);
    }

    #[test]
    fn upsert_replaces_existing_row() {
        let (_dir, db) = open_test_db();
        let original = sample_user();
        upsert_user(&db, &original).expect("upsert original");

        let updated = UserRecord {
            name: Some("Alice Updated".to_string()),
            ..original
        };
        upsert_user(&db, &updated).expect("upsert updated");

        let retrieved = get_user(&db, "user123").expect("get user");
        assert_eq!(retrieved, Some(updated));
    }
}
