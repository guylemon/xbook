# Task: Manual-Only Sync by Default (R-403)

**Crate root:** `/app/xbook` (run all `cargo` commands from here. Paths below are relative to `/app/xbook` unless otherwise noted.)

**Crate name:** `xbook` (see `Cargo.toml`).

**Prerequisite:** TUI background sync complete — see [`complete/tui-sync-TASK.md`](complete/tui-sync-TASK.md). Application configuration complete — see [`complete/config-TASK.md`](complete/config-TASK.md). Architecture: [`Architecture.md`](../Architecture.md) §5.6 (sync trigger policy), §7.1 step 5, §7.2 steps 4–5. Features policy: [`Features.md`](../Features.md) intro + “Bookmark Synchronization and Offline Startup”. Roadmap: [`Roadmap.md`](../Roadmap.md) R-403.

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement the full R-403 change in one pass.

---

## 1. High-level requirements

### Goal

Implement **Roadmap R-403** — change the TUI default from automatic background sync on launch and post-auth to **manual-only** sync, so operators browse cached SQLite bookmarks without incurring X API cost unless they choose to fetch updates.

When done:

- **Default:** TUI launch with valid credentials and post-auth transition to List show cached bookmarks immediately; **no** `SyncCoordinator` worker is started and **no** `SyncCommand::Run` is queued.
- **Opt-in:** `XBOOK_SYNC_ON_STARTUP=true` (or `1`) restores Phase 3.4 behavior: start the background worker and queue incremental sync after list load (launch) and after successful auth submit.
- **`Config`** exposes `sync_on_startup: bool` parsed at load time per Architecture §5.6.
- **`README.md`** documents the default, the env var, and the CLI sync path (`xbook sync`).
- Headless `xbook sync` / `xbook sync --full` remain unchanged.
- Existing `SyncCoordinator`, `on_tick` drain, and manual sync hooks (for future R-401) stay intact — only **when** autostart runs changes.

Deliver a **behavior-change vertical slice**: operator opens TUI with stored creds → sees cache instantly, no API bookmark fetch; operator runs `xbook sync` in another terminal (or enables `XBOOK_SYNC_ON_STARTUP`) to refresh data.

### Roadmap context

| Item | Priority | This task | Companion |
|------|----------|-----------|-----------|
| **R-403 (this doc)** | P0 | Manual-only default + opt-in env | — |
| R-401 | P1 | — | TUI manual sync command (recommended after R-403) |
| R-402 | P2 | — | TUI force-full sync |

### Global success criteria (definition of done)

- [ ] All phases complete (leaf checkboxes in §3).
- [ ] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `/app/xbook`.
- [ ] `Config::load()` sets `sync_on_startup` from `XBOOK_SYNC_ON_STARTUP` (`true`/`1` only; default `false`).
- [ ] `run_tui()` does **not** call `ensure_sync_started` / `request_background_sync` when `sync_on_startup` is false.
- [ ] `submit_redirect` success path does **not** autostart sync when `sync_on_startup` is false.
- [ ] When `sync_on_startup` is true, launch and post-auth behavior matches pre-R-403 (`ensure_sync_started` + `request_background_sync(false)`).
- [ ] Cached list still loads synchronously at bootstrap and post-auth (§7.2 step 4 unchanged).
- [ ] Empty-list status hints how to fetch bookmarks when manual-only default applies (Features.md first-time auth scenario).
- [ ] `xbook/README.md` documents default policy, `XBOOK_SYNC_ON_STARTUP`, and `xbook sync`.
- [ ] Headless CLI `xbook sync` unchanged.
- [ ] No TUI manual-sync key/palette (R-401), no `force_full` from TUI (R-402), no config file/TOML parser.

### Out of scope

