# Task: Sync Engine (API → SQLite)

**Crate root:** `/app/xbook` (run all `cargo` commands from here. Paths below are relative to `/app/xbook` unless otherwise noted.)

**Crate name:** `xbook` (see `Cargo.toml`).

**Prerequisite:** Application configuration complete — see [`config-TASK.md`](config-TASK.md). Credential storage complete — see [`credentials-TASK.md`](credentials-TASK.md). Authentication core complete — see [`auth-TASK.md`](auth-TASK.md). Persistence layer complete — see [`persistence-TASK.md`](persistence-TASK.md). X API client complete — see [`api-TASK.md`](api-TASK.md). Architecture: [`Architecture.md`](../Architecture.md) §7.2, §9 Phase 2. API reference: [`X-Bookmarks-API-Reference.md`](../X-Bookmarks-API-Reference.md).

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement the full `sync/` module in one pass.

---

## 1. High-level requirements

### Goal

Add a `sync/` module that orchestrates authenticated bookmark fetches and SQLite persistence for XBook:

- Maps `api/` response types to `persistence/` records (including per-tweet `raw_json`).
- Implements **incremental sync** via newest-first pagination with early-stop on fully-known pages (no server-side delta API exists).
- Implements **full sync** (initial load, `--full`, or resume after interruption) with pagination-cursor persistence.
- Applies rate-limit backoff around page fetches (caller-side sleep; API client still does not retry).
- Exposes a headless `xbook sync` CLI command.
- Provides a `SyncCoordinator` with `std::sync::mpsc` channels for Phase 3 TUI integration.

Deliver the **headless, testable** vertical slice per `Architecture.md` §9 Phase 2 (sync portion): valid credentials → `get_me` → sync bookmarks → rows in SQLite → `sync_state` updated. The TUI reads from the DB; it does not call the API directly.

`SyncEngine` receives an open `Database`, an `XApiClient`, and the authenticated user ID. Callers obtain tokens via `AuthService::ensure_valid_credentials()` and open the DB via `Database::open_and_migrate(config.database_path())`; the sync module does **not** call `Config::load()` internally except from CLI wiring in `main.rs`.

### Incremental sync strategy (summary)

The X bookmarks API returns results **newest bookmark first** and provides no `since` filter or `bookmarked_at` field. Incremental sync therefore means:

1. Always start at **page 1** (no `pagination_token`).
2. Upsert each page's authors and tweets.
3. **Stop** when an entire page consists of tweet IDs already in SQLite (all-known page).
4. On success, update `KEY_LAST_SYNC_AT` and clear `KEY_LAST_SYNC_PAGINATION_TOKEN`.

`KEY_LAST_SYNC_PAGINATION_TOKEN` is used only to **resume interrupted full syncs**, not as the entry point for incremental runs.

See §2.5 for the full algorithm, edge cases, and v1 limitations (no unbookmark detection).

### Global success criteria (definition of done)

- [ ] All phases complete (leaf checkboxes in §3).
- [ ] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `/app/xbook`.
- [ ] `src/sync/` and updated `src/lib.rs` match the layout in §1.
- [ ] `sync/mapper.rs` converts `ApiTweet` / `ApiAuthor` / `ApiUser` → `BookmarkRecord` / `UserRecord`.
- [ ] `sync/incremental.rs` implements mode resolution, page-known stats, and early-stop.
- [ ] `sync/engine.rs` runs full, full-resume, and incremental sync; updates `sync_state` on success.
- [ ] `sync/backoff.rs` retries page fetches on `ApiError::RateLimited` with bounded sleeps.
- [ ] `xbook sync` and `xbook sync --full` work headlessly from `main.rs`.
- [ ] `sync/coordinator.rs` runs sync on a background thread and reports `SyncEvent` over `mpsc`.
- [ ] All sync tests use `tiny_http` mocks and in-memory/temp SQLite — no real network, no real credentials file.
- [ ] No `reqwest`, `tokio`, `clap`, or third-party channel crates.

### Out of scope

- TUI / `ratatui` integration (Phase 3).
- `app.rs` top-level orchestrator (Phase 3).
- Bookmark folder endpoints.
- Bookmark create/delete and **unbookmark detection** (removed bookmarks stay in SQLite until a future reconcile pass).
- FTS5 / search.
- Async runtime.
- Automatic retry for transport errors (only rate-limit backoff in this task).
- Phase 5 overlap buffer (requiring N consecutive all-known pages before stop).
- Purging SQLite data on account switch (warn and continue; see §2.5).
- Logging crate setup (use `println!` / `eprintln!` in CLI only).
- New SQLite tables or migrations beyond optional small `persistence` helper functions.
- `domain/` crate split (`SyncResult` lives in `sync/types.rs` for now).

