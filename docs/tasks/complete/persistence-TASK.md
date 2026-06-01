# Task: Persistence Layer (SQLite)

**Crate root:** `/app/xbook` (run all `cargo` commands from here. Paths below are relative to `/app/xbook` unless otherwise noted.)

**Crate name:** `xbook` (see `Cargo.toml`).

**Prerequisite:** Application configuration module complete — see [`config-TASK.md`](config-TASK.md). `Config::database_path()` supplies the DB file location.

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement the full persistence layer in one pass.

---

## 1. High-level requirements

### Goal

Add a `persistence/` module that owns all SQLite access for XBook:

- Opens the database at `Config::database_path()` (callers pass the path; this module does not call `Config::load()`).
- Runs versioned SQL migrations from `migrations/*.sql` (embedded via `include_str!`).
- Exposes a `Database` handle and small repository modules for **users**, **bookmarks**, and **sync_state**.
- Maps failures to existing `DatabaseError` variants (`Sqlite`, `Migration`, `Schema`) via `crate::error::Result<T>`.

Deliver the persistence foundation needed before sync/API work (Phase 2). Record structs live in the persistence modules for now; a separate `domain/` crate layout is deferred.

### Global success criteria (definition of done)

- [ ] All phases complete (leaf checkboxes in §3).
- [ ] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `/app/xbook`.
- [ ] `rusqlite` added with `bundled` feature only (no ORM crates).
- [ ] `migrations/0001_initial.sql` creates `users`, `bookmarks`, and `sync_state` per `Architecture.md` §6.
- [ ] Migration runner is idempotent (second run applies zero pending migrations).
- [ ] `Database::open` maps open failures with `"open:"` prefix (fatal per `error.rs` convention).
- [ ] Bookmark list supports ascending/descending sort by `created_at` (v1 sort requirement).
- [ ] No new `DatabaseError` variants; no `thiserror` / `anyhow`.

### Out of scope

- `domain/` module (record structs stay in `persistence/*` for this task).
- API client, sync coordinator, or background workers.
- Credential file I/O (`storage/credentials.rs`).
- Logging setup.
- TUI integration.
- FTS5 / full-text search.
- Connection pooling or async database access.
- Public transaction API (internal `transaction()` use inside repositories is fine).
- Bookmark folder tables or write/delete bookmark operations.
- Mapping `rusqlite::Error` into new top-level error categories.

### Target layout

```
/app/xbook/
├── Cargo.toml                          # + rusqlite dependency
├── migrations/
│   └── 0001_initial.sql                # initial schema
└── src/
    ├── lib.rs                          # pub mod persistence;
    └── persistence/
        ├── mod.rs                      # module wiring + re-exports
        ├── db.rs                       # Database, migration runner
        ├── users.rs                    # UserRecord, upsert/get
        ├── bookmarks.rs                # BookmarkRecord, upsert/list/get
        └── sync_state.rs               # key/value ops + key constants
```

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 Dependencies

Add to `Cargo.toml`:

```toml
rusqlite = { version = "0.32", features = ["bundled"] }
```

Use the latest compatible `0.32.x` at implementation time. Do **not** enable `chrono` on `rusqlite` for this task — store timestamps as `TEXT` (ISO-8601 strings) matching the schema sketch.

### 2.2 Initial schema (`migrations/0001_initial.sql`)

Per `Architecture.md` §6 (verbatim intent):

```sql
CREATE TABLE users (
    id TEXT PRIMARY KEY,
    username TEXT,
    name TEXT,
    profile_image_url TEXT,
    fetched_at TEXT
);

CREATE TABLE bookmarks (
    tweet_id TEXT PRIMARY KEY,
    text TEXT NOT NULL,
    author_id TEXT NOT NULL REFERENCES users(id),
    created_at TEXT,
    lang TEXT,
    public_metrics TEXT,
    referenced_tweets TEXT,
    entities TEXT,
    raw_json TEXT
);

CREATE TABLE sync_state (
    key TEXT PRIMARY KEY,
    value TEXT
);
```

Notes:

- JSON-ish columns (`public_metrics`, `referenced_tweets`, `entities`, `raw_json`) are opaque `TEXT` blobs; serialization is the caller's responsibility.
- `created_at` is the tweet creation timestamp from the API (`tweet.fields=created_at`); used for list sorting.
- Do **not** create `schema_version` in this file — the migration runner owns that table (§2.3).

### 2.3 Migration runner

**`schema_version` bootstrap** (created by runner, not in `0001_initial.sql`):