- R-401 / R-402 — discoverable TUI sync commands (worker may remain unstarted until those ship; `maybe_autostart_sync` is the only autostart entry point).
- Changing `SyncEngine` / `SyncCoordinator` semantics.
- Config file (`sync.on_startup` in TOML) — env var only for v1.x per Architecture §5.6 implementation note.
- Offline/stale indicator widgets (Appendix B deferred).
- `tokio`, `clap`, new HTTP crates, or async runtime.
- Editing `docs/Architecture.md` or `docs/Features.md` (already updated for R-403 intent).

### Target layout

```
/app/xbook/
├── README.md                           # operator notes: default policy + XBOOK_SYNC_ON_STARTUP
└── src/
    ├── config.rs                       # ENV_SYNC_ON_STARTUP, sync_on_startup field, parser, tests
    ├── main.rs                         # run_tui: conditional autostart via maybe_autostart_sync
    ├── app.rs                          # sync_on_startup field, maybe_autostart_sync, empty-list hint, test updates
    └── auth/
        ├── service.rs                  # optional: sync_on_startup() accessor on AuthService
        └── test_support.rs             # sample_config adds sync_on_startup: false
```

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 Dependencies

No new runtime dependencies. Reuse `Config`, `App`, `AuthService`, `SyncHandle`, `SyncCommand`.

Do **not** add config-file parsers, `clap` flags for sync policy, or new crates.

### 2.2 `XBOOK_SYNC_ON_STARTUP` on `Config` (`config.rs`)

Add module constant:

```rust
pub const ENV_SYNC_ON_STARTUP: &str = "XBOOK_SYNC_ON_STARTUP";
```

Extend `Config`:

```rust
#[derive(Debug, Clone)]
pub struct Config {
    pub client_id: String,
    pub redirect_uri: String,
    pub scopes: String,
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    /// When true, TUI launch and post-auth queue incremental background sync (pre-R-403 behavior).
    pub sync_on_startup: bool,
}
```

**Parser** (private helper, e.g. `fn sync_on_startup_from_env() -> bool`):

| `XBOOK_SYNC_ON_STARTUP` value | `sync_on_startup` |
|-----------------------------|-------------------|
| unset | `false` |
| whitespace-only | `false` |
| `true` or `1` (case-insensitive, trimmed) | `true` |
| any other string (`false`, `0`, `yes`, etc.) | `false` |

`Config::load()` assigns `sync_on_startup: sync_on_startup_from_env()` after OAuth env vars; **no error** when the var is missing or unrecognized.

### 2.3 `AuthService` accessor (`auth/service.rs`)

`AuthService` holds a private `config: Config`. Add a thin accessor so `App` can read policy without making `config` public:

```rust
impl<S: CredentialStore> AuthService<S> {
    #[must_use]
    pub(crate) fn sync_on_startup(&self) -> bool {
        self.config.sync_on_startup
    }
}
```

Alternative (acceptable if fewer call sites): pass `sync_on_startup: bool` into `App::bootstrap` / `App::new` from `main.rs` only — but `submit_redirect` still needs the flag on `App`; prefer storing `sync_on_startup: bool` on `App` set once in `new()` from `service.sync_on_startup()`.

### 2.4 `App` sync policy (`app.rs`)

Add field to `App`:

```rust
pub struct App {
    // ... existing fields ...
    /// When true, launch/post-auth may autostart background sync (R-403 opt-in).
    sync_on_startup: bool,
}
```

Set in **both** `AppBootstrap` arms of `App::new`:

- `NeedsAuth` → `sync_on_startup: service.sync_on_startup()`
- `Authenticated` → same

Add centralized autostart helper:

```rust
impl App {
    /// Starts the background sync worker and queues incremental sync when
    /// [`Self::sync_on_startup`] is true and the app is on [`AppView::List`].
    ///
    /// No-op when policy is manual-only (default). On worker start failure, sets
    /// `status_message` from [`Error::user_message()`] (same as current submit_redirect path).
    pub(crate) fn maybe_autostart_sync(&mut self) {
        if !self.sync_on_startup || self.view != AppView::List {
            return;
        }
        if let Err(err) = self.ensure_sync_started() {
            self.status_message = err.user_message();
        } else {
            self.request_background_sync(false);
        }
    }
}
```

