# Task: Authentication Module Review Fixes (Round 2)

**Crate root:** `/app/xbook` (run all `cargo` commands from here. Paths below are relative to `/app/xbook` unless otherwise noted.)

**Crate name:** `xbook` (see `Cargo.toml`).

**Prerequisite:** Authentication core complete — see [`auth-TASK.md`](auth-TASK.md). First review-fix pass complete — see [`auth-review-fixes-TASK.md`](auth-review-fixes-TASK.md). This task addresses the seven open findings from the high-effort Phase 1 auth review (June 2026) against [`auth-TASK.md`](auth-TASK.md) and [`Architecture.md`](../Architecture.md).

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement all fixes in one pass.

---

## 1. High-level requirements

### Goal

Close the open findings from the second Phase 1 authentication module review without changing the overall auth architecture:

1. Align the headless CLI with Architecture §7.2: fall through to browser re-auth when refresh fails with `needs_reauth()` (401/403).
2. Fix UTF-8-safe truncation in shared HTTP error helpers (prevent panic on multibyte bodies).
3. Harden JSON token redaction (recursive + improved text fallback).
4. Document refresh-success / save-failure hazard in `ensure_valid_credentials`.
5. Validate pasted redirect URLs against configured `redirect_uri` (defense in depth).
6. Document single-instance expectation for concurrent refresh (or add advisory lock).
7. Optionally harden CSRF `state` comparison (constant-time; deferrable nit).

Deliver a **review-clean** auth module ready for Phase 2 API client work.

### Global success criteria (definition of done)

- [x] All phases complete (leaf checkboxes in §3).
- [x] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `/app/xbook`.
- [x] `xbook auth` falls through to `start_auth()` when `ensure_valid_credentials()` fails with `needs_reauth() == true`.
- [x] `truncate_for_error` never panics on multibyte UTF-8 bodies at the max-length boundary.
- [x] `sanitize_error_body` redacts `access_token` / `refresh_token` at any JSON depth; text fallback tolerates whitespace after `:`.
- [x] `ensure_valid_credentials` documents refresh-then-save failure hazard.
- [x] `parse_redirect_url` rejects redirect URLs whose origin/path do not match `config.redirect_uri`.
- [x] Single-instance / concurrent-refresh behavior is documented (or file lock implemented).
- [x] All seven review issues (§1.1) are resolved or explicitly documented as deferred.

### Review findings addressed (§1.1)

| # | Severity | Summary | Phase |
|---|----------|---------|-------|
| 1 | bug | CLI does not re-auth after refresh 401/403 | A |
| 2 | bug | `truncate_for_error` panics on UTF-8 boundary | B |
| 3 | suggestion | Refresh success + `save` failure can orphan tokens | C |
| 4 | suggestion | Nested / malformed JSON token redaction gaps | D |
| 5 | suggestion | Redirect URL origin not validated | E |
| 6 | suggestion | No cross-process lock on refresh | F |
| 7 | nit | Non-constant-time `state` comparison | G (optional) |

### Out of scope

- Relocating `fetch_current_user` to `api/users.rs` (Phase 2).
- Atomic credential persistence refactor in `storage/credentials.rs` (document hazard only in Phase C; atomic save is a future enhancement).
- Auto-clearing credentials on refresh failure (callers may clear during re-auth in Phase A).
- Changing `xbook auth status` to perform refresh (status remains read-only).
- TUI auth view, worker-thread channels, logging setup.
- New HTTP client crates, async runtime, or `oauth2`.
- Adding `subtle` dependency unless Phase G is explicitly executed.
- Re-running manual live API smoke (operator-only; not a gate for this task).

### Target layout (changes)

```
/app/xbook/
└── src/
    ├── main.rs                      # needs_reauth fall-through; optional CLI tests
    └── auth/
        ├── http_error.rs            # UTF-8-safe truncate; recursive sanitize
        ├── pkce.rs                  # redirect_uri validation; optional constant-time state
        ├── service.rs               # pass redirect_uri to parser; refresh/save docs; lock docs
        └── mod.rs                   # unchanged unless re-exports needed
```

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 CLI re-auth fall-through (Finding 1)

