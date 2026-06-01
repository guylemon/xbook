//! Bookmark record persistence.

use crate::error::{DatabaseError, Result};
use crate::persistence::db::Database;
use rusqlite::{OptionalExtension, Row, params};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookmarkRecord {
    pub tweet_id: String,
    pub text: String,
    pub author_id: String,
    pub created_at: Option<String>,
    pub lang: Option<String>,
    pub public_metrics: Option<String>,
    pub referenced_tweets: Option<String>,
    pub entities: Option<String>,
    pub raw_json: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookmarkSortOrder {
    CreatedAtAsc,
    CreatedAtDesc,
}

fn bookmark_from_row(row: &Row<'_>) -> rusqlite::Result<BookmarkRecord> {
    Ok(BookmarkRecord {
        tweet_id: row.get("tweet_id")?,
        text: row.get("text")?,
        author_id: row.get("author_id")?,
        created_at: row.get("created_at")?,
        lang: row.get("lang")?,
        public_metrics: row.get("public_metrics")?,
        referenced_tweets: row.get("referenced_tweets")?,
        entities: row.get("entities")?,
        raw_json: row.get("raw_json")?,
    })
}

/// Inserts or replaces a bookmark row keyed by `tweet_id`.
///
/// Callers must ensure `author_id` references an existing user row; this function
/// does not auto-insert authors.
///
/// # Errors
///
/// Returns [`DatabaseError::Sqlite`] when the insert fails.
pub fn upsert_bookmark(db: &Database, bookmark: &BookmarkRecord) -> Result<()> {
    db.connection()
        .execute(
            "INSERT OR REPLACE INTO bookmarks (
                tweet_id, text, author_id, created_at, lang,
                public_metrics, referenced_tweets, entities, raw_json
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                bookmark.tweet_id,
                bookmark.text,
                bookmark.author_id,
                bookmark.created_at,
                bookmark.lang,
                bookmark.public_metrics,
                bookmark.referenced_tweets,
                bookmark.entities,
                bookmark.raw_json,
            ],
        )
        .map_err(|e| DatabaseError::Sqlite(e.to_string()))?;
    Ok(())
}

/// Returns `true` when a bookmark row exists for `tweet_id`.
///
/// # Errors
///
/// Returns [`DatabaseError::Sqlite`] when the query fails.
pub fn bookmark_exists(db: &Database, tweet_id: &str) -> Result<bool> {
    let exists = db
        .connection()
        .query_row(
            "SELECT 1 FROM bookmarks WHERE tweet_id = ?1",
            params![tweet_id],
            |_| Ok(()),
        )
        .optional()
        .map_err(|e| DatabaseError::Sqlite(e.to_string()))?;
    Ok(exists.is_some())
}

/// Fetches a bookmark by `tweet_id`, or `None` when no row exists.
///
/// # Errors
///
/// Returns [`DatabaseError::Sqlite`] when the query fails.
pub fn get_bookmark(db: &Database, tweet_id: &str) -> Result<Option<BookmarkRecord>> {
    let bookmark = db
        .connection()
        .query_row(
            "SELECT tweet_id, text, author_id, created_at, lang,
                    public_metrics, referenced_tweets, entities, raw_json
             FROM bookmarks WHERE tweet_id = ?1",
            params![tweet_id],
            bookmark_from_row,
        )
        .optional()
        .map_err(|e| DatabaseError::Sqlite(e.to_string()))?;
    Ok(bookmark)
}