### Target layout

```
/app/xbook/
└── src/
    ├── lib.rs                          # pub mod sync;
    ├── main.rs                         # + `sync` subcommands (Phase H)
    ├── error.rs                        # + SyncError variant on Error (Phase B)
    └── sync/
        ├── mod.rs                      # module wiring + re-exports
        ├── types.rs                    # SyncMode, SyncResult, SyncStats, PageKnownStats
        ├── mapper.rs                   # API → persistence record mapping
        ├── incremental.rs              # mode resolution, early-stop helpers
        ├── backoff.rs                  # rate-limit sleep + retry wrapper
        ├── engine.rs                   # SyncEngine: full / resume / incremental
        └── coordinator.rs              # background thread + mpsc channels
```

**Persistence extensions** (small helpers only — no schema change):

```
/app/xbook/src/persistence/
    ├── bookmarks.rs                    # + bookmark_exists (Phase D)
    └── sync_state.rs                   # + delete_sync_value, KEY_AUTHENTICATED_USER_ID (Phase F)
```

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 Dependencies

No new runtime dependencies. Reuse existing: `ureq` (via `api/`), `rusqlite`, `serde`/`serde_json`, `chrono`.

`tiny_http` is already a dev-dependency. Reuse `api::test_support` patterns for mock servers.

Do **not** add `crossbeam-channel`, `tokio`, or `clap`.

### 2.2 `SyncError` (`error.rs`)

Add a minimal sync-specific error category:

```rust
/// Bookmark sync orchestration failures (distinct from API/DB transport).
#[derive(Debug)]
pub enum SyncError {
    /// Authenticated user id is empty after trimming.
    MissingUserId,
    /// Operation was cancelled (coordinator shutdown).
    Cancelled,
    Other(String),
}
```

| Situation | Variant |
|-----------|---------|
| `user_id` empty | `MissingUserId` |
| Coordinator received `SyncCommand::Shutdown` mid-run | `Cancelled` |
| Unclassified | `Other` |

**`Display`:**

- `MissingUserId` → `"sync error: missing user id"`
- `Cancelled` → `"sync cancelled"`
- `Other(msg)` → `"sync error: {msg}"`

Add `Error::Sync(SyncError)` to the top-level `Error` enum. Update `Display`, `source`, `user_message`, `needs_reauth`, and `is_fatal`:

| Method | `Error::Sync` behavior |
|--------|------------------------|
| `user_message()` | `"An internal error occurred."` (same as Auth/Api for v1) |
| `needs_reauth()` | `false` |
| `is_fatal()` | `false` |

Add `From<SyncError> for Error`.

### 2.3 Sync domain types (`sync/types.rs`)

```rust
/// How the engine walks the bookmarks API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncMode {
    /// Paginate from page 1 until `next_token` is absent (initial or `--full`).
    Full,
    /// Resume an interrupted full sync using `KEY_LAST_SYNC_PAGINATION_TOKEN`.
    FullResume,
    /// Fetch from page 1; stop on first all-known page (default).
    Incremental,
}

/// Per-page classification for incremental early-stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PageKnownStats {
    pub total: usize,
    pub known: usize,
    pub new: usize,
}

/// Outcome of a completed or partially completed sync run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncResult {
    pub mode: SyncMode,
    pub pages_fetched: usize,
    pub tweets_upserted: usize,
    pub tweets_new: usize,
    /// `true` when incremental mode stopped before exhausting pagination.
    pub stopped_early: bool,
    /// `true` when the run finished its mode-specific termination condition.
    pub completed: bool,
}
```

**Invariants:**

- `tweets_new <= tweets_upserted`.
- `stopped_early` is `true` only for `SyncMode::Incremental` when termination was all-known page.
- `completed` is `false` when rate-limit retries are exhausted mid-run or coordinator cancelled.

### 2.4 API → persistence mapping (`sync/mapper.rs`)

```rust
use chrono::Utc;

/// Maps `ApiUser` (authenticated account) to `UserRecord` with `fetched_at` set to now (RFC3339).
pub fn api_user_to_record(user: &ApiUser) -> UserRecord;

/// Maps expanded bookmark author to `UserRecord` with `fetched_at` set to now.
pub fn api_author_to_record(author: &ApiAuthor) -> UserRecord;

/// Maps one bookmark tweet to `BookmarkRecord`, serializing the tweet as `raw_json`.
pub fn api_tweet_to_bookmark(tweet: &ApiTweet) -> Result<BookmarkRecord>;
```

**`api_tweet_to_bookmark` field mapping:**

