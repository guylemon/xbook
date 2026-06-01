# Task: Authentication Core (PKCE + Token Lifecycle)

**Crate root:** `/app/xbook` (run all `cargo` commands from here. Paths below are relative to `/app/xbook` unless otherwise noted.)

**Crate name:** `xbook` (see `Cargo.toml`).

**Prerequisite:** Application configuration complete — see [`config-TASK.md`](config-TASK.md). Credential storage complete — see [`credentials-TASK.md`](credentials-TASK.md). Spike reference: [`PKCE_X_Authentication_Spike_Report.md`](../PKCE_X_Authentication_Spike_Report.md) and `spike.rs` at repo root (validated flows; do not import spike code into the crate).

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement the full auth module in one pass.

---

## 1. High-level requirements

### Goal

Add an `auth/` module that owns the OAuth 2.0 Authorization Code + PKCE flow and token lifecycle for XBook:

- Generates PKCE verifier/challenge pairs and CSRF `state` values (`auth/pkce.rs`).
- Builds the X authorization URL from `Config` (`auth/pkce.rs`).
- Parses and validates pasted redirect URLs (`auth/pkce.rs`).
- Deserializes token endpoint responses and converts them to `StoredCredentials` (`auth/token.rs`).
- Performs token exchange and refresh over HTTP via `ureq` (`auth/token.rs`).
- Orchestrates start/complete auth, proactive refresh, and logout through `AuthService` (`auth/service.rs`).
- Maps failures to `AuthError` variants via `crate::error::Result<T>`.

Deliver a **headless, testable** vertical slice per `Architecture.md` §9 Phase 1 and §11: no credentials → print auth URL → paste redirect → exchange tokens → persist credentials → optional `GET /2/users/me` proof via a minimal helper (relocated to `api/` in Phase 2).

`AuthService` receives a loaded `Config` and a `CredentialStore` implementation (typically `FileCredentialStore::new(config.credentials_path())`). It does **not** call `Config::load()` internally.

### Global success criteria (definition of done)

- [ ] All phases complete (leaf checkboxes in §3).
- [ ] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `/app/xbook`.
- [ ] `src/auth/` and updated `src/lib.rs` match the layout in §2.
- [ ] `AuthService::start_auth()` returns a browser-openable authorization URL plus session secrets for `complete_auth`.
- [ ] `AuthService::complete_auth()` validates redirect URL, exchanges code, saves `StoredCredentials`.
- [ ] `AuthService::ensure_valid_credentials()` returns usable credentials, refreshing proactively when `expires_at` is in the past (when `refresh_token` present).
- [ ] `AuthService::logout()` clears stored credentials via `CredentialStore::clear()`.
- [ ] `Error::needs_reauth()` returns `true` for recoverable auth failures that require a new browser flow (per §2.6).
- [ ] Token exchange POST omits `state` (PKCE spec); redirect parsing verifies `state` before exchange.
- [ ] No `oauth2` crate; no async runtime; no TUI code.

### Out of scope

- Full `api/` client wrapper, bookmark pagination, rate-limit handling (Phase 2).
- Relocating `fetch_current_user` to `api/users.rs` (Phase 2 — keep minimal proof in `auth/service.rs` for this task only).
- Persisting authenticated user ID to SQLite `users` table (Phase 2 sync).
- TUI auth view, worker-thread channel pattern, `app.rs` orchestrator (Phase 3).
- Localhost callback HTTP server (terminal paste method only).
- Explicit logout/re-auth palette commands (deferred per Architecture Appendix B).
- Per-scenario Gherkin error messaging (collapsed to actionable `AuthError` + generic `user_message` for v1).
- Logging setup (deferred Phase 0 item).
- `oauth2` or third-party X client crates.

### Target layout

```
/app/xbook/
├── Cargo.toml                          # + url dependency; optional tiny_http dev-dep for HTTP mocks
└── src/
    ├── lib.rs                          # pub mod auth;
    ├── main.rs                         # headless `auth` subcommand (Phase N)
    └── auth/
        ├── mod.rs                      # module wiring + re-exports
        ├── pkce.rs                     # PKCE/state generation, authorize URL, redirect parsing
        ├── token.rs                    # TokenResponse, HTTP exchange/refresh, expiry helpers
        └── service.rs                  # AuthService, AuthSession, minimal users/me proof
```

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 Dependencies

Add to `Cargo.toml` `[dependencies]`:

