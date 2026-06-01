# Task: X API Client (users + bookmarks)

**Crate root:** `/app/xbook` (run all `cargo` commands from here. Paths below are relative to `/app/xbook` unless otherwise noted.)

**Crate name:** `xbook` (see `Cargo.toml`).

**Prerequisite:** Application configuration complete — see [`config-TASK.md`](config-TASK.md). Credential storage complete — see [`credentials-TASK.md`](credentials-TASK.md). Authentication core complete — see [`auth-TASK.md`](auth-TASK.md). Persistence layer complete — see [`persistence-TASK.md`](persistence-TASK.md). API references: [`X-Bookmarks-API-Reference.md`](../X-Bookmarks-API-Reference.md), [`X-API-Onboarding-Guide.md`](../X-API-Onboarding-Guide.md).

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement the full `api/` module in one pass.

---

## 1. High-level requirements

### Goal

Add an `api/` module that owns authenticated X API v2 HTTP access for XBook:

- Provides a thin `ureq`-based client with bearer-token injection and shared error mapping (`api/client.rs`).
- Parses `x-rate-limit-*` response headers for backoff decisions (`api/rate_limit.rs`).
- Relocates `GET /2/users/me` from `auth/service.rs` to `api/users.rs`.
- Fetches bookmark pages with pagination support (`api/bookmarks.rs`).
- Maps failures to `ApiError` variants via `crate::error::Result<T>`.

Deliver a **headless, testable** vertical slice per `Architecture.md` §9 Phase 2 (API client portion): valid credentials → `get_me` → fetch bookmark page(s) → print summary to stdout. Database writes and sync orchestration are deferred to [`sync-TASK.md`](sync-TASK.md) (to be written after this task).

`XApiClient` receives a bearer access token at construction time. Callers obtain tokens via `AuthService::ensure_valid_credentials()`; the API client does **not** call `Config::load()`, refresh tokens, or read the credentials file.

### Global success criteria (definition of done)

- [ ] All phases complete (leaf checkboxes in §3).
- [ ] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `/app/xbook`.
- [ ] `src/api/` and updated `src/lib.rs` match the layout in §2.
- [ ] `api/users.rs::get_me()` returns the authenticated user profile (replaces `auth/service.rs::fetch_current_user`).
- [ ] `api/bookmarks.rs::get_bookmarks_page()` returns one page of bookmark tweets plus expanded authors.
- [ ] `api/bookmarks.rs` provides a pagination helper that follows `meta.next_token` until exhausted (with optional page cap for tests/CLI).
- [ ] HTTP 401 on API calls maps to `ApiError::Unauthorized`; `Error::needs_reauth()` returns `true` for it.
- [ ] HTTP 429 maps to `ApiError::RateLimited` with parsed rate-limit metadata when headers are present.
- [ ] Error response bodies are sanitized (no bearer tokens in `Display`); reuse or share logic with `auth/http_error.rs`.
- [ ] All tests use `tiny_http` mocks — no real network calls, no real credentials file.
- [ ] No `reqwest`, `tokio`, or third-party X client crates.

### Out of scope

- `sync/coordinator.rs`, background worker thread, `std::sync::mpsc` channels (sync task).
- Writing bookmarks/users to SQLite (`persistence/` consumers only in sync task).
- `sync_state` cursor persistence (sync task uses `KEY_LAST_SYNC_PAGINATION_TOKEN`).
- Bookmark folder endpoints (`/bookmarks/folders`, `/bookmarks/folders/{id}`).
- Bookmark create/delete (read-only).
- Automatic retry/backoff loops inside the client (parse rate-limit info; caller/sync decides when to sleep).
- TUI integration, `app.rs` orchestrator (Phase 3).
- Full Gherkin per-scenario API error messaging (generic `user_message` for v1).
- Logging setup (deferred).
- Relocating `auth/http_error.rs` to a top-level `util/` module (optional cleanup; not required if `api/` imports `pub(crate)` helpers from `auth`).

### Target layout

