//! Database connection handle and migration runner.
//!
//! ## Migrations
//!
//! Versioned SQL migrations live under `migrations/` and will be embedded via
//! `include_str!` in a `MIGRATIONS` manifest (Phase C):
//!
//! | Version | Path | Description |
//! |---------|------|-------------|
//! | 1 | `migrations/0001_initial.sql` | `users`, `bookmarks`, `sync_state` |
//!
//! The `schema_version` table is created by the migration runner, not in
//! `0001_initial.sql`.

use crate::error::{DatabaseError, Result};
use rusqlite::{Connection, OptionalExtension};
use std::path::Path;

pub struct Database {
    conn: Connection,
}

impl Database {
    /// Opens a `SQLite` connection at `path` without running migrations.
    ///
    /// # Errors
    ///
    /// Returns [`DatabaseError::Sqlite`] when the database file cannot be opened.
    pub fn open(path: &Path) -> Result<Self> {
        Connection::open(path)
            .map(|conn| Self { conn })
            .map_err(|err| DatabaseError::Sqlite(format!("open: {err}")).into())
    }

    /// Opens a `SQLite` connection and applies pending migrations.
    ///
    /// # Errors
    ///
    /// Returns [`DatabaseError::Sqlite`] when the database cannot be opened, or when
    /// migration-runner setup fails (PRAGMA, schema bootstrap, or version query).
    /// Returns [`DatabaseError::Migration`] when applying migration SQL fails.
    pub fn open_and_migrate(path: &Path) -> Result<Self> {
        let db = Self::open(path)?;
        db.migrate()?;
        Ok(db)
    }

    /// Applies pending migrations to an already-open connection.
    ///
    /// # Errors
    ///
    /// Returns [`DatabaseError::Sqlite`] when migration-runner setup fails (PRAGMA,
    /// schema bootstrap, or version query).
    /// Returns [`DatabaseError::Migration`] when applying migration SQL fails.
    pub fn migrate(&self) -> Result<()> {
        run_migrations(&self.conn)
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }
}

struct Migration {
    version: u32,
    sql: &'static str,
}

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: include_str!("../../migrations/0001_initial.sql"),
}];

const SCHEMA_VERSION_BOOTSTRAP: &str = r"
CREATE TABLE IF NOT EXISTS schema_version (
    version INTEGER NOT NULL
);
";

pub(crate) fn run_migrations(conn: &Connection) -> Result<()> {
    #[cfg(debug_assertions)]
    {
        let mut prev_version = 0u32;
        for migration in MIGRATIONS {
            debug_assert!(
                migration.version > prev_version,
                "MIGRATIONS must be strictly ascending by version"
            );
            prev_version = migration.version;
        }
    }

    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(|e| DatabaseError::Sqlite(e.to_string()))?;

    conn.execute_batch(SCHEMA_VERSION_BOOTSTRAP)
        .map_err(|e| DatabaseError::Sqlite(e.to_string()))?;

    let current_version = read_schema_version(conn)?;

    for migration in MIGRATIONS {
        if migration.version <= current_version {
            continue;
        }

        if let Err(err) = apply_migration(conn, migration) {
            return Err(DatabaseError::Migration {
                version: migration.version,
                message: err.to_string(),
            }
            .into());
        }
    }

    Ok(())
}

#[cfg(test)]
pub(crate) fn open_test_db() -> (tempfile::TempDir, Database) {
    let temp_dir = tempfile::tempdir().expect("create temp dir");
    let db_path = temp_dir.path().join("xbook.db");
    let db = Database::open_and_migrate(&db_path).expect("open and migrate test db");
    (temp_dir, db)
}

fn read_schema_version(conn: &Connection) -> Result<u32> {
    let mut stmt = conn
        .prepare("SELECT version FROM schema_version LIMIT 1")
        .map_err(|e| DatabaseError::Sqlite(e.to_string()))?;

    let version = stmt
        .query_row([], |row| row.get::<_, u32>(0))
        .optional()
        .map_err(|e| DatabaseError::Sqlite(e.to_string()))?;

    Ok(version.unwrap_or(0))
}