```toml
url = "2"
```

`base64`, `sha2`, `rand`, `ureq`, `serde`, `serde_json`, and `chrono` are already present.

Optional **dev-dependency** for mocked token-endpoint tests (Phase G/H):

```toml
tiny_http = "0.12"
```

Use the latest compatible versions at implementation time. Do **not** add `oauth2`, `reqwest`, or `tokio`.

### 2.2 Module surface (`auth/mod.rs`)

```rust
pub mod pkce;
pub mod service;
pub mod token;

pub use pkce::{build_authorize_url, generate_pkce_pair, generate_state, parse_redirect_url};
pub use service::{AuthService, AuthSession, AuthenticatedUser};
pub use token::{TokenResponse, EXPIRY_SKEW_SECS, exchange_authorization_code, refresh_access_token};
pub use crate::storage::StoredCredentials; // ergonomic re-export; struct defined in storage/
```

Keep `AuthService` concrete (no trait object for the service itself). HTTP helpers in `token.rs` are free functions taking `&Config` (or explicit OAuth parameters) for testability.

### 2.3 `auth/pkce.rs`

#### PKCE generation (RFC 7636)

```rust
/// Returns `(code_verifier, code_challenge)` using S256 method.
pub fn generate_pkce_pair() -> (String, String);

/// Returns a 32-character alphanumeric CSRF state value.
pub fn generate_state() -> String;
```

| Function | Contract |
|----------|----------|
| `generate_pkce_pair` | Verifier length **64** chars from unreserved set `A-Za-z0-9-._~`. Challenge = `base64url(SHA256(verifier))` without padding. |
| `generate_state` | 32 chars from `A-Za-z0-9`. Cryptographically suitable RNG via `rand`. |

Port logic from `spike.rs` `generate_pkce` / `generate_state` (already validated).

#### Authorization URL

```rust
pub fn build_authorize_url(config: &crate::config::Config, state: &str, code_challenge: &str) -> crate::error::Result<String>;
```

Build `url::Url` from `config::OAUTH_AUTHORIZE_URL` with query pairs:

| Parameter | Value |
|-----------|-------|
| `response_type` | `code` |
| `client_id` | `config.client_id` |
| `redirect_uri` | `config.redirect_uri` |
| `scope` | `config.scopes` |
| `state` | `state` |
| `code_challenge` | `code_challenge` |
| `code_challenge_method` | `S256` |

Use `url::Url::parse` + `query_pairs_mut()`. On URL parse failure → `AuthError::Other(message)` (static base URL should not fail; still map defensively).

#### Redirect parsing

```rust
pub struct RedirectParams {
    pub code: String,
    pub state: String,
}

pub fn parse_redirect_url(pasted: &str, expected_state: &str) -> crate::error::Result<RedirectParams>;
```

| Step | Behavior |
|------|----------|
| Trim whitespace on `pasted`; empty → `AuthError::RedirectInvalid("empty redirect url")` |
| `url::Url::parse` failure → `AuthError::RedirectInvalid(...)` |
| Query contains `error` (OAuth denial) → `AuthError::RedirectInvalid` with generic message (do not echo sensitive query values) |
| Missing `code` → `AuthError::RedirectInvalid("missing authorization code")` |
| Missing `state` → `AuthError::RedirectInvalid("missing state")` |
| `state` != `expected_state` → `AuthError::StateMismatch` |
| Empty `code` after extraction → `AuthError::RedirectInvalid("empty authorization code")` |
| Success | `RedirectParams { code, state }` |

**Security:** Never log or include raw `code`, `access_token`, or `refresh_token` in `Display` / error messages.

### 2.4 `auth/token.rs`

#### `TokenResponse`

Per spike §2.1:

```rust
#[derive(Debug, serde::Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: u64,
    pub token_type: String,
    pub scope: Option<String>,
    #[serde(flatten)]
    pub extra: std::collections::HashMap<String, serde_json::Value>,
}
```

Do **not** derive `Debug` on a wrapper that prints tokens in production logs — if `TokenResponse` keeps `Debug`, document that it must not be logged. Prefer manual `Debug` redacting token fields (mirror `StoredCredentials` pattern from `storage/credentials.rs`).

#### Expiry conversion

```rust
/// Seconds subtracted from `expires_in` when computing `expires_at` (clock skew buffer).
pub const EXPIRY_SKEW_SECS: i64 = 30;

pub fn token_to_stored_credentials(token: TokenResponse) -> crate::storage::StoredCredentials;
```