| `BookmarkRecord` | Source |
|----------------|--------|
| `tweet_id` | `tweet.id` |
| `text` | `tweet.text` |
| `author_id` | `tweet.author_id` |
| `created_at` | `tweet.created_at` |
| `lang` | `tweet.lang` |
| `public_metrics` | `serde_json::to_string` of `tweet.public_metrics` when `Some`, else `None` |
| `referenced_tweets` | same pattern for `referenced_tweets` |
| `entities` | same pattern for `entities` |
| `raw_json` | `serde_json::to_string(tweet)` — always `Some` on success |

**Errors:** JSON serialization failure → `ApiError::Json` with endpoint `"sync/mapper"` or `SyncError::Other` — pick one and document in code; prefer `SyncError::Other("serialize tweet: …")`.

**Page persistence helper:**

```rust
/// Upserts all authors then all tweets from one `BookmarkPage`.
/// Returns `(upserted_count, new_count)`.
pub fn persist_bookmark_page(
    db: &Database,
    page: &BookmarkPage,
) -> Result<(usize, usize)>;
```

**Order:** upsert each author in `page.authors` first (FK), then each tweet in `page.tweets`. A tweet counts as **new** when `!bookmark_exists(db, &tweet.id)?` **before** upsert.

### 2.5 Incremental sync algorithm (`sync/incremental.rs`)

#### Mode resolution

```rust
/// Chooses sync mode from DB state and CLI intent.
///
/// - `force_full: true` → `SyncMode::Full` (ignores resume token).
/// - Else if `KEY_LAST_SYNC_PAGINATION_TOKEN` is non-empty → `SyncMode::FullResume`.
/// - Else if `count_bookmarks(db) == 0` → `SyncMode::Full`.
/// - Else → `SyncMode::Incremental`.
pub fn resolve_sync_mode(db: &Database, force_full: bool) -> Result<SyncMode>;
```

#### Page-known stats and early stop

```rust
/// Classifies tweets on one page against existing DB rows.
pub fn page_known_stats(db: &Database, tweets: &[ApiTweet]) -> Result<PageKnownStats>;

/// Returns `true` when `stats.total > 0` and every tweet on the page already exists.
pub fn should_stop_incremental(stats: &PageKnownStats) -> bool;
```

**Incremental loop (conceptual):**

```
request ← BookmarkRequest::default()   // page 1, no token
loop:
    page ← get_bookmarks_page(client, user_id, &request)  // via backoff wrapper
    (upserted, new) ← persist_bookmark_page(db, &page)
    stats ← page_known_stats(db, &page.tweets)   // or use new_count from persist
    if should_stop_incremental(&stats): break
    if page.next_token is None/empty: break
    request.pagination_token ← page.next_token
on success:
    delete_sync_value(KEY_LAST_SYNC_PAGINATION_TOKEN)
    set_sync_value(KEY_LAST_SYNC_AT, now_rfc3339)
    set_sync_value(KEY_AUTHENTICATED_USER_ID, user_id)
```

**Full sync loop:**

```
token ← get_sync_value(KEY_LAST_SYNC_PAGINATION_TOKEN) if mode == FullResume else None
request.pagination_token ← token
loop:
    page ← get_bookmarks_page(...)
    persist_bookmark_page(...)
    if let Some(next) = page.next_token:
        set_sync_value(KEY_LAST_SYNC_PAGINATION_TOKEN, next)   // resume checkpoint
    else:
        delete_sync_value(KEY_LAST_SYNC_PAGINATION_TOKEN)
        break
on success:
    delete_sync_value(KEY_LAST_SYNC_PAGINATION_TOKEN)  // idempotent
    set_sync_value(KEY_LAST_SYNC_AT, ...)
    set_sync_value(KEY_AUTHENTICATED_USER_ID, ...)
```

**v1 limitations (document in module comment, do not fix in this task):**

- **No unbookmark detection.** Bookmarks removed on X remain in SQLite.
- **Account switch.** If `KEY_AUTHENTICATED_USER_ID` differs from current `get_me().id`, update the key and continue; stale rows from a prior account may remain.
- **Ordering quirks.** Single all-known page stops immediately; Phase 5 may require two consecutive all-known pages.

### 2.6 Persistence helpers

#### `persistence/bookmarks.rs`

```rust
/// Returns `true` when a bookmark row exists for `tweet_id`.
pub fn bookmark_exists(db: &Database, tweet_id: &str) -> Result<bool>;
```

Implementation: `SELECT 1 FROM bookmarks WHERE tweet_id = ?1` with `.optional()`.

#### `persistence/sync_state.rs`

