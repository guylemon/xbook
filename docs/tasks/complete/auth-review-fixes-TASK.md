# Task: Authentication Module Review Fixes

**Crate root:** `/app/xbook` (run all `cargo` commands from here. Paths below are relative to `/app/xbook` unless otherwise noted.)

**Crate name:** `xbook` (see `Cargo.toml`).

**Prerequisite:** Authentication core complete — see [`auth-TASK.md`](auth-TASK.md). Application configuration complete — see [`config-TASK.md`](config-TASK.md). This task addresses findings from the Phase 1 auth code review against [`auth-TASK.md`](auth-TASK.md) and [`Architecture.md`](../Architecture.md).

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement all fixes in one pass.

---

## 1. High-level requirements

### Goal

Close the open findings from the Phase 1 authentication module review without changing the overall auth architecture:

1. Align `DEFAULT_SCOPES` with Architecture §5.3 and the validated PKCE spike.
2. Apply consistent HTTP error-body sanitization and truncation to `fetch_current_user` (matching `token.rs`).
3. Wire the headless CLI `xbook auth` entry point to `ensure_valid_credentials()` for proactive refresh on startup.
4. Add missing failure-path tests for `fetch_current_user` and `ensure_valid_credentials` refresh failures.
5. Document deliberate `TokenRejected` mapping choices for non-OAuth API responses.
6. Consolidate duplicated auth test fixtures into shared test support.
7. Harden the test-only token URL override against panic-induced leakage.

Deliver a **review-clean** auth module ready for Phase 2 API client work (`api/users.rs` relocation).

### Global success criteria (definition of done)

- [x] All phases complete (leaf checkboxes in §3).
- [x] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `/app/xbook`.
- [x] `DEFAULT_SCOPES` includes `tweet.read` per Architecture §5.3 and spike-granted scope.
- [x] `fetch_current_user_with_url` sanitizes and truncates non-2xx bodies (no raw token material in `Display`).
- [x] `xbook auth` calls `ensure_valid_credentials()` before starting a new browser flow.
- [x] Mocked tests cover `fetch_current_user` failure paths (401, network, malformed JSON).
- [x] Mocked test covers `ensure_valid_credentials` when refresh returns 401.
- [x] `auth/test_support.rs` (or equivalent) provides shared `sample_config()` / `temp_store()`.
- [x] `with_test_token_url` uses a `Drop` guard so thread-local override is cleared on panic.
- [x] All eight review issues (§1.1) are resolved or explicitly documented as deferred.

### Review findings addressed (§1.1)

| # | Severity | Summary | Phase |
|---|----------|---------|-------|
| 1 | suggestion | `DEFAULT_SCOPES` omits `tweet.read` | A |
| 2 | suggestion | `fetch_current_user` lacks error-body sanitization | B, C |
| 3 | suggestion | CLI `xbook auth` skips proactive refresh | D |
| 4 | suggestion | `fetch_current_user` missing failure-path tests | C |
| 5 | suggestion | No test for refresh 401 leaving stale creds on disk | E |
| 6 | nit | `TokenRejected` used for all non-2xx users/me responses | F |
| 7 | nit | Duplicated `sample_config()` across auth tests | G |
| 8 | nit | `TEST_TOKEN_URL_OVERRIDE` may leak on panic | H |

### Out of scope

- Relocating `fetch_current_user` to `api/users.rs` (Phase 2).
- Clearing credentials automatically on refresh failure (document caller behavior only; optional future enhancement).
- Changing `xbook auth status` to perform refresh (status remains read-only reporting).
- TUI auth view, worker-thread channels, logging setup.
- New HTTP client crates, async runtime, or `oauth2`.
- Re-running manual live API smoke (operator-only; not a gate for this task).

### Target layout (changes)

```
/app/xbook/
└── src/
    ├── config.rs                    # DEFAULT_SCOPES update + test
    ├── main.rs                      # proactive refresh in `xbook auth`
    └── auth/
        ├── mod.rs                   # optional: `#[cfg(test)] mod test_support;`
        ├── http_error.rs            # NEW — shared sanitize/truncate helpers (or `util/http_error.rs`)
        ├── test_support.rs          # NEW — shared test fixtures (#[cfg(test)] only)
        ├── token.rs                 # refactor to use shared helpers; Drop guard
        └── service.rs               # sanitized users/me errors; new tests; doc comments