/// Lists all bookmarks ordered by `created_at`.
///
/// `SQLite` `NULL` ordering for `created_at` is acceptable (NULLs sort first in
/// ASC and last in DESC per `SQLite` defaults).
///
/// # Errors
///
/// Returns [`DatabaseError::Sqlite`] when the query fails.
pub fn list_bookmarks(db: &Database, order: BookmarkSortOrder) -> Result<Vec<BookmarkRecord>> {
    let sql = match order {
        BookmarkSortOrder::CreatedAtAsc => {
            "SELECT tweet_id, text, author_id, created_at, lang,
                    public_metrics, referenced_tweets, entities, raw_json
             FROM bookmarks ORDER BY created_at ASC"
        }
        BookmarkSortOrder::CreatedAtDesc => {
            "SELECT tweet_id, text, author_id, created_at, lang,
                    public_metrics, referenced_tweets, entities, raw_json
             FROM bookmarks ORDER BY created_at DESC"
        }
    };

    let mut stmt = db
        .connection()
        .prepare(sql)
        .map_err(|e| DatabaseError::Sqlite(e.to_string()))?;

    let bookmarks = stmt
        .query_map([], bookmark_from_row)
        .map_err(|e| DatabaseError::Sqlite(e.to_string()))?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| DatabaseError::Sqlite(e.to_string()))?;

    Ok(bookmarks)
}