```rust
/// Authenticated X user id from the last successful sync.
pub const KEY_AUTHENTICATED_USER_ID: &str = "authenticated_user_id";

/// Removes a sync state row by `key` (no error when missing).
pub fn delete_sync_value(db: &Database, key: &str) -> Result<()>;
```

Re-export `KEY_AUTHENTICATED_USER_ID` from `persistence/mod.rs`.

### 2.7 Rate-limit backoff (`sync/backoff.rs`)

```rust
/// Fetches one bookmarks page, retrying on [`ApiError::RateLimited`] up to `max_retries`.
///
/// Sleep duration:
/// 1. `retry_after_secs` from the error when present.
/// 2. Else `reset_at` from error minus now when computable.
/// 3. Else exponential backoff starting at `2` seconds, cap `120` seconds.
///
/// Does not retry other error variants. Does not retry on 401 (propagate for re-auth).
pub fn get_bookmarks_page_with_backoff(
    client: &XApiClient,
    user_id: &str,
    request: &BookmarkRequest,
    max_retries: u32,
) -> Result<BookmarkPage>;
```

**Test strategy:** inject a `sleep_fn` or use `max_retries: 0` in tests that expect immediate failure; for retry tests, use a callback mock that returns 429 once then 200 (no real sleep — pass `max_retries` and mock sequence; optional `#[cfg(test)]` sleep override).

**v1 default:** `max_retries: 5` in `SyncEngine`.

### 2.8 Sync engine (`sync/engine.rs`)

```rust
pub struct SyncEngine<'a> {
    db: &'a Database,
    client: &'a XApiClient,
    user_id: &'a str,
}

impl<'a> SyncEngine<'a> {
    pub fn new(db: &'a Database, client: &'a XApiClient, user_id: &'a str) -> Self;

    /// Runs sync in the resolved or forced mode.
    pub fn run(&self, mode: SyncMode) -> Result<SyncResult>;

    /// Convenience: `resolve_sync_mode` then `run`.
    pub fn run_auto(&self, force_full: bool) -> Result<SyncResult>;
}
```

**`run` behavior:**

| Mode | Pagination start | Stop condition | `stopped_early` | `completed` |
|------|------------------|----------------|-------------------|-------------|
| `Full` | Page 1 | No `next_token` | `false` | `true` unless rate-limit exhaustion |
| `FullResume` | Stored token | No `next_token` | `false` | `true` unless rate-limit exhaustion |
| `Incremental` | Page 1 | All-known page or no `next_token` | `true` on all-known | `true` unless rate-limit exhaustion |

On any `Err` after partial progress: **leave DB rows already upserted**; **keep** `KEY_LAST_SYNC_PAGINATION_TOKEN` if set during full sync (resume next run).

Reject empty `user_id` with `SyncError::MissingUserId`.

Also upsert authenticated `ApiUser` to `users` at start of every run (caller passes user from `get_me`, or engine accepts `&ApiUser` — prefer `SyncEngine::run_with_user(&self, user: &ApiUser, mode)` to avoid duplicate `get_me` in CLI).

**Preferred signature:**

```rust
pub fn run_with_user(&self, user: &ApiUser, mode: SyncMode) -> Result<SyncResult>;
pub fn run_auto_with_user(&self, user: &ApiUser, force_full: bool) -> Result<SyncResult>;
```

Uses `user.id` as `user_id`; upserts `api_user_to_record(user)` before pagination.

### 2.9 Coordinator (`sync/coordinator.rs`)

Uses **`std::sync::mpsc`** only.

```rust
pub enum SyncCommand {
    /// Run sync; `force_full` maps to `resolve_sync_mode(..., true)`.
    Run { force_full: bool },
    Shutdown,
}

pub enum SyncEvent {
    Started { mode: SyncMode },
    Progress {
        pages_fetched: usize,
        tweets_new: usize,
    },
    Completed(SyncResult),
    Failed(Error),
}

pub struct SyncCoordinator {
    command_tx: mpsc::Sender<SyncCommand>,
    event_rx: mpsc::Receiver<SyncEvent>,
    // join handle for worker thread
}

impl SyncCoordinator {
    /// Spawns worker thread. Caller provides `db_path`, access token, and `ApiUser` id
    /// OR spawns with closures/factory — see implementation note below.
    pub fn start(
        db: Arc<Mutex<Database>>,
        client: XApiClient,
        user: ApiUser,
    ) -> Self;

    pub fn command_sender(&self) -> mpsc::Sender<SyncCommand>;
    pub fn take_event_receiver(&mut self) -> mpsc::Receiver<SyncEvent>;

    /// Sends Shutdown and joins worker (blocking).
    pub fn shutdown(self) -> Result<()>;
}
```