**Invariant:** `ensure_sync_started` + `request_background_sync(false)` must appear **only** inside `maybe_autostart_sync` (and tests that exercise sync machinery directly may still call them explicitly).

### 2.5 Empty-list status copy (`app.rs`)

Update `list_status_for_user` when the list is empty:

| `sync_on_startup` | Message |
|-------------------|---------|
| `false` (default) | `No bookmarks stored yet. Run xbook sync to fetch from X.` |
| `true` | `No bookmarks stored yet.` (unchanged) |

When the list has items, keep existing welcome message (`Welcome, {name} (@{username})!`).

### 2.6 `run_tui` wiring (`main.rs`)

Replace unconditional autostart:

```rust
// BEFORE (tui-sync Phase E — remove):
if app.view == AppView::List {
    app.ensure_sync_started()?;
    app.request_background_sync(false);
}

// AFTER (R-403):
if app.view == AppView::List {
    app.maybe_autostart_sync();
}
```

Notes:

- `maybe_autostart_sync` does not return `Result`; worker start errors surface via `status_message` (consistent with `submit_redirect`).
- `run_tui` still calls `app.shutdown_sync()` on exit (no-op when worker never started).

### 2.7 `submit_redirect` wiring (`app.rs`)

Replace the post-auth block:

```rust
// BEFORE:
if let Err(err) = self.ensure_sync_started() {
    self.status_message = err.user_message();
} else {
    self.request_background_sync(false);
}

// AFTER:
self.maybe_autostart_sync();
```

Order unchanged: load list → set user/api_user → set status → `view = List` → clear auth → `maybe_autostart_sync()`.

### 2.8 Test support (`auth/test_support.rs`)

Update `sample_config()`:

```rust
pub fn sample_config() -> Config {
    Config {
        // ... existing fields ...
        sync_on_startup: false,
    }
}
```

Add helper for opt-in tests:

```rust
pub fn sample_config_with_sync_on_startup() -> Config {
    let mut config = sample_config();
    config.sync_on_startup = true;
    config
}
```

### 2.9 Test expectations to update

| Test | Default (`sync_on_startup: false`) | Opt-in (`sync_on_startup: true`) |
|------|--------------------------------------|----------------------------------|
| `submit_redirect_success_transitions_to_list` | `sync` is `None`; status mentions `xbook sync` when list empty | N/A or separate test |
| `submit_redirect_success_queues_background_sync` | Rename/split: **no** `SyncEvent::Started` within timeout | Worker started; `Started` event received |
| `bootstrap_valid_credentials_routes_to_list` | Unchanged view routing | N/A |
| New: `maybe_autostart_sync_no_op_when_manual_only` | `test_app_list_with_credentials` + `maybe_autostart_sync` → `sync` stays `None` | — |
| New: `maybe_autostart_sync_queues_when_opt_in` | — | `sample_config_with_sync_on_startup` + `maybe_autostart_sync` → worker + `Started` |

Tests that call `ensure_sync_started()` / `request_background_sync()` directly (sync machinery unit tests) remain valid — they test the worker, not autostart policy.

### 2.10 README operator notes (`xbook/README.md`)

Add to **Environment variables** table:

| Variable | Required | Description |
|----------|----------|-------------|
| `XBOOK_SYNC_ON_STARTUP` | no | When `true` or `1`, TUI launch and post-auth queue background bookmark sync (legacy automatic behavior). Default: manual-only — browse cache without API fetch. |

Add short **Sync policy** subsection (after “Rate limits & cost” or within it):