```sql
CREATE TABLE IF NOT EXISTS schema_version (
    version INTEGER NOT NULL
);
```

**Migration manifest** in `db.rs`:

```rust
struct Migration {
    version: u32,
    sql: &'static str,
}

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: include_str!("../../migrations/0001_initial.sql"),
}];
```

**`run_migrations(conn: &Connection) -> crate::error::Result<()>`** algorithm:

1. Execute `PRAGMA foreign_keys = ON;`.
2. Ensure `schema_version` table exists (bootstrap SQL above).
3. Read current version: `SELECT version FROM schema_version LIMIT 1`. No row → treat as `0`.
4. For each `Migration` where `migration.version > current`:
   - Begin transaction.
   - Execute `migration.sql` (may contain multiple statements).
   - `DELETE FROM schema_version; INSERT INTO schema_version (version) VALUES (?1);` with `migration.version`.
   - Commit.
   - On failure → `DatabaseError::Migration { version: migration.version, message: err.to_string() }`.
5. If already at latest version → `Ok(())` immediately (idempotent).

Future migrations add `0002_*.sql` entries to `MIGRATIONS` in version order.

### 2.4 `Database` handle (`db.rs`)

```rust
pub struct Database {
    conn: rusqlite::Connection,
}
```

| Method | Behavior |
|--------|----------|
| `open(path: &Path) -> crate::error::Result<Self>` | `Connection::open(path)`; on failure → `DatabaseError::Sqlite(format!("open: {err}"))` |
| `open_and_migrate(path: &Path) -> crate::error::Result<Self>` | `open` then `run_migrations(&conn)` |
| `migrate(&self) -> crate::error::Result<()>` | `run_migrations(&self.conn)` |
| `connection(&self) -> &rusqlite::Connection` | Borrow inner connection for repositories |

Repositories take `&Database` (or `&Connection` via `database.connection()`).

**Operational SQLite errors** (queries, not open):

```rust
.map_err(|e| DatabaseError::Sqlite(e.to_string()))
```

**Schema / constraint violations** (optional, when detecting FK failures on insert):

```rust
DatabaseError::Schema(msg)
```

Prefer `Sqlite` for generic failures; use `Schema` only when asserting a predictable constraint message in tests.

### 2.5 `UserRecord` (`users.rs`)

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRecord {
    pub id: String,
    pub username: Option<String>,
    pub name: Option<String>,
    pub profile_image_url: Option<String>,
    pub fetched_at: Option<String>,
}
```

| Function | Signature | Behavior |
|----------|-----------|----------|
| `upsert_user` | `(&Database, &UserRecord) -> Result<()>` | `INSERT OR REPLACE INTO users (...)` all columns |
| `get_user` | `(&Database, &str) -> Result<Option<UserRecord>>` | `SELECT` by `id`; none → `Ok(None)` |

### 2.6 `BookmarkRecord` and sorting (`bookmarks.rs`)

```rust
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
```

| Function | Signature | Behavior |
|----------|-----------|----------|
| `upsert_bookmark` | `(&Database, &BookmarkRecord) -> Result<()>` | `INSERT OR REPLACE INTO bookmarks (...)` |
| `get_bookmark` | `(&Database, &str) -> Result<Option<BookmarkRecord>>` | By `tweet_id` |
| `list_bookmarks` | `(&Database, BookmarkSortOrder) -> Result<Vec<BookmarkRecord>>` | All rows; `ORDER BY created_at ASC` or `DESC` per enum. SQLite `NULL` ordering is acceptable (document in code comment). |
| `count_bookmarks` | `(&Database) -> Result<u64>` | `SELECT COUNT(*) FROM bookmarks` — test helper |

**FK convention:** `upsert_bookmark` does not auto-insert authors. Callers (and tests) must `upsert_user` for `author_id` first, or expect FK failure.

### 2.7 Sync state (`sync_state.rs`)

**Key constants** (public):

| Constant | Value | Purpose |
|----------|-------|---------|
| `KEY_LAST_SYNC_PAGINATION_TOKEN` | `"last_sync_pagination_token"` | Bookmark pagination cursor |
| `KEY_LAST_SYNC_AT` | `"last_sync_at"` | ISO timestamp of last successful sync |

| Function | Signature | Behavior |
|----------|-----------|----------|
| `get_sync_value` | `(&Database, &str) -> Result<Option<String>>` | `SELECT value FROM sync_state WHERE key = ?1` |
| `set_sync_value` | `(&Database, &str, &str) -> Result<()>` | `INSERT OR REPLACE INTO sync_state (key, value) VALUES (?1, ?2)` |

### 2.8 Module surface (`persistence/mod.rs`)

Re-export at minimum:

- `Database`
- `UserRecord`, `upsert_user`, `get_user`
- `BookmarkRecord`, `BookmarkSortOrder`, `upsert_bookmark`, `get_bookmark`, `list_bookmarks`
- `get_sync_value`, `set_sync_value`, `KEY_LAST_SYNC_PAGINATION_TOKEN`, `KEY_LAST_SYNC_AT`

Keep repository functions as free functions taking `&Database` (not trait objects).

### 2.9 Error mapping summary

| Situation | `DatabaseError` variant |
|-----------|-------------------------|
| `Connection::open` failure | `Sqlite("open: …")` |
| SQL query execution failure | `Sqlite(message)` |
| Migration failure at version N | `Migration { version: N, message }` |
| Predictable constraint violation (tests) | `Schema(message)` (optional) |

Do not add variants. Use `?` with existing `From<DatabaseError> for Error`.

### 2.10 Test helpers

In `db.rs` `#[cfg(test)]`:

