# Task: Unified Application Error Type

**Crate root:** `/app` (Docker execution context: this directory is the Cargo crate root; run all `cargo` commands from here. Paths below are relative to `/app` unless otherwise noted.)

**Crate name:** `xbook` (see `Cargo.toml`).

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement the full module in one pass.

---

## 1. High-level requirements

### Goal

Add a single application-wide error type in `src/error.rs` that:

- Implements `std::error::Error` and `std::fmt::Display` **manually** (stdlib only — no `thiserror`, `anyhow`, or other error-derive crates).
- Exposes `pub type Result<T> = std::result::Result<T, Error>`.
- Groups errors into five categories: **Auth**, **Api**, **Database**, **Ui**, **Config**.
- Provides user-facing text via `user_message()` (separate from technical `Display` output).

Deliver **only** the error module. Do not implement `config.rs`, SQLite, auth flows, HTTP client wiring, or TUI code.

### Global success criteria (definition of done)

- [x] All phases complete (leaf checkboxes in §3).
- [x] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `/app/xbook`.
- [x] `src/error.rs`, `src/lib.rs`, and updated `src/main.rs` match the layout in §2.
- [x] **Config** and **Database** sub-enums are fully implemented.
- [x] **Auth**, **Api**, and **Ui** are minimal stubs (one variant each).
- [x] `Error::user_message()`, `Error::is_fatal()`, and `Error::needs_reauth()` behave per §4.
- [x] No `thiserror` or `anyhow` in `Cargo.toml`; existing Clippy lint settings still pass.

### Out of scope

- Mapping `ureq`, `url`, or OAuth into real `AuthError` / `ApiError` variants.
- Adding `thiserror` or `anyhow`.
- Modules that *consume* these errors (`config.rs`, persistence, UI, etc.).
- Logging setup.

### Target layout

```
/app/
├── Cargo.toml
└── src/
    ├── lib.rs          # pub mod error;
    ├── error.rs        # all error types
    └── main.rs         # main() -> xbook::error::Result<()>
```

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 Top-level `Error`

```rust
#[derive(Debug)]
pub enum Error {
    Auth(AuthError),
    Api(ApiError),
    Database(DatabaseError),
    Ui(UiError),
    Config(ConfigError),
}

pub type Result<T> = std::result::Result<T, Error>;
```

Module-level doc comment: **user-visible** messages must come from `Error::user_message()`, not from `Display`.

On `Error` (implemented across phases E and F):

| Item | Behavior |
|------|----------|
| `Display` | Delegate to inner enum |
| `std::error::Error` | Delegate `source()` to inner enum where applicable |
| `From<SubError>` | One per sub-enum |
| `user_message(&self) -> String` | See §2.5 |
| `is_fatal(&self) -> bool` | See §2.3–2.4 |
| `needs_reauth(&self) -> bool` | Always `false` for this task |

### 2.2 `ConfigError` (full)

| Variant | Purpose |
|---------|---------|
| `EnvVar { name: &'static str }` | Required environment variable missing |
| `Path(String)` | Config/data path cannot be resolved or created |
| `Io(std::io::Error)` | File permission or I/O failure on config paths |

Traits: `Debug`, manual `Display`, manual `std::error::Error`; `source()` returns inner `io::Error` for `Io`.

`Error::is_fatal()` → `true` for all `Error::Config(...)`.

### 2.3 `DatabaseError` (full)

| Variant | Purpose |
|---------|---------|
| `Sqlite(String)` | SQLite operation failed (`String` unless `rusqlite` is already in `Cargo.toml`) |
| `Migration { version: u32, message: String }` | Schema migration failed |
| `Schema(String)` | Data invariant / schema logic violation |

Same manual `Display` / `Error` pattern as `ConfigError`.

`is_fatal`: `true` for `Migration`; `true` for `Sqlite` when it means failing to **open** the database; `false` for other database cases. Document the open-vs-other distinction in a short comment in code.

**`rusqlite`:** If not in `Cargo.toml`, keep `Sqlite(String)`; do not add the dependency.

### 2.4 Stub enums (`AuthError`, `ApiError`, `UiError`)