- Default: TUI shows cached bookmarks; use `xbook sync` (or `xbook sync --full`) to fetch updates.
- Opt-in: `export XBOOK_SYNC_ON_STARTUP=true` before `cargo run` restores automatic background sync at launch and after auth.
- First-time auth with manual-only default may show an empty list until the first `xbook sync`.

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  A[Phase A: Config flag] --> B[Phase B: App policy]
  B --> C[Phase C: Call sites]
  C --> D[Phase D: Tests]
  D --> E[Phase E: README]
  E --> G[Phase G: Integration gate]
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — Config `sync_on_startup` | `A.*` | — | — |
| B — App policy + helper | `B.*` | A | — |
| C — `run_tui` + `submit_redirect` | `C.*` | B | — |
| D — Test updates | `D.*` | C | E (after C) |
| E — README | `E.*` | C | D |
| G — Final verification | `G.*` | D, E | — |

**Recommended serial path for weakest agents:** `A → B → C → D → E → G`.

---

### Phase A — Config `sync_on_startup`

**Phase goal:** `Config::load()` exposes `sync_on_startup` parsed from `XBOOK_SYNC_ON_STARTUP`.

| Done | ID | Subtask | Files | Prerequisite |
|------|-----|---------|-------|--------------|
| [ ] | A.1 | Constant, parser, struct field, `load()` | `config.rs` | — |
| [ ] | A.2 | Config parser unit tests | `config.rs` | A.1 |
| [ ] | A.3 | Update `sample_config` + opt-in helper | `auth/test_support.rs` | A.1 |

#### A.1 — Config field and loader

- [ ] **Leaf done** — `ENV_SYNC_ON_STARTUP`, `sync_on_startup` on `Config`, parser per §2.2, `load()` sets field; verify: `cd /app/xbook && cargo build`.
- **Context:** §2.1, §2.2 only.
- **Do:** Implement §2.2 exactly. Fix any compile errors from struct literal sites (test_support, inline `Config { ... }` in tests).
- **Do not:** Add TOML/config-file support; change OAuth env var behavior; touch `app.rs` or `main.rs`.
- **Verify:** `cd /app/xbook && cargo build`
- **Acceptance:** `Config` has `sync_on_startup: bool`; default when env unset is `false`.

#### A.2 — Config parser tests

- [ ] **Leaf done** — table-driven tests for unset / `true` / `1` / `TRUE` / `false` / `0` / garbage / whitespace; verify: `cd /app/xbook && cargo test config::`.
- **Context:** §2.2 only.
- **Do:** Add `#[test]` functions in `config.rs` `mod tests` using existing `EnvGuard` pattern.
- **Do not:** Change production parser semantics; add dev-dependencies.
- **Verify:** `cd /app/xbook && cargo test config::`
- **Acceptance:** All parser cases in §2.2 covered; tests pass.

#### A.3 — Test support defaults

- [ ] **Leaf done** — `sample_config` sets `sync_on_startup: false`; add `sample_config_with_sync_on_startup()` per §2.8; verify: `cd /app/xbook && cargo build`.
- **Context:** §2.8 only.
- **Do:** Update `auth/test_support.rs`; export helper for opt-in tests.
- **Do not:** Change autostart behavior yet.
- **Verify:** `cd /app/xbook && cargo build`
- **Acceptance:** Tests compile; default fixture is manual-only.

**Phase A gate:** `cargo build` and `cargo test config::` pass ✓

---

### Phase B — App policy and helper

**Phase goal:** `App` stores sync policy and exposes `maybe_autostart_sync`.

| Done | ID | Subtask | Files | Prerequisite |
|------|-----|---------|-------|--------------|
| [ ] | B.1 | `AuthService::sync_on_startup` + `App` field | `auth/service.rs`, `app.rs` | A |
| [ ] | B.2 | `maybe_autostart_sync` implementation | `app.rs` | B.1 |
| [ ] | B.3 | Empty-list status hint | `app.rs` | B.1 |

#### B.1 — Policy field on `App`