```rust
pub(crate) fn open_test_db() -> (tempfile::TempDir, Database)
```

Implementation options (pick one in Phase D; document in handoff):

- **A (preferred):** Add `tempfile` as a **dev-dependency** for isolated DB files.
- **B:** Use `std::env::temp_dir()` + unique filename + manual cleanup (no new dev-dep).

All persistence integration tests should use `open_test_db()` (or `open_and_migrate`) to avoid polluting the real `~/.local/share/xbook/xbook.db`.

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  A[Phase A: Wiring] --> B[Phase B: Migration SQL]
  B --> C[Phase C: Migration runner]
  C --> D[Phase D: Database handle]
  D --> E[Phase E: Users repo]
  D --> F[Phase F: Bookmarks repo]
  D --> G[Phase G: Sync state]
  E --> H[Phase H: Integration gate]
  F --> H
  G --> H
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — Wiring | `A.*` | — | — |
| B — Migration SQL | `B.*` | A | — |
| C — Migration runner | `C.*` | B | — |
| D — Database handle | `D.*` | C | — |
| E — Users repository | `E.*` | D | F, G (after D) |
| F — Bookmarks repository | `F.*` | D, E | G (E before F.2 if FK tests) |
| G — Sync state | `G.*` | D | E, F |
| H — Final verification | `H.*` | E, F, G | — |

**Recommended serial path:** `A → B → C → D → E → F → G → H`.

**Note:** Phase F bookmark upsert tests need at least one user row (Phase E) — run E before F.2+.

---

### Phase A — Crate wiring

**Phase goal:** `persistence` module exists; `rusqlite` linked; project compiles.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | A.1 | Add `rusqlite` to `Cargo.toml` | — |
| [ ] | A.2 | `pub mod persistence;` + `persistence/mod.rs` stub | A.1 |
| [ ] | A.3 | Stub child modules (`db`, `users`, `bookmarks`, `sync_state`) | A.2 |
| [ ] | A.4 | Phase A gate: `cargo build` | A.3 |

#### A.1 — Dependency

- [ ] **Leaf done** — `Cargo.toml` adds `rusqlite` per §2.1; verify: `cargo build` pass.

#### A.2 — Root module

- [ ] **Leaf done** — `lib.rs` adds `pub mod persistence;`; `persistence/mod.rs` has module doc comment (SQLite ownership, migrations, no business logic outside repositories); verify: `cargo build` pass.

#### A.3 — Child module stubs

- [ ] **Leaf done** — `persistence/mod.rs` declares `mod db; mod users; mod bookmarks; mod sync_state;` (empty or doc-only child files); verify: `cargo build` pass.

#### A.4 — Phase A gate

- [ ] **Leaf done** — `cargo build` from `/app/xbook` exits 0.

**Phase A gate:** `cargo build` ✓

---

### Phase B — Migration SQL

**Phase goal:** Initial schema file exists and matches Architecture §6.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | B.1 | Create `migrations/0001_initial.sql` | A |
| [ ] | B.2 | Document migration file in `db.rs` comment (manifest preview) | B.1 |

#### B.1 — Initial schema

- [ ] **Leaf done** — `migrations/0001_initial.sql` contains `users`, `bookmarks`, `sync_state` tables per §2.2; no `schema_version` table; verify: file exists, `cargo build` still passes.

#### B.2 — Manifest comment

- [ ] **Leaf done** — `db.rs` module docs note migration 1 path and version; verify: `cargo build` pass.