```
/app/xbook/
├── Cargo.toml                          # tiny_http dev-dep already present
└── src/
    ├── lib.rs                          # pub mod api;
    ├── main.rs                         # headless `api` subcommands (Phase K)
    ├── config.rs                       # + API_BASE_URL, bookmark query defaults
    └── api/
        ├── mod.rs                      # module wiring + re-exports
        ├── client.rs                   # XApiClient, authenticated GET, error mapping
        ├── rate_limit.rs               # RateLimitInfo + header parsing
        ├── users.rs                    # get_me(), ApiUser
        └── bookmarks.rs                # BookmarkPage, get_bookmarks_page, pagination helper
```

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 Dependencies

No new runtime dependencies. `ureq`, `serde`, `serde_json`, and `url` are already present.

`tiny_http` is already a dev-dependency (from auth task). Reuse for API mock servers.

Do **not** add `reqwest`, `tokio`, or HTTP client wrappers beyond `ureq`.

### 2.2 Config constants (`config.rs`)

Add to `config.rs`:

```rust
/// Base URL for X API v2 (no trailing slash).
pub const API_BASE_URL: &str = "https://api.x.com";

/// Default `tweet.fields` for bookmark fetches (comma-separated, no spaces).
pub const BOOKMARK_TWEET_FIELDS: &str =
    "text,created_at,author_id,lang,public_metrics,referenced_tweets,entities";

/// Default `expansions` for bookmark fetches.
pub const BOOKMARK_EXPANSIONS: &str = "author_id";

/// Default `user.fields` for expanded authors in bookmark responses.
pub const BOOKMARK_USER_FIELDS: &str = "username,name,profile_image_url";

/// Default page size for bookmark requests (`max_results`).
pub const BOOKMARK_MAX_RESULTS: u8 = 100;
```

Keep `USER_AGENT` in `auth/token.rs` for now. `api/client.rs` imports `crate::auth::token::USER_AGENT` (or re-export from `config` in a later cleanup leaf). Do **not** duplicate the string.

### 2.3 `ApiError` expansion (`error.rs`)

Extend `ApiError` (keep minimal surface; grow per [`Error-Enum-Plan.md`](../Error-Enum-Plan.md) Phase 2 sketch):

```rust
pub enum ApiError {
    /// `ureq` transport failure or failure reading the response body.
    Transport(String),
    /// Non-success HTTP status from an X API endpoint (excluding 401 and 429; see dedicated variants).
    HttpStatus {
        status: u16,
        endpoint: String,
        message: String,
    },
    /// HTTP 429 Too Many Requests.
    RateLimited {
        endpoint: String,
        retry_after_secs: Option<u64>,
        limit: Option<u32>,
        remaining: Option<u32>,
        reset_at: Option<u64>,
    },
    /// HTTP 401 Unauthorized — access token invalid or revoked.
    Unauthorized { endpoint: String },
    /// Response body could not be deserialized as JSON.
    Json { endpoint: String, message: String },
    Other(String),
}
```

| Situation | Variant |
|-----------|---------|
| Connection refused, timeout, TLS error (`ureq::Error`) | `Transport` |
| HTTP 401 | `Unauthorized` |
| HTTP 429 | `RateLimited` (parse headers when present) |
| HTTP 4xx/5xx other than 401/429 | `HttpStatus { status, endpoint, message }` |
| 2xx body fails JSON deserialize | `Json { endpoint, message }` |
| Unclassified | `Other` |

**`Display`:**

- `Transport(msg)` → `"api transport error: {msg}"`
- `HttpStatus { status, endpoint, message }` → `"api request failed ({status} {endpoint}): {message}"`
- `RateLimited { endpoint, .. }` → `"api rate limited ({endpoint})"`
- `Unauthorized { endpoint }` → `"api unauthorized ({endpoint})"`
- `Json { endpoint, message }` → `"api response invalid ({endpoint}): {message}"`
- `Other(msg)` → `"api error: {msg}"`

**`std::error::Error::source`:** unchanged pattern (no inner sources for v1 API variants).

**`Error::needs_reauth()`** — update to return `true` for:

- Existing auth variants (unchanged).
- `ApiError::Unauthorized`.

Return `false` for `Transport`, `HttpStatus`, `RateLimited`, `Json`, and `Other`.

**`Error::user_message()`** — keep generic `"An internal error occurred."` for `Api` errors in this task (v1 headless). Do not surface endpoint paths or response bodies.

### 2.4 `api/rate_limit.rs`