```rust
let expires_at = chrono::Utc::now()
    + chrono::Duration::seconds(token.expires_in.cast_signed() - EXPIRY_SKEW_SECS);
```

Reject tokens with empty `access_token` → `AuthError::TokenRejected { status: 200, message: "missing access_token" }` (or `AuthError::Other` — pick one and test consistently).

#### Expiry helpers (on `StoredCredentials`)

Add inherent impl in `token.rs` (or `storage` extension — prefer `token.rs` to keep storage I/O-only):

```rust
impl StoredCredentials {
    pub fn is_expired(&self) -> bool;
    pub fn needs_refresh(&self) -> bool; // alias for is_expired for Phase 1
}
```

`is_expired()` → `Utc::now() >= self.expires_at`.

#### HTTP: token exchange

```rust
pub fn exchange_authorization_code(
    config: &crate::config::Config,
    code: &str,
    code_verifier: &str,
) -> crate::error::Result<TokenResponse>;
```

POST `application/x-www-form-urlencoded` to `config::OAUTH_TOKEN_URL` with:

| Field | Value |
|-------|-------|
| `grant_type` | `authorization_code` |
| `code` | `code` |
| `redirect_uri` | `config.redirect_uri` |
| `client_id` | `config.client_id` |
| `code_verifier` | `code_verifier` |

**Do not send `state`** in the token request (PKCE spec — spike §3.5).

Headers:

- `Accept: application/json`
- `User-Agent: xbook/0.1` (define `pub const USER_AGENT: &str` in `config.rs` or `auth/token.rs`)

| Response | Mapping |
|----------|---------|
| Transport failure (`ureq::Error`) | `AuthError::Network(err.to_string())` |
| HTTP 2xx with JSON body | Deserialize `TokenResponse`; JSON failure → `AuthError::TokenRejected { status, message }` |
| HTTP non-2xx | `AuthError::TokenRejected { status: status.as_u16(), message: body snippet or status text }` — truncate body in message; never include tokens |

Read body as text before JSON parse (spike pattern) for clearer error messages.

#### HTTP: refresh

```rust
pub fn refresh_access_token(
    config: &crate::config::Config,
    refresh_token: &str,
) -> crate::error::Result<TokenResponse>;
```

POST form to `OAUTH_TOKEN_URL`:

| Field | Value |
|-------|-------|
| `grant_type` | `refresh_token` |
| `refresh_token` | `refresh_token` |
| `client_id` | `config.client_id` |

Same error mapping as exchange. When X returns a new `refresh_token`, persist it; when absent, keep the previous refresh token in the saved `StoredCredentials` (standard OAuth rotation-safe behavior):

```rust
let refresh_token = token.refresh_token.or(previous_refresh_token);
```

### 2.5 `auth/service.rs`

```rust
pub struct AuthSession {
    pub authorize_url: String,
    pub state: String,
    code_verifier: String, // private; required for complete_auth
}

pub struct AuthService<S: crate::storage::CredentialStore> {
    config: crate::config::Config,
    store: S,
}

pub struct AuthenticatedUser {
    pub id: String,
    pub username: String,
    pub name: String,
}
```

| Method | Behavior |
|--------|----------|
| `new(config, store) -> Self` | Stores dependencies; no I/O |
| `start_auth(&self) -> Result<AuthSession>` | Generates PKCE + state, builds URL |
| `complete_auth(&self, session: &AuthSession, redirect_url: &str) -> Result<StoredCredentials>` | Parse redirect → exchange → `token_to_stored_credentials` → `store.save` → return creds |
| `load_credentials(&self) -> Result<Option<StoredCredentials>>` | Delegates to `store.load()` |
| `ensure_valid_credentials(&self) -> Result<StoredCredentials>` | `load` → `None` → `AuthError::RefreshUnavailable` or dedicated variant; if expired and refresh present → `refresh_access_token` + save; if expired and no refresh → `AuthError::RefreshUnavailable` |
| `logout(&self) -> Result<()>` | `store.clear()` |
| `fetch_current_user(&self, access_token: &str) -> Result<AuthenticatedUser>` | Minimal `GET https://api.x.com/2/users/me` proof (spike §2.3). **TODO(phase-2):** move to `api/users.rs`. |

`ensure_valid_credentials` is the startup entry point for later phases (load cached creds, refresh transparently).