**Phase B gate:** SQL file matches §2.2 ✓

---

### Phase C — Migration runner

**Phase goal:** Versioned migrations apply idempotently.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | C.1 | `MIGRATIONS` manifest + `run_migrations` | B |
| [ ] | C.2 | Test: fresh DB reaches version 1 | C.1 |
| [ ] | C.3 | Test: second `migrate()` is no-op | C.2 |

#### C.1 — Runner implementation

- [ ] **Leaf done** — `db.rs` implements `run_migrations` per §2.3 with `MIGRATIONS` including `include_str!("../../migrations/0001_initial.sql")`; verify: `cargo build` pass.

#### C.2 — First migration test

- [ ] **Leaf done** — test opens empty temp DB file, runs `run_migrations`, asserts `schema_version` is `1` and application tables exist (`sqlite_master` query or simple `SELECT COUNT(*) FROM users`); verify: `cargo test` pass.

#### C.3 — Idempotency test

- [ ] **Leaf done** — test calls `run_migrations` twice; assert no error and version still `1`; verify: `cargo test` pass.

**Phase C gate:** migration tests pass ✓

---

### Phase D — Database handle

**Phase goal:** `Database::open` / `open_and_migrate` usable by repositories.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | D.1 | `Database` struct + `open` | C |
| [ ] | D.2 | `migrate` + `open_and_migrate` | D.1 |
| [ ] | D.3 | `open_test_db` test helper | D.2 |
| [ ] | D.4 | Test: `open` failure uses `open:` prefix | D.1 |

#### D.1 — Open

- [ ] **Leaf done** — `Database::open` per §2.4; verify: `cargo build` pass.

#### D.2 — Migrate wiring

- [ ] **Leaf done** — `Database::migrate` and `Database::open_and_migrate`; `connection()` accessor; verify: `cargo build` pass.

#### D.3 — Test helper

- [ ] **Leaf done** — `open_test_db()` per §2.10; verify: `cargo test` pass (smoke test that helper returns migrated DB).

#### D.4 — Open error test

- [ ] **Leaf done** — test `Database::open` on invalid path (e.g. `/nonexistent/no/file/xbook.db` parent missing) returns `Err(Error::Database(DatabaseError::Sqlite(msg)))` with `msg.starts_with("open:")`; verify: `cargo test` pass.

**Phase D gate:** open/migrate tests pass ✓

---

### Phase E — Users repository

**Phase goal:** User records can be stored and retrieved.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | E.1 | `UserRecord` struct | D |
| [ ] | E.2 | `upsert_user`, `get_user` | E.1 |
| [ ] | E.3 | Round-trip test | E.2 |

#### E.1 — Record type

- [ ] **Leaf done** — `UserRecord` per §2.5 in `users.rs`; verify: `cargo build` pass.

#### E.2 — Upsert and get

- [ ] **Leaf done** — `upsert_user`, `get_user` per §2.5; re-export from `mod.rs`; verify: `cargo build` pass.

#### E.3 — Round-trip test

- [ ] **Leaf done** — test inserts user, `get_user` returns equal `UserRecord`; missing id returns `None`; verify: `cargo test` pass.

**Phase E gate:** user round-trip test passes ✓

---

### Phase F — Bookmarks repository

**Phase goal:** Bookmark CRUD/list suitable for offline list + sort.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | F.1 | `BookmarkRecord` + `BookmarkSortOrder` | E |
| [ ] | F.2 | `upsert_bookmark`, `get_bookmark` | F.1 |
| [ ] | F.3 | `list_bookmarks` with sort orders | F.2 |
| [ ] | F.4 | `count_bookmarks` helper | F.2 |
| [ ] | F.5 | Tests: round-trip, sort, FK | F.3 |

#### F.1 — Record types

- [ ] **Leaf done** — `BookmarkRecord` and `BookmarkSortOrder` per §2.6; verify: `cargo build` pass.

#### F.2 — Upsert and get

- [ ] **Leaf done** — `upsert_bookmark`, `get_bookmark`; re-export from `mod.rs`; verify: `cargo build` pass.

#### F.3 — List with sort

- [ ] **Leaf done** — `list_bookmarks(db, order)` with `CreatedAtAsc` / `CreatedAtDesc`; verify: `cargo build` pass.

#### F.4 — Count helper

- [ ] **Leaf done** — `count_bookmarks` per §2.6; verify: `cargo build` pass.

#### F.5 — Bookmark tests