```rust
/// Parsed `x-rate-limit-*` headers from an X API response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimitInfo {
    pub limit: Option<u32>,
    pub remaining: Option<u32>,
    pub reset_at: Option<u64>,
}

/// Parses rate-limit headers from a `ureq` response.
///
/// Header names (case-insensitive): `x-rate-limit-limit`, `x-rate-limit-remaining`,
/// `x-rate-limit-reset`. Missing or malformed values become `None` (no error).
pub fn parse_rate_limit_headers(response: &ureq::Response) -> RateLimitInfo;

/// Parses `Retry-After` as seconds when present (integer seconds only for v1).
pub fn parse_retry_after(response: &ureq::Response) -> Option<u64>;
```

### 2.5 `api/client.rs`

```rust
/// Authenticated X API v2 HTTP client.
pub struct XApiClient {
    access_token: String,
    base_url: String,
}

impl XApiClient {
    /// Creates a client using [`crate::config::API_BASE_URL`].
    pub fn new(access_token: impl Into<String>) -> Self;

    /// Test seam: custom base URL (e.g. `http://127.0.0.1:PORT`).
    pub fn with_base_url(access_token: impl Into<String>, base_url: impl Into<String>) -> Self;

    /// Performs an authenticated GET with query parameters.
    ///
    /// Sets `Authorization: Bearer {token}`, `Accept: application/json`,
    /// `User-Agent: {USER_AGENT}`. Uses `http_status_as_error(false)`.
    pub fn get(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> crate::error::Result<ApiResponse>;
}

/// Raw HTTP result before endpoint-specific JSON parsing.
pub struct ApiResponse {
    pub status: u16,
    pub endpoint: String,
    pub body: String,
    pub rate_limit: RateLimitInfo,
    pub retry_after_secs: Option<u64>,
}
```

| Response | Mapping in `get()` |
|----------|-------------------|
| Transport failure | `ApiError::Transport` |
| HTTP 401 | `ApiError::Unauthorized { endpoint: path }` |
| HTTP 429 | `ApiError::RateLimited { endpoint, retry_after_secs, limit, remaining, reset_at }` |
| HTTP other non-2xx | `ApiError::HttpStatus { status, endpoint, message }` — `message` from sanitized+truncated body via `auth::http_error::api_error_message` |
| HTTP 2xx | `Ok(ApiResponse { .. })` |

**Security:** Never include the bearer token in error messages. Sanitize JSON error bodies the same way as auth token errors (reuse `auth::http_error`).

**Test override:** Prefer explicit `with_base_url` over thread-local globals. Production code uses `API_BASE_URL`.

### 2.6 `api/users.rs`

```rust
/// Authenticated user profile from `GET /2/users/me`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiUser {
    pub id: String,
    pub username: String,
    pub name: String,
    pub profile_image_url: Option<String>,
}

/// Fetches the authenticated user via `GET /2/users/me`.
///
/// Optional query: `user.fields=profile_image_url` (include in request).
pub fn get_me(client: &XApiClient) -> crate::error::Result<ApiUser>;
```

Response shape (spike-validated):

```json
{ "data": { "id": "...", "username": "...", "name": "...", "profile_image_url": "..." } }
```

| Error | Mapping |
|-------|---------|
| Client transport/401/429/status | Propagate from `client.get()` |
| Missing `data` or required string fields | `ApiError::Json { endpoint, message }` |
| Empty required string after trim | `ApiError::Json { endpoint, message: "missing {field}" }` |

**Relocation from auth:** Move logic from `auth/service.rs::fetch_current_user` / `fetch_current_user_with_url`. Remove the private `UsersMeResponse` structs from `auth/service.rs`. Update `auth/mod.rs` to stop exporting `AuthenticatedUser` (or re-export `ApiUser` as `AuthenticatedUser` temporarily — prefer renaming to `ApiUser` everywhere and updating `main.rs`).

### 2.7 `api/bookmarks.rs`

#### Response types

```rust
/// One tweet from a bookmarks page (subset of X API Tweet object).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct ApiTweet {
    pub id: String,
    pub text: String,
    pub author_id: String,
    pub created_at: Option<String>,
    pub lang: Option<String>,
    pub public_metrics: Option<serde_json::Value>,
    pub referenced_tweets: Option<serde_json::Value>,
    pub entities: Option<serde_json::Value>,
}