```

Prefer `auth/http_error.rs` to keep HTTP error hygiene co-located with auth until Phase 2 extracts a general `api/` client.

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 `DEFAULT_SCOPES` (Finding 1)

Update `config.rs`:

```rust
pub const DEFAULT_SCOPES: &str =
    "bookmark.read users.read tweet.read offline.access";
```

| Requirement | Detail |
|-------------|--------|
| Scope set | Minimum `bookmark.read`; recommended `users.read`, `tweet.read`, `offline.access` per Architecture §5.3 |
| Spike alignment | Matches granted scope observed in PKCE spike: `users.read tweet.read offline.access bookmark.read` (order in string is not significant to OAuth) |
| `Config::load` | Continues assigning `scopes: DEFAULT_SCOPES.to_string()` — no env override |

Add a unit test in `config.rs` asserting `DEFAULT_SCOPES` contains each required scope substring.

### 2.2 Shared HTTP error helpers (Finding 2)

Extract from `auth/token.rs` into `auth/http_error.rs` (or equivalent):

```rust
pub const HTTP_ERROR_BODY_MAX_LEN: usize = 512;

pub fn sanitize_error_body(body: &str) -> String;
pub fn truncate_for_error(body: &str) -> String;
pub fn api_error_message(status: u16, body: &str) -> String;
```

| Function | Contract |
|----------|----------|
| `sanitize_error_body` | Parse JSON when possible; redact `access_token` and `refresh_token` keys; fall back to regex-style redaction for malformed JSON |
| `truncate_for_error` | Return body unchanged if `len <= HTTP_ERROR_BODY_MAX_LEN`; else `body[..MAX] + "..."` |
| `api_error_message` | If body non-empty after trim → `truncate_for_error(sanitize_error_body(trimmed))`; else HTTP canonical reason or `"HTTP {status}"` |

`auth/token.rs` re-exports or uses these helpers; `TOKEN_ERROR_BODY_MAX_LEN` becomes an alias to `HTTP_ERROR_BODY_MAX_LEN` or is removed in favor of the shared constant.

Keep helpers **pub(crate)** unless Phase 2 `api/` needs them — then re-export from `auth/mod.rs` temporarily.

### 2.3 `fetch_current_user` error mapping (Findings 2, 6)

Update `fetch_current_user_with_url` in `auth/service.rs`:

| Response | Mapping |
|----------|---------|
| Transport failure | `AuthError::Network` |
| HTTP 2xx, JSON parse failure | `AuthError::TokenRejected { status, message: serde message }` |
| HTTP 2xx, success | `Ok(AuthenticatedUser)` |
| HTTP non-2xx | `AuthError::TokenRejected { status, message: api_error_message(status, &raw_body) }` |

**Documentation (Finding 6):** Add a module-level comment on `fetch_current_user` stating:

- All non-2xx users/me responses map to `TokenRejected` for Phase 1 simplicity.
- `Error::needs_reauth()` remains `true` only for status 401/403.
- Phase 2 `api/users.rs` may split rate limits (429) and other API errors to `ApiError` / `AuthError::Other`.

Do **not** change `needs_reauth()` behavior in this task.

### 2.4 Headless CLI proactive refresh (Finding 3)

Update `run_auth_interactive` in `main.rs`:

```
1. AuthService from auth_service() (unchanged)
2. match ensure_valid_credentials():
     Ok(creds) → println!("credentials already valid until {}", creds.expires_at); return Ok(())
     Err(Error::Auth(RefreshUnavailable)) → fall through to browser flow (step 3)
     Err(other) → return Err(other)   // network, I/O, etc.
3. start_auth() → print URL + instructions (unchanged)
4. read stdin redirect paste (unchanged)
5. complete_auth() → fetch_current_user() → print authenticated line (unchanged)
```

`xbook auth status` and `xbook auth logout` remain unchanged (read-only status; no refresh side effects).

### 2.5 Test support module (Finding 7)

Create `auth/test_support.rs` (compiled under `#[cfg(test)]` only):

```rust
pub fn sample_config() -> crate::config::Config;
pub fn temp_store() -> (tempfile::TempDir, crate::storage::FileCredentialStore);
```

| Helper | Contract |
|--------|----------|
| `sample_config` | Same fields as existing per-module copies: test client ID, `http://127.0.0.1` redirect, `DEFAULT_SCOPES`, temp config/data dirs |
| `temp_store` | `tempfile::tempdir()` + `FileCredentialStore::new(dir.join("credentials.json"))` |