/// Returns the total number of bookmark rows.
///
/// # Errors
///
/// Returns [`DatabaseError::Sqlite`] when the query fails.
pub fn count_bookmarks(db: &Database) -> Result<u64> {
    let count: i64 = db
        .connection()
        .query_row("SELECT COUNT(*) FROM bookmarks", [], |row| row.get(0))
        .map_err(|e| DatabaseError::Sqlite(e.to_string()))?;
    Ok(count.cast_unsigned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::persistence::db::open_test_db;
    use crate::persistence::users::{UserRecord, upsert_user};

    fn sample_author() -> UserRecord {
        UserRecord {
            id: "author1".to_string(),
            username: Some("author".to_string()),
            name: Some("Author One".to_string()),
            profile_image_url: None,
            fetched_at: None,
        }
    }

    fn sample_bookmark(tweet_id: &str, created_at: Option<&str>) -> BookmarkRecord {
        BookmarkRecord {
            tweet_id: tweet_id.to_string(),
            text: format!("Tweet text for {tweet_id}"),
            author_id: "author1".to_string(),
            created_at: created_at.map(str::to_string),
            lang: Some("en".to_string()),
            public_metrics: Some(r#"{"like_count":1}"#.to_string()),
            referenced_tweets: None,
            entities: None,
            raw_json: Some(r#"{"id":"tweet"}"#.to_string()),
        }
    }

    #[test]
    fn upsert_and_get_round_trip() {
        let (_dir, db) = open_test_db();
        upsert_user(&db, &sample_author()).expect("upsert author");

        let bookmark = sample_bookmark("tweet1", Some("2024-01-01T10:00:00Z"));
        upsert_bookmark(&db, &bookmark).expect("upsert bookmark");

        let retrieved = get_bookmark(&db, "tweet1").expect("get bookmark");
        assert_eq!(retrieved, Some(bookmark));
    }

    #[test]
    fn upsert_and_get_with_null_optionals() {
        let (_dir, db) = open_test_db();
        upsert_user(&db, &sample_author()).expect("upsert author");

        let bookmark = BookmarkRecord {
            tweet_id: "tweet_minimal".to_string(),
            text: "Required text".to_string(),
            author_id: "author1".to_string(),
            created_at: None,
            lang: None,
            public_metrics: None,
            referenced_tweets: None,
            entities: None,
            raw_json: None,
        };
        upsert_bookmark(&db, &bookmark).expect("upsert bookmark");

        let retrieved = get_bookmark(&db, "tweet_minimal").expect("get bookmark");
        assert_eq!(retrieved, Some(bookmark));
    }

    #[test]
    fn upsert_replaces_existing_row() {
        let (_dir, db) = open_test_db();
        upsert_user(&db, &sample_author()).expect("upsert author");

        let original = sample_bookmark("tweet1", Some("2024-01-01T10:00:00Z"));
        upsert_bookmark(&db, &original).expect("upsert original");

        let updated = BookmarkRecord {
            text: "Updated tweet text".to_string(),
            lang: Some("fr".to_string()),
            ..original
        };
        upsert_bookmark(&db, &updated).expect("upsert updated");

        let retrieved = get_bookmark(&db, "tweet1").expect("get bookmark");
        assert_eq!(retrieved, Some(updated));
        assert_eq!(count_bookmarks(&db).expect("count"), 1);
    }

    #[test]
    fn get_bookmark_missing_returns_none() {
        let (_dir, db) = open_test_db();

        let result = get_bookmark(&db, "nonexistent").expect("get bookmark");
        assert_eq!(result, None);
    }

    #[test]
    fn bookmark_exists_returns_true_when_present() {
        let (_dir, db) = open_test_db();
        upsert_user(&db, &sample_author()).expect("upsert author");
        upsert_bookmark(
            &db,
            &sample_bookmark("tweet1", Some("2024-01-01T10:00:00Z")),
        )
        .expect("upsert bookmark");

        assert!(bookmark_exists(&db, "tweet1").expect("exists check"));
    }

    #[test]
    fn bookmark_exists_returns_false_when_missing() {
        let (_dir, db) = open_test_db();

        assert!(!bookmark_exists(&db, "nonexistent").expect("exists check"));
    }

    #[test]
    fn list_bookmarks_sort_asc() {
        let (_dir, db) = open_test_db();
        upsert_user(&db, &sample_author()).expect("upsert author");

        let older = sample_bookmark("tweet_old", Some("2024-01-01T10:00:00Z"));
        let newer = sample_bookmark("tweet_new", Some("2024-01-02T10:00:00Z"));
        upsert_bookmark(&db, &newer).expect("upsert newer");
        upsert_bookmark(&db, &older).expect("upsert older");

        let listed = list_bookmarks(&db, BookmarkSortOrder::CreatedAtAsc).expect("list asc");
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].tweet_id, "tweet_old");
        assert_eq!(listed[1].tweet_id, "tweet_new");
    }

    #[test]
    fn list_bookmarks_sort_desc() {
        let (_dir, db) = open_test_db();
        upsert_user(&db, &sample_author()).expect("upsert author");

        let older = sample_bookmark("tweet_old", Some("2024-01-01T10:00:00Z"));
        let newer = sample_bookmark("tweet_new", Some("2024-01-02T10:00:00Z"));
        upsert_bookmark(&db, &older).expect("upsert older");
        upsert_bookmark(&db, &newer).expect("upsert newer");

        let listed = list_bookmarks(&db, BookmarkSortOrder::CreatedAtDesc).expect("list desc");
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].tweet_id, "tweet_new");
        assert_eq!(listed[1].tweet_id, "tweet_old");
    }

    #[test]
    fn count_bookmarks_matches_inserted_rows() {
        let (_dir, db) = open_test_db();
        upsert_user(&db, &sample_author()).expect("upsert author");

        assert_eq!(count_bookmarks(&db).expect("count"), 0);

        upsert_bookmark(
            &db,
            &sample_bookmark("tweet1", Some("2024-01-01T10:00:00Z")),
        )
        .expect("upsert tweet1");
        upsert_bookmark(
            &db,
            &sample_bookmark("tweet2", Some("2024-01-02T10:00:00Z")),
        )
        .expect("upsert tweet2");

        assert_eq!(count_bookmarks(&db).expect("count"), 2);
    }

    #[test]
    fn upsert_without_author_fails_fk() {
        let (_dir, db) = open_test_db();
        let bookmark = sample_bookmark("tweet_orphan", Some("2024-01-01T10:00:00Z"));

        let err = upsert_bookmark(&db, &bookmark).unwrap_err();
        match err {
            Error::Database(DatabaseError::Sqlite(msg)) => {
                assert!(
                    msg.contains("FOREIGN KEY"),
                    "expected FK violation, got: {msg}"
                );
            }
            other => panic!("expected Sqlite FK error, got: {other:?}"),
        }
    }
}