#### `fetch_current_user` (minimal proof)

```
GET https://api.x.com/2/users/me
Authorization: Bearer {access_token}
User-Agent: xbook/0.1
```

Deserialize `{ "data": { "id", "username", "name" } }`. Network failure → `AuthError::Network`. Non-2xx → `AuthError::TokenRejected` (or `AuthError::Other` for non-OAuth API errors — use `TokenRejected` only when status suggests auth failure; document choice in module comment).

### 2.6 `AuthError` expansion (`error.rs`)

Extend `AuthError` (keep existing `CredentialsIo`, `CredentialsInvalid`, `Other`):

```rust
pub enum AuthError {
    CredentialsIo(std::io::Error),
    CredentialsInvalid(String),
    RedirectInvalid(String),
    StateMismatch,
    Network(String),
    TokenRejected { status: u16, message: String },
    RefreshUnavailable,
    Other(String),
}
```

| Situation | Variant |
|-----------|---------|
| Malformed/empty redirect URL, missing code, OAuth `error` query param | `RedirectInvalid` |
| `state` mismatch | `StateMismatch` |
| `ureq` transport failure | `Network` |
| Token endpoint non-2xx or unparseable success body | `TokenRejected { status, message }` |
| No stored creds when required, or expired without refresh token | `RefreshUnavailable` |
| Credential file I/O (existing) | `CredentialsIo` |
| Credential JSON parse (existing) | `CredentialsInvalid` |

**`Display`:**

- `RedirectInvalid(msg)` → `"invalid redirect url: {msg}"`
- `StateMismatch` → `"oauth state mismatch"`
- `Network(msg)` → `"auth network error: {msg}"`
- `TokenRejected { status, message }` → `"token request failed ({status}): {message}"`
- `RefreshUnavailable` → `"re-authentication required"`

**`std::error::Error::source`:** unchanged pattern (`CredentialsIo` only).

**`Error::needs_reauth()`** — update to return `true` for:

- `AuthError::StateMismatch`
- `AuthError::TokenRejected` when `status == 401` or `status == 403`
- `AuthError::RefreshUnavailable`

Return `false` for `RedirectInvalid`, `Network`, `CredentialsIo`, `CredentialsInvalid`, and other variants (user can retry paste or fix env without full re-auth).

**`Error::user_message()`** — keep generic `"An internal error occurred."` for auth errors in this task (Phase 1 headless). Do not surface token or redirect details.

### 2.7 Headless CLI (`main.rs`)

Add a minimal subcommand for manual vertical-slice testing:

```
xbook auth          # full interactive flow
xbook auth status   # print whether credentials exist and expiry (no secrets)
xbook auth logout   # clear credentials
```

`xbook auth` (no sub-subcommand):

1. `Config::load()`
2. `FileCredentialStore::new(config.credentials_path())`
3. `AuthService::new(config, store)`
4. If `load_credentials()` returns `Some` and not expired → print status and exit 0.
5. Else `start_auth()` → print URL and instructions (spike-style stdout messages; no secrets).
6. Read one line from stdin (redirect paste).
7. `complete_auth()` → `fetch_current_user()` → print `Authenticated as {name} (@{username})`.
8. Exit 0 on success; exit 1 on error with `Display` of error (not `user_message` — CLI/debug tool).

`xbook auth status`: print `no credentials` / `valid until {expires_at}` / `expired` without printing tokens.

`xbook auth logout`: call `logout()`, print confirmation.

Do not build a full CLI framework (`clap` etc.) unless already present — use `std::env::args` matching.

### 2.8 Test helpers

In `auth/*/tests` or `#[cfg(test)]` modules:

```rust
fn sample_config() -> Config { ... }  // build Config struct directly; no env var mutation required
```

For HTTP mock tests, spin up `tiny_http::Server` on `127.0.0.1:0`, point `exchange_authorization_code` at the listening URL via a **test-only** override or injectable token URL parameter. Prefer adding an optional `token_url: &str` parameter to exchange/refresh functions (defaulting to `OAUTH_TOKEN_URL`) rather than global state.