/// Expanded author from `includes.users`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct ApiAuthor {
    pub id: String,
    pub username: Option<String>,
    pub name: Option<String>,
    pub profile_image_url: Option<String>,
}

/// One page of bookmark results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookmarkPage {
    pub tweets: Vec<ApiTweet>,
    pub authors: Vec<ApiAuthor>,
    pub next_token: Option<String>,
    pub result_count: Option<u32>,
}
```

Deserialize the full response with private wrapper structs; map `includes.users` into `authors`. Store per-tweet `raw_json` only in the sync layer (sync task); API layer returns typed fields. Optionally attach `raw_json` later — **out of scope** for this task unless a leaf explicitly adds it.

#### Single-page fetch

```rust
/// Fetches one page of bookmarks for `user_id`.
///
/// `GET /2/users/{user_id}/bookmarks` with default field/expansion constants from
/// [`crate::config`] unless overridden via `BookmarkRequest`.
pub fn get_bookmarks_page(
    client: &XApiClient,
    user_id: &str,
    request: &BookmarkRequest,
) -> crate::error::Result<BookmarkPage>;
```

```rust
#[derive(Debug, Clone)]
pub struct BookmarkRequest {
    pub max_results: u8,
    pub pagination_token: Option<String>,
    pub tweet_fields: &'static str,
    pub expansions: &'static str,
    pub user_fields: &'static str,
}

impl Default for BookmarkRequest {
    fn default() -> Self {
        Self {
            max_results: crate::config::BOOKMARK_MAX_RESULTS,
            pagination_token: None,
            tweet_fields: crate::config::BOOKMARK_TWEET_FIELDS,
            expansions: crate::config::BOOKMARK_EXPANSIONS,
            user_fields: crate::config::BOOKMARK_USER_FIELDS,
        }
    }
}
```

| Validation | Behavior |
|------------|----------|
| Empty `user_id` | `ApiError::Other("missing user id")` |
| `max_results` not in 1..=100 | Clamp or error — **pick clamp to 100** and document |

#### Pagination helper

```rust
/// Collects bookmark pages until `next_token` is absent or `max_pages` is reached.
///
/// `max_pages: None` means no cap (intended for sync; use with care in CLI).
pub fn collect_bookmark_pages(
    client: &XApiClient,
    user_id: &str,
    max_pages: Option<usize>,
) -> crate::error::Result<Vec<BookmarkPage>>;
```

**Rate limits:** This helper does **not** sleep on 429; it propagates `ApiError::RateLimited`. The sync coordinator (future task) will handle backoff.

### 2.8 Module surface (`api/mod.rs`)

```rust
pub mod bookmarks;
pub mod client;
pub mod rate_limit;
pub mod users;

