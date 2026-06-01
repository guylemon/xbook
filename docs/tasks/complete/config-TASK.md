# Task: Application Configuration Module

**Crate root:** `/app/xbook` (run all `cargo` commands from here. Paths below are relative to `/app/xbook` unless otherwise noted.)

**Crate name:** `xbook` (see `Cargo.toml`).

**Prerequisite:** Unified error type complete — see [`error-TASK.md`](error-TASK.md).

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement the full module in one pass.

---

## 1. High-level requirements

### Goal

Add `src/config.rs` that centralizes paths, OAuth-related constants, and environment-variable loading for XBook:

- Resolves config and data directories using **only** `std::env` and `std::path` (no `directories` or similar crates).
- Reads required OAuth settings from environment variables.
- Creates config/data directories on load when missing.
- Returns `crate::error::Result<T>` and maps failures to the existing `ConfigError` variants (`EnvVar`, `Path`, `Io`).

Deliver **only** the config module. Do not implement credential storage, SQLite, auth flows, HTTP client wiring, logging, or TUI code.

### Global success criteria (definition of done)

- [ ] All phases complete (leaf checkboxes in §3).
- [ ] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `/app/xbook`.
- [ ] `src/config.rs` and updated `src/lib.rs` match the layout in §2.
- [ ] `Config::load()` resolves paths, reads env vars, and ensures directories exist.
- [ ] Path helpers honor `XDG_CONFIG_HOME` / `XDG_DATA_HOME` with conventional fallbacks per `Architecture.md` §5.3.
- [ ] No new error-derive crates; all errors flow through existing `ConfigError` / `Error`.

### Out of scope

- Reading or writing `credentials.json` (deferred to `storage/credentials.rs`).
- SQLite connection or migrations (deferred to `persistence/`).
- Logging setup.
- Loading secrets from files other than env vars.
- Windows-specific path logic (Unix/XDG conventions only for this task; document the limitation in a module comment).

### Target layout

```
/app/xbook/
├── Cargo.toml
└── src/
    ├── lib.rs          # pub mod config; (pub mod error; already exists)
    ├── config.rs       # paths, constants, Config::load
    ├── error.rs        # unchanged except if a thin From helper is needed
    └── main.rs         # unchanged for this task
```

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 Module-level constants

| Name | Value / purpose |
|------|-----------------|
| `APP_NAME` | `"xbook"` — used in default path segments |
| `ENV_CLIENT_ID` | `"XBOOK_CLIENT_ID"` — required OAuth client ID |
| `ENV_REDIRECT_URI` | `"XBOOK_REDIRECT_URI"` — required redirect URI (must match X developer app registration exactly) |
| `OAUTH_AUTHORIZE_URL` | `"https://x.com/i/oauth2/authorize"` |
| `OAUTH_TOKEN_URL` | `"https://api.x.com/2/oauth2/token"` |
| `DEFAULT_SCOPES` | `"bookmark.read users.read tweet.read offline.access"` — space-separated scopes for PKCE authorize URL |

All constants are `pub const` unless they are internal helpers.

### 2.2 `Config` struct

```rust
#[derive(Debug, Clone)]
pub struct Config {
    pub client_id: String,
    pub redirect_uri: String,
    pub scopes: String,
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
}
```

| Field | Source |
|-------|--------|
| `client_id` | `std::env::var(ENV_CLIENT_ID)` |
| `redirect_uri` | `std::env::var(ENV_REDIRECT_URI)` |
| `scopes` | `DEFAULT_SCOPES` (fixed for v1; not overridden by env in this task) |
| `config_dir` | `resolve_config_dir()` |
| `data_dir` | `resolve_data_dir()` |

### 2.3 Path resolution

**Config directory** (`resolve_config_dir`):

1. If `XDG_CONFIG_HOME` is set and non-empty → `{XDG_CONFIG_HOME}/{APP_NAME}`.
2. Else if `HOME` is set and non-empty → `{HOME}/.config/{APP_NAME}`.
3. Else → `ConfigError::EnvVar { name: "HOME" }` (when `XDG_CONFIG_HOME` is unset).

**Data directory** (`resolve_data_dir`):

1. If `XDG_DATA_HOME` is set and non-empty → `{XDG_DATA_HOME}/{APP_NAME}`.
2. Else if `HOME` is set and non-empty → `{HOME}/.local/share/{APP_NAME}`.
3. Else → `ConfigError::EnvVar { name: "HOME" }` (when `XDG_DATA_HOME` is unset).

Whitespace-only env values are treated as unset (fall through to the next rule or error).

Invalid UTF-8 in env vars is not required to be handled specially; use `std::env::var` behavior.

### 2.4 Directory creation

`ensure_directory(path: &Path) -> crate::error::Result<()>`:

- Calls `std::fs::create_dir_all(path)`.
- On failure → `ConfigError::Io(err)`.
- On success → `Ok(())`.

`Config::load()` calls `ensure_directory` for both `config_dir` and `data_dir` after resolving paths.

### 2.5 Derived paths

On `Config`:

