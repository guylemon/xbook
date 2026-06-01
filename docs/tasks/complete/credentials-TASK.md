# Task: Credential Storage (Secure File)

**Crate root:** `/app/xbook` (run all `cargo` commands from here. Paths below are relative to `/app/xbook` unless otherwise noted.)

**Crate name:** `xbook` (see `Cargo.toml`).

**Prerequisite:** Application configuration module complete — see [`config-TASK.md`](config-TASK.md). `Config::credentials_path()` supplies the credentials file location. Persistence layer complete — see [`persistence-TASK.md`](persistence-TASK.md) (no direct dependency, but Phase 0 foundations should be landed before this task).

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement the full storage module in one pass.

---

## 1. High-level requirements

### Goal

Add a `storage/` module that owns secure on-disk credential persistence for XBook:

- Defines the persisted credential document shape (`StoredCredentials`) validated by the auth spike.
- Exposes a `CredentialStore` trait abstracting load/save/clear operations.
- Provides a file-backed implementation writing JSON to `Config::credentials_path()` with restrictive Unix permissions (`0600`).
- Maps I/O and deserialization failures to `AuthError` credential variants via `crate::error::Result<T>`.

Deliver the credential storage foundation needed before Phase 1 auth work (`auth/pkce.rs`, `auth/token.rs`, `auth/service.rs`). Callers pass the credentials file path (from `Config::credentials_path()`); this module does not call `Config::load()`.

### Global success criteria (definition of done)

- [ ] All phases complete (leaf checkboxes in §3).
- [ ] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `/app/xbook`.
- [ ] `src/storage/credentials.rs` and updated `src/lib.rs` match the layout in §2.
- [ ] `FileCredentialStore::load()` returns `Ok(None)` when the credentials file is absent (first launch).
- [ ] `FileCredentialStore::save()` writes pretty-printed JSON and sets `0600` permissions on Unix (best-effort if `chmod` fails).
- [ ] `FileCredentialStore::clear()` removes the file when present; `Ok(())` when already absent.
- [ ] No new top-level error categories; credential failures use `AuthError` variants only.
- [ ] No `thiserror` / `anyhow`; no keychain or encryption crates.

### Out of scope

- OAuth PKCE flow, token exchange, or refresh logic (`auth/` — Phase 1).
- `TokenResponse` and expiry helper methods (`auth/token.rs` — Phase 1; may import `StoredCredentials` from `storage`).
- API client or `GET /2/users/me` (`api/` — Phase 2).
- SQLite access (`persistence/` — already complete).
- Logging setup (deferred Phase 0 item).
- TUI integration.
- Windows ACL / permission APIs (Unix `0600` only for this task; document the limitation in a module comment).
- Encrypting credentials at rest beyond filesystem permissions.
- Loading OAuth client secrets from files (client ID stays in env vars via `config.rs`).

### Target layout

```
/app/xbook/
├── Cargo.toml                          # serde, serde_json, chrono already present
└── src/
    ├── lib.rs                          # pub mod storage;
    └── storage/
        ├── mod.rs                      # module wiring + re-exports
        └── credentials.rs              # StoredCredentials, CredentialStore, FileCredentialStore
```

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 Dependencies

No new runtime dependencies are required. Use existing crate entries:

- `serde` / `serde_json` — JSON serialization
- `chrono` with `serde` feature — `expires_at` timestamp

`tempfile` is already a **dev-dependency** (from persistence tests); reuse it for credential file tests.

### 2.2 `StoredCredentials`

Per `PKCE_X_Authentication_Spike_Report.md` §2.2 and `Architecture.md` §5.3:

```rust
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoredCredentials {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: chrono::DateTime<chrono::Utc>,
}
```

Notes:

- This is the **on-disk document shape** only. Token-exchange response types and expiry computation (`expires_in` → `expires_at` with skew) belong in Phase 1 `auth/token.rs`.
- Phase 1 may re-export this type from `auth::token` for ergonomic imports; do not duplicate the struct in `auth/` during this task.
- Field names must match the spike JSON keys exactly (`access_token`, `refresh_token`, `expires_at`) so files written by the spike remain readable.

Example persisted file:

```json
{
  "access_token": "…",
  "refresh_token": "…",
  "expires_at": "2026-01-01T12:00:00Z"
}
```

### 2.3 `CredentialStore` trait

```rust
pub trait CredentialStore {
    fn load(&self) -> crate::error::Result<Option<StoredCredentials>>;
    fn save(&self, creds: &StoredCredentials) -> crate::error::Result<()>;
    fn clear(&self) -> crate::error::Result<()>;
}
```