Update `run_auth_interactive` in `main.rs`:

```
1. AuthService from auth_service() (unchanged)
2. match ensure_valid_credentials():
     Ok(creds) → println!("credentials already valid until {}", creds.expires_at); return Ok(())
     Err(err) if err.needs_reauth() → fall through to browser flow (step 3)
     Err(err) => return Err(err)   // network, I/O, non-reauth token errors, etc.
3. Optionally println a short message: "session expired; starting re-authentication"
4. start_auth() → print URL + instructions (unchanged)
5. read stdin redirect paste (unchanged)
6. complete_auth() → fetch_current_user() → print authenticated line (unchanged)
```

| Requirement | Detail |
|-------------|--------|
| `needs_reauth()` true cases | `RefreshUnavailable`, `StateMismatch`, `TokenRejected` with status 401 or 403 |
| Stale creds on disk | Phase 1: do not auto-clear before browser flow; `complete_auth` overwrites on success |
| `xbook auth status` / `logout` | Unchanged |

**Optional:** Add a `#[cfg(test)]` unit test module in `main.rs` (or integration test) that exercises the `needs_reauth` branch logic via a small extracted helper — only if it keeps `main.rs` testable without spawning the full binary.

### 2.2 UTF-8-safe truncation (Finding 2)

Update `truncate_for_error` in `auth/http_error.rs`:

```rust
pub(crate) fn truncate_for_error(body: &str) -> String {
    if body.len() <= HTTP_ERROR_BODY_MAX_LEN {
        body.to_string()
    } else {
        let end = body.floor_char_boundary(HTTP_ERROR_BODY_MAX_LEN);
        format!("{}...", &body[..end])
    }
}
```

| Requirement | Detail |
|-------------|--------|
| No panic | Truncation boundary must be a valid UTF-8 char boundary |
| Suffix | Append `"..."` only when truncating |
| `floor_char_boundary` | Available on `str` in Rust 1.75+; project uses edition 2024 — no new dependency |

**Test:** Body of 600+ bytes where byte index 512 falls inside a multibyte character (e.g. repeated `é` or CJK). Assert result length ≤ `HTTP_ERROR_BODY_MAX_LEN + 3` and `truncate_for_error(&body)` does not panic.

### 2.3 Recursive JSON sanitization (Finding 4)

Update `sanitize_error_body` in `auth/http_error.rs`:

| Step | Behavior |
|------|----------|
| JSON parse success | Walk `serde_json::Value` recursively; at every object, replace `access_token` and `refresh_token` string values with `"[redacted]"` |
| JSON parse failure | Fall back to `redact_token_fields_in_text` |
| Text fallback | Match `"field"` followed by optional whitespace, `:`, optional whitespace, then `"value"` |

Keep redaction keys limited to `access_token` and `refresh_token` (do not redact arbitrary nested keys).

**New tests in `http_error.rs`:**

| Test | Assert |
|------|--------|
| Nested tokens | `{"error":{"access_token":"secret"}}` → no `secret` in output |
| Spaced malformed JSON | `{ "access_token": "secret" }` → no `secret` when JSON parse fails |
| Top-level (regression) | Existing `test_sanitize_error_body_redacts_json_token_fields` still passes |

### 2.4 Refresh / save failure documentation (Finding 3)

Expand `ensure_valid_credentials` doc comment in `auth/service.rs`:

- Order of operations: `load` → optional `refresh_access_token` → `token_to_stored_credentials_with_refresh` → `store.save`.
- If refresh succeeds but `save` fails, new tokens exist only in memory and are lost; the on-disk refresh token may already be invalidated server-side if rotation occurred.
- Callers should treat save failures after refresh as requiring re-auth (`needs_reauth()` may be false for pure I/O — document that callers may need to start a new OAuth flow manually).
- Phase 2 may add atomic credential writes in `storage/credentials.rs`.