**Threading note:** `rusqlite::Connection` is not `Send`. Wrap `Database` in `Arc<Mutex<Database>>`; worker locks mutex per page persist. `XApiClient` is moved into the worker thread (clone token string internally if needed).

**Worker loop:**

```
while recv(command_rx):
    Run { force_full } → emit Started → run SyncEngine::run_auto_with_user → emit Progress per page → emit Completed
    Shutdown → break
```

Emit `Progress` after each page. On error, emit `Failed` and continue listening (do not exit thread until `Shutdown`).

**Tests:** use `mpsc` channels; mock API with `tiny_http`; in-memory DB; send `Run`, assert `Completed` event.

### 2.10 Headless CLI (`main.rs`)

Add subcommands:

```
xbook sync            # auto mode (incremental or resume/full per resolve_sync_mode)
xbook sync --full     # force SyncMode::Full (clears resume semantics via force_full)
```

**Flow:**

1. `Config::load()`, `AuthService::ensure_valid_credentials()`.
2. `Database::open_and_migrate(config.database_path())`.
3. `XApiClient::new(creds.access_token)`, `get_me(&client)`.
4. `SyncEngine::new(&db, &client, &user.id).run_auto_with_user(&user, force_full)`.
5. Print summary:

```
sync mode: incremental
pages: 2
tweets upserted: 105
tweets new: 3
stopped early: true
completed: true
db bookmarks: 2403
last sync at: 2026-06-20T14:30:00Z
```

Read `count_bookmarks` and `get_sync_value(KEY_LAST_SYNC_AT)` for the last two lines.

Update `print_usage()`:

```
xbook sync [--full]
```

**Do not** trigger sync from `auth` completion in this task (optional follow-up in Phase 3). Keep auth and sync CLI separate.

### 2.11 Module surface (`sync/mod.rs`)

Re-export at minimum:

- `SyncMode`, `SyncResult`, `PageKnownStats`
- `SyncEngine`
- `resolve_sync_mode`, `should_stop_incremental`
- `SyncCoordinator`, `SyncCommand`, `SyncEvent`

Keep `mapper` and `backoff` private unless tests need `pub(crate)`.

### 2.12 Test fixtures

- Reuse bookmark page JSON from `api/bookmarks.rs` tests (`SAMPLE_BOOKMARK_PAGE_JSON`, `PAGE_ONE_WITH_NEXT_TOKEN_JSON`, etc.) — duplicate minimal fixtures into `sync/` tests or use `pub(crate)` test helpers from `api/bookmarks.rs` if already exposed.
- Use `persistence::db::open_test_db()` for all DB tests.
- Seed known bookmarks with `upsert_user` + `upsert_bookmark` before incremental early-stop tests.

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  A[Phase A: Wiring] --> B[Phase B: SyncError]
  B --> C[Phase C: Mapper]
  C --> D[Phase D: bookmark_exists]
  D --> E[Phase E: Incremental logic]
  E --> F[Phase F: sync_state helpers]
  F --> G[Phase G: Backoff]
  G --> H[Phase H: SyncEngine]
  H --> I[Phase I: Headless CLI]
  I --> J[Phase J: Coordinator]
  J --> K[Phase K: Integration gate]
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — Crate wiring | `A.*` | — | — |
| B — SyncError | `B.*` | A | — |
| C — API→DB mapper | `C.*` | B | — |
| D — bookmark_exists | `D.*` | C | — |
| E — Incremental logic | `E.*` | D | — |
| F — sync_state helpers | `F.*` | E | — |
| G — Rate-limit backoff | `G.*` | F | — |
| H — SyncEngine | `H.*` | G | — |
| I — Headless CLI | `I.*` | H | — |
| J — Coordinator | `J.*` | H | — |
| K — Integration gate | `K.*` | I, J | — |

**Recommended serial path:** `A → B → C → D → E → F → G → H → I → J → K`.

**Note:** Phase J depends on H but not I; I and J can run in parallel after H.

---

### Phase A — Crate wiring

**Phase goal:** `sync` module exists; project compiles.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | A.1 | `pub mod sync;` + `sync/mod.rs` stub | — |
| [ ] | A.2 | Stub child modules | A.1 |
| [ ] | A.3 | Phase A gate: `cargo build` | A.2 |

#### A.1 — Declare module

- [ ] **Leaf done** — `xbook/src/lib.rs` adds `pub mod sync;`; `sync/mod.rs` declares submodules with module doc comment (orchestrates API fetch + SQLite writes, headless-first); verify: `cargo build` pass.

#### A.2 — Placeholder submodules