Wire from `auth/mod.rs`:

```rust
#[cfg(test)]
mod test_support;
```

Remove duplicate `sample_config()` / `temp_store()` from `pkce.rs`, `token.rs`, and `service.rs` tests; import from `crate::auth::test_support`.

### 2.6 `with_test_token_url` Drop guard (Finding 8)

Replace manual clear in `with_test_token_url` with a guard struct:

```rust
struct TestTokenUrlGuard(Option<String>);

impl Drop for TestTokenUrlGuard {
    fn drop(&mut self) {
        TEST_TOKEN_URL_OVERRIDE.with(|slot| *slot.borrow_mut() = None);
    }
}
```

Set override in guard constructor; `with_test_token_url` holds guard for closure lifetime. Panics inside `f()` must still clear override.

### 2.7 New tests (Findings 4, 5)

**`fetch_current_user` failure paths** (`auth/service.rs` `mod tests`):

| Test | Assert |
|------|--------|
| 401 mock | `Err(TokenRejected { status: 401, .. })`; `needs_reauth()` true; message does not contain bearer token |
| Network (closed port) | `Err(Network(_))` |
| Malformed JSON 200 | `Err(TokenRejected { status: 200, .. })` |
| Non-2xx body with fake `access_token` field | Message contains `[redacted]` or omits secret value |

**`ensure_valid_credentials` refresh failure** (`auth/service.rs` `mod tests`):

| Test | Assert |
|------|--------|
| Expired creds + mock refresh 401 | `Err(TokenRejected { status: 401, .. })`; `needs_reauth()` true; credentials file still present (document stale-cred behavior) |

Use existing `MockTokenServer` / `with_test_token_url` patterns from `auth/token.rs` tests.

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  A[Phase A: Scopes] --> B[Phase B: HTTP error helpers]
  B --> C[Phase C: users/me sanitize + failure tests]
  B --> E[Phase E: Refresh 401 test]
  C --> D[Phase D: CLI proactive refresh]
  C --> F[Phase F: Error mapping docs]
  G[Phase G: Test support] --> I[Phase I: Integration gate]
  H[Phase H: Drop guard] --> I
  D --> I
  E --> I
  F --> I
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — Scopes alignment | `A.*` | — | — |
| B — HTTP error helpers | `B.*` | A | — |
| C — users/me errors + tests | `C.*` | B | — |
| D — CLI proactive refresh | `D.*` | C | E, F |
| E — Refresh 401 test | `E.*` | B | D, F |
| F — Error mapping docs | `F.*` | C | D, E |
| G — Test support consolidation | `G.*` | — | A–F (after C tests exist) |
| H — Drop guard | `H.*` | — | G |
| I — Integration gate | `I.*` | D, E, F, G, H | — |

**Recommended serial path:** `A → B → C → E → D → F → G → H → I`.

Phase G can start after C (once new tests exist to migrate) but is sequenced before I so consolidation does not invalidate freshly added tests.

---

### Phase A — Scopes alignment

**Phase goal:** `DEFAULT_SCOPES` includes `tweet.read` and is tested.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | A.1 | Update `DEFAULT_SCOPES` constant | — |
| [x] | A.2 | Add scope assertion test | A.1 |

#### A.1 — Update constant

- [x] **Leaf done** — `config.rs` sets `DEFAULT_SCOPES` per §2.1; verify: `cargo build` pass.

#### A.2 — Scope test

- [x] **Leaf done** — `config.rs` `mod tests` asserts `DEFAULT_SCOPES` contains `bookmark.read`, `users.read`, `tweet.read`, and `offline.access`; verify: `cargo test config` pass.

**Phase A gate:** scope test passes ✓

---

### Phase B — HTTP error helpers

**Phase goal:** Sanitization/truncation logic is shared between token and users/me paths.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | B.1 | Create `auth/http_error.rs` with shared helpers | A |
| [x] | B.2 | Refactor `token.rs` to use shared module | B.1 |
| [x] | B.3 | Move/adapt existing sanitize tests | B.2 |

#### B.1 — New module

- [x] **Leaf done** — `auth/http_error.rs` implements §2.2; `auth/mod.rs` adds `mod http_error;` (private); verify: `cargo build` pass.

#### B.2 — Token refactor

- [x] **Leaf done** — `token.rs` delegates to `http_error` helpers; remove duplicated private functions; verify: `cargo build` pass.

#### B.3 — Helper tests