Do **not** add a new `AuthError` variant in this task unless a leaf explicitly requires it.

### 2.5 Redirect URI validation (Finding 5)

Add redirect URI matching to redirect parsing.

**Preferred API** — extend `parse_redirect_url`:

```rust
pub fn parse_redirect_url(
    pasted: &str,
    expected_state: &str,
    expected_redirect_uri: &str,
) -> crate::error::Result<RedirectParams>;
```

| Step | Behavior |
|------|----------|
| After URL parse, before query extraction | Normalize `parsed` and `expected_redirect_uri` as `url::Url` values |
| Compare | `scheme`, `host` (case-insensitive ASCII), `port`, and `path` must match |
| Mismatch | `AuthError::RedirectInvalid("redirect url does not match configured redirect_uri")` |
| Query / fragment | Ignored for comparison (OAuth redirects vary in query) |

**Call site:** `AuthService::complete_auth` passes `&self.config.redirect_uri`.

**Tests in `pkce.rs`:**

| Test | Assert |
|------|--------|
| Happy path | `http://127.0.0.1?code=abc&state=xyz` with expected `http://127.0.0.1` → Ok |
| Host mismatch | `http://evil.example?code=abc&state=xyz` → `RedirectInvalid` with mismatch message |
| Port mismatch | `http://127.0.0.1:9?...` vs expected `http://127.0.0.1` → mismatch |
| Path mismatch | `http://127.0.0.1/callback?...` vs expected `http://127.0.0.1` → mismatch |

Update `auth/mod.rs` re-export if signature changes (same function name).

### 2.6 Concurrent refresh documentation (Finding 6)

**Minimum (Phase F.1):** Add documentation to `ensure_valid_credentials` and/or `auth/mod.rs`:

- XBook does not acquire a cross-process lock on the credentials file in Phase 1.
- Running two `xbook` processes that refresh simultaneously may race on refresh-token rotation.
- Operators should avoid concurrent auth/refresh against the same credentials file.

**Optional (Phase F.2):** Advisory file lock around load→refresh→save using `std` only:

- On Unix: `libc::flock` or `rustix` — **prefer documenting only** unless the operator requests lock implementation.
- If implemented: lock file adjacent to credentials path; release on drop; test with two threads in `service.rs` tests.

Default path: **document only** (F.1). F.2 is explicitly optional and may be marked deferred in the integration gate.

### 2.7 Constant-time state comparison (Finding 7, optional)

If executing Phase G, update `parse_redirect_url` in `auth/pkce.rs`:

```rust
use subtle::ConstantTimeEq;

if state.len() != expected_state.len()
    || !state.as_bytes().ct_eq(expected_state.as_bytes()).into()
{
    return Err(crate::error::AuthError::StateMismatch.into());
}
```

| Requirement | Detail |
|-------------|--------|
| Dependency | Add `subtle = "2"` to `[dependencies]` only if this phase runs |
| Length mismatch | Return `StateMismatch` without short-circuiting on content |
| Tests | Existing `parse_redirect_url_state_mismatch` tests must still pass |

**Deferral:** Phase G may be skipped; mark Finding 7 deferred in Phase H checklist with rationale (negligible risk for local CLI).

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  B[Phase B: UTF-8 truncate] --> D[Phase D: Recursive sanitize]
  A[Phase A: CLI re-auth] --> H[Phase H: Integration gate]
  C[Phase C: Refresh/save docs] --> H
  D --> H
  E[Phase E: Redirect URI validate] --> H
  F[Phase F: Concurrent refresh docs] --> H
  G[Phase G: Constant-time state] --> H
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — CLI re-auth fall-through | `A.*` | — | B, C |
| B — UTF-8-safe truncation | `B.*` | — | A, C |
| C — Refresh/save docs | `C.*` | — | A, B |
| D — Recursive sanitization | `D.*` | B | E, F |
| E — Redirect URI validation | `E.*` | — | D, F |
| F — Concurrent refresh docs | `F.*` | — | D, E |
| G — Constant-time state (optional) | `G.*` | E | — |
| H — Integration gate | `H.*` | A, C, D, E, F | G optional |