- [ ] **Leaf done** — `sync/types.rs`, `sync/mapper.rs`, `sync/incremental.rs`, `sync/backoff.rs`, `sync/engine.rs`, `sync/coordinator.rs` exist with brief module doc comments; verify: `cargo build` pass.

#### A.3 — Phase A gate

- [ ] **Leaf done** — `cargo build` from `/app/xbook` exits 0.

**Phase A gate:** `cargo build` ✓

---

### Phase B — SyncError

**Phase goal:** Sync failures have a typed error category on `Error`.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | B.1 | `SyncError` variants + `Error::Sync` | A |
| [ ] | B.2 | `Display`, trait updates, tests | B.1 |

#### B.1 — Variants

- [ ] **Leaf done** — `error.rs` adds `SyncError` and `Error::Sync` per §2.2; verify: `cargo build` pass.

#### B.2 — Display and tests

- [ ] **Leaf done** — `Display` per §2.2; update `user_message`, `needs_reauth`, `is_fatal` for `Error::Sync`; add tests for display + behavior matrix; verify: `cargo test` pass.

**Phase B gate:** SyncError tests pass ✓

---

### Phase C — API→DB mapper

**Phase goal:** API types map to persistence records with `raw_json`.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | C.1 | `api_user_to_record`, `api_author_to_record`, `api_tweet_to_bookmark` | B |
| [ ] | C.2 | Mapper unit tests | C.1 |
| [ ] | C.3 | `persist_bookmark_page` | C.2 |

#### C.1 — Record mappers

- [ ] **Leaf done** — `sync/mapper.rs` implements §2.4 single-record mappers; verify: `cargo build` pass.

#### C.2 — Mapper tests

- [ ] **Leaf done** — tests assert field mapping and `raw_json` round-trip for sample `ApiTweet`; verify: `cargo test` pass.

#### C.3 — Page persist

- [ ] **Leaf done** — `persist_bookmark_page` upserts authors then tweets; returns `(upserted, new)`; temporarily use `get_bookmark` for existence check until Phase D; verify: `cargo test` pass with `open_test_db`.

**Phase C gate:** mapper tests pass ✓

---

### Phase D — bookmark_exists

**Phase goal:** O(1) existence check supports incremental stats.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | D.1 | `bookmark_exists` in `persistence/bookmarks.rs` | C |
| [ ] | D.2 | Re-export + refactor mapper to use it | D.1 |

#### D.1 — Existence helper

- [ ] **Leaf done** — `bookmark_exists` per §2.6; tests for present/missing; verify: `cargo test` pass.

#### D.2 — Mapper integration

- [ ] **Leaf done** — `persist_bookmark_page` uses `bookmark_exists` for `new` count; re-export from `persistence/mod.rs` if needed; verify: `cargo test` pass.

**Phase D gate:** bookmark_exists + persist tests pass ✓

---

### Phase E — Incremental logic

**Phase goal:** Mode resolution and early-stop helpers work in isolation.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | E.1 | `SyncMode`, `SyncResult`, `PageKnownStats` in `types.rs` | D |
| [ ] | E.2 | `resolve_sync_mode` | E.1 |
| [ ] | E.3 | `page_known_stats`, `should_stop_incremental` | E.2 |
| [ ] | E.4 | Incremental helper tests | E.3 |

#### E.1 — Domain types

- [ ] **Leaf done** — `sync/types.rs` per §2.3; re-export from `mod.rs`; verify: `cargo build` pass.

#### E.2 — Mode resolution

- [ ] **Leaf done** — `sync/incremental.rs::resolve_sync_mode` per §2.5; tests: empty DB → Full, non-empty → Incremental, token present → FullResume, `force_full` → Full; verify: `cargo test` pass.

#### E.3 — Early-stop helpers

- [ ] **Leaf done** — `page_known_stats`, `should_stop_incremental` per §2.5; verify: `cargo build` pass.

#### E.4 — Early-stop tests

- [ ] **Leaf done** — seed DB with tweet ids; assert stats and `should_stop_incremental` true/false cases; verify: `cargo test` pass.

**Phase E gate:** incremental logic tests pass ✓

---

### Phase F — sync_state helpers

**Phase goal:** Authenticated user key and token deletion support engine checkpoints.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | F.1 | `KEY_AUTHENTICATED_USER_ID`, `delete_sync_value` | E |
| [ ] | F.2 | Tests + re-exports | F.1 |

#### F.1 — Helpers

- [ ] **Leaf done** — `sync_state.rs` per §2.6; verify: `cargo build` pass.

#### F.2 — Tests

- [ ] **Leaf done** — `delete_sync_value` removes row; missing key is ok; re-export `KEY_AUTHENTICATED_USER_ID`; verify: `cargo test` pass.