| Method | Returns |
|--------|---------|
| `credentials_path(&self) -> PathBuf` | `self.config_dir.join("credentials.json")` |
| `database_path(&self) -> PathBuf` | `self.data_dir.join("xbook.db")` |

These paths are not created or validated beyond directory creation in `load()`.

### 2.6 `Config::load`

```rust
impl Config {
    pub fn load() -> crate::error::Result<Self> { ... }
}
```

Steps:

1. Read `client_id` from `ENV_CLIENT_ID`; missing → `ConfigError::EnvVar { name: ENV_CLIENT_ID }`.
2. Read `redirect_uri` from `ENV_REDIRECT_URI`; missing → `ConfigError::EnvVar { name: ENV_REDIRECT_URI }`.
3. Resolve `config_dir` and `data_dir`.
4. `ensure_directory` for each.
5. Return `Ok(Config { ... })`.

Use `?` with `From<ConfigError> for Error` (already implemented in `error.rs`).

### 2.7 Error mapping summary

| Situation | `ConfigError` variant |
|-----------|----------------------|
| Required env var unset or empty | `EnvVar { name: ... }` |
| `HOME` required but unset for path fallback | `EnvVar { name: "HOME" }` |
| `create_dir_all` failure | `Io(io::Error)` |

Do not introduce new `ConfigError` variants in this task.

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  A[Phase A: Wiring] --> B[Phase B: Constants]
  B --> C[Phase C: Path resolution]
  C --> D[Phase D: ensure_directory]
  D --> E[Phase E: Config + load]
  E --> F[Phase F: Derived paths]
  F --> G[Phase G: Integration gate]
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — Crate wiring | `A.*` | — | — |
| B — Constants | `B.*` | A | — |
| C — Path resolution | `C.*` | B | — |
| D — Directory creation | `D.*` | C | — |
| E — Config + load | `E.*` | D | — |
| F — Derived paths | `F.*` | E | — |
| G — Final verification | `G.*` | F | — |

**Recommended serial path:** `A → B → C → D → E → F → G`.

---

### Phase A — Crate wiring

**Phase goal:** Library crate exposes `config` module; project still compiles.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | A.1 | Add `pub mod config;` to `src/lib.rs` | — |
| [ ] | A.2 | Create `src/config.rs` with module doc comment (paths + env ownership) | A.1 |
| [ ] | A.3 | Verify `cargo build` | A.2 |

#### A.1 — Declare module

- [ ] **Leaf done** — `xbook/src/lib.rs` adds `pub mod config;`; verify: `cargo build` pass.

#### A.2 — Placeholder module

- [ ] **Leaf done** — `xbook/src/config.rs` exists with a brief module-level doc comment stating this module owns XDG-style path resolution and OAuth env loading; verify: `cargo build` pass.

#### A.3 — Phase A gate

- [ ] **Leaf done** — `cargo build` from `/app/xbook` exits 0.

**Phase A gate:** `cargo build` ✓

---

### Phase B — Constants

**Phase goal:** Public OAuth and env-name constants are defined.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | B.1 | `APP_NAME`, env var name constants | A |
| [ ] | B.2 | OAuth URLs and `DEFAULT_SCOPES` | B.1 |

#### B.1 — App and env constants

- [ ] **Leaf done** — `config.rs` defines `pub const APP_NAME`, `ENV_CLIENT_ID`, `ENV_REDIRECT_URI` per §2.1; verify: `cargo build` pass.

#### B.2 — OAuth constants

- [ ] **Leaf done** — `config.rs` defines `OAUTH_AUTHORIZE_URL`, `OAUTH_TOKEN_URL`, `DEFAULT_SCOPES` per §2.1; verify: `cargo build` pass.

**Phase B gate:** constants compile and are `pub` ✓

---

### Phase C — Path resolution

**Phase goal:** Config and data dirs resolve per XDG conventions.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | C.1 | `resolve_config_dir()` | B |
| [ ] | C.2 | `resolve_data_dir()` | C.1 |
| [ ] | C.3 | Unit tests for path resolution | C.2 |

#### C.1 — Config dir

- [ ] **Leaf done** — `pub(crate) fn resolve_config_dir() -> crate::error::Result<PathBuf>` implements §2.3 config-dir rules; verify: `cargo build` pass.

#### C.2 — Data dir

- [ ] **Leaf done** — `pub(crate) fn resolve_data_dir() -> crate::error::Result<PathBuf>` implements §2.3 data-dir rules; verify: `cargo build` pass.

#### C.3 — Path resolution tests