**Recommended serial path:** `B → D → A → C → E → F → (G optional) → H`.

Phase A is user-facing and should complete before the integration gate even though it can start in parallel with B.

---

### Phase A — CLI re-auth fall-through

**Phase goal:** `xbook auth` starts a browser OAuth flow when refresh fails with 401/403.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | A.1 | Update `run_auth_interactive` match arms | — |
| [x] | A.2 | Add comment + manual test notes | A.1 |

#### A.1 — Interactive flow

- [x] **Leaf done** — `main.rs` implements §2.1: `needs_reauth()` errors fall through to `start_auth()`; other errors propagate; verify: `cargo build` pass.

#### A.2 — Documentation

- [x] **Leaf done** — comment above `run_auth_interactive` notes Architecture §7.2 alignment for refresh 401/403 → browser re-auth; verify: `cargo clippy --all-targets` pass.

**Phase A gate:** `cargo build` ✓

**Manual check (operator, not CI):** With expired creds and invalid/revoked refresh token on disk, `xbook auth` prints a new authorize URL instead of exiting with `token request failed (401)`.

---

### Phase B — UTF-8-safe truncation

**Phase goal:** `truncate_for_error` never panics on multibyte UTF-8.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | B.1 | Implement `floor_char_boundary` truncation | — |
| [x] | B.2 | Multibyte truncation test | B.1 |

#### B.1 — Fix truncation

- [x] **Leaf done** — `http_error.rs` `truncate_for_error` per §2.2; verify: `cargo build` pass.

#### B.2 — Regression test

- [x] **Leaf done** — test with non-ASCII body longer than 512 bytes; assert no panic and output ends with `"..."`; verify: `cargo test auth::http_error` pass.

**Phase B gate:** http_error tests pass ✓

---

### Phase C — Refresh / save failure documentation

**Phase goal:** `ensure_valid_credentials` documents refresh-then-save hazard.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | C.1 | Expand `ensure_valid_credentials` doc comment | — |

#### C.1 — Documentation

- [x] **Leaf done** — `service.rs` doc comment per §2.4; verify: `cargo build` pass.

**Phase C gate:** doc comment present ✓

---

### Phase D — Recursive JSON sanitization

**Phase goal:** Token redaction works for nested and malformed JSON bodies.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | D.1 | Recursive `sanitize_error_body` | B |
| [x] | D.2 | Improved text fallback + tests | D.1 |

#### D.1 — Recursive walk

- [x] **Leaf done** — `http_error.rs` walks `serde_json::Value` tree per §2.3; verify: `cargo build` pass.

#### D.2 — Tests

- [x] **Leaf done** — nested JSON and spaced-malformed JSON tests per §2.3; existing sanitize test still passes; verify: `cargo test auth::http_error` pass.

**Phase D gate:** http_error tests pass ✓

---

### Phase E — Redirect URI validation

**Phase goal:** Pasted redirect URLs must match configured `redirect_uri`.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | E.1 | Extend `parse_redirect_url` signature + validation | — |
| [x] | E.2 | Update `complete_auth` call site | E.1 |
| [x] | E.3 | Mismatch + regression tests | E.2 |

#### E.1 — Parser validation

- [x] **Leaf done** — `pkce.rs` adds `expected_redirect_uri` parameter and normalization per §2.5; verify: `cargo build` pass.

#### E.2 — Service wiring

- [x] **Leaf done** — `service.rs` `complete_auth` passes `&self.config.redirect_uri`; verify: `cargo build` pass.

#### E.3 — Tests

- [x] **Leaf done** — happy path + host/port/path mismatch tests per §2.5; existing redirect tests still pass; verify: `cargo test auth::pkce` pass.

**Phase E gate:** pkce redirect tests pass ✓

---

### Phase F — Concurrent refresh documentation

**Phase goal:** Concurrent refresh race is documented for operators.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | F.1 | Document single-instance expectation | — |