- [ ] **Leaf done** — `sync_on_startup` on `App`, set from `service.sync_on_startup()` in both `new()` arms; verify: `cd /app/xbook && cargo build`.
- **Context:** §2.3, §2.4 only.
- **Do:** Add `AuthService::sync_on_startup` per §2.3; wire `App` field per §2.4.
- **Do not:** Change `run_tui` or `submit_redirect` yet; start sync worker in `new()`.
- **Verify:** `cd /app/xbook && cargo build`
- **Acceptance:** Every `App::new` path copies policy from service config.

#### B.2 — `maybe_autostart_sync`

- [ ] **Leaf done** — implement §2.4 helper; verify: `cd /app/xbook && cargo build`.
- **Context:** §2.4 only.
- **Do:** Add method; keep `ensure_sync_started` / `request_background_sync` as existing public/test APIs.
- **Do not:** Call `maybe_autostart_sync` from `main` or `submit_redirect` yet (Phase C).
- **Verify:** `cd /app/xbook && cargo build`
- **Acceptance:** Method no-ops when `!sync_on_startup` or view ≠ `List`.

#### B.3 — Empty-list messaging

- [ ] **Leaf done** — `list_status_for_user` uses §2.5 copy when list empty and manual-only; verify: `cd /app/xbook && cargo test list_status` (or targeted test you add).
- **Context:** §2.5 only.
- **Do:** Branch on `self.sync_on_startup` for empty-list string only.
- **Do not:** Change non-empty welcome message; add UI widgets.
- **Verify:** `cd /app/xbook && cargo test` (at least one test asserts new copy)
- **Acceptance:** Manual-only empty list mentions `xbook sync`.

**Phase B gate:** `cargo build` ✓

---

### Phase C — Autostart call sites

**Phase goal:** Launch and post-auth use `maybe_autostart_sync` instead of unconditional sync.

| Done | ID | Subtask | Files | Prerequisite |
|------|-----|---------|-------|--------------|
| [ ] | C.1 | `run_tui` conditional autostart | `main.rs` | B |
| [ ] | C.2 | `submit_redirect` conditional autostart | `app.rs` | B |

#### C.1 — `run_tui`

- [ ] **Leaf done** — replace unconditional sync start with `maybe_autostart_sync` per §2.6; verify: `cd /app/xbook && cargo build`.
- **Context:** §2.6 only.
- **Do:** Edit `run_tui` only (plus imports if needed).
- **Do not:** Change CLI `run_sync`; alter bootstrap credential logic.
- **Verify:** `cd /app/xbook && cargo build`
- **Acceptance:** Default config path does not call `ensure_sync_started` at launch.

#### C.2 — `submit_redirect`

- [ ] **Leaf done** — post-auth uses `maybe_autostart_sync` per §2.7; verify: `cd /app/xbook && cargo build`.
- **Context:** §2.7 only.
- **Do:** Replace inline ensure/request block with single `maybe_autostart_sync()` call.
- **Do not:** Reorder list load / view transition; fetch bookmarks on auth thread.
- **Verify:** `cd /app/xbook && cargo build`
- **Acceptance:** Post-auth path delegates autostart to helper.

**Phase C gate:** `cargo build` ✓

---

### Phase D — Test updates

**Phase goal:** Tests reflect manual-only default; opt-in behavior explicitly covered.

| Done | ID | Subtask | Files | Prerequisite |
|------|-----|---------|-------|--------------|
| [ ] | D.1 | Fix post-auth tests for default policy | `app.rs` (`mod tests`) | C |
| [ ] | D.2 | Add opt-in autostart tests | `app.rs` (`mod tests`) | C |
| [ ] | D.3 | Fix tests asserting old empty-list copy | `app.rs` (`mod tests`) | B.3, C |

#### D.1 — Default-policy post-auth tests

- [ ] **Leaf done** — `submit_redirect_success_transitions_to_list` expects `sync` is `None` and new empty status; `submit_redirect_success_queues_background_sync` removed or gated behind opt-in config; verify: `cd /app/xbook && cargo test submit_redirect`.
- **Context:** §2.9 only.
- **Do:** Update tests per §2.9 default column; use `sample_config()` (manual-only).
- **Do not:** Weaken assertions on List transition or credential persistence.
- **Verify:** `cd /app/xbook && cargo test submit_redirect`
- **Acceptance:** Post-auth tests pass without background sync under default policy.