**Phase F gate:** sync_state helper tests pass ✓

---

### Phase G — Rate-limit backoff

**Phase goal:** Page fetch retries on 429 with bounded sleep.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | G.1 | `get_bookmarks_page_with_backoff` | F |
| [ ] | G.2 | Mock tests: 429 then 200; exhausted retries | G.1 |

#### G.1 — Backoff wrapper

- [ ] **Leaf done** — `sync/backoff.rs` per §2.7; verify: `cargo build` pass.

#### G.2 — Backoff tests

- [ ] **Leaf done** — `tiny_http` mock returns 429 once then 200; assert single retry success; assert max retries exceeded returns `RateLimited`; verify: `cargo test` pass.

**Phase G gate:** backoff tests pass ✓

---

### Phase H — SyncEngine

**Phase goal:** Full, resume, and incremental sync write to SQLite and update `sync_state`.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | H.1 | `SyncEngine` struct + `run_with_user` incremental path | G |
| [ ] | H.2 | Full + FullResume paths with token checkpoint | H.1 |
| [ ] | H.3 | `run_auto_with_user` + sync_state success updates | H.2 |
| [ ] | H.4 | Engine integration tests (mock API + temp DB) | H.3 |

#### H.1 — Incremental engine path

- [ ] **Leaf done** — `sync/engine.rs` implements incremental loop per §2.5–§2.8 using `get_bookmarks_page_with_backoff` + `persist_bookmark_page`; verify: `cargo build` pass.

#### H.2 — Full sync paths

- [ ] **Leaf done** — `SyncMode::Full` and `FullResume` per §2.5; saves/clears `KEY_LAST_SYNC_PAGINATION_TOKEN` per page; verify: `cargo build` pass.

#### H.3 — Auto mode + metadata

- [ ] **Leaf done** — `run_auto_with_user` calls `resolve_sync_mode`; on success sets `KEY_LAST_SYNC_AT` and `KEY_AUTHENTICATED_USER_ID`; upserts authenticated user at start; verify: `cargo build` pass.

#### H.4 — Engine tests

- [ ] **Leaf done** — mock two-page full sync persists rows; incremental test stops early when page 2 is all-known (seed page 2 ids); FullResume test resumes from stored token; verify: `cargo test` pass.

**Phase H gate:** engine integration tests pass ✓

---

### Phase I — Headless CLI

**Phase goal:** `xbook sync` runs engine from the binary.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | I.1 | `run_sync` + usage string | H |
| [ ] | I.2 | Summary output | I.1 |
| [ ] | I.3 | CLI dispatch tests (optional argv helper) | I.2 |

#### I.1 — Subcommand wiring

- [ ] **Leaf done** — `main.rs` adds `sync` and `sync --full` dispatch per §2.10; verify: `cargo build` pass.

#### I.2 — Summary output

- [ ] **Leaf done** — prints `SyncResult` fields + `count_bookmarks` + `KEY_LAST_SYNC_AT`; verify: `cargo build` pass.

#### I.3 — CLI tests

- [ ] **Leaf done** — unit test for argv parsing helper (`parse_sync_args` or similar) if extracted; OR document manual smoke only; verify: `cargo test` pass if tests added.

**Phase I gate:** `cargo build` ✓

---

### Phase J — Coordinator

**Phase goal:** Background thread + `mpsc` channels deliver sync events.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | J.1 | `SyncCommand`, `SyncEvent`, channel setup | H |
| [ ] | J.2 | Worker thread runs `SyncEngine` | J.1 |
| [ ] | J.3 | `Shutdown` + graceful join | J.2 |
| [ ] | J.4 | Coordinator tests | J.3 |

#### J.1 — Types and channels

- [ ] **Leaf done** — `sync/coordinator.rs` defines §2.9 enums; verify: `cargo build` pass.

#### J.2 — Worker loop

- [ ] **Leaf done** — `SyncCoordinator::start` spawns thread with `Arc<Mutex<Database>>`; `Run` emits `Started`, per-page `Progress`, `Completed`; verify: `cargo build` pass.

#### J.3 — Shutdown

- [ ] **Leaf done** — `Shutdown` stops thread; `shutdown()` joins handle; verify: `cargo build` pass.

#### J.4 — Coordinator tests

- [ ] **Leaf done** — mock API + temp DB; send `Run`, receive `Completed` with expected counts; verify: `cargo test` pass.

**Phase J gate:** coordinator tests pass ✓

---

### Phase K — Integration gate