All tests must avoid real network calls and real `~/.config/xbook/credentials.json`.

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  A[Phase A: Wiring] --> B[Phase B: AuthError]
  B --> C[Phase C: PKCE generation]
  C --> D[Phase D: Authorize URL]
  D --> E[Phase E: Redirect parse]
  E --> F[Phase F: TokenResponse]
  F --> G[Phase G: Token exchange HTTP]
  G --> H[Phase H: Token refresh HTTP]
  H --> I[Phase I: Expiry helpers]
  I --> J[Phase J: AuthService wiring]
  J --> K[Phase K: start + complete auth]
  K --> L[Phase L: ensure_valid + logout]
  L --> M[Phase M: users/me proof]
  M --> N[Phase N: Headless CLI]
  N --> O[Phase O: Integration gate]
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — Crate wiring | `A.*` | — | — |
| B — AuthError variants | `B.*` | A | — |
| C — PKCE generation | `C.*` | B | — |
| D — Authorize URL | `D.*` | C | — |
| E — Redirect parsing | `E.*` | D | — |
| F — TokenResponse + conversion | `F.*` | E | — |
| G — Token exchange HTTP | `G.*` | F | — |
| H — Token refresh HTTP | `H.*` | G | — |
| I — Expiry helpers | `I.*` | F | — |
| J — AuthService wiring | `J.*` | H, I | — |
| K — start + complete auth | `K.*` | J | — |
| L — ensure_valid + logout | `L.*` | K | — |
| M — users/me proof | `M.*` | L | — |
| N — Headless CLI | `N.*` | M | — |
| O — Integration gate | `O.*` | N | — |

**Recommended serial path:** `A → B → C → D → E → F → G → H → I → J → K → L → M → N → O`.

**Note:** Phase I depends only on F (not G/H) but is sequenced after H to keep `token.rs` work consolidated. Phase J requires both H and I complete.

---

### Phase A — Crate wiring

**Phase goal:** `auth` module exists; project compiles.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | A.1 | `pub mod auth;` + `auth/mod.rs` stub | — |
| [ ] | A.2 | Stub `pkce.rs`, `token.rs`, `service.rs` | A.1 |
| [ ] | A.3 | Add `url` dependency | A.1 |
| [ ] | A.4 | Phase A gate: `cargo build` | A.2, A.3 |

#### A.1 — Declare module

- [ ] **Leaf done** — `xbook/src/lib.rs` adds `pub mod auth;`; `auth/mod.rs` declares submodules with module doc comment (PKCE ownership, headless-first design); verify: `cargo build` pass.

#### A.2 — Placeholder submodules

- [ ] **Leaf done** — `auth/pkce.rs`, `auth/token.rs`, `auth/service.rs` exist with brief module doc comments; verify: `cargo build` pass.

#### A.3 — `url` dependency

- [ ] **Leaf done** — `Cargo.toml` adds `url = "2"`; verify: `cargo build` pass.

#### A.4 — Phase A gate

- [ ] **Leaf done** — `cargo build` from `/app/xbook` exits 0.

**Phase A gate:** `cargo build` ✓

---

### Phase B — AuthError variants

**Phase goal:** OAuth flow failures have typed `AuthError` variants; `needs_reauth` updated.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | B.1 | Add redirect/network/token/refresh variants | A |
| [ ] | B.2 | `Display`, `source`, `needs_reauth`, tests | B.1 |

#### B.1 — Variants

- [ ] **Leaf done** — `error.rs` adds variants per §2.6; keeps existing credential variants; verify: `cargo build` pass.

#### B.2 — Display, needs_reauth, tests

- [ ] **Leaf done** — `Display` strings per §2.6; `needs_reauth()` returns `true` for `StateMismatch`, `RefreshUnavailable`, and `TokenRejected` with status 401/403 only; add tests for display + needs_reauth matrix; verify: `cargo test` pass.

**Phase B gate:** AuthError auth-flow tests pass ✓

---

### Phase C — PKCE generation

**Phase goal:** Verifier/challenge and state generation match spike behavior.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | C.1 | `generate_pkce_pair` + `generate_state` | B |
| [ ] | C.2 | Tests: charset, length, challenge correctness | C.1 |

#### C.1 — Implement generators

- [ ] **Leaf done** — `generate_pkce_pair` and `generate_state` per §2.3; verify: `cargo build` pass.

#### C.2 — Generator tests

- [ ] **Leaf done** — tests assert verifier length 64, challenge = known SHA256/base64url vector for fixed verifier (test helper), state length 32; verify: `cargo test` pass.

**Phase C gate:** PKCE generator tests pass ✓

---

### Phase D — Authorization URL