#### D.2 — Opt-in autostart tests

- [ ] **Leaf done** — tests using `sample_config_with_sync_on_startup()` prove worker starts and `SyncEvent::Started` fires; verify: `cd /app/xbook && cargo test maybe_autostart`.
- **Context:** §2.9 opt-in column.
- **Do:** Add `maybe_autostart_sync_no_op_when_manual_only` and `maybe_autostart_sync_queues_when_opt_in` (or equivalent names).
- **Do not:** Require live network; use existing mock patterns and `sync_event_recv_timeout_for_test`.
- **Verify:** `cd /app/xbook && cargo test maybe_autostart`
- **Acceptance:** Opt-in path restores pre-R-403 autostart semantics in tests.

#### D.3 — Empty-list copy assertions

- [ ] **Leaf done** — update tests that expect `"No bookmarks stored yet."` to expect §2.5 manual-only copy where `sample_config()` is used; verify: `cd /app/xbook && cargo test`.
- **Context:** §2.5, §2.9.
- **Do:** Grep for exact old string in `app.rs` tests; update or split opt-in cases.
- **Do not:** Change production strings in this leaf if B.3 already did — only fix test expectations.
- **Verify:** `cd /app/xbook && cargo test`
- **Acceptance:** Full `cargo test` passes.

**Phase D gate:** `cargo test` ✓

---

### Phase E — README operator notes

**Phase goal:** Operators can discover default policy and opt-in env var.

| Done | ID | Subtask | Files | Prerequisite |
|------|-----|---------|-------|--------------|
| [ ] | E.1 | Document sync policy and env var | `README.md` | C |

#### E.1 — README sync policy

- [ ] **Leaf done** — §2.10 content in README; verify: read-through matches Architecture §5.6.
- **Context:** §2.10 only.
- **Do:** Add env var row and Sync policy subsection per §2.10.
- **Do not:** Rewrite unrelated README sections; add config file docs.
- **Verify:** Manual review (no `cargo` gate required)
- **Acceptance:** README states manual-only default, `XBOOK_SYNC_ON_STARTUP` opt-in, and `xbook sync` path.

**Phase E gate:** README updated ✓

---

### Phase G — Final verification

**Phase goal:** Full toolchain green; manual smoke documented.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | G.1 | `cargo fmt`, `build`, `test`, `clippy` | D, E |
| [ ] | G.2 | Manual smoke checklist | G.1 |

#### G.1 — Toolchain gate

- [ ] **Leaf done** — all commands exit 0.
- **Do:** Run full verification from §8.
- **Acceptance:** `cargo fmt && cargo build && cargo test && cargo clippy --all-targets` — all pass.

#### G.2 — Manual smoke (operator)

- [ ] **Leaf done** — operator confirms in an interactive terminal:

| Step | Command / action | Expected |
|------|------------------|----------|
| 1 | Valid creds + seeded SQLite (`xbook sync` once) | Cache populated |
| 2 | `cargo run` (no `XBOOK_SYNC_ON_STARTUP`) | Cached list immediately; **no** sync progress in status |
| 3 | `RUST_LOG=xbook=info cargo run` | No bookmark API fetch logs on launch |
| 4 | `XBOOK_SYNC_ON_STARTUP=true cargo run` | Cached list + background sync status (pre-R-403 behavior) |
| 5 | Fresh auth, empty DB, no env var | Empty list + status mentions `xbook sync` |
| 6 | `cargo run -- sync` | Headless CLI still works |
| 7 | `q` after opt-in run | Clean exit; worker joined when started |

**Phase G gate:** all toolchain commands exit 0 ✓; operator sign-off on G.2 ✓

---

## 4. Agent prompt template (per leaf subtask)

Copy into a new session. Replace `{ID}`, `{TITLE}`, and the scope lines.

```markdown
## Subtask {ID}: {TITLE}

**Crate root:** /app/xbook
**Prerequisite:** {list completed IDs, e.g. "A.1–A.3, B.1"}

### Scope (strict)
- Modify ONLY: {file list}
- Read ONLY: manual-sync-default-TASK.md §2.{n} and §3.{phase} for {ID}
- Reference: Architecture.md §5.6, §7.1 step 5, §7.2 step 5; Roadmap R-403
- Do NOT: {explicit exclusions for this leaf}

### Instructions
1. Implement exactly what §3.{ID} describes.
2. Run: `cd /app/xbook && cargo fmt && cargo build` (and `cargo test` if the leaf adds or updates tests).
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

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full manual-sync-default-TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Same test failing ≥3 times | Stop; report failing test name and last output; do not rewrite entire `app.rs`. |
| Agent still autostarts sync at launch after C.1 | Grep for `ensure_sync_started` / `request_background_sync` outside `maybe_autostart_sync` and sync unit tests. |
| Agent removes `SyncCoordinator` entirely | R-403 gates **when** sync runs, not **whether** sync infrastructure exists; keep worker for opt-in and future R-401. |
| Agent adds TUI sync key binding “while here” | Out of scope (R-401); only `maybe_autostart_sync` policy change. |
| Agent parses `sync.on_startup` from a TOML file | Env var only per §2.2; no new deps. |
| Agent breaks headless `xbook sync` | CLI `run_sync` must remain untouched. |
| Agent treats `XBOOK_SYNC_ON_STARTUP=false` as enabling sync | Only `true`/`1` enable; everything else is manual-only. |
| Agent blocks draw loop on sync | HTTP stays on coordinator thread; manual-only means worker may not exist until opt-in or R-401. |
| Post-auth test expects `SyncEvent` under default config | Use `sample_config_with_sync_on_startup()` for opt-in tests only. |
| Context feels full | End session; hand off with §5 template; next agent takes one new leaf only. |
| Spec ambiguity | Document convention in handoff; do not block other leaves. |

---

## 7. Mapping to Architecture.md (R-403 / §5.6)

| Architecture item | This task | Deferred |
|-------------------|-----------|----------|
| §5.6 sync trigger policy table | Full — default manual-only + env opt-in | TOML config file |
| §7.2 step 4 cached list first | Unchanged | — |
| §7.2 step 5 background fetch | Gated by `sync_on_startup` | Always-on default (reverted) |
| §7.1 step 5 post-auth sync | Gated by `sync_on_startup` | — |
| TUI manual sync (§7.3) | — | R-401 |
| TUI force-full sync | — | R-402 |
| Headless `xbook sync` | Preserved | — |
| `SyncCoordinator` + `on_tick` drain | Preserved for opt-in / future manual trigger | — |
| First-time empty list messaging | §2.5 status hint | Dedicated empty-state widget |
| Explicit offline/stale indicators | — | Appendix B |

**Next task after this doc:** **R-401** — TUI manual sync command (`SyncCommand::Run { force_full: false }` on demand) so operators need not use CLI while in the app. Task doc: `tui-manual-sync-TASK.md` (to be written). **R-402** follows for force-full.

---

## 8. Quick reference — verification commands

```bash
cd /app/xbook
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```

**Targeted tests during development:**

```bash
cd /app/xbook
cargo test config::                    # Phase A
cargo test submit_redirect            # Phase D post-auth
cargo test maybe_autostart            # Phase D opt-in
```

**Manual smoke (interactive terminal):**

```bash
export XBOOK_CLIENT_ID="your-client-id"
export XBOOK_REDIRECT_URI="http://127.0.0.1"
# Optional: populate cache once
cargo run -- sync

# Default — no API fetch on launch
cargo run

# Opt-in — automatic background sync
XBOOK_SYNC_ON_STARTUP=true cargo run
```