**Phase goal:** Full toolchain green; manual smoke documented.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | K.1 | `cargo fmt && cargo build && cargo test && cargo clippy --all-targets` | I, J |
| [ ] | K.2 | Re-export audit in `sync/mod.rs` | K.1 |
| [ ] | K.3 | Manual smoke (operator) | K.2 |

#### K.1 — Toolchain

- [ ] **Leaf done** — all four commands exit 0 from `/app/xbook`.

#### K.2 — Public API audit

- [ ] **Leaf done** — `sync/mod.rs` re-exports match §2.11; no unintended `pub` on internal modules; verify: `cargo doc --no-deps` optional.

#### K.3 — Manual smoke

- [ ] **Leaf done** — with real credentials and `bookmark.read` scope:

```bash
cargo run -- api bookmarks          # note live count (optional baseline)
cargo run -- sync --full            # first run or forced full import
cargo run -- sync                   # incremental; expect stopped_early: true when caught up
```

Confirm DB bookmark count increases on first `--full`, second `sync` reports low `tweets new`. Document pass/fail in handoff.

**Phase K gate:** all four toolchain commands exit 0 ✓

---

## 4. Agent prompt template (per leaf subtask)

Copy into a new session. Replace `{ID}`, `{TITLE}`, and the scope lines.

```markdown
## Subtask {ID}: {TITLE}

**Crate root:** /app/xbook
**Prerequisite:** {list completed IDs, e.g. "A.1–A.3, B.1"}

### Scope (strict)
- Modify ONLY: {file list}
- Read ONLY: sync-TASK.md §2.{n} and §3.{phase} for {ID}
- Reference: Architecture.md §7.2 for startup/sync flow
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

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full sync-TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Same test failing ≥3 times | Stop; report failing test name and last `cargo test` output; do not rewrite entire `sync/`. |
| Agent implements TUI or `ratatui` | Out of scope until Phase 3; stay in `sync/` + `main.rs` CLI. |
| Agent adds retry loops inside `api/client.rs` | Backoff belongs in `sync/backoff.rs` only. |
| Agent uses `collect_bookmark_pages` in engine without per-page persist | Engine must persist and checkpoint after **each** page. |
| Tests hit real X API or real credentials file | Use `tiny_http` mocks + `open_test_db` only. |
| Agent deletes bookmarks on incremental sync | v1 never deletes; upsert only. |
| Agent stores pagination token for incremental entry | Incremental always starts page 1; token is for full-resume only. |
| SQLite thread errors | Use `Arc<Mutex<Database>>` in coordinator; do not share `Connection` across threads unsafely. |
| Agent adds `crossbeam` / `tokio` | Use `std::sync::mpsc` only. |
| Context feels full | End session; hand off with §5 template; next agent takes one new leaf only. |

---

## 7. Mapping to Architecture.md Phase 2

| Architecture item | api-TASK (done) | This task |
|-------------------|-----------------|-----------|
| `api/client.rs` — HTTP client | ✓ | Consumes as-is |
| `api/bookmarks.rs` — pagination | ✓ | Per-page fetch via backoff wrapper |
| `api/users.rs` — `get_me()` | ✓ | Caller supplies `ApiUser` to engine |
| `api/rate_limit.rs` — header parse | ✓ | Backoff reads `RateLimited` metadata |
| `persistence/bookmarks.rs` | ✓ | + `bookmark_exists`; upsert from mapper |
| `persistence/sync_state.rs` | ✓ | + `delete_sync_value`, `KEY_AUTHENTICATED_USER_ID` |
| `sync/incremental.rs` | — | Full delivery |
| `sync/coordinator.rs` | — | Full delivery |
| Worker thread + `mpsc` | — | Full delivery |
| Headless vertical slice | `api me/bookmarks` CLI | `sync` CLI |
| TUI list from DB | — | Deferred (Phase 3) |

**Next task after this doc:** Phase 3 TUI — `ui/tui.rs`, bookmark list from `list_bookmarks`, background `SyncCoordinator` integration per `Architecture.md` §9.

---

## 8. Quick reference — verification commands

```bash
cd /app/xbook
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```

**Manual vertical slice (requires env vars + completed auth):**

```bash
export XBOOK_CLIENT_ID="..."
export XBOOK_REDIRECT_URI="http://127.0.0.1"
cargo run -- auth status
cargo run -- sync --full
cargo run -- sync
```

**Inspect local DB after sync (operator):**

```bash
sqlite3 "$(python3 -c 'from pathlib import Path; import os; print(Path(os.environ.get("XDG_DATA_HOME", Path.home()/".local/share"))/"xbook"/"xbook.db")')" \
  "SELECT COUNT(*) FROM bookmarks; SELECT key, value FROM sync_state;"
```

Adjust the sqlite path to match `Config::database_path()` on your system.