pub use bookmarks::{
    ApiAuthor, ApiTweet, BookmarkPage, BookmarkRequest, collect_bookmark_pages,
    get_bookmarks_page,
};
pub use client::{ApiResponse, XApiClient};
pub use rate_limit::{RateLimitInfo, parse_rate_limit_headers, parse_retry_after};
pub use users::{ApiUser, get_me};
```

### 2.9 Auth module cleanup (`auth/service.rs`, `auth/mod.rs`)

After `api/users.rs` ships:

- Remove `fetch_current_user`, `fetch_current_user_with_url`, `USERS_ME_URL`, and `UsersMeResponse` / `UserData` from `auth/service.rs`.
- Remove `AuthenticatedUser` from `auth/service.rs` and `auth/mod.rs` re-exports.
- `AuthService` retains only credential lifecycle methods (no X API data fetches).
- Update `main.rs` `run_auth_interactive` to call `api::users::get_me` after `complete_auth`.
- Remove or relocate `auth/service.rs` tests that covered `fetch_current_user` — equivalent coverage must exist in `api/users.rs` tests.

### 2.10 Headless CLI (`main.rs`)

Add subcommands (no `clap`; `std::env::args` matching):

```
xbook api me                 # ensure valid creds, fetch /2/users/me, print user line
xbook api bookmarks          # fetch pages (default: first page only)
xbook api bookmarks --all    # paginate until next_token exhausted
```

#### `xbook api me`

1. `Config::load()`, `AuthService` + `FileCredentialStore`.
2. `ensure_valid_credentials()`.
3. `XApiClient::new(creds.access_token)`, `get_me(&client)`.
4. Print `Authenticated as {name} (@{username})` (same format as current auth flow).
5. Exit 0 on success; exit 1 with `Display` of error on failure.

#### `xbook api bookmarks`

1. Same auth preamble as `api me`.
2. `get_me` to obtain `user_id` (validates token + scope).
3. If `--all` flag present: `collect_bookmark_pages(&client, &user.id, None)`.
4. Else: single `get_bookmarks_page` with `BookmarkRequest::default()`.
5. Print summary: page count, tweet count, `next_token` presence (no raw tweet text dump by default — print counts only; optional `--verbose` may print tweet ids, not required for v1).
6. Exit 0/1 as above.

`xbook auth` interactive flow: switch `fetch_current_user` call to `api::users::get_me` (Phase J).

### 2.11 Test helpers

In `api/*/tests` or `#[cfg(test)]` modules:

```rust
fn sample_access_token() -> &'static str { "test-access-token" }

fn mock_api_server<F>(handler: F) -> String  // returns base URL http://127.0.0.1:PORT
where F: Fn(tiny_http::Request) + Send + 'static;
```

Reuse patterns from `auth/token.rs` mock servers. All tests must avoid real network and real `~/.config/xbook/credentials.json`.

**Fixture sources:**

- `auth/service.rs` spike `SPIKE_USERS_ME_JSON` — move or duplicate into `api/users.rs` tests.
- Construct minimal bookmark JSON inline in `api/bookmarks.rs` tests (1–2 tweets, `includes.users`, `meta.next_token`).

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  A[Phase A: Wiring] --> B[Phase B: ApiError]
  B --> C[Phase C: Config constants]
  C --> D[Phase D: Rate limit parsing]
  D --> E[Phase E: XApiClient]
  E --> F[Phase F: users/me]
  F --> G[Phase G: Bookmark types]
  G --> H[Phase H: Single-page fetch]
  H --> I[Phase I: Pagination helper]
  I --> J[Phase J: Auth cleanup]
  J --> K[Phase K: Headless CLI]
  K --> L[Phase L: Integration gate]
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — Crate wiring | `A.*` | — | — |
| B — ApiError variants | `B.*` | A | — |
| C — Config constants | `C.*` | B | — |
| D — Rate limit parsing | `D.*` | C | — |
| E — XApiClient | `E.*` | D | — |
| F — users/me | `F.*` | E | — |
| G — Bookmark types | `G.*` | E | — |
| H — Single-page bookmarks | `H.*` | G | — |
| I — Pagination helper | `I.*` | H | — |
| J — Auth relocation | `J.*` | F | — |
| K — Headless CLI | `K.*` | I, J | — |
| L — Integration gate | `L.*` | K | — |

**Recommended serial path:** `A → B → C → D → E → F → G → H → I → J → K → L`.

**Note:** Phase G depends only on E (not F) but is sequenced after F to keep `api/` work consolidated. Phase J requires F. Phase K requires both I and J.

---

### Phase A — Crate wiring

**Phase goal:** `api` module exists; project compiles.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | A.1 | `pub mod api;` + `api/mod.rs` stub | — |
| [ ] | A.2 | Stub `client.rs`, `rate_limit.rs`, `users.rs`, `bookmarks.rs` | A.1 |
| [ ] | A.3 | Phase A gate: `cargo build` | A.2 |

#### A.1 — Declare module

- [ ] **Leaf done** — `xbook/src/lib.rs` adds `pub mod api;`; `api/mod.rs` declares submodules with module doc comment (thin HTTP client, headless-first, no DB writes); verify: `cargo build` pass.

#### A.2 — Placeholder submodules

- [ ] **Leaf done** — `api/client.rs`, `api/rate_limit.rs`, `api/users.rs`, `api/bookmarks.rs` exist with brief module doc comments; verify: `cargo build` pass.

#### A.3 — Phase A gate

- [ ] **Leaf done** — `cargo build` from `/app/xbook` exits 0.

**Phase A gate:** `cargo build` ✓

---

### Phase B — ApiError variants

**Phase goal:** API failures have typed `ApiError` variants; `needs_reauth` updated for `Unauthorized`.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | B.1 | Add transport/status/rate-limit/json/unauthorized variants | A |
| [ ] | B.2 | `Display`, `needs_reauth`, tests | B.1 |

#### B.1 — Variants

- [ ] **Leaf done** — `error.rs` expands `ApiError` per §2.3; remove or migrate `Other`-only usage; verify: `cargo build` pass.

#### B.2 — Display, needs_reauth, tests

- [ ] **Leaf done** — `Display` strings per §2.3; `needs_reauth()` returns `true` for `ApiError::Unauthorized`; add tests for display + needs_reauth matrix; verify: `cargo test` pass.

**Phase B gate:** ApiError tests pass ✓

---

### Phase C — Config constants

**Phase goal:** Shared API URL and bookmark query defaults are centralized.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | C.1 | Add `API_BASE_URL` and bookmark field constants | B |
| [ ] | C.2 | Tests assert constants are non-empty and bookmark fields include `created_at` | C.1 |

#### C.1 — Constants

- [ ] **Leaf done** — `config.rs` adds constants per §2.2; verify: `cargo build` pass.

#### C.2 — Constant tests

- [ ] **Leaf done** — test `BOOKMARK_TWEET_FIELDS` contains `created_at` and `author_id`; verify: `cargo test` pass.

**Phase C gate:** config constant tests pass ✓

---

### Phase D — Rate limit parsing

**Phase goal:** Rate-limit headers parse into `RateLimitInfo`.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | D.1 | `RateLimitInfo` + `parse_rate_limit_headers` + `parse_retry_after` | C |
| [ ] | D.2 | Tests: full headers, missing headers, malformed values | D.1 |

#### D.1 — Parser

- [ ] **Leaf done** — `api/rate_limit.rs` per §2.4; verify: `cargo build` pass.

#### D.2 — Parser tests

- [ ] **Leaf done** — unit tests build synthetic header maps (or mock response adapter); verify: `cargo test` pass.

**Phase D gate:** rate limit parser tests pass ✓

---

### Phase E — XApiClient

**Phase goal:** Authenticated GET works with shared error mapping.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | E.1 | `XApiClient`, `ApiResponse`, `get()` | D |
| [ ] | E.2 | Mocked 200 success test | E.1 |
| [ ] | E.3 | Mocked 401, 429, 500 tests | E.2 |

#### E.1 — Client

- [ ] **Leaf done** — `api/client.rs` per §2.5; reuses `auth::http_error::api_error_message` for non-2xx bodies; verify: `cargo build` pass.

#### E.2 — Mock success

- [ ] **Leaf done** — `tiny_http` returns 200 JSON; assert `ApiResponse` status/body; verify: `cargo test` pass.

#### E.3 — Mock failures

- [ ] **Leaf done** — tests for 401 → `Unauthorized`, 429 → `RateLimited` with headers, 500 → `HttpStatus`; verify: `cargo test` pass.

**Phase E gate:** client HTTP tests pass ✓

---

### Phase F — users/me

**Phase goal:** Authenticated user fetch lives in `api/users.rs`.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | F.1 | `ApiUser` + `get_me` | E |
| [ ] | F.2 | Mocked spike-shaped success test | F.1 |
| [ ] | F.3 | Mocked 401 test + needs_reauth | F.2 |

#### F.1 — get_me

- [ ] **Leaf done** — `api/users.rs` per §2.6; verify: `cargo build` pass.

#### F.2 — Mock success

- [ ] **Leaf done** — mock returns spike-shaped `users/me` JSON; assert `ApiUser` fields; verify: `cargo test` pass.

#### F.3 — Mock 401

- [ ] **Leaf done** — mock returns 401; assert `Err(Error::Api(ApiError::Unauthorized { .. }))` and `needs_reauth()`; verify: `cargo test` pass.

**Phase F gate:** users/me tests pass ✓

---

### Phase G — Bookmark types

**Phase goal:** Tweet/author/page types deserialize from API JSON.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | G.1 | `ApiTweet`, `ApiAuthor`, `BookmarkPage`, `BookmarkRequest` | E |
| [ ] | G.2 | Deserialize fixture test (inline JSON) | G.1 |

#### G.1 — Types

- [ ] **Leaf done** — types in `api/bookmarks.rs` per §2.7; verify: `cargo build` pass.

#### G.2 — Deserialize test

- [ ] **Leaf done** — test deserializes sample bookmark page JSON into `BookmarkPage`; verify: `cargo test` pass.

**Phase G gate:** bookmark type tests pass ✓

---

### Phase H — Single-page bookmarks fetch

**Phase goal:** One bookmarks page can be fetched over HTTP.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | H.1 | `get_bookmarks_page` | G |
| [ ] | H.2 | Mocked success test (query params + response) | H.1 |
| [ ] | H.3 | Mocked 401/429 tests | H.2 |

#### H.1 — Fetch function

- [ ] **Leaf done** — `get_bookmarks_page` per §2.7; builds path `/2/users/{id}/bookmarks` with query pairs; verify: `cargo build` pass.

#### H.2 — Mock success

- [ ] **Leaf done** — mock asserts `max_results`, `tweet.fields`, `expansions`, `user.fields` query keys; returns 1-tweet page with `next_token`; verify: `cargo test` pass.

#### H.3 — Mock failures

- [ ] **Leaf done** — 401 and 429 map to correct `ApiError` variants; verify: `cargo test` pass.

**Phase H gate:** single-page bookmark tests pass ✓

---

### Phase I — Pagination helper

**Phase goal:** Multi-page collection works for sync/CLI `--all`.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | I.1 | `collect_bookmark_pages` | H |
| [ ] | I.2 | Mock test: two pages then stop | I.1 |
| [ ] | I.3 | Mock test: `max_pages` cap | I.1 |

#### I.1 — Helper

- [ ] **Leaf done** — `collect_bookmark_pages` per §2.7; verify: `cargo build` pass.

#### I.2 — Two-page mock

- [ ] **Leaf done** — mock returns page1 with `next_token`, page2 without; assert `Vec` length 2 and total tweet count; verify: `cargo test` pass.

#### I.3 — Page cap

- [ ] **Leaf done** — `max_pages: Some(1)` returns only first page even when `next_token` present; verify: `cargo test` pass.

**Phase I gate:** pagination helper tests pass ✓

---

### Phase J — Auth relocation

**Phase goal:** `auth/` no longer owns X API data fetches; `main.rs` auth flow uses `api::users::get_me`.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | J.1 | Remove `fetch_current_user` from `auth/service.rs` | F |
| [ ] | J.2 | Update `auth/mod.rs` re-exports; fix `main.rs` auth flow | J.1 |
| [ ] | J.3 | Delete migrated tests from `auth/service.rs`; confirm api tests cover behavior | J.2 |

#### J.1 — Remove API fetch from auth

- [ ] **Leaf done** — `auth/service.rs` contains only credential lifecycle; `AuthenticatedUser` removed; verify: `cargo build` pass.

#### J.2 — Wire callers

- [ ] **Leaf done** — `main.rs` `run_auth_interactive` uses `api::users::get_me`; `api/mod.rs` re-exports per §2.8; verify: `cargo build` pass.

#### J.3 — Test migration

- [ ] **Leaf done** — no `fetch_current_user` tests remain in `auth/service.rs`; `cargo test` pass.

**Phase J gate:** auth tests + api users tests pass ✓

---

### Phase K — Headless CLI

**Phase goal:** `xbook api` subcommands exercise the API vertical slice manually.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | K.1 | `main.rs` subcommand routing for `api me`, `api bookmarks` | I, J |
| [ ] | K.2 | Handlers per §2.10 | K.1 |

#### K.1 — Routing

- [ ] **Leaf done** — `main.rs` dispatches `api` subcommands; prints usage on unknown args; verify: `cargo build` pass.

#### K.2 — Handlers

- [ ] **Leaf done** — `api me` and `api bookmarks` / `api bookmarks --all` per §2.10; verify: `cargo build` pass.

**Phase K gate:** `cargo build` produces `xbook` binary with `api` subcommands ✓

---

### Phase L — Integration gate

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | L.1 | Confirm required tests + re-exports | K |
| [ ] | L.2 | Full toolchain check | L.1 |
| [ ] | L.3 | Manual live API smoke (operator) | L.2 |

#### L.1 — Test inventory

Required tests (may exist from earlier phases):

- [ ] `ApiError` display + `needs_reauth` matrix (including `Unauthorized`)
- [ ] Rate-limit header parsing (full, partial, missing)
- [ ] `XApiClient` mocked 200 / 401 / 429 / 500
- [ ] `get_me` spike JSON + 401
- [ ] Bookmark JSON deserialize
- [ ] `get_bookmarks_page` query params + success + 401
- [ ] `collect_bookmark_pages` multi-page + `max_pages` cap
- [ ] Auth module no longer contains `fetch_current_user` tests

Module surface per §2.8:

- [ ] `api/mod.rs` re-exports `XApiClient`, `get_me`, `get_bookmarks_page`, `collect_bookmark_pages`, `ApiUser`, `BookmarkPage`

#### L.2 — Final verification

- [ ] **Leaf done** — run from `/app/xbook`:

```bash
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```

#### L.3 — Manual smoke (operator, not CI)

- [ ] **Leaf done** — with real credentials and `bookmark.read` scope, run:

```bash
cargo run -- api me
cargo run -- api bookmarks
cargo run -- api bookmarks --all
```

Confirm user line and bookmark counts print without panic. Document pass/fail in PR or session handoff.

**Phase L gate:** all four toolchain commands exit 0 ✓

---

## 4. Agent prompt template (per leaf subtask)

Copy into a new session. Replace `{ID}`, `{TITLE}`, and the scope lines.

```markdown
## Subtask {ID}: {TITLE}

**Crate root:** /app/xbook
**Prerequisite:** {list completed IDs, e.g. "A.1–A.3, B.1"}

### Scope (strict)
- Modify ONLY: {file list}
- Read ONLY: api-TASK.md §2.{n} and §3.{phase} for {ID}
- Reference: X-Bookmarks-API-Reference.md when implementing bookmarks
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

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full api-TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Same test failing ≥3 times | Stop; report failing test name and last `cargo test` output; do not rewrite entire `api/`. |
| Agent implements `sync/coordinator.rs` or DB writes | Out of scope; stay in `api/` + minimal `main.rs` subcommands. |
| Agent adds `reqwest` / `tokio` / `clap` | Remove; `ureq` + `std::env::args` only. |
| Tests hit real X API or real credentials file | Use `tiny_http` mocks + `XApiClient::with_base_url` only. |
| Agent duplicates OAuth/token logic in `api/` | API client takes bearer token only; auth stays in `auth/`. |
| Agent calls `Config::load()` inside `XApiClient` | Caller loads config and credentials; pass access token in. |
| Bearer tokens appear in error `Display` or test assertions | Redact; assert error variant only. |
| Agent keeps `fetch_current_user` in `auth/` after Phase F | Relocate to `api/users.rs` per Phase J. |
| Agent writes bookmarks to SQLite in this task | Deferred to sync task; API returns typed pages only. |
| Context feels full | End session; hand off with §5 template; next agent takes one new leaf only. |

---

## 7. Mapping to Architecture.md Phase 2

| Architecture item | This task | Deferred to sync task |
|-------------------|-----------|------------------------|
| `api/client.rs` — `ureq` wrapper, request builder, error mapping | Full delivery | — |
| `api/users.rs` — `get_me()` | Full delivery (replaces auth proof) | Persist user to `users` table |
| `api/bookmarks.rs` — bookmark pagination | Full delivery | Incremental sync logic |
| `api/rate_limit.rs` — `RateLimitInfo` + backoff policy | Parse headers only | Sleep/retry loops in coordinator |
| `auth/service.rs` — `fetch_current_user` | Removed (relocated) | — |
| `sync/coordinator.rs` | — | Full delivery |
| `sync/incremental.rs` | — | Full delivery |
| Worker thread + `mpsc` channels | — | Full delivery |
| `persistence/` consumers | — | Upsert from API pages |
| TUI bookmark list | — | Phase 3 |

**Next task after this doc:** [`sync-TASK.md`](sync-TASK.md) — sync coordinator, DB writes, `sync_state` cursor, headless `xbook sync` command.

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
cargo run -- auth          # if not already authenticated
cargo run -- api me
cargo run -- api bookmarks
cargo run -- api bookmarks --all
```