- [ ] **Leaf done** — tests cover:
  - upsert + get round-trip (with `upsert_user` for author first)
  - `list_bookmarks` returns rows in correct order for two bookmarks with different `created_at`
  - `count_bookmarks` matches inserted rows
  - optional: upsert without author → `Err` (FK)
  - verify: `cargo test` pass.

**Phase F gate:** bookmark tests pass ✓

---

### Phase G — Sync state

**Phase goal:** Key/value operational metadata persisted.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | G.1 | Key constants | D |
| [ ] | G.2 | `get_sync_value`, `set_sync_value` | G.1 |
| [ ] | G.3 | Round-trip test | G.2 |

#### G.1 — Constants

- [ ] **Leaf done** — `KEY_LAST_SYNC_PAGINATION_TOKEN`, `KEY_LAST_SYNC_AT` per §2.7; verify: `cargo build` pass.

#### G.2 — Get/set

- [ ] **Leaf done** — `get_sync_value`, `set_sync_value` per §2.7; re-export from `mod.rs`; verify: `cargo build` pass.

#### G.3 — Round-trip test

- [ ] **Leaf done** — test sets and gets both keys; missing key returns `None`; verify: `cargo test` pass.

**Phase G gate:** sync_state tests pass ✓

---

### Phase H — Integration gate

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | H.1 | Confirm required tests exist | E, F, G |
| [ ] | H.2 | Full toolchain check | H.1 |

#### H.1 — Test inventory

Required tests (may already exist from earlier phases):

- [ ] Migration: fresh DB → version 1
- [ ] Migration: idempotent second run
- [ ] `open_test_db` smoke
- [ ] Open failure `open:` prefix
- [ ] User upsert/get round-trip
- [ ] Bookmark upsert/get round-trip
- [ ] Bookmark list sort asc/desc
- [ ] Bookmark count
- [ ] Sync state set/get + missing key

#### H.2 — Final verification

- [ ] **Leaf done** — run from `/app/xbook`:

```bash
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```

**Phase H gate:** all four commands exit 0 ✓

---

## 4. Agent prompt template (per leaf subtask)

Copy into a new session. Replace `{ID}`, `{TITLE}`, and the scope lines.

```markdown
## Subtask {ID}: {TITLE}

**Crate root:** /app/xbook
**Prerequisite:** {list completed IDs, e.g. "A.1–A.4, B.1"}

### Scope (strict)
- Modify ONLY: {file list}
- Read ONLY: persistence-TASK.md §2.{n} and §3.{phase} for {ID}
- Do NOT: {explicit exclusions for this leaf}

### Instructions
1. Implement exactly what §3.{ID} describes.
2. Run: `cd /app/xbook && cargo fmt && cargo build` (and `cargo test` if the leaf adds tests).
3. Stop. Report: files changed, command output, and any spec ambiguity.

### Acceptance
{paste acceptance from §3 leaf}
```

---

## 5. Session handoff

After each leaf, append to your external notes (or PR description):

```markdown
### Completed: {ID} — {TITLE}
- Files: ...
- Tests added: yes/no
- Verify: `cargo build` / `cargo test` — pass/fail
- Next: {next ID}
- Notes for next agent: ...
```

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full persistence-TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Same test failing ≥3 times | Stop; report failing test name and last `cargo test` output; do not rewrite entire `persistence/`. |
| Agent adds Diesel/SQLx/ORM | Remove; use `rusqlite` only per §2.1. |
| Agent puts `schema_version` in `0001_initial.sql` | Move bootstrap to runner only (§2.3). |
| Tests write to real `~/.local/share/xbook/xbook.db` | Use `open_test_db()` temp files only. |
| FK errors in bookmark tests | Ensure `upsert_user` runs before `upsert_bookmark`. |
| Context feels full | End session; hand off with §5 template; next agent takes one new leaf only. |

---

## 7. Mapping to Architecture.md Phase 0

| Architecture item | This task |
|-------------------|-----------|
| `persistence/db.rs` — connection, migration runner | Full delivery |
| `persistence/bookmarks.rs` | Full delivery (read path) |
| `persistence/users.rs` | Full delivery |
| `persistence/sync_state.rs` | Full delivery |
| `domain/*` | Deferred (record structs in persistence for now) |
| Logging | Deferred |
| Credential storage (`storage/credentials.rs`) | Deferred |
| Sync coordinator / API client | Deferred (Phase 2) |

**Next task after this doc:** `storage/credentials.rs` (secure credential file) or logging setup — both are Phase 0 items that can proceed in parallel once persistence lands.

---

## 8. Quick reference — verification commands

```bash
cd /app/xbook
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```