#### F.1 — Documentation

- [x] **Leaf done** — `auth/mod.rs` module doc and/or `ensure_valid_credentials` doc per §2.6; verify: `cargo build` pass.

**Phase F gate:** documentation present ✓

**Optional F.2 (deferrable):** Advisory file lock — not required for Phase H gate.

---

### Phase G — Constant-time state comparison (optional)

**Phase goal:** CSRF `state` compared in constant time.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | G.1 | Add `subtle` + constant-time compare | E |
| [ ] | G.2 | Regression tests | G.1 |

#### G.1 — Implementation

- [ ] **Leaf done** — `pkce.rs` per §2.7; `Cargo.toml` adds `subtle`; verify: `cargo build` pass.

#### G.2 — Tests

- [ ] **Leaf done** — existing state mismatch tests pass; verify: `cargo test auth::pkce` pass.

**Phase G gate:** pkce tests pass ✓

**Skip policy:** If skipped, record "Finding 7 deferred — negligible local CLI risk" in Phase H.1.

---

### Phase H — Integration gate

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | H.1 | Confirm review finding checklist | A, C, D, E, F |
| [x] | H.2 | Full toolchain check | H.1 |

#### H.1 — Finding checklist

- [x] Finding 1 — CLI `needs_reauth()` fall-through to browser flow
- [x] Finding 2 — UTF-8-safe `truncate_for_error` + test
- [x] Finding 3 — refresh/save hazard documented
- [x] Finding 4 — recursive sanitize + new tests
- [x] Finding 5 — redirect URI validation wired through `complete_auth`
- [x] Finding 6 — concurrent refresh documented
- [x] Finding 7 — constant-time state **or** explicitly deferred (deferred — negligible local CLI risk)

#### H.2 — Final verification

- [x] **Leaf done** — run from `/app/xbook`:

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
**Prerequisite:** {list completed IDs, e.g. "B.1–B.2"}

### Scope (strict)
- Modify ONLY: {file list}
- Read ONLY: auth-review-fixes-2-TASK.md §2.{n} and §3.{phase} for {ID}
- Reference: auth-TASK.md and Architecture.md §7.2 when behavior is ambiguous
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

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full auth-review-fixes-2-TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Same test failing ≥3 times | Stop; report failing test name and last `cargo test` output; do not rewrite entire `auth/`. |
| Agent relocates `fetch_current_user` to `api/` | Out of scope until Phase 2. |
| Agent changes `needs_reauth()` matrix | Out of scope; behavior is correct per auth-TASK §2.6. |
| Agent adds atomic credential save in `storage/` | Out of scope for this task; document only in Phase C. |
| Agent adds file lock + new syscall crate without F.2 approval | Revert; Phase F default is document-only. |
| `parse_redirect_url` signature change breaks external callers | Only `complete_auth` and `pkce` tests call it; update all call sites in same leaf. |
| Tests hit real X API | Use `tiny_http` mocks + `with_test_token_url` only. |
| Token values in error `Display` or test output | Redact; assert variant and redaction only. |
| Context feels full | End session; hand off with §5 template; next agent takes one new leaf only. |

---

## 7. Mapping to Architecture.md

| Architecture item | This task |
|-------------------|-----------|
| §7.2 refresh failure → force re-auth | Phase A |
| §5.3 token hygiene in errors | Phases B, D |
| §7.1 redirect URL validation before exchange | Phase E |
| §5.3 credential file security | Phase F (concurrency docs) |
| Phase 2 `api/users.rs` relocation | Unchanged |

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
cargo test auth::http_error
cargo test auth::pkce
cargo test auth::service
```

**Manual CLI checks (require env vars):**

```bash
export XBOOK_CLIENT_ID="..."
export XBOOK_REDIRECT_URI="http://127.0.0.1"

# Revoked refresh token on disk → should print new authorize URL (Phase A)
cargo run -- auth

# Valid creds → should print valid until ...
cargo run -- auth status
```