- [ ] **Leaf done** — `mod tests` adds cases using `temp_env` pattern (set/unset `HOME`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME` in test scope — use `std::env::set_var` / `remove_var` with care, or a small test helper that restores prior values):
  - `XDG_CONFIG_HOME` set → config dir is `{xdg}/xbook`
  - `HOME` only → config dir is `{home}/.config/xbook`
  - neither `HOME` nor `XDG_CONFIG_HOME` → `Err` with `ConfigError::EnvVar { name: "HOME" }`
  - analogous data-dir cases for `XDG_DATA_HOME` / `HOME/.local/share/xbook`
  - verify: `cargo test` pass.

**Phase C gate:** path resolution tests pass ✓

---

### Phase D — Directory creation

**Phase goal:** `ensure_directory` creates missing dirs and maps I/O errors.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | D.1 | `ensure_directory` helper | C |
| [ ] | D.2 | Test successful creation | D.1 |

#### D.1 — Helper

- [ ] **Leaf done** — `pub(crate) fn ensure_directory(path: &Path) -> crate::error::Result<()>` per §2.4; verify: `cargo build` pass.

#### D.2 — Creation test

- [ ] **Leaf done** — test creates a temp path, calls `ensure_directory`, asserts path is a directory; verify: `cargo test` pass.

**Phase D gate:** ensure_directory test passes ✓

---

### Phase E — Config + load

**Phase goal:** `Config` struct and `load()` wire env + paths + directory creation.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | E.1 | `Config` struct | D |
| [ ] | E.2 | `Config::load()` happy path | E.1 |
| [ ] | E.3 | Tests: missing env vars | E.2 |

#### E.1 — Struct

- [ ] **Leaf done** — `Config` struct per §2.2 with `Debug` + `Clone`; verify: `cargo build` pass.

#### E.2 — Load

- [ ] **Leaf done** — `Config::load()` per §2.6; verify: `cargo build` pass.

#### E.3 — Env error tests

- [ ] **Leaf done** — tests assert:
  - missing `XBOOK_CLIENT_ID` → `Error::Config(ConfigError::EnvVar { name: "XBOOK_CLIENT_ID" })`
  - missing `XBOOK_REDIRECT_URI` → `ConfigError::EnvVar { name: "XBOOK_REDIRECT_URI" }`
  - verify: `cargo test` pass.

**Phase E gate:** load + env error tests pass ✓

---

### Phase F — Derived paths

**Phase goal:** Credential and database path helpers exist and are tested.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | F.1 | `credentials_path`, `database_path` | E |
| [ ] | F.2 | Test derived paths after `load` | F.1 |

#### F.1 — Methods

- [ ] **Leaf done** — `credentials_path` and `database_path` on `Config` per §2.5; verify: `cargo build` pass.

#### F.2 — Path test

- [ ] **Leaf done** — test with env + temp `HOME`/`XDG_*` dirs: after `Config::load()`, assert `credentials_path()` ends with `credentials.json` under config dir and `database_path()` ends with `xbook.db` under data dir; verify: `cargo test` pass.

**Phase F gate:** derived path test passes ✓

---

### Phase G — Integration gate

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | G.1 | Confirm required tests exist in `config.rs` `mod tests` | F |
| [ ] | G.2 | Full toolchain check | G.1 |

#### G.1 — Test inventory

Required tests (may already exist from earlier phases):

- [ ] Config dir: `XDG_CONFIG_HOME` precedence
- [ ] Config dir: `HOME` fallback
- [ ] Config dir: missing `HOME` error
- [ ] Data dir: `XDG_DATA_HOME` precedence
- [ ] Data dir: `HOME` fallback
- [ ] `ensure_directory` creates directory
- [ ] Missing `XBOOK_CLIENT_ID` env error
- [ ] Missing `XBOOK_REDIRECT_URI` env error
- [ ] Derived `credentials_path` / `database_path` after load

#### G.2 — Final verification

- [ ] **Leaf done** — run from `/app/xbook`:

```bash
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```

**Phase G gate:** all four commands exit 0 ✓

---

## 4. Agent prompt template (per leaf subtask)

Copy into a new session. Replace `{ID}`, `{TITLE}`, and the scope lines.

```markdown
## Subtask {ID}: {TITLE}

**Crate root:** /app/xbook
**Prerequisite:** {list completed IDs, e.g. "A.1–A.3, B.1"}

### Scope (strict)
- Modify ONLY: {file list}
- Read ONLY: config-TASK.md §2.{n} and §3.{phase} for {ID}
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

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full config-TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Same test failing ≥3 times | Stop; report failing test name and last `cargo test` output; do not rewrite entire `config.rs`. |
| Agent adds `directories` or config-file crates | Remove dependency; use `std::env` + `std::path` only. |
| Agent implements credential I/O | Out of scope; stop at path helpers. |
| Flaky env tests polluting developer shell | Restore env vars in test teardown; prefer temp dirs under `std::env::temp_dir()`. |
| Context feels full | End session; hand off with §5 template; next agent takes one new leaf only. |

---

## 7. Mapping to Architecture.md Phase 0

| Architecture item | This task |
|-------------------|-----------|
| `config.rs` — paths, constants, env var handling | Full delivery |
| Logging | Deferred |
| SQLite + migrations | Deferred (only `database_path()` exposed) |
| Credential storage | Deferred (only `credentials_path()` exposed) |

**Next task after this doc:** logging setup or `persistence/db.rs` + `rusqlite` (both depend on paths from `config.rs`).

---

## 8. Quick reference — verification commands

```bash
cd /app/xbook
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```