**Phase goal:** Browser URL can be built from `Config` + PKCE values.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | D.1 | `build_authorize_url` | C |
| [ ] | D.2 | Test: query params present and encoded | D.1 |

#### D.1 — URL builder

- [ ] **Leaf done** — `build_authorize_url(config, state, code_challenge)` per §2.3; verify: `cargo build` pass.

#### D.2 — URL test

- [ ] **Leaf done** — test builds URL from `sample_config()`, parses with `url::Url`, asserts required query keys and `code_challenge_method=S256`; verify: `cargo test` pass.

**Phase D gate:** authorize URL test passes ✓

---

### Phase E — Redirect parsing

**Phase goal:** Pasted redirect URLs are validated before token exchange.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | E.1 | `RedirectParams` + `parse_redirect_url` | D |
| [ ] | E.2 | Tests: success, state mismatch, missing code, OAuth error param | E.1 |

#### E.1 — Parser

- [ ] **Leaf done** — `parse_redirect_url` per §2.3; verify: `cargo build` pass.

#### E.2 — Parser tests

- [ ] **Leaf done** — tests cover happy path (`http://127.0.0.1?code=abc&state=xyz`), `StateMismatch`, missing `code`, `error=access_denied` query; verify: `cargo test` pass.

**Phase E gate:** redirect parse tests pass ✓

---

### Phase F — TokenResponse + conversion

**Phase goal:** Token JSON deserializes and converts to `StoredCredentials`.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | F.1 | `TokenResponse` struct | E |
| [ ] | F.2 | `token_to_stored_credentials` + spike fixture test | F.1 |
| [ ] | F.3 | Redacted `Debug` on `TokenResponse` (if derived) | F.1 |

#### F.1 — Struct

- [ ] **Leaf done** — `TokenResponse` per §2.4 with serde deserialize; verify: `cargo build` pass.

#### F.2 — Conversion

- [ ] **Leaf done** — `EXPIRY_SKEW_SECS` + `token_to_stored_credentials`; test deserializes spike raw JSON from report §2.1 and asserts `expires_at` is ~`now + expires_in - 30s`; verify: `cargo test` pass.

#### F.3 — Debug hygiene

- [ ] **Leaf done** — `TokenResponse` does not print raw tokens in `Debug` output; verify: `cargo test` pass.

**Phase F gate:** token conversion tests pass ✓

---

### Phase G — Token exchange HTTP

**Phase goal:** Authorization code can be exchanged for tokens over HTTP.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | G.1 | `exchange_authorization_code` | F |
| [ ] | G.2 | Mocked success test (`tiny_http`) | G.1 |
| [ ] | G.3 | Mocked 401 → `TokenRejected` test | G.2 |

#### G.1 — Exchange function

- [ ] **Leaf done** — `exchange_authorization_code` per §2.4 (form body, headers, no `state` param); verify: `cargo build` pass.

#### G.2 — Mock success

- [ ] **Leaf done** — dev-dep `tiny_http`; mock returns spike-shaped JSON; assert `TokenResponse` parsed; verify: `cargo test` pass.

#### G.3 — Mock failure

- [ ] **Leaf done** — mock returns HTTP 401; assert `Err(Error::Auth(AuthError::TokenRejected { .. }))`; verify: `cargo test` pass.

**Phase G gate:** exchange HTTP tests pass ✓

---

### Phase H — Token refresh HTTP

**Phase goal:** Expired access tokens can be refreshed.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | H.1 | `refresh_access_token` | G |
| [ ] | H.2 | Mocked refresh success test | H.1 |
| [ ] | H.3 | Refresh token rotation behavior | H.2 |

#### H.1 — Refresh function

- [ ] **Leaf done** — `refresh_access_token` per §2.4; verify: `cargo build` pass.

#### H.2 — Mock success

- [ ] **Leaf done** — mock returns new access token JSON; verify: `cargo test` pass.

#### H.3 — Rotation helper

- [ ] **Leaf done** — test documents/verifies that when response omits `refresh_token`, previous refresh is preserved in `token_to_stored_credentials` wrapper or `AuthService` save path; verify: `cargo test` pass.

**Phase H gate:** refresh HTTP tests pass ✓

---

### Phase I — Expiry helpers

**Phase goal:** Callers can check whether credentials need refresh.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | I.1 | `is_expired` / `needs_refresh` on `StoredCredentials` | F |
| [ ] | I.2 | Tests with fixed timestamps | I.1 |

#### I.1 — Helpers