fn apply_migration(conn: &Connection, migration: &Migration) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch(migration.sql)?;
    tx.execute("DELETE FROM schema_version", [])?;
    tx.execute(
        "INSERT INTO schema_version (version) VALUES (?1)",
        [migration.version],
    )?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_db_path() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time before UNIX epoch")
            .as_nanos();
        std::env::temp_dir().join(format!("xbook_migration_test_{nanos}.db"))
    }

    fn table_exists(conn: &Connection, name: &str) -> bool {
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [name],
            |row| row.get::<_, i64>(0),
        )
        .is_ok_and(|count| count > 0)
    }

    #[test]
    fn run_migrations_fresh_db_reaches_version_1() {
        let path = temp_db_path();
        let conn = Connection::open(&path).expect("open temp db");
        run_migrations(&conn).expect("run migrations");

        assert_eq!(read_schema_version(&conn).expect("read version"), 1);
        assert!(table_exists(&conn, "users"));
        assert!(table_exists(&conn, "bookmarks"));
        assert!(table_exists(&conn, "sync_state"));
        assert!(table_exists(&conn, "schema_version"));

        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM users", [], |row| row.get(0))
            .expect("count users");
        assert_eq!(count, 0);

        fs::remove_file(path).expect("cleanup temp db");
    }

    /// C.3: second `run_migrations` call is a no-op when already at latest version.
    #[test]
    fn run_migrations_is_idempotent() {
        let path = temp_db_path();
        let conn = Connection::open(&path).expect("open temp db");
        run_migrations(&conn).expect("first run");
        run_migrations(&conn).expect("second run");

        assert_eq!(read_schema_version(&conn).expect("read version"), 1);

        fs::remove_file(path).expect("cleanup temp db");
    }

    #[test]
    fn migration_failure_maps_to_database_error() {
        let path = temp_db_path();
        let conn = Connection::open(&path).expect("open temp db");
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .expect("pragma");
        conn.execute_batch(SCHEMA_VERSION_BOOTSTRAP)
            .expect("bootstrap");

        let bad_migration = Migration {
            version: 2,
            sql: "THIS IS NOT VALID SQL;",
        };
        let apply_err = apply_migration(&conn, &bad_migration).expect_err("invalid sql");
        let err: crate::error::Error = DatabaseError::Migration {
            version: bad_migration.version,
            message: apply_err.to_string(),
        }
        .into();

        match err {
            crate::error::Error::Database(DatabaseError::Migration { version, message }) => {
                assert_eq!(version, 2);
                assert!(!message.is_empty());
            }
            other => panic!("expected Migration error, got {other:?}"),
        }

        fs::remove_file(path).expect("cleanup temp db");
    }

    #[test]
    fn open_test_db_returns_migrated_db() {
        let (_temp_dir, db) = open_test_db();
        assert_eq!(
            read_schema_version(db.connection()).expect("read version"),
            1
        );
        assert!(table_exists(db.connection(), "users"));
        assert!(table_exists(db.connection(), "bookmarks"));
        assert!(table_exists(db.connection(), "sync_state"));
        assert!(table_exists(db.connection(), "schema_version"));
    }

    #[test]
    fn database_open_invalid_path_uses_open_prefix() {
        let Err(err) = Database::open(Path::new("/nonexistent/no/file/xbook.db")) else {
            panic!("expected open to fail");
        };
        match err {
            crate::error::Error::Database(DatabaseError::Sqlite(ref msg)) => {
                assert!(msg.starts_with("open:"));
                assert!(err.is_fatal());
            }
            other => panic!("expected Sqlite open error, got {other:?}"),
        }
    }

    #[test]
    fn database_migrate_propagates_migration_error() {
        let path = temp_db_path();
        let db = Database::open(&path).expect("open temp db");
        db.connection()
            .execute_batch("PRAGMA foreign_keys = ON;")
            .expect("pragma");
        db.connection()
            .execute_batch(SCHEMA_VERSION_BOOTSTRAP)
            .expect("bootstrap");
        db.connection()
            .execute_batch("CREATE VIEW users AS SELECT 1 AS id;")
            .expect("create conflicting view");

        let err = db.migrate().expect_err("migrate should fail");
        match err {
            crate::error::Error::Database(DatabaseError::Migration { version, message }) => {
                assert_eq!(version, 1);
                assert!(!message.is_empty());
            }
            other => panic!("expected Migration error, got {other:?}"),
        }

        fs::remove_file(path).expect("cleanup temp db");
    }
}