- [x] **Leaf done** — existing `test_sanitize_error_body_redacts_json_token_fields` and truncation tests pass (in `http_error.rs` or `token.rs`); verify: `cargo test auth::token` pass.

**Phase B gate:** token HTTP tests pass ✓

---

### Phase C — users/me sanitization + failure tests

**Phase goal:** `fetch_current_user` error bodies match token-endpoint hygiene; failure paths tested.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | C.1 | Apply `api_error_message` to `fetch_current_user_with_url` | B |
| [x] | C.2 | 401 + redaction test | C.1 |
| [x] | C.3 | Network + malformed JSON tests | C.1 |

#### C.1 — Sanitized errors

- [x] **Leaf done** — non-2xx branch in `fetch_current_user_with_url` uses `api_error_message`; verify: `cargo build` pass.

#### C.2 — 401 test

- [x] **Leaf done** — mock `tiny_http` returns 401 JSON; assert `TokenRejected`, `needs_reauth()` true, error `Display` does not contain the bearer token sent in `Authorization` header; verify: `cargo test` pass.

#### C.3 — Network + malformed JSON tests

- [x] **Leaf done** — tests for closed-port `Network` and 200 non-JSON body → `TokenRejected`; verify: `cargo test auth::service` pass.

**Phase C gate:** users/me failure tests pass ✓

---

### Phase D — CLI proactive refresh

**Phase goal:** `xbook auth` refreshes expired credentials before forcing browser re-auth.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | D.1 | Update `run_auth_interactive` flow | C |
| [x] | D.2 | Document CLI behavior in `main.rs` comment | D.1 |

#### D.1 — Interactive flow

- [x] **Leaf done** — `main.rs` `run_auth_interactive` implements §2.4; `RefreshUnavailable` falls through to `start_auth()`; other errors propagate; verify: `cargo build` pass.

#### D.2 — Module comment

- [x] **Leaf done** — brief comment above `run_auth_interactive` notes Architecture §7.2 alignment via `ensure_valid_credentials()`; verify: `cargo clippy --all-targets` pass.

**Phase D gate:** `cargo build` ✓

**Manual check (operator, not CI):** With expired on-disk creds and valid refresh token, `xbook auth` refreshes without printing a new authorize URL.

---

### Phase E — Refresh 401 integration test

**Phase goal:** `ensure_valid_credentials` refresh failure is tested and documented.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | E.1 | Mock refresh 401 test | B |
| [x] | E.2 | Document stale-credential behavior | E.1 |

#### E.1 — Refresh failure test

- [x] **Leaf done** — seed expired creds with refresh token; mock token server returns 401; assert `ensure_valid_credentials()` returns `TokenRejected { status: 401, .. }` and `needs_reauth()` true; credentials file still on disk; verify: `cargo test` pass.

#### E.2 — Caller documentation

- [x] **Leaf done** — `ensure_valid_credentials` doc comment notes: on refresh 401/403 callers should start new OAuth (via `needs_reauth()`); credentials are not auto-cleared in Phase 1; verify: `cargo doc --no-deps` builds (optional).

**Phase E gate:** refresh 401 test passes ✓

---

### Phase F — Error mapping documentation

**Phase goal:** Deliberate `TokenRejected` mapping for users/me is documented (Finding 6).

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | F.1 | Expand `fetch_current_user` docs per §2.3 | C |

#### F.1 — Documentation

- [x] **Leaf done** — `fetch_current_user` and/or `auth/service.rs` module docs state Phase 1 maps all users/me non-2xx to `TokenRejected`; `needs_reauth()` limited to 401/403; Phase 2 may refine; verify: `cargo build` pass.

**Phase F gate:** doc comment present ✓

---

### Phase G — Test support consolidation

**Phase goal:** Shared auth test fixtures eliminate duplication (Finding 7).

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | G.1 | Create `auth/test_support.rs` | C |
| [x] | G.2 | Migrate `pkce.rs` tests | G.1 |
| [x] | G.3 | Migrate `token.rs` and `service.rs` tests | G.2 |

#### G.1 — Test support module

- [x] **Leaf done** — `auth/test_support.rs` per §2.5; `#[cfg(test)] mod test_support;` in `auth/mod.rs`; verify: `cargo test` pass.

#### G.2 — pkce migration

- [x] **Leaf done** — remove local `sample_config()` from `pkce.rs` tests; use `test_support::sample_config()`; verify: `cargo test auth::pkce` pass.