- [ ] **Leaf done** — inherent impl on `StoredCredentials` in `token.rs` per §2.4; verify: `cargo build` pass.

#### I.2 — Expiry tests

- [ ] **Leaf done** — tests for past/future `expires_at`; verify: `cargo test` pass.

**Phase I gate:** expiry helper tests pass ✓

---

### Phase J — AuthService wiring

**Phase goal:** Service struct holds config + store; no flows yet.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | J.1 | `AuthSession`, `AuthService::new` | H, I |
| [ ] | J.2 | `auth/mod.rs` re-exports | J.1 |

#### J.1 — Types

- [ ] **Leaf done** — `AuthSession` (private `code_verifier`), `AuthService<S: CredentialStore>::new`; verify: `cargo build` pass.

#### J.2 — Re-exports

- [ ] **Leaf done** — `auth/mod.rs` re-exports per §2.2; verify: `cargo build` pass.

**Phase J gate:** service types compile ✓

---

### Phase K — start + complete auth

**Phase goal:** Full browser PKCE flow persists credentials.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | K.1 | `start_auth` | J |
| [ ] | K.2 | `complete_auth` | K.1 |
| [ ] | K.3 | Integration test with mocked token server + temp store | K.2 |

#### K.1 — start_auth

- [ ] **Leaf done** — generates PKCE/state, returns `AuthSession` with `authorize_url`; verify: `cargo build` pass.

#### K.2 — complete_auth

- [ ] **Leaf done** — parse → exchange → convert → `store.save`; verify: `cargo build` pass.

#### K.3 — End-to-end service test

- [ ] **Leaf done** — mocked HTTP + `temp_store()`; `start_auth` + synthetic redirect URL + `complete_auth` leaves credentials file on disk; verify: `cargo test` pass.

**Phase K gate:** complete_auth integration test passes ✓

---

### Phase L — ensure_valid + logout

**Phase goal:** Startup refresh and logout work.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | L.1 | `load_credentials` + `logout` | K |
| [ ] | L.2 | `ensure_valid_credentials` (refresh path) | L.1 |
| [ ] | L.3 | Tests: expired+refresh, expired no refresh, absent creds | L.2 |

#### L.1 — Load + logout

- [ ] **Leaf done** — `load_credentials` delegates to store; `logout` calls `clear`; verify: `cargo test` pass.

#### L.2 — ensure_valid

- [ ] **Leaf done** — `ensure_valid_credentials` per §2.5; verify: `cargo build` pass.

#### L.3 — ensure_valid tests

- [ ] **Leaf done** — mocked refresh for expired creds; `RefreshUnavailable` when no refresh token; verify: `cargo test` pass.

**Phase L gate:** ensure_valid tests pass ✓

---

### Phase M — users/me proof

**Phase goal:** Minimal authenticated user fetch proves access token works.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | M.1 | `AuthenticatedUser` + `fetch_current_user` | L |
| [ ] | M.2 | Mocked users/me test | M.1 |

#### M.1 — Fetch helper

- [ ] **Leaf done** — `fetch_current_user` per §2.5 with `TODO(phase-2)` relocation comment; verify: `cargo build` pass.

#### M.2 — Mock test

- [ ] **Leaf done** — `tiny_http` returns spike-shaped `users/me` JSON; verify: `cargo test` pass.

**Phase M gate:** users/me mock test passes ✓

---

### Phase N — Headless CLI

**Phase goal:** `xbook auth` subcommand exercises the vertical slice manually.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | N.1 | `main.rs` subcommand routing | M |
| [ ] | N.2 | `auth`, `auth status`, `auth logout` handlers | N.1 |

#### N.1 — Routing

- [ ] **Leaf done** — `main.rs` dispatches `auth` subcommands per §2.7; verify: `cargo build` pass.

#### N.2 — Handlers

- [ ] **Leaf done** — interactive `auth` flow prints URL, reads stdin, completes auth, prints user name; `status`/`logout` behave per §2.7; verify: `cargo build` pass.

**Phase N gate:** `cargo build` produces `xbook` binary with auth subcommands ✓

---

### Phase O — Integration gate

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | O.1 | Confirm required tests + re-exports | N |
| [ ] | O.2 | Full toolchain check | O.1 |
| [ ] | O.3 | Manual live API smoke (operator) | O.2 |

#### O.1 — Test inventory

Required tests (may exist from earlier phases):