Each: one variant (e.g. `Other(String)`), plus `Debug`, `Display`, `std::error::Error`. No `From` for external crates.

### 2.5 `user_message()` mappings

| Category | Message |
|----------|---------|
| `Config` | `"Cannot start: "` + brief safe summary (may use inner `Display`; no stack traces) |
| `Database` + `Migration` | `"Database setup failed: "` + brief summary |
| `Database` (other) | `"A database error occurred."` |
| `Auth`, `Api`, `Ui` | `"An internal error occurred."` |

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  A[Phase A: Wiring] --> B[Phase B: ConfigError]
  A --> C[Phase C: DatabaseError]
  A --> D[Phase D: Stubs]
  B --> E[Phase E: Top-level Error]
  C --> E
  D --> E
  E --> F[Phase F: Helpers]
  F --> G[Phase G: Integration gate]
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — Crate wiring | `A.*` | — | — |
| B — ConfigError | `B.*` | A | C, D (after A) |
| C — DatabaseError | `C.*` | A | B, D (after A) |
| D — Stub categories | `D.*` | A | B, C (after A) |
| E — Top-level composition | `E.*` | B, C, D | — |
| F — Behavioral helpers | `F.*` | E | — |
| G — Final verification | `G.*` | F | — |

**Recommended serial path for weakest agents:** `A → B → C → D → E → F → G` (skip parallelism).

---

### Phase A — Crate wiring

**Phase goal:** Library crate exposes `error` module; binary compiles with `Result<()>` signature.

| Done | ID | Subtask | Files | Prerequisite |
|------|-----|---------|-------|--------------|
| [x] | A.1 | Create `src/lib.rs` with `pub mod error;` | `src/lib.rs` | — |
| [x] | A.2 | Create `src/error.rs` as empty module (or `// TODO` only) | `src/error.rs` | A.1 |
| [x] | A.3 | Change `main` to `fn main() -> xbook::error::Result<()>` returning `Ok(())` | `src/main.rs` | A.1, A.2 |

#### A.1 — `lib.rs` (complete)