#### G.3 — token + service migration

- [x] **Leaf done** — remove duplicate helpers from `token.rs` and `service.rs` tests; use `test_support`; verify: `cargo test auth` pass.

**Phase G gate:** all auth tests pass ✓

---

### Phase H — Drop guard for test URL override

**Phase goal:** Thread-local token URL override is panic-safe (Finding 8).

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | H.1 | Implement `TestTokenUrlGuard` | B |
| [x] | H.2 | Optional panic-safety test | H.1 |

#### H.1 — Guard struct

- [x] **Leaf done** — `with_test_token_url` uses `Drop` guard per §2.6; verify: `cargo test auth::token` pass.

#### H.2 — Panic-safety test (optional)

- [x] **Leaf done** — test spawns thread, panics inside `with_test_token_url`, asserts subsequent call on same thread does not hit stale URL (or document why skipped); verify: `cargo test` pass.

**Phase H gate:** token override tests pass ✓

---

### Phase I — Integration gate

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | I.1 | Confirm review finding checklist | D, E, F, G, H |
| [x] | I.2 | Full toolchain check | I.1 |

#### I.1 — Finding checklist

- [x] Finding 1 — `tweet.read` in `DEFAULT_SCOPES` + test
- [x] Finding 2 — users/me uses shared sanitization
- [x] Finding 3 — CLI calls `ensure_valid_credentials()`
- [x] Finding 4 — users/me failure-path tests
- [x] Finding 5 — refresh 401 integration test
- [x] Finding 6 — error mapping documented
- [x] Finding 7 — `test_support` consolidated
- [x] Finding 8 — `Drop` guard on URL override

#### I.2 — Final verification

- [x] **Leaf done** — run from `/app/xbook`:

```bash
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```

**Phase I gate:** all four commands exit 0 ✓

---

## 4. Agent prompt template (per leaf subtask)

Copy into a new session. Replace `{ID}`, `{TITLE}`, and the scope lines.

```markdown
## Subtask {ID}: {TITLE}

**Crate root:** /app/xbook
**Prerequisite:** {list completed IDs, e.g. "A.1–A.2, B.1–B.3"}

### Scope (strict)
- Modify ONLY: {file list}
- Read ONLY: auth-review-fixes-TASK.md §2.{n} and §3.{phase} for {ID}
- Reference: auth-TASK.md and Architecture.md §5.3 / §7.2 when behavior is ambiguous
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

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full auth-review-fixes-TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Same test failing ≥3 times | Stop; report failing test name and last `cargo test` output; do not rewrite entire `auth/`. |
| Agent relocates `fetch_current_user` to `api/` | Out of scope until Phase 2; keep changes in `auth/service.rs`. |
| Agent changes `needs_reauth()` matrix | Out of scope; behavior is correct per auth-TASK §2.6. |
| Agent adds credential auto-clear on refresh failure | Out of scope; document only (Phase E). |
| Tests hit real X API | Use `tiny_http` mocks + `with_test_token_url` only. |
| Token values in error `Display` or test output | Redact; assert variant and redaction only. |
| `config-TASK.md` scope string drift | Update `config-TASK.md` §2.1 `DEFAULT_SCOPES` row in Phase A if docs must stay in sync. |
| Context feels full | End session; hand off with §5 template; next agent takes one new leaf only. |

---

## 7. Mapping to Architecture.md

| Architecture item | This task |
|-------------------|-----------|
| §5.3 recommended scopes include `tweet.read` | Phase A |
| §5.3 proactive refresh on startup | Phase D (CLI); library already has `ensure_valid_credentials` |
| §5.3 token hygiene in errors | Phases B, C |
| §7.2 launch with stored creds → refresh if expired | Phase D |
| Phase 2 `api/users.rs` relocation | Unchanged; docs in Phase F prepare handoff |

**Next task after this doc:** Phase 2 API client + sync engine per `Architecture.md` §9 (`api/client.rs`, `api/bookmarks.rs`, `api/users.rs` relocation).

---

## 8. Quick reference — verification commands

```bash
cd /app/xbook
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```

**Targeted test subsets during development:**

```bash
cargo test auth::pkce
cargo test auth::token
cargo test auth::service
cargo test config::
```

**Manual CLI check (requires env vars + expired creds with refresh token):**

```bash
export XBOOK_CLIENT_ID="..."
export XBOOK_REDIRECT_URI="http://127.0.0.1"
cargo run -- auth
```