- [ ] `AuthError` display + `needs_reauth` matrix
- [ ] PKCE challenge correctness (fixed vector)
- [ ] Authorize URL query params
- [ ] Redirect parse: success, mismatch, missing code, OAuth error
- [ ] `TokenResponse` spike JSON deserialize + `token_to_stored_credentials`
- [ ] `TokenResponse` / token redacted `Debug`
- [ ] Mocked token exchange success + 401 failure
- [ ] Mocked refresh success + rotation behavior
- [ ] `StoredCredentials::is_expired`
- [ ] `complete_auth` integration (mock HTTP + temp store)
- [ ] `ensure_valid_credentials` refresh + `RefreshUnavailable`
- [ ] Mocked `fetch_current_user`

Module surface per §2.2:

- [ ] `auth/mod.rs` re-exports `AuthService`, `AuthSession`, `AuthenticatedUser`, PKCE helpers, token helpers, `StoredCredentials`

#### O.2 — Final verification

- [ ] **Leaf done** — run from `/app/xbook`:

```bash
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```

#### O.3 — Manual smoke (operator, not CI)

- [ ] **Leaf done** — with real `XBOOK_CLIENT_ID` / `XBOOK_REDIRECT_URI`, run `xbook auth` and complete browser flow; confirm credentials file written and user line printed. Document pass/fail in PR or session handoff (no automated test required).

**Phase O gate:** all four toolchain commands exit 0 ✓

---

## 4. Agent prompt template (per leaf subtask)

Copy into a new session. Replace `{ID}`, `{TITLE}`, and the scope lines.

```markdown
## Subtask {ID}: {TITLE}

**Crate root:** /app/xbook
**Prerequisite:** {list completed IDs, e.g. "A.1–A.4, B.1"}

### Scope (strict)
- Modify ONLY: {file list}
- Read ONLY: auth-TASK.md §2.{n} and §3.{phase} for {ID}
- Reference: PKCE_X_Authentication_Spike_Report.md §{section} when porting spike logic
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

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full auth-TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Same test failing ≥3 times | Stop; report failing test name and last `cargo test` output; do not rewrite entire `auth/`. |
| Agent implements TUI or `api/client.rs` | Out of scope; stay in `auth/` + minimal `main.rs` subcommand. |
| Agent adds `oauth2` / `clap` / async crates | Remove; manual PKCE + `std::env::args` only. |
| Tests hit real X API or real credentials file | Use `tiny_http` mocks + `temp_store()` only. |
| Agent sends `state` in token POST | Remove; PKCE spec omits `state` at token endpoint (spike §3.5). |
| Agent duplicates `StoredCredentials` in `auth/` | Import/re-export from `storage::credentials` only. |
| Agent calls `Config::load()` inside `AuthService` | Caller loads config once and passes `Config` + store. |
| Token values appear in error `Display` or test assertions | Redact; assert error variant only. |
| Context feels full | End session; hand off with §5 template; next agent takes one new leaf only. |

---

## 7. Mapping to Architecture.md Phase 1

| Architecture item | This task |
|-------------------|-----------|
| `auth/pkce.rs` — PKCE + authorize URL + redirect parse | Full delivery |
| `auth/token.rs` — `TokenResponse`, expiry, exchange/refresh HTTP | Full delivery |
| `auth/service.rs` — start/complete/refresh/logout flows | Full delivery |
| `storage/credentials.rs` — `CredentialStore` | Prerequisite (consume, do not reimplement) |
| `config.rs` — OAuth URLs, client ID, redirect URI, scopes | Prerequisite (read via `Config`) |
| `api/users.rs` — `get_me()` | Minimal proof in `service.rs`; full client deferred Phase 2 |
| `api/client.rs`, bookmark sync | Deferred (Phase 2) |
| TUI auth view | Deferred (Phase 3) |
| Logging | Deferred |
| Worker thread + `mpsc` channels | Deferred (Phase 2 sync coordinator) |

**Next task after this doc:** Phase 2 API client + sync engine (`api/client.rs`, `api/bookmarks.rs`, `api/users.rs` relocation, `sync/coordinator.rs`) per `Architecture.md` §9.

---

## 8. Quick reference — verification commands

```bash
cd /app/xbook
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```

**Manual vertical slice (requires env vars):**

```bash
export XBOOK_CLIENT_ID="..."
export XBOOK_REDIRECT_URI="http://127.0.0.1"
cargo run -- auth
cargo run -- auth status
```