- [x] **Leaf done** — implemented at `xbook/src/lib.rs`; verify: `cargo build` fails with `E0583` until A.2.
- **Do:** Add `src/lib.rs` containing exactly `pub mod error;`.
- **Do not:** Add other modules or error types yet.
- **Verify:** `cd /app && cargo build` (may fail until A.2/A.3; that's expected if run early).

#### A.2 — Empty `error.rs` (complete)

- [x] **Leaf done** — `xbook/src/error.rs` placeholder (`// TODO: error types`); verify: `cargo build` / `cargo test` pass; A.3 still pending for `main` signature.
- **Do:** Create `src/error.rs` so the module exists (empty or placeholder comment).
- **Verify:** `cargo build` with A.3 complete.

#### A.3 — `main` signature (complete)

- [x] **Leaf done** — `xbook/src/main.rs` returns `xbook::error::Result<()>`; `xbook/src/error.rs` has placeholder `Error {}` and `Result<T>`; verify: `cargo build` / `cargo test` pass. Known: `cargo clippy` reports `unnecessary_wraps` on `main` until fallible paths exist (Phase G).
- **Do:** Update `src/main.rs` to use `xbook::error::Result<()>` and `Ok(())`.
- **Acceptance:** `cargo build` succeeds from `/app`.

**Phase A gate:** `cargo build` ✓ (complete)

---

### Phase B — `ConfigError`

**Phase goal:** Full `ConfigError` enum with traits; one focused unit test.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | B.1 | Enum variants + `Debug` | A |
| [x] | B.2 | `impl Display for ConfigError` | B.1 |
| [x] | B.3 | `impl std::error::Error for ConfigError` (+ `source` for `Io`) | B.2 |
| [x] | B.4 | Unit test: `ConfigError::Io` has `source()` | B.3 |

#### B.1 — Variants (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds `ConfigError` (`EnvVar`, `Path`, `Io`) with derived `Debug`; placeholder `Error` / `Result<T>` unchanged; verify: `cargo build` pass.
- **Context:** §2.2 only.
- **Do:** Define `ConfigError` with `EnvVar`, `Path`, `Io` variants; derive or implement `Debug`.
- **Do not:** Implement `Error`, top-level `Error`, or helpers.
- **Verify:** `cargo build`

#### B.2 — Display (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds manual `impl Display for ConfigError` (EnvVar, Path, Io); technical messages only; verify: `cargo build` pass.
- **Do:** Manual `fmt::Display` for all three variants (technical messages, not user-facing copy).
- **Verify:** `cargo build`

#### B.3 — `std::error::Error` (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds manual `impl std::error::Error for ConfigError`; `source()` returns `Some` for `Io` only; verify: `cargo build` pass.
- **Do:** `impl std::error::Error`; `source()` returns `Some` for `Io` only.
- **Verify:** `cargo build`

#### B.4 — Test `Io` source (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds `test_config_error_io_source` asserting `ConfigError::Io(...).source().is_some()`; verify: `cargo build` / `cargo test` pass.
- **Do:** In `#[cfg(test)] mod tests`, assert `ConfigError::Io(...).source().is_some()`.
- **Acceptance:** `cargo test` passes for this test.

**Phase B gate:** `cargo test` includes Config `source` test ✓ (complete)

---

### Phase C — `DatabaseError`

**Phase goal:** Full `DatabaseError` with traits; migration `Display` test.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | C.1 | Enum variants + `Debug` | A |
| [x] | C.2 | `impl Display` (include version in `Migration`) | C.1 |
| [x] | C.3 | `impl std::error::Error` | C.2 |
| [x] | C.4 | Unit test: `Migration` `Display` contains version | C.3 |

#### C.1 — Variants (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds `DatabaseError` (`Sqlite`, `Migration`, `Schema`) with derived `Debug`; placeholder `Error` / `Result<T>` unchanged; verify: `cargo build` / `cargo test` pass.
- **Context:** §2.3 only. Check `Cargo.toml` for `rusqlite` before choosing `Sqlite` representation.
- **Do:** `Sqlite`, `Migration { version, message }`, `Schema`.
- **Verify:** `cargo build`

#### C.2 — Display (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds manual `impl Display for DatabaseError` (Sqlite, Migration with `version`, Schema); technical messages only; `test_config_error_io_source` unchanged; verify: `cargo build` / `cargo test` pass.
- **Do:** `Display` must embed `version` for `Migration`.
- **Verify:** `cargo build`

#### C.3 — `std::error::Error` (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds manual `impl std::error::Error for DatabaseError` (blank impl; no `source()` override); verify: `cargo build` / `cargo test` pass.
- **Do:** Manual `Error` impl (no `source` required unless you add chained errors).
- **Verify:** `cargo build`

#### C.4 — Test migration display (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds `test_database_error_migration_display` asserting `format!("{err}")` contains `'1'` for `Migration { version: 1, ... }`; verify: `cargo fmt` / `cargo build` / `cargo test` / `cargo clippy --all-targets` pass.
- **Do:** Test e.g. `Migration { version: 1, message: "x".into() }` — `format!("{e}")` contains `"1"`.
- **Acceptance:** `cargo test` ✓

**Phase C gate:** migration display test ✓ (complete)

---

### Phase D — Stub categories

**Phase goal:** Minimal `AuthError`, `ApiError`, `UiError` so top-level shape is stable.

| Done | ID | Subtask | Prerequisite | Notes |
|------|-----|---------|--------------|-------|
| [x] | D.1 | `AuthError` stub | A | Can run in parallel with D.2, D.3 |
| [x] | D.2 | `ApiError` stub | A | |
| [x] | D.3 | `UiError` stub | A | |

#### D.1 — AuthError stub (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds `AuthError::Other(String)` with derived `Debug` and manual `Display` / `std::error::Error`; top-level `Error` unchanged; verify: `cargo fmt` / `cargo build` / `cargo clippy --all-targets` pass.
- **Context:** §2.4 only.
- **Do:** `Other(String)` (or equivalent single variant), `Debug`, `Display`, `std::error::Error`.
- **Do not:** `From` for external crates; do not wire into top-level `Error` yet.
- **Verify:** `cargo build`

#### D.2 — ApiError stub (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds `ApiError::Other(String)` with derived `Debug` and manual `Display` / `std::error::Error`; top-level `Error` unchanged; verify: `cargo fmt` / `cargo build` / `cargo test` / `cargo clippy --all-targets` pass.
- **Context:** §2.4 only.
- **Do:** `Other(String)` (or equivalent single variant), `Debug`, `Display`, `std::error::Error`.
- **Do not:** `From` for external crates; do not wire into top-level `Error` yet.
- **Verify:** `cargo build`

#### D.3 — UiError stub (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds `UiError::Other(String)` with derived `Debug` and manual `Display` / `std::error::Error`; top-level `Error` unchanged; verify: `cargo fmt` / `cargo build` / `cargo test` / `cargo clippy --all-targets` pass.
- **Context:** §2.4 only.
- **Do:** `Other(String)` (or equivalent single variant), `Debug`, `Display`, `std::error::Error`.
- **Do not:** `From` for external crates; do not wire into top-level `Error` yet.
- **Verify:** `cargo build`

Each leaf:

- **Context:** §2.4 only.
- **Do:** `Other(String)` (or equivalent single variant), `Debug`, `Display`, `std::error::Error`.
- **Do not:** `From` for external crates; do not wire into top-level `Error` yet.
- **Verify:** `cargo build`

**Phase D gate:** All three enums compile ✓

---

### Phase E — Top-level `Error` composition

**Phase goal:** Unified `Error` enum delegates traits; `From` conversions work.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | E.1 | `Error` enum + `Result<T>` + module doc comment | B, C, D |
| [x] | E.2 | `impl Display for Error` (delegate) | E.1 |
| [x] | E.3 | `impl std::error::Error for Error` (delegate `source`) | E.2 |
| [x] | E.4 | `impl From<SubError> for Error` × 5 | E.3 |
| [x] | E.5 | Test: `format!("{e}")` for one variant per category | E.4 |

#### E.1 — Root types (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds top-level `Error` enum (five variants), `pub type Result<T>`, and module doc comment; verify: `cargo build` pass.
- **Context:** §2.1 (enum + alias + doc only).
- **Do:** `Error` variants wrapping sub-enums; `pub type Result<T>`; module doc about `user_message()`.
- **Do not:** Implement `user_message`, `is_fatal`, or `needs_reauth` yet.
- **Verify:** `cargo build`

#### E.2 — Display delegation (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds `impl Display for Error` delegating to sub-enums; verify: `cargo build` pass.
- **Do:** Match on `self`, forward to inner `Display`.
- **Verify:** `cargo build`

#### E.3 — Error delegation (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds `impl std::error::Error for Error` with `source()` delegation; verify: `cargo build` pass.
- **Do:** `source()` forwards to inner error when present.
- **Verify:** `cargo build`

#### E.4 — `From` impls (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds `From` impls for all five sub-enums; verify: `cargo build` pass.
- **Do:** `From<ConfigError>`, `From<DatabaseError>`, `From<AuthError>`, `From<ApiError>`, `From<UiError>`.
- **Verify:** `Error::from(ConfigError::EnvVar { name: "HOME" })` compiles.

#### E.5 — Delegation smoke test (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds `test_error_display_delegation` with one `format!("{e}")` assertion per category; verify: `cargo test` pass.
- **Do:** One `format!("{e}")` assertion per category in tests.
- **Acceptance:** `cargo test` ✓

**Phase E gate:** top-level delegation tests ✓ (complete)

---

### Phase F — Behavioral helpers

**Phase goal:** `user_message`, `is_fatal`, `needs_reauth` with tests.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | F.1 | `needs_reauth()` — always `false` | E |
| [x] | F.2 | `is_fatal()` per §2.2–2.3 (+ Sqlite open comment) | E |
| [x] | F.3 | `user_message()` per §2.5 | E |
| [x] | F.4 | Test: config env → `user_message` contains `"Cannot start"` | F.3 |
| [x] | F.5 | Test: `Error::from(ConfigError::...)` → `is_fatal() == true` | F.2 |
| [x] | F.6 | Test: config env `user_message` non-empty, no backtrace/panic strings | F.3 |

#### F.1 — `needs_reauth` (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds `needs_reauth()` returning `false` for all variants; verify: `cargo build` pass.
- **Do:** `pub fn needs_reauth(&self) -> bool { false }` (or equivalent for all arms).
- **Verify:** `cargo build`

#### F.2 — `is_fatal` (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds `is_fatal()` per §2.2–2.3 with `Sqlite` open-prefix comment; verify: `cargo build` pass.
- **Context:** §2.2–2.3 fatality rules; add comment for `Sqlite` open vs operational failure.
- **Do:** Match all `Error` variants; config always fatal; database rules as specified.
- **Verify:** `cargo build`

#### F.3 — `user_message` (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds `user_message()` per §2.5 mappings; verify: `cargo build` pass.
- **Context:** §2.5 table only.
- **Do:** No stack traces in user strings.
- **Verify:** `cargo build`

#### F.4–F.6 — Helper tests (complete)

- [x] **Leaf done** — `xbook/src/error.rs` adds `test_config_env_user_message_contains_cannot_start`, `test_config_error_is_fatal`, and `test_config_env_user_message_is_safe`; verify: `cargo test` pass.
- **Acceptance:** `cargo test` ✓ for each new test.

**Phase F gate:** all helper tests pass ✓ (complete)

---

### Phase G — Integration gate

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | G.1 | Confirm required tests exist in `error.rs` `mod tests` | F |
| [x] | G.2 | Full toolchain check | G.1 |

#### G.1 — Test inventory

Required tests (may already exist from earlier phases):

- [x] `ConfigError::Io` — `source()` is `Some`
- [x] `DatabaseError::Migration` — `Display` contains version
- [x] `Error::from(ConfigError::...)` — `is_fatal()` is `true`
- [x] Config env error — `user_message()` non-empty, safe content

#### G.2 — Final verification (complete)

- [x] **Leaf done** — ran `cargo build`, `cargo test` (6 passed), and `cargo clippy --all-targets` from `/app/xbook`; all exit 0. `main.rs` uses `Ok::<(), xbook::error::Error>(())` (clippy-clean; avoids `unnecessary_wraps` on bare `-> Result<()>`).

```bash
cd /app/xbook
cargo build
cargo test
cargo clippy --all-targets
```

**Phase G gate:** all three commands exit 0 ✓ (complete)

---

## 4. Agent prompt template (per leaf subtask)

Copy into a new session. Replace `{ID}`, `{TITLE}`, and the scope lines.

```markdown
## Subtask {ID}: {TITLE}

**Crate root:** /app
**Prerequisite:** {list completed IDs, e.g. "A.1–A.3, B.1–B.3"}

### Scope (strict)
- Modify ONLY: {file list}
- Read ONLY: TASK.md §2.{n} and §3.{phase} for {ID}
- Do NOT: {explicit exclusions for this leaf}

### Instructions
1. Implement exactly what §3.{ID} describes.
2. Run: `cd /app && cargo build` (and `cargo test` if the leaf adds tests).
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

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Same test failing ≥3 times | Stop; report failing test name and last `cargo test` output; do not rewrite entire `error.rs`. |
| Agent adds `thiserror`/`anyhow` | Remove dependency; use manual `impl` only. |
| Context feels full | End session; hand off with §5 template; next agent takes one new leaf only. |
| Unclear `Sqlite` fatality | Use a documented convention (e.g. message prefix `"open:"`) until real `rusqlite` mapping exists; do not block other leaves. |

---

## 7. Mapping from original checklist

| Original ID | New leaves |
|-------------|------------|
| `p0-lib-wiring` | A.1, A.2, A.3 |
| `p0-error-root` | E.1 |
| `p0-config-error` | B.1–B.4 |
| `p0-database-error` | C.1–C.4 |
| `p0-placeholder-categories` | D.1, D.2, D.3 |
| `p0-top-traits` | E.2, E.3, E.4, E.5 |
| `p0-user-message` | F.1–F.6 |
| `p0-tests` | Distributed in B.4, C.4, E.5, F.4–F.6; consolidated in G.1 |

---

## 8. Quick reference — verification commands

```bash
cd /app
cargo build
cargo test
cargo clippy --all-targets
```