| Method | Contract |
|--------|----------|
| `load` | Returns `Ok(None)` if the backing store has no credentials file / empty state. Returns `Ok(Some(creds))` on successful read + deserialize. |
| `save` | Atomically replaces stored credentials (write + restrictive permissions per §2.4). |
| `clear` | Removes stored credentials. `Ok(())` if already absent. |

The trait is synchronous and intended for use from a worker thread or startup path — not from the TUI draw loop directly.

### 2.4 `FileCredentialStore`

```rust
#[derive(Debug, Clone)]
pub struct FileCredentialStore {
    path: std::path::PathBuf,
}
```

| Constructor / method | Behavior |
|---------------------|----------|
| `new(path: PathBuf) -> Self` | Stores path; does not touch the filesystem. |
| `path(&self) -> &Path` | Borrow configured path (useful for tests and logging later). |

**`save(creds)` algorithm:**

1. `create_dir_all` on `path.parent()` when parent is `Some`; on failure → `AuthError::CredentialsIo`.
2. Serialize with `serde_json::to_string_pretty(creds)`; on failure → `AuthError::CredentialsInvalid(message)`.
3. `std::fs::write(&path, json)`; on failure → `AuthError::CredentialsIo`.
4. On Unix (`#[cfg(unix)]`): set permissions to `0o600` via `std::fs::set_permissions` and `std::os::unix::fs::PermissionsExt::set_mode`. If `chmod` fails, **do not** fail the operation — the write already succeeded. (Matches spike best-effort behavior; no logging crate yet.)
5. Return `Ok(())`.

**`load()` algorithm:**

1. If `!path.exists()` → `Ok(None)`.
2. `std::fs::read_to_string(&path)`; on failure → `AuthError::CredentialsIo`.
3. `serde_json::from_str`; on failure → `AuthError::CredentialsInvalid(message)`.
4. Return `Ok(Some(creds))`.

**`clear()` algorithm:**

1. If `!path.exists()` → `Ok(())`.
2. `std::fs::remove_file(&path)`; on failure → `AuthError::CredentialsIo`.
3. Return `Ok(())`.

**Atomicity:** Full atomic rename (`write temp + rename`) is not required for v1. A simple write is acceptable for a personal single-user tool. Document this in a brief code comment on `save`.

### 2.5 `AuthError` expansion (`error.rs`)

Replace the credential-relevant stub surface. Add these variants to `AuthError` (keep `Other(String)` for Phase 1 expansion):

```rust
pub enum AuthError {
    CredentialsIo(std::io::Error),
    CredentialsInvalid(String),
    Other(String),
}
```

| Situation | `AuthError` variant |
|-----------|---------------------|
| `read`, `write`, `remove_file`, `create_dir_all` failure | `CredentialsIo(err)` |
| JSON serialize/deserialize failure | `CredentialsInvalid(message)` |
| Placeholder / future auth errors | `Other(message)` |

**`Display`:**

- `CredentialsIo` → `"credentials io error: {err}"`
- `CredentialsInvalid` → `"invalid credentials file: {msg}"`
- `Other` → `"auth error: {msg}"` (unchanged)

**`std::error::Error::source`:**

- `CredentialsIo` → `Some(&io::Error)`
- Others → `None`

Update `Error::user_message()` only if needed to keep compiling; credential errors may continue using the generic auth line until Phase 1. Do **not** add new top-level `Error` variants.

### 2.6 Module surface (`storage/mod.rs`)

```rust
pub mod credentials;

pub use credentials::{CredentialStore, FileCredentialStore, StoredCredentials};
```

Keep the trait object-free API: callers use `FileCredentialStore` directly or generic bounds on `CredentialStore` in tests.

### 2.7 Error mapping summary

| Situation | Variant |
|-----------|---------|
| Missing credentials file on `load` | `Ok(None)` — not an error |
| Missing file on `clear` | `Ok(())` — not an error |
| Filesystem failures | `AuthError::CredentialsIo` |
| JSON failures | `AuthError::CredentialsInvalid` |

Use `?` with existing `From<AuthError> for Error`.

### 2.8 Test helpers

In `credentials.rs` `#[cfg(test)]`:

```rust
fn sample_credentials() -> StoredCredentials { ... }

fn temp_store() -> (tempfile::TempDir, FileCredentialStore)
```

`temp_store()` creates a `tempfile::TempDir`, builds `FileCredentialStore::new(dir.path().join("credentials.json"))`, and returns both (keep `TempDir` alive for the test).

All credential tests must use `temp_store()` — never read or write `~/.config/xbook/credentials.json`.

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  A[Phase A: Wiring] --> B[Phase B: AuthError variants]
  B --> C[Phase C: StoredCredentials]
  C --> D[Phase D: CredentialStore trait]
  D --> E[Phase E: save + permissions]
  E --> F[Phase F: load]
  F --> G[Phase G: clear]
  G --> H[Phase H: Integration gate]
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — Crate wiring | `A.*` | — | — |
| B — AuthError variants | `B.*` | A | — |
| C — StoredCredentials | `C.*` | B | — |
| D — CredentialStore trait | `D.*` | C | — |
| E — Save + permissions | `E.*` | D | — |
| F — Load | `F.*` | E | — |
| G — Clear | `G.*` | F | — |
| H — Final verification | `H.*` | G | — |

**Recommended serial path:** `A → B → C → D → E → F → G → H`.

---

### Phase A — Crate wiring

**Phase goal:** `storage` module exists; project compiles.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | A.1 | `pub mod storage;` + `storage/mod.rs` stub | — |
| [ ] | A.2 | Create `storage/credentials.rs` with module doc comment | A.1 |
| [ ] | A.3 | Phase A gate: `cargo build` | A.2 |

#### A.1 — Declare module

- [ ] **Leaf done** — `xbook/src/lib.rs` adds `pub mod storage;`; `storage/mod.rs` declares `pub mod credentials;` with module doc comment (credential file I/O ownership, Unix permissions note); verify: `cargo build` pass.

#### A.2 — Placeholder credentials module

- [ ] **Leaf done** — `storage/credentials.rs` exists with brief module-level doc comment stating this module owns the credentials JSON file shape and `CredentialStore` abstraction; verify: `cargo build` pass.

#### A.3 — Phase A gate

- [ ] **Leaf done** — `cargo build` from `/app/xbook` exits 0.

**Phase A gate:** `cargo build` ✓

---

### Phase B — AuthError variants

**Phase goal:** `AuthError` carries credential I/O and parse failures.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | B.1 | Add `CredentialsIo`, `CredentialsInvalid` variants | A |
| [ ] | B.2 | Update `Display`, `source`, and tests | B.1 |

#### B.1 — Variants

- [ ] **Leaf done** — `error.rs` adds `AuthError::CredentialsIo(std::io::Error)` and `AuthError::CredentialsInvalid(String)` per §2.5; keeps `AuthError::Other(String)`; verify: `cargo build` pass.

#### B.2 — Display, source, tests

- [ ] **Leaf done** — `Display` and `Error::source` for new variants per §2.5; update any existing `AuthError` tests that assume only `Other`; add test asserting `CredentialsIo` propagates `source()`; verify: `cargo test` pass.

**Phase B gate:** AuthError credential variant tests pass ✓

---

### Phase C — StoredCredentials

**Phase goal:** Persisted credential document type is defined and serializable.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | C.1 | `StoredCredentials` struct | B |
| [ ] | C.2 | JSON round-trip test | C.1 |

#### C.1 — Struct

- [ ] **Leaf done** — `StoredCredentials` per §2.2 in `credentials.rs`; verify: `cargo build` pass.

#### C.2 — Serde test

- [ ] **Leaf done** — test serializes a sample struct to JSON and deserializes back to equal value (include `refresh_token: Some(...)` and `None` cases); verify: `cargo test` pass.

**Phase C gate:** serde round-trip test passes ✓

---

### Phase D — CredentialStore trait

**Phase goal:** Storage abstraction is defined; `FileCredentialStore` holds a path.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | D.1 | `CredentialStore` trait | C |
| [ ] | D.2 | `FileCredentialStore::new` + `path()` | D.1 |

#### D.1 — Trait

- [ ] **Leaf done** — `CredentialStore` trait per §2.3 (methods may `todo!()` in `FileCredentialStore` impl until Phases E–G); verify: `cargo build` pass.

#### D.2 — File store constructor

- [ ] **Leaf done** — `FileCredentialStore` struct with `new(path: PathBuf) -> Self` and `path(&self) -> &Path` per §2.4; verify: `cargo build` pass.

**Phase D gate:** trait + struct compile ✓

---

### Phase E — Save + permissions

**Phase goal:** Credentials can be written to disk with restrictive Unix permissions.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | E.1 | `save` implementation | D |
| [ ] | E.2 | Test: save creates file with expected JSON | E.1 |
| [ ] | E.3 | Test: Unix permissions `0600` (cfg-gated) | E.2 |

#### E.1 — Save

- [ ] **Leaf done** — `FileCredentialStore::save` per §2.4 (including parent dir creation and best-effort `chmod`); verify: `cargo build` pass.

#### E.2 — Save content test

- [ ] **Leaf done** — test uses `temp_store()`, calls `save(sample_credentials())`, asserts file exists and parsed JSON matches input fields; verify: `cargo test` pass.

#### E.3 — Permissions test (Unix)

- [ ] **Leaf done** — `#[cfg(unix)]` test asserts mode bits are `0o600` (mask with `0o777`) after save; on non-Unix, skip or document N/A in test comment; verify: `cargo test` pass.

**Phase E gate:** save tests pass ✓

---

### Phase F — Load

**Phase goal:** Credentials can be read back; missing file is not an error.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | F.1 | `load` implementation | E |
| [ ] | F.2 | Test: round-trip save → load | F.1 |
| [ ] | F.3 | Test: missing file → `None` | F.1 |
| [ ] | F.4 | Test: invalid JSON → `CredentialsInvalid` | F.1 |

#### F.1 — Load

- [ ] **Leaf done** — `FileCredentialStore::load` per §2.4; verify: `cargo build` pass.

#### F.2 — Round-trip test

- [ ] **Leaf done** — save then load returns `Ok(Some(creds))` equal to input; verify: `cargo test` pass.

#### F.3 — Missing file test

- [ ] **Leaf done** — fresh `temp_store()` without save returns `Ok(None)`; verify: `cargo test` pass.

#### F.4 — Invalid JSON test

- [ ] **Leaf done** — write garbage bytes to credentials path, assert `load()` returns `Err(Error::Auth(AuthError::CredentialsInvalid(_)))`; verify: `cargo test` pass.

**Phase F gate:** load tests pass ✓

---

### Phase G — Clear

**Phase goal:** Stored credentials can be removed (logout foundation).

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | G.1 | `clear` implementation | F |
| [ ] | G.2 | Test: clear after save removes file | G.1 |
| [ ] | G.3 | Test: clear when absent is no-op | G.1 |

#### G.1 — Clear

- [ ] **Leaf done** — `FileCredentialStore::clear` per §2.4; verify: `cargo build` pass.

#### G.2 — Clear after save

- [ ] **Leaf done** — save, clear, assert file does not exist and subsequent `load()` returns `Ok(None)`; verify: `cargo test` pass.

#### G.3 — Clear idempotent

- [ ] **Leaf done** — `clear()` twice (or clear without save) returns `Ok(())`; verify: `cargo test` pass.

**Phase G gate:** clear tests pass ✓

---

### Phase H — Integration gate

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | H.1 | Confirm required tests + module re-exports | G |
| [ ] | H.2 | Full toolchain check | H.1 |

#### H.1 — Test inventory

Required tests (may already exist from earlier phases):

- [ ] `AuthError::CredentialsIo` source propagation
- [ ] `StoredCredentials` JSON round-trip (`Some` and `None` refresh token)
- [ ] Save writes expected JSON content
- [ ] Unix permissions `0600` after save (`#[cfg(unix)]`)
- [ ] Load round-trip after save
- [ ] Load missing file → `None`
- [ ] Load invalid JSON → `CredentialsInvalid`
- [ ] Clear removes file; subsequent load → `None`
- [ ] Clear when absent → `Ok(())`

Module surface per §2.6:

- [ ] `storage/mod.rs` re-exports `CredentialStore`, `FileCredentialStore`, `StoredCredentials`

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
**Prerequisite:** {list completed IDs, e.g. "A.1–A.3, B.1"}

### Scope (strict)
- Modify ONLY: {file list}
- Read ONLY: credentials-TASK.md §2.{n} and §3.{phase} for {ID}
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

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full credentials-TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Same test failing ≥3 times | Stop; report failing test name and last `cargo test` output; do not rewrite entire `credentials.rs`. |
| Agent implements PKCE or token exchange | Out of scope; stop at file I/O and `StoredCredentials` shape. |
| Agent adds keychain / encryption crates | Remove; JSON file + `0600` per Architecture §5.3 only. |
| Tests write to real `~/.config/xbook/credentials.json` | Use `temp_store()` only. |
| Agent calls `Config::load()` inside storage | Callers pass `credentials_path()`; storage stays config-agnostic. |
| `chmod` failure fails `save` | Best-effort only — write success is sufficient per §2.4. |
| Context feels full | End session; hand off with §5 template; next agent takes one new leaf only. |

---

## 7. Mapping to Architecture.md Phase 0

| Architecture item | This task |
|-------------------|-----------|
| `storage/credentials.rs` — `CredentialStore` + secure file JSON | Full delivery |
| `auth/token.rs` — `TokenResponse`, expiry helpers | Deferred (imports `StoredCredentials` later) |
| `auth/pkce.rs`, `auth/service.rs` | Deferred (Phase 1) |
| Logging | Deferred |
| SQLite + migrations | Already delivered (`persistence/`) |
| `config.rs` — `credentials_path()` | Prerequisite (already delivered) |

**Next task after this doc:** Phase 1 authentication core (`auth/pkce.rs`, `auth/token.rs`, `auth/service.rs`) — headless PKCE vertical slice per `Architecture.md` §9 and §11. Logging setup remains an optional parallel Phase 0 item with no task doc yet.

---

## 8. Quick reference — verification commands

```bash
cd /app/xbook
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```