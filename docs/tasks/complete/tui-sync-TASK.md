# Task: TUI Background Sync (Architecture Phase 3.4)

**Crate root:** `/app/xbook` (run all `cargo` commands from here. Paths below are relative to `/app/xbook` unless otherwise noted.)

**Crate name:** `xbook` (see `Cargo.toml`).

**Prerequisite:** TUI skeleton complete — see [`complete/tui-skeleton-TASK.md`](complete/tui-skeleton-TASK.md). TUI auth view complete — see [`complete/tui-auth-TASK.md`](complete/tui-auth-TASK.md). TUI bookmark list complete — see [`complete/tui-list-TASK.md`](complete/tui-list-TASK.md). Application configuration complete — see [`complete/config-TASK.md`](complete/config-TASK.md). Persistence layer complete — see [`complete/persistence-TASK.md`](complete/persistence-TASK.md). Sync engine complete — see [`complete/sync-TASK.md`](complete/sync-TASK.md). Architecture: [`Architecture.md`](../Architecture.md) §3, §5.2, §7.1 step 5, §7.2 steps 5–7, §8, §9 Phase 3 (fourth bullet), Appendix B. Error plan: [`Error-Enum-Plan.md`](../Error-Enum-Plan.md) §3.2 `UiError` and `user_message()` policy.

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement the full background-sync stack in one pass.

---

## 1. High-level requirements

### Goal

Deliver **Architecture §9 Phase 3.4** — the fourth slice of Phase 3 (“Basic TUI”):

> **Background sync integration (list populates/refreshes)**

Wire the existing headless [`SyncCoordinator`](../xbook/src/sync/coordinator.rs) into the TUI event loop so authenticated sessions fetch bookmarks in the background without blocking draw or keyboard handling:

- Start `SyncCoordinator` on a worker thread when the app enters an authenticated session (bootstrap → List, or successful auth submit → List).
- Share the existing `Arc<Mutex<Database>>` with the coordinator (already on `App` from Phase 3.3).
- Drain `SyncEvent` values in `App::on_tick()` via `mpsc::Receiver::try_recv` (non-blocking; piggybacks on the Phase 3.1 poll timeout).
- After auth or launch with valid credentials: show the **cached** bookmark list immediately (Phase 3.3 behavior), then queue an automatic incremental sync (`SyncCommand::Run { force_full: false }`).
- On `SyncEvent::Completed`: reload bookmarks from SQLite and refresh the list view, **preserving selection by `tweet_id`** when the row still exists.
- On `SyncEvent::Failed`: keep the cached list visible; surface a recoverable message via `app.status_message` using `Error::user_message()`.
- During sync: update `status_message` for `Started` / `Progress` / `Completed` (minimal copy; no dedicated offline/stale UI chrome per Appendix B).
- On quit (`q` / `Ctrl+C`): send `SyncCommand::Shutdown` and join the worker thread before restoring the terminal.
- Preserve headless CLI subcommands (`auth`, `api`, `sync`) unchanged.

Deliver a **runnable vertical slice**: operator runs `cargo run` with stored credentials; cached bookmarks appear immediately; new bookmarks merge in the background when connectivity allows; network failure leaves the cached list usable.

### Phase 3 decomposition (context)

| Slice | Architecture §9 Phase 3 item | Task doc |
|-------|------------------------------|----------|
| 3.1 (done) | ratatui skeleton + event loop | [`complete/tui-skeleton-TASK.md`](complete/tui-skeleton-TASK.md) |
| 3.2 (done) | Auth view (URL + paste prompt) | [`complete/tui-auth-TASK.md`](complete/tui-auth-TASK.md) |
| 3.3 (done) | Read-only bookmark list + j/k navigation | [`complete/tui-list-TASK.md`](complete/tui-list-TASK.md) |
| **3.4 (this doc)** | Background sync integration | `tui-sync-TASK.md` |

### Global success criteria (definition of done)

- [x] All phases complete (leaf checkboxes in §3).
- [x] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `/app/xbook`.
- [x] `SyncCoordinator` starts only for authenticated sessions (`AppView::List`); not started on `AppView::Auth`.
- [x] `run_tui()` starts (or schedules) background sync after bootstrap when credentials are valid.
- [x] Successful `submit_redirect` starts background sync and queues initial `Run`.
- [x] `App::on_tick` drains all pending `SyncEvent` values each tick via `try_recv`.
- [x] `SyncEvent::Completed` triggers `load_list_from_db` with selection preserved by `tweet_id`.
- [x] `SyncEvent::Failed` does not clear the list; sets recoverable `status_message`.
- [x] HTTP / sync engine work runs only on the coordinator worker thread — **not** in `draw_ui`, `handle_key`, or `on_tick` beyond channel recv + SQLite reload.
- [x] Cached list still loads synchronously at bootstrap / post-auth before the first background `Run` (§7.2 step 4 unchanged).
- [x] Quit path shuts down the coordinator (worker joined, no leaked thread).
- [x] Headless `xbook sync` CLI unchanged.
- [x] No manual sync keyboard shortcut, `force_full` from TUI, offline/stale indicators, or tweet detail view (Phase 4 / Appendix B deferred).

### Out of scope

- Tweet detail view, Enter-to-open, Esc back navigation (Phase 4).
- Sort ascending/descending toggle (Phase 4).
- Explicit offline / stale-data indicators (Appendix B trimmed).
- Manual “sync now” palette command or `r`/`s` key binding (deferred; only automatic sync on launch and post-auth in 3.4).
- `SyncCommand::Run { force_full: true }` from the TUI (CLI `xbook sync --full` remains the operator path for forced full sync).
- Auth HTTP on a worker thread (auth submit stays synchronous in the UI thread per Phase 3.2).
- `tokio`, `clap`, `crossbeam-channel`, or third-party channel crates.
- Changing `SyncCoordinator` / `SyncEngine` semantics (reuse Phase 2 implementation as-is unless a bug blocks TUI wiring).

### Target layout

```
/app/xbook/
└── src/
    ├── app.rs                          # SyncHandle, on_tick drain, reload + selection preserve, shutdown
    ├── main.rs                         # run_tui: start coordinator, shutdown after run_app
    └── ui/
        └── tui.rs                      # optional: call app.shutdown_sync after loop (if not in main)
```

No new source files required unless the implementer prefers a small `app/sync_runtime.rs` helper module (optional; keep changes localized).

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 Dependencies

No new runtime dependencies. Reuse existing: `std::sync::mpsc`, `SyncCoordinator`, `SyncCommand`, `SyncEvent`, `XApiClient`, `ApiUser`, `Database`.

Do **not** add `tokio`, `clap`, `crossbeam-channel`, or new HTTP crates.

### 2.2 Sync runtime handle (`app.rs`)

Private struct holding the coordinator and channel ends the UI thread uses:

```rust
use std::sync::mpsc::{self, Receiver, Sender};
use crate::sync::{SyncCommand, SyncCoordinator, SyncEvent};

/// Owns the background sync worker and the UI-facing channel ends.
pub(crate) struct SyncHandle {
    coordinator: SyncCoordinator,
    command_tx: Sender<SyncCommand>,
    event_rx: Receiver<SyncEvent>,
}

impl SyncHandle {
    /// Spawns the worker. Caller provides shared `db`, API client, and authenticated `ApiUser`.
    pub(crate) fn start(
        db: Arc<Mutex<Database>>,
        client: XApiClient,
        user: ApiUser,
    ) -> Self;

    pub(crate) fn command_sender(&self) -> Sender<SyncCommand>;
    pub(crate) fn event_receiver(&self) -> &Receiver<SyncEvent>;

    /// Sends `Shutdown` and joins the worker (blocking).
    pub(crate) fn shutdown(self) -> Result<(), Error>;
}
```

**Alternative (acceptable):** store `command_tx` + `event_rx` directly on `App` and keep `SyncCoordinator` in an `Option<SyncCoordinator>` solely for shutdown. Prefer one cohesive `SyncHandle` type to avoid partial initialization.

### 2.3 `App` extensions (`app.rs`)

Extend Phase 3.3 `App`:

```rust
pub struct App {
    // ... existing fields ...
    /// Authenticated X user id + profile for `SyncCoordinator` (set when entering List).
    api_user: Option<ApiUser>,
    /// Background sync worker; `None` on Auth view or before first authenticated transition.
    sync: Option<SyncHandle>,
    /// When true, a `SyncCommand::Run` is in flight on the worker (avoid duplicate queue spam).
    sync_in_progress: bool,
}
```

Extend bootstrap payload to retain `ApiUser` (needed for coordinator; `AuthenticatedUserSummary` alone lacks `id`):

```rust
pub(crate) enum AppBootstrap {
    NeedsAuth(AuthSession),
    Authenticated {
        summary: AuthenticatedUserSummary,
        api_user: ApiUser,
    },
}
```

**Construction changes:**

- `App::bootstrap` / `App::new` authenticated path: set `api_user: Some(api_user)` alongside `user: Some(summary)`.
- `submit_redirect` success path: set both `user` and `api_user` from the `get_me` result before transitioning to List.

**New methods:**

```rust
impl App {
    /// Starts the sync worker when authenticated and not already running.
    ///
    /// Uses `service.ensure_valid_credentials()` for a fresh access token and
    /// `api_user` for the worker's `SyncEngine` user id.
    ///
    /// # Errors
    ///
    /// Returns [`Error`] when credentials are missing, `api_user` is unset,
    /// or coordinator startup fails.
    pub(crate) fn ensure_sync_started(&mut self) -> Result<(), Error>;

    /// Queues background sync when the worker is running and no sync is in flight.
    pub(crate) fn request_background_sync(&mut self, force_full: bool);

    /// Drains pending [`SyncEvent`] values (non-blocking). Called from the TUI loop each tick.
    pub fn on_tick(&mut self);

    /// Joins the sync worker. Safe to call when `sync` is `None`.
    pub(crate) fn shutdown_sync(&mut self) -> Result<(), Error>;
}
```

Keep `service`, `db`, `api_user`, and `sync` private; expose behavior through methods.

### 2.4 Event handling (`app.rs` — `on_tick`)

**Drain algorithm (each tick):**

```
while let Ok(event) = sync.event_rx.try_recv():
    handle_sync_event(event)
```

**`handle_sync_event` policy:**

| Event | `sync_in_progress` | `status_message` | List data |
|-------|-------------------|------------------|-----------|
| `Started { mode }` | `true` | `"Syncing bookmarks ({mode})…"` or similar short copy | unchanged |
| `Progress { pages_fetched, tweets_new }` | `true` | `"Syncing… {pages_fetched} pages, {tweets_new} new"` (diminishing updates OK) | unchanged |
| `Completed(result)` | `false` | Summary from `SyncResult` (e.g. `"Sync complete: {tweets_new} new bookmarks"`) or fall back to `list_status_for_user()` when `tweets_new == 0` | reload from DB (§2.5) |
| `Failed(err)` | `false` | `err.user_message()` | unchanged (cached list) |

On `Failed`, do **not** transition to Auth unless the error is a re-auth case (`err.needs_reauth()`). For 3.4, network/API failures keep the operator on List with cached data per Architecture §7.2 step 6 and §8 partial-data policy. Re-auth surfacing can remain the existing bootstrap behavior on **next** launch; mid-session token revocation during background sync is out of scope for distinct recovery flows (Appendix B).

**Placement:** HTTP and pagination run only on the worker thread inside `SyncCoordinator`. `on_tick` may lock `db` briefly for `load_list_from_db` on `Completed` — same mutex the worker uses per page; acceptable contention for v1.

### 2.5 List reload after sync (`app.rs`)

Extend the Phase 3.3 load path with selection preservation:

```rust
impl App {
    /// Reloads list items from SQLite, preserving selection by `tweet_id` when possible.
    fn reload_list_preserving_selection(&mut self) -> Result<(), Error>;

    /// Existing Phase 3.3 loader; may delegate to `reload_list_preserving_selection`
    /// with no prior selection (bootstrap / post-auth).
    fn load_list_from_db(&mut self) -> Result<(), Error>;
}
```

**`reload_list_preserving_selection` algorithm:**

```
selected_id ← list.items.get(list.selected).map(|b| b.tweet_id.clone())
items ← list_bookmarks(db, CreatedAtDesc)
selected ← 0
scroll_offset ← 0
if let Some(id) = selected_id:
    if let Some(idx) = items.iter().position(|b| b.tweet_id == id):
        selected ← idx
        scroll_offset ← clamp so selected stays within last_visible_rows window
→ assign ListUiState { items, selected, scroll_offset }
```

When the previously selected tweet was removed from the API/DB (unlikely in normal sync), fall back to `selected = 0`.

**SQLite placement:** `reload_list_preserving_selection` runs from `on_tick` on `Completed` and from bootstrap/post-auth via `load_list_from_db` — **never** from `draw_ui` or `handle_key`.

### 2.6 Startup and auth transition (`main.rs` + `app.rs`)

**`run_tui` (extend Phase 3.3):**

```rust
fn run_tui() -> Result<(), Error> {
    let config = Config::load()?;
    let store = FileCredentialStore::new(config.credentials_path());
    let service = AuthService::new(config.clone(), store);
    let db = Arc::new(Mutex::new(Database::open_and_migrate(&config.database_path())?));
    let mut app = App::bootstrap(service, db)?;
    if app.view() == AppView::List {
        app.ensure_sync_started()?;
        app.request_background_sync(false);
    }
    let result = xbook::ui::run_app(&mut app);
    app.shutdown_sync()?;
    result
}
```

(`app.view()` accessor is optional; matching on `AppView::List` via a crate-private field or new `#[must_use] pub fn current_view(&self) -> AppView` is acceptable.)

**Bootstrap** (extend Phase 3.3): when `get_me` succeeds, pass full `ApiUser` into `AppBootstrap::Authenticated { summary, api_user }`. Cached list load remains synchronous before returning `App`.

**`submit_redirect` success path** (extend Phase 3.3): after `load_list_from_db` succeeds and `view = List`:

```
app.ensure_sync_started()   // ignore Err → set status_message (in-app recovery, same as DB load failure style)
app.request_background_sync(false)
```

Order: load cached list first (immediate display), then start worker + queue sync.

**Auth-only bootstrap:** `sync` stays `None`; `on_tick` is a no-op for sync when `sync` is absent.

### 2.7 TUI loop (`ui/tui.rs`)

No structural change required beyond Phase 3.1 — `run_app` already calls `app.on_tick()` after each poll timeout.

Optional: move `shutdown_sync` into `run_app` after the `while` loop instead of `main.rs` (either location is acceptable; pick one and document in handoff).

Do **not** block the event loop waiting on `recv`; only `try_recv` in `on_tick`.

### 2.8 Command palette (`ui/components/command_palette.rs`)

No new key bindings required for 3.4. Optional copy tweak on List view when `sync_in_progress` (e.g. append `syncing…` to help line) — **not required** for definition of done; status line carries primary feedback.

### 2.9 Test strategy

Automated tests (no real TTY, no live network):

| Test | Location | Asserts |
|------|----------|---------|
| `reload_list_preserving_selection` keeps `tweet_id` | `app.rs` | selected index moves with row; falls back to 0 when id gone |
| `on_tick` handles `Completed` → list count changes | `app.rs` | mock channel or test helper injects events |
| `on_tick` `Failed` keeps items + sets status | `app.rs` | list `items` unchanged |
| `request_background_sync` no-op when `sync_in_progress` | `app.rs` | only one Run queued until `Completed`/`Failed` |
| `ensure_sync_started` idempotent | `app.rs` | second call does not spawn second thread |
| `shutdown_sync` without worker | `app.rs` | `Ok(())` when `sync` is `None` |
| Coordinator integration (existing) | `sync/coordinator.rs` | unchanged; still passes |
| CLI argv tests | `main.rs` | unchanged |

**Preferred test approach for `on_tick`:** extract `fn apply_sync_event(&mut self, event: SyncEvent)` (crate-private) and unit-test it without spawning threads. Use `SyncHandle` only in integration-style tests or rely on existing `coordinator.rs` tests for worker behavior.

Use `persistence::db::open_test_db` + `upsert_bookmark` for reload tests. Do **not** require live X API in `cargo test`.

**Manual smoke (§3 Phase H):** Requires stored credentials, network, and interactive terminal.

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  A[Phase A: SyncHandle + App fields] --> B[Phase B: ensure_sync_started]
  B --> C[Phase C: on_tick drain]
  C --> D[Phase D: reload preserving selection]
  B --> E[Phase E: startup + post-auth triggers]
  D --> E
  E --> F[Phase F: shutdown lifecycle]
  F --> H[Phase H: Integration gate]
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — Sync types + App fields | `A.*` | — | — |
| B — Coordinator startup | `B.*` | A | — |
| C — on_tick event drain | `C.*` | B | D (after C.1) |
| D — List refresh on Completed | `D.*` | C | — |
| E — Initial sync triggers | `E.*` | B, D | — |
| F — Shutdown lifecycle | `F.*` | E | — |
| H — Integration gate | `H.*` | F | — |

**Recommended serial path:** `A → B → C → D → E → F → H`.

---

### Phase A — Sync types and App fields

**Phase goal:** `SyncHandle`, `api_user`, `sync` / `sync_in_progress` fields, and extended `AppBootstrap` compile.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | A.1 | Add `SyncHandle` struct | — |
| [x] | A.2 | Extend `App` + `AppBootstrap` with `api_user` / sync fields | A.1 |
| [x] | A.3 | Update `bootstrap`, `new`, `submit_redirect` to set `api_user` | A.2 |
| [x] | A.4 | Phase A gate | A.3 |

#### A.1 — SyncHandle

- [x] **Leaf done** — add `SyncHandle` per §2.2 wrapping `SyncCoordinator::start`, `command_sender`, `event_receiver`, `shutdown`; verify: `cargo build` pass.

#### A.2 — App fields

- [x] **Leaf done** — extend `App` per §2.3; extend `AppBootstrap::Authenticated` to carry `ApiUser`; verify: `cargo build` pass.

#### A.3 — api_user wiring

- [x] **Leaf done** — `bootstrap` / `new` / `submit_redirect` store `api_user` on authenticated paths; verify: `cargo test` pass (update existing bootstrap/submit tests if needed).

#### A.4 — Phase A gate

- [x] **Leaf done** — `cargo build` exits 0.

**Phase A gate:** `cargo build` ✓

---

### Phase B — Coordinator startup

**Phase goal:** `ensure_sync_started` spawns the worker when authenticated.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | B.1 | Implement `ensure_sync_started` | A |
| [x] | B.2 | Implement `request_background_sync` (queue guard) | B.1 |
| [x] | B.3 | Phase B gate | B.2 |

#### B.1 — ensure_sync_started

- [x] **Leaf done** — implement §2.3 `ensure_sync_started` (idempotent; uses `ensure_valid_credentials` + `XApiClient::new`); verify: `cargo build` pass.

#### B.2 — request_background_sync

- [x] **Leaf done** — send `SyncCommand::Run` only when `sync` is `Some` and `!sync_in_progress`; verify: `cargo build` pass.

#### B.3 — Phase B gate

- [x] **Leaf done** — unit test: second `ensure_sync_started` does not duplicate worker; `cargo test` exits 0.

**Phase B gate:** `cargo test` ✓

---

### Phase C — on_tick event drain

**Phase goal:** Non-blocking `try_recv` loop dispatches sync events to state updates.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | C.1 | Extract `apply_sync_event` / `handle_sync_event` | B |
| [x] | C.2 | Implement `on_tick` drain loop | C.1 |
| [x] | C.3 | Phase C gate | C.2 |

#### C.1 — Event dispatch

- [x] **Leaf done** — implement event table per §2.4 (`Started`, `Progress`, `Failed`, stub `Completed` without reload yet); verify: `cargo test` pass for `Failed` + `Started` status updates.

#### C.2 — on_tick

- [x] **Leaf done** — replace no-op `on_tick` with `try_recv` while loop per §2.4; verify: `cargo build` pass.

#### C.3 — Phase C gate

- [x] **Leaf done** — `cargo test` exits 0.

**Phase C gate:** event dispatch tests pass ✓

---

### Phase D — List refresh on Completed

**Phase goal:** `SyncEvent::Completed` reloads SQLite and preserves list selection.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | D.1 | Implement `reload_list_preserving_selection` | C |
| [x] | D.2 | Wire `Completed` → reload in `apply_sync_event` | D.1 |
| [x] | D.3 | Phase D gate | D.2 |

#### D.1 — Reload helper

- [x] **Leaf done** — implement §2.5 `reload_list_preserving_selection`; refactor `load_list_from_db` to use it; verify: `cargo test` pass for selection preservation cases.

#### D.2 — Completed handler

- [x] **Leaf done** — `Completed` clears `sync_in_progress`, sets status from `SyncResult`, calls reload; verify: `cargo test` pass.

#### D.3 — Phase D gate

- [x] **Leaf done** — `cargo test` exits 0.

**Phase D gate:** reload + selection tests pass ✓

---

### Phase E — Startup and post-auth triggers

**Phase goal:** Automatic background sync after launch and after first auth.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | E.1 | `run_tui` starts sync when bootstrap → List | B, D |
| [x] | E.2 | `submit_redirect` starts sync after List transition | B, D |
| [x] | E.3 | Phase E gate | E.1, E.2 |

#### E.1 — run_tui wiring

- [x] **Leaf done** — extend `run_tui` per §2.6 (`ensure_sync_started` + `request_background_sync(false)` when `AppView::List`); verify: `cargo build` pass.

#### E.2 — submit_redirect wiring

- [x] **Leaf done** — after successful auth → List, call `ensure_sync_started` + `request_background_sync(false)` per §2.6; verify: `cargo test` pass (extend `submit_redirect_success` test or add dedicated test with mock sync state).

#### E.3 — Phase E gate

- [x] **Leaf done** — `cargo test` exits 0.

**Phase E gate:** startup + post-auth tests pass ✓

---

### Phase F — Shutdown lifecycle

**Phase goal:** Worker thread stops cleanly on app exit.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | F.1 | Implement `shutdown_sync` | E |
| [x] | F.2 | Call `shutdown_sync` after `run_app` | F.1 |
| [x] | F.3 | Phase F gate | F.2 |

#### F.1 — shutdown_sync

- [x] **Leaf done** — implement §2.3 `shutdown_sync` (take `sync`, call `SyncHandle::shutdown`); verify: `cargo test` pass.

#### F.2 — run_tui / run_app exit

- [x] **Leaf done** — call `shutdown_sync` after the main loop per §2.6; verify: `cargo build` pass.

#### F.3 — Phase F gate

- [x] **Leaf done** — `cargo clippy --all-targets` exits 0.

**Phase F gate:** `cargo clippy --all-targets` ✓

---

### Phase H — Integration gate

**Phase goal:** Full toolchain green; manual background-sync smoke documented.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | H.1 | Toolchain gate | F |
| [x] | H.2 | Manual smoke checklist | H.1 |

#### H.1 — Toolchain

- [x] **Leaf done** — from `/app/xbook`: `cargo fmt`, `cargo build`, `cargo test`, `cargo clippy --all-targets` all exit 0.

#### H.2 — Manual smoke (operator)

- [x] **Leaf done** — operator confirms in an interactive terminal:

| Step | Command / action | Expected |
|------|------------------|----------|
| 1 | Valid credentials + populated SQLite (`xbook sync` optional) | Cached rows exist |
| 2 | `cargo run` | List appears immediately from cache |
| 3 | Wait (network available) | Status shows sync progress; list refreshes when new bookmarks exist |
| 4 | Disconnect network / block API, relaunch with cache | Cached list still shown; sync failure message in status; app remains usable |
| 5 | Fresh auth (or empty DB) → complete OAuth | List shows (possibly empty), background sync runs, rows appear when API returns data |
| 6 | `j` / `k` during sync | Navigation still works |
| 7 | `q` | Clean exit; no hung process (worker joined) |
| 8 | `cargo run -- sync` | Headless CLI still works |

**Phase H gate:** all toolchain commands exit 0 ✓; operator sign-off on H.2 ✓

---

## 4. Agent prompt template (per leaf subtask)

Copy into a new session. Replace `{ID}`, `{TITLE}`, and the scope lines.

```markdown
## Subtask {ID}: {TITLE}

**Crate root:** /app/xbook
**Prerequisite:** {list completed IDs, e.g. "A.1–A.3, B.1"}

### Scope (strict)
- Modify ONLY: {file list}
- Read ONLY: tui-sync-TASK.md §2.{n} and §3.{phase} for {ID}
- Reference: Architecture.md §5.2, §7.2 steps 5–7, §8, Appendix B sync scope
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

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full tui-sync-TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Agent performs HTTP in `draw_ui`, `handle_key`, or `on_tick` | Forbidden except `try_recv` + SQLite reload on `Completed`; HTTP stays on coordinator thread. |
| Agent blocks event loop on `event_rx.recv()` | Use only `try_recv` in `on_tick`. |
| Agent clears list on `SyncEvent::Failed` | Keep cached `ListUiState`; update `status_message` only. |
| Agent spawns coordinator on Auth view | Start worker only when entering/maintaining `AppView::List`. |
| Agent refactors `SyncEngine` / coordinator semantics | Out of scope unless fixing a defect blocking wiring; prefer thin glue in `app.rs`. |
| Agent adds manual sync key / palette command | Deferred past 3.4; automatic sync only. |
| Agent adds offline/stale indicator widgets | Appendix B trimmed; status line text is sufficient. |
| Agent removes CLI `sync` subcommand | Preserve headless `xbook sync` per §2.6. |
| Agent queries SQLite every frame | Reload only on bootstrap, post-auth, and `SyncEvent::Completed`. |
| Second worker thread on relaunch within same run | `ensure_sync_started` must be idempotent. |
| Terminal left in raw mode after panic | `TerminalGuard` RAII from Phase 3.1 still applies. |
| Context feels full | End session; hand off with §5 template. |

---

## 7. Mapping to Architecture.md Phase 3.4

| Architecture item | This task | Deferred |
|-------------------|-----------|----------|
| Worker thread + `mpsc` (§5.2) | `SyncCoordinator` in TUI | — |
| Startup: cached list first (§7.2 step 4) | Unchanged from 3.3 | — |
| Background fetch (§7.2 step 5) | `Run { force_full: false }` after List | Manual re-sync from TUI |
| Network failure: cached data (§7.2 step 6) | `Failed` keeps list | Explicit offline indicator (Appendix B) |
| Merge + `sync_state` (§7.2 step 7) | Via existing `SyncEngine` on worker | — |
| Initial sync after auth (§7.1 step 5) | Post-submit `request_background_sync` | — |
| `on_tick` channel drain (§3 skeleton) | Full delivery | — |
| Partial data / resilience (§8) | Failed sync non-fatal to list | Per-scenario re-auth mid-sync |
| Enter → detail view (§7.3) | — | Phase 4 |
| Sort toggle (Appendix B) | — | Phase 4 |
| Logout / re-auth palette (Appendix B) | — | Phase 4 |
| Headless CLI | Preserved | — |

**Next task after this doc:** Phase 4 — tweet detail view, Enter-to-open, sort toggle, and remaining Appendix B items. Task doc: `tui-detail-TASK.md` (to be written).

---

## 8. Quick reference — verification commands

```bash
cd /app/xbook
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```

**Manual background-sync smoke (interactive terminal only):**

```bash
export XBOOK_CLIENT_ID="your-client-id"
export XBOOK_REDIRECT_URI="http://127.0.0.1"
# credentials already stored from prior auth
xbook sync          # optional: pre-populate cache
cargo run
# cached list appears; status updates during background sync; q to quit
```

**Offline / failure smoke:**

```bash
# block network or use invalid API state, then:
cargo run
# expect cached bookmarks still listed; status shows sync error; q exits cleanly
```