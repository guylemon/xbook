# Task: TUI Bookmark List (Architecture Phase 3.3)

**Crate root:** `/app/xbook` (run all `cargo` commands from here. Paths below are relative to `/app/xbook` unless otherwise noted.)

**Crate name:** `xbook` (see `Cargo.toml`).

**Prerequisite:** TUI skeleton complete — see [`complete/tui-skeleton-TASK.md`](complete/tui-skeleton-TASK.md). TUI auth view complete — see [`complete/tui-auth-TASK.md`](complete/tui-auth-TASK.md). Application configuration complete — see [`complete/config-TASK.md`](complete/config-TASK.md). Persistence layer complete — see [`complete/persistence-TASK.md`](complete/persistence-TASK.md). Sync engine complete — see [`complete/sync-TASK.md`](complete/sync-TASK.md). Architecture: [`Architecture.md`](../Architecture.md) §3, §5.1–§5.2, §7.2 step 4, §7.3, §9 Phase 3 (third bullet), Appendix B. Error plan: [`Error-Enum-Plan.md`](../Error-Enum-Plan.md) §3.2 `UiError` and `user_message()` policy.

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement the full list TUI stack in one pass.

---

## 1. High-level requirements

### Goal

Deliver **Architecture §9 Phase 3.3** — the third slice of Phase 3 (“Basic TUI”):

> **Read-only bookmark list with j/k navigation**

Replace the Phase 3.2 authenticated placeholder with a real bookmark list backed by the local SQLite cache:

- Open `Database` at TUI startup (`Config::database_path()` + `Database::open_and_migrate`).
- After valid credentials (bootstrap or successful auth submit), load bookmarks via `persistence::list_bookmarks` and show the **List view**.
- Render one row per bookmark (truncated tweet text; optional `created_at` prefix when present).
- Support **j / k / Down / Up** to move selection; clamp at list boundaries (no wrap, no error).
- Scroll the visible window when the selection moves beyond the viewport (list longer than terminal height).
- Show a basic **empty state** when SQLite has zero bookmark rows.
- Preserve `q` / `Ctrl+C` quit from prior phases on all views.
- Surface DB load failures through `app.status_message` using `Error::user_message()` where recoverable; fatal open/migrate failures exit before the alternate screen (same as config/credential bootstrap).

Deliver a **runnable vertical slice**: operator runs `xbook sync` headlessly to populate SQLite, then `cargo run` shows a keyboard-navigable bookmark list from cached data. No live API calls from the TUI in this phase.

### Phase 3 decomposition (context)

| Slice | Architecture §9 Phase 3 item | Task doc |
|-------|------------------------------|----------|
| 3.1 (done) | ratatui skeleton + event loop | [`complete/tui-skeleton-TASK.md`](complete/tui-skeleton-TASK.md) |
| 3.2 (done) | Auth view (URL + paste prompt) | [`complete/tui-auth-TASK.md`](complete/tui-auth-TASK.md) |
| 3.3 (done) | Read-only bookmark list + j/k navigation | [`complete/tui-list-TASK.md`](complete/tui-list-TASK.md) |
| 3.4 (next) | Background sync integration | to be written |

### Global success criteria (definition of done)

- [x] All phases complete (leaf checkboxes in §3).
- [x] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `/app/xbook`.
- [x] `AppView` includes `List` (replaces `Authenticated` placeholder variant).
- [x] `src/ui/views/list.rs` renders bookmark rows, selection highlight, empty state, and status line.
- [x] `run_tui()` opens the database and passes it into `App` before bootstrap.
- [x] Startup with valid credentials → List view with rows from `list_bookmarks`.
- [x] Successful auth submit → List view (same load path as bootstrap).
- [x] Empty database → List view with empty-state message (not a crash).
- [x] `j` / `k` / arrow keys move selection; top/bottom boundaries are no-ops.
- [x] Long lists scroll so the selected row stays visible within the main content area.
- [x] Default sort order is `BookmarkSortOrder::CreatedAtDesc` (newest tweet `created_at` first).
- [x] SQLite reads happen at bootstrap / post-auth transition only — **not** in `draw_ui` or per-key handlers.
- [x] Headless CLI subcommands (`auth`, `api`, `sync`) unchanged.
- [x] No `SyncCoordinator`, background worker thread, or `mpsc` event draining in this task.
- [x] No tweet detail view, Enter-to-open, or sort toggle (Phase 4).

### Out of scope

- Background sync after launch or post-auth (`SyncCoordinator`, worker thread, `on_tick` event drain) — Phase 3.4.
- Initial sync immediately after first auth (operator uses `xbook sync` headlessly until 3.4).
- Tweet detail view, Enter key, Esc back navigation (Phase 4).
- Sort ascending/descending toggle shortcut (Phase 4).
- Offline/stale indicators and explicit sync status messaging (Appendix B trimmed items; Phase 4).
- Logout / re-auth palette commands (deferred per Appendix B).
- Live X API bookmark fetches from the TUI event loop.
- Author name resolution in list rows (optional nice-to-have; not required for v1 list per Appendix B).
- `tokio`, `clap`, or third-party channel crates.

### Target layout

```
/app/xbook/
└── src/
    ├── app.rs                          # AppView::List, ListUiState, DB field, j/k dispatch
    ├── main.rs                         # run_tui opens Database, passes into App
    └── ui/
        ├── tui.rs                      # draw_ui matches List; remove Authenticated arm
        ├── views/
        │   ├── mod.rs                  # + pub mod list; remove authenticated export
        │   ├── list.rs                 # NEW — bookmark list render
        │   └── authenticated.rs        # REMOVE (placeholder superseded by list.rs)
        └── components/
            └── command_palette.rs      # List view key bindings
```

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 Dependencies

No new runtime dependencies. Reuse existing: `ratatui`, `crossterm`, `persistence`, `rusqlite` (via `Database`).

Do **not** add `tokio`, `clap`, `crossbeam-channel`, or new HTTP crates.

### 2.2 `AppView` and list state (`app.rs`)

Replace the Phase 3.2 `Authenticated` placeholder with list routing:

```rust
/// High-level view routing (grows in Phase 3.4 and Phase 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppView {
    /// OAuth URL display + redirect paste input.
    Auth,
    /// Read-only bookmark list from local SQLite (Phase 3.3).
    List,
}

/// Cached bookmark rows and list navigation state (only meaningful in `AppView::List`).
#[derive(Debug, Clone, PartialEq)]
pub struct ListUiState {
    /// Rows loaded from `list_bookmarks` (default sort: newest `created_at` first).
    pub items: Vec<crate::persistence::BookmarkRecord>,
    /// Highlighted row index into `items`.
    pub selected: usize,
    /// Index of the first visible row when the list scrolls within the viewport.
    pub scroll_offset: usize,
}

/// Optional authenticated user summary for welcome status / list header context.
#[derive(Debug, Clone, PartialEq)]
pub struct AuthenticatedUserSummary {
    pub name: String,
    pub username: String,
}
```

**`App` fields (extend Phase 3.2):**

```rust
use std::sync::{Arc, Mutex};
use crate::persistence::Database;

pub struct App {
    pub view: AppView,
    pub status_message: String,
    pub should_quit: bool,
    auth: Option<AuthUiState>,
    list: Option<ListUiState>,
    user: Option<AuthenticatedUserSummary>,
    service: crate::auth::AuthService<crate::storage::FileCredentialStore>,
    db: Arc<Mutex<Database>>,
}
```

Use `Arc<Mutex<Database>>` so Phase 3.4 can share the handle with `SyncCoordinator` without refactoring `App` construction.

Keep `service` and `db` private; expose behavior through methods (`handle_key`, `load_list_from_db`, accessors) rather than public fields.

**Construction:**

```rust
impl App {
    /// Builds app state after config/credential bootstrap (see §2.5).
    pub fn new(
        service: AuthService<FileCredentialStore>,
        db: Arc<Mutex<Database>>,
        initial: AppBootstrap,
    ) -> Result<Self, Error>;

    /// Loads credentials and returns an app routed to auth or the bookmark list.
    pub fn bootstrap(
        service: AuthService<FileCredentialStore>,
        db: Arc<Mutex<Database>>,
    ) -> Result<Self, Error>;
}
```

`App::new` returns `Result` because authenticated bootstrap paths call `load_list_from_db`. Auth-only bootstrap (`NeedsAuth`) does not require a successful list load.

### 2.3 Loading bookmarks (`app.rs`)

```rust
impl App {
    /// Reads bookmarks from SQLite and resets list navigation state.
    ///
    /// Uses [`BookmarkSortOrder::CreatedAtDesc`] until Phase 4 adds a sort toggle.
    ///
    /// # Errors
    ///
    /// Returns [`Error`] when the database mutex is poisoned or `list_bookmarks` fails.
    fn load_list_from_db(&mut self) -> Result<(), Error>;

    /// Builds a fresh [`ListUiState`] from the database (used by bootstrap and post-auth).
    fn fresh_list_state(db: &Database) -> Result<ListUiState, Error>;
}
```

**`fresh_list_state` algorithm:**

```
items ← list_bookmarks(db, CreatedAtDesc)
selected ← 0 when items non-empty, else 0
scroll_offset ← 0
→ ListUiState { items, selected, scroll_offset }
```

On load failure after valid credentials: prefer returning `Err` from `bootstrap` / `submit_redirect` so the operator sees a fatal message before or during transition — do not enter List view with a silent empty list when the query failed.

**Implementation note (Phase 3.3):** `bootstrap` propagates load failures as `Err` before the TUI starts. `submit_redirect` uses in-app recovery instead (stay on `AppView::Auth`, set `status_message` from `Error::user_message()`, clear `busy`) because it runs synchronously inside the event loop and credentials are already persisted — consistent with the existing `get_me` failure path in Phase 3.2.

On success with zero rows: enter List view with `items = []`, `selected = 0`, and status message such as `"No bookmarks stored yet."` (empty state copy also appears in the main panel per §2.4).

**SQLite placement:** `load_list_from_db` / `fresh_list_state` run from `bootstrap`, `submit_redirect` success path, and future sync refresh (3.4) — **never** from `draw_ui` or `handle_key`.

### 2.4 List view render (`ui/views/list.rs`)

```rust
use ratatui::layout::Rect;
use ratatui::Frame;

use crate::app::{App, ListUiState};

/// Renders the bookmark list: header, scrollable rows, empty state, status line.
pub fn render(frame: &mut Frame<'_>, area: Rect, app: &App, list: &ListUiState);
```

**Layout (vertical split inside `area`):**

| Block | Content |
|-------|---------|
| Header (1 line) | `Bookmarks` + optional count `({n})`; dim welcome from `app.user()` when present |
| List body (`Min`) | Scrollable rows or empty-state paragraph |
| Status (`Min` 1) | `app.status_message` via `theme::status_style` |

**Row format (v1 minimal):**

- One line per bookmark; truncate with ellipsis to fit `area.width` (account for selection prefix).
- Prefix selected row with `▶ ` (or ratatui `List` highlight); unselected rows use two-space indent or default list styling.
- Primary text: first line of `BookmarkRecord.text` (collapse internal newlines to spaces for display).
- Optional suffix: `created_at` in dim style when `Some` — omit when `None` (do not crash on missing timestamps).

**Empty state (when `items.is_empty()`):**

```
No bookmarks stored yet.
Sync bookmarks with: xbook sync
```

Center or left-align; must not panic on small `area`.

**Scrolling:**

- Visible row count = list body height in terminal rows (from `Layout` / `area.height`).
- Render rows `[scroll_offset .. scroll_offset + visible_count)` from `items`.
- Do not mutate `scroll_offset` in `render` — navigation in §2.6 updates it.

Use `ratatui::widgets::List` + `ListState` **or** manual `Paragraph` lines; either is acceptable if selection highlight and scroll window are correct.

### 2.5 Startup and auth transition (`main.rs` + `app.rs`)

**`run_tui` (extend Phase 3.2):**

```rust
fn run_tui() -> Result<(), Error> {
    let config = Config::load()?;
    let store = FileCredentialStore::new(config.credentials_path());
    let service = AuthService::new(config.clone(), store);
    let db = Arc::new(Mutex::new(Database::open_and_migrate(&config.database_path())?));
    let mut app = App::bootstrap(service, db)?;
    xbook::ui::run_app(&mut app)
}
```

**Bootstrap algorithm** (extend Phase 3.2):

```
creds_result ← service.ensure_valid_credentials()
match creds_result:
  Ok(creds):
    client ← XApiClient::new(creds.access_token)
    user ← get_me(&client)
    list_state ← fresh_list_state(&db)
    → AppView::List + ListUiState + AuthenticatedUserSummary + welcome status
  Err(e) if e.needs_reauth():
    session ← service.start_auth()
    → AppView::Auth + AuthUiState (no list load)
  Err(e):
    return Err(e)
```

**`submit_redirect` success path** (extend §2.6 in auth task): after `get_me` succeeds, call `load_list_from_db()` (or `fresh_list_state` + assign), set `view = AppView::List`, clear `auth`, set welcome status — same as bootstrap authenticated path.

**Database open failure:** `open_and_migrate` error returns `Err` from `run_tui` before alternate screen (fatal, same as missing config).

### 2.6 Key handling (`app.rs`)

Extend `handle_key` (still only `KeyEventKind::Press`):

| View | Input | Action |
|------|-------|--------|
| any | `q` (no modifiers) | `should_quit = true`, return `true` |
| any | `Ctrl+c` | same as `q` |
| Auth | (unchanged from Phase 3.2) | paste buffer, Enter submit, `r` restart |
| List | `j` or `Down` | `list_move_down(visible_rows)` |
| List | `k` or `Up` | `list_move_up()` |
| List | `Enter` | no-op in 3.3 (detail deferred to Phase 4) |
| List | other | no-op |

**`visible_rows` for navigation:** pass a conservative constant (e.g. `24 - layout_overhead`) from `handle_key`, **or** store `last_visible_rows` on `App` updated from `draw_ui` — prefer a fixed testable helper that accepts `visible_rows` as an argument:

```rust
pub(crate) fn list_move_down(state: &mut ListUiState, visible_rows: usize);
pub(crate) fn list_move_up(state: &mut ListUiState);
```

**Boundary rules (Appendix B):**

- At top (`selected == 0`): `k` / `Up` no-op.
- At bottom (`selected == items.len().saturating_sub(1)`): `j` / `Down` no-op.
- Empty list: all navigation no-ops.

**Scroll offset update (when moving down):**

```
if selected + 1 < items.len():
    selected += 1
    if selected >= scroll_offset + visible_rows:
        scroll_offset = selected + 1 - visible_rows
```

**Scroll offset update (when moving up):**

```
if selected > 0:
    selected -= 1
    if selected < scroll_offset:
        scroll_offset = selected
```

### 2.7 Command palette (`ui/components/command_palette.rs`)

Extend view-aware help:

| `AppView` | Help text |
|-----------|-----------|
| `Auth` (busy) | `Please wait…` |
| `Auth` | `Enter: submit URL  Backspace: edit  r: new URL  q: quit` |
| `List` | `j/k: move  q: quit` |

Add `Enter: open` in Phase 4 when detail view exists.

### 2.8 Draw routing (`ui/tui.rs`)

```rust
fn draw_ui(frame: &mut ratatui::Frame<'_>, app: &App) {
    let viewport = split_vertical(frame.area());
    match app.view {
        AppView::Auth => { /* unchanged */ }
        AppView::List => {
            if let Some(ref list) = app.list_state() {
                list_view::render(frame, viewport.main, app, list);
            }
        }
    }
    command_palette::render(frame, viewport.palette, app);
}
```

Remove `AppView::Authenticated` arm and `authenticated` import. Delete `ui/views/authenticated.rs` once `list.rs` replaces it.

Optional: update `app.last_visible_rows` from `viewport.main.height` before rendering list (if navigation uses dynamic viewport size).

### 2.9 Test strategy

Automated tests (no real TTY, no real network):

| Test | Location | Asserts |
|------|----------|---------|
| `list_move_down` / `list_move_up` boundaries | `app.rs` | clamp at ends; no wrap |
| Scroll offset follows selection | `app.rs` | down/up moves window correctly |
| Empty list navigation no-op | `app.rs` | j/k do nothing when `items` empty |
| `fresh_list_state` sort order | `app.rs` | uses `CreatedAtDesc`; obeys DB order |
| Bootstrap → List with seeded DB | `app.rs` | temp DB + `upsert_bookmark` → non-empty list |
| Auth success → List transition | `app.rs` | mock/stub path sets `AppView::List` |
| List view render smoke | `ui/views/list.rs` | `TestBackend` 80×24 does not panic |
| Quit keys on List view | `app.rs` | existing quit tests updated for `List` |
| CLI argv tests | `main.rs` | unchanged |

Use `persistence::db::open_test_db` and `upsert_bookmark` for seeded list tests. Do **not** require live X API or `xbook sync` in `cargo test`.

**Manual smoke (§3 Phase H):** Requires populated SQLite (`xbook sync`) and interactive terminal.

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  A[Phase A: AppView + ListUiState] --> B[Phase B: list render]
  A --> C[Phase C: DB load helpers]
  C --> D[Phase D: j/k navigation]
  B --> F[Phase F: draw + palette]
  C --> E[Phase E: bootstrap + run_tui]
  D --> E
  E --> F
  F --> H[Phase H: Integration gate]
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — App types | `A.*` | — | — |
| B — List view render | `B.*` | A | C (after A) |
| C — DB load path | `C.*` | A | B |
| D — List navigation | `D.*` | A | B, C |
| E — Bootstrap + run_tui | `E.*` | C, D | — |
| F — tui draw + palette | `F.*` | B, E | — |
| H — Integration gate | `H.*` | F | — |

**Recommended serial path:** `A → B → C → D → E → F → H`.

---

### Phase A — App types and view enum

**Phase goal:** `AppView::List`, `ListUiState`, `db` field, and removal of `Authenticated` variant compile.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | A.1 | Replace `Authenticated` with `List` in `AppView` | — |
| [x] | A.2 | Add `ListUiState`, `list` field, `db: Arc<Mutex<Database>>` | A.1 |
| [x] | A.3 | Adjust `App::new` / accessors (`list_state`) | A.2 |
| [x] | A.4 | Phase A gate: `cargo build` | A.3 |

#### A.1 — View enum

- [x] **Leaf done** — update `AppView` per §2.2; remove `Authenticated`; verify: `cargo build` pass (temporary stubs OK).

#### A.2 — State structs

- [x] **Leaf done** — add `ListUiState`, `list: Option<ListUiState>`, `db` field; verify: `cargo build` pass.

#### A.3 — Constructors and accessors

- [x] **Leaf done** — extend `App::new` signature with `db`; add `list_state()` accessor; update test helpers; verify: `cargo build` pass.

#### A.4 — Phase A gate

- [x] **Leaf done** — `cargo build` exits 0.

**Phase A gate:** `cargo build` ✓

---

### Phase B — List view render

**Phase goal:** List screen draws rows, selection, empty state, and status without I/O.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | B.1 | Create `ui/views/list.rs` + `mod.rs` export | A |
| [x] | B.2 | Phase B gate: render smoke test | B.1 |

#### B.1 — list.rs

- [x] **Leaf done** — implement `list::render` per §2.4; verify: `cargo build` pass.

#### B.2 — Phase B gate

- [x] **Leaf done** — `TestBackend` smoke test (populated + empty list); `cargo test` pass.

**Phase B gate:** `cargo test` ✓

---

### Phase C — Database load path

**Phase goal:** `fresh_list_state` and `load_list_from_db` read SQLite once per transition.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | C.1 | Implement `fresh_list_state` + `load_list_from_db` | A |
| [x] | C.2 | Unit tests with `open_test_db` | C.1 |
| [x] | C.3 | Phase C gate | C.2 |

#### C.1 — Load helpers

- [x] **Leaf done** — implement §2.3 helpers on `App`; verify: `cargo build` pass.

#### C.2 — Tests

- [x] **Leaf done** — seed bookmarks; assert sort order and `ListUiState` defaults; verify: `cargo test` pass.

#### C.3 — Phase C gate

- [x] **Leaf done** — `cargo test` exits 0.

**Phase C gate:** DB load tests pass ✓

---

### Phase D — List navigation keys

**Phase goal:** j/k/arrow movement and scroll offset helpers.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | D.1 | `list_move_up` / `list_move_down` pure helpers | A |
| [x] | D.2 | Wire `handle_key` for List view | D.1 |
| [x] | D.3 | Navigation unit tests | D.2 |

#### D.1 — Pure helpers

- [x] **Leaf done** — implement §2.6 scroll/selection helpers; verify: `cargo test` pass.

#### D.2 — Key dispatch

- [x] **Leaf done** — extend `handle_key` for List per §2.6; verify: `cargo build` pass.

#### D.3 — Tests

- [x] **Leaf done** — boundary + scroll tests per §2.9; verify: `cargo test` pass.

**Phase D gate:** navigation tests pass ✓

---

### Phase E — Bootstrap and run_tui wiring

**Phase goal:** Startup and post-auth paths open DB and land on List with loaded rows.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | E.1 | `App::bootstrap` loads list on authenticated path | C, D |
| [x] | E.2 | `submit_redirect` success → List + load | E.1 |
| [x] | E.3 | Update `run_tui` in `main.rs` | E.1 |
| [x] | E.4 | Phase E gate | E.2, E.3 |

#### E.1 — Bootstrap

- [x] **Leaf done** — authenticated bootstrap calls `fresh_list_state` per §2.5; verify: `cargo test` pass.

#### E.2 — Post-auth transition

- [x] **Leaf done** — `submit_redirect` success sets `AppView::List` and loads bookmarks; verify: `cargo test` pass.

#### E.3 — main.rs

- [x] **Leaf done** — `run_tui` opens `Database` and passes `Arc<Mutex<_>>` into `App::bootstrap`; verify: `cargo build` pass.

#### E.4 — Phase E gate

- [x] **Leaf done** — `cargo test` exits 0.

**Phase E gate:** bootstrap + auth transition tests pass ✓

---

### Phase F — Draw routing and palette

**Phase goal:** Event loop renders List view; palette shows list bindings; placeholder removed.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | F.1 | `tui.rs` draw match for List | B, E |
| [x] | F.2 | Command palette List help | F.1 |
| [x] | F.3 | Remove `authenticated.rs` | F.1 |
| [x] | F.4 | Phase F gate | F.2, F.3 |

#### F.1 — draw_ui

- [x] **Leaf done** — update `ui/tui.rs` per §2.8; verify: `cargo build` pass.

#### F.2 — Palette

- [x] **Leaf done** — `command_palette` List branch per §2.7; verify: `cargo build` pass.

#### F.3 — Cleanup

- [x] **Leaf done** — delete `authenticated.rs`; update `views/mod.rs`; fix imports/tests; verify: `cargo test` pass.

#### F.4 — Phase F gate

- [x] **Leaf done** — `cargo clippy --all-targets` exits 0.

**Phase F gate:** `cargo clippy --all-targets` ✓

---

### Phase H — Integration gate

**Phase goal:** Full toolchain green; manual list smoke documented.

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
| 1 | Valid credentials + `xbook sync` (populate DB) | SQLite has bookmark rows |
| 2 | `cargo run` | List view with bookmark rows |
| 3 | `j` / `k` (and arrows) | Selection moves; stops at ends |
| 4 | Resize terminal shorter than list | Selected row stays visible while moving |
| 5 | Empty DB (fresh data dir or new DB) | Empty-state message; no panic |
| 6 | `q` | Clean exit |
| 7 | `cargo run -- sync` / `api bookmarks` | Headless CLI still works |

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
- Read ONLY: tui-list-TASK.md §2.{n} and §3.{phase} for {ID}
- Reference: Architecture.md §7.2 step 4, §7.3, Appendix B list navigation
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

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full tui-list-TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Agent adds `SyncCoordinator` or background thread | Out of scope until Phase 3.4. |
| Agent calls X API from `draw` or list keys | Forbidden; list data comes from SQLite load helpers only. |
| Agent implements Enter → detail view | Deferred to Phase 4. |
| Agent adds sort toggle | Deferred to Phase 4. |
| Agent queries SQLite every frame | Forbidden; load only on bootstrap / post-auth / future sync event. |
| Agent removes CLI subcommands | Preserve `auth`, `api`, `sync` per §2.5. |
| Tests hit real network or real credentials | Use `open_test_db` + `upsert_bookmark` fixtures. |
| `Authenticated` variant left alongside `List` | Remove placeholder; single post-auth route is `List`. |
| Terminal left in raw mode after panic | `TerminalGuard` RAII from Phase 3.1 still applies. |
| Context feels full | End session; hand off with §5 template. |

---

## 7. Mapping to Architecture.md Phase 3.3

| Architecture item | This task | Deferred |
|-------------------|-----------|----------|
| `ui/views/list.rs` — bookmark list | Full delivery | — |
| `app.rs` — view routing + list state | `AppView::List` + `ListUiState` | Detail in Phase 4 |
| Load cached bookmarks on launch (§7.2 step 4) | `list_bookmarks` at bootstrap | Live refresh in 3.4 |
| j/k list navigation (§7.3, Appendix B) | Full delivery | — |
| Empty list messaging (Appendix B) | Basic copy in list view | — |
| Transition to List after auth (§7.1 step 5) | Post-submit + bootstrap | Initial sync in 3.4 |
| Background sync (§7.2 steps 5–7) | — | Phase 3.4 |
| Enter → detail view (§7.3) | — | Phase 4 |
| Sort asc/desc toggle (Appendix B) | Fixed `CreatedAtDesc` | Phase 4 |
| `SyncCoordinator` + `mpsc` (§5.2) | — | Phase 3.4 |
| Headless CLI | Preserved | — |

**Next task after this doc:** Phase 3.4 — background sync integration (`SyncCoordinator` in TUI event loop, list refresh on `SyncEvent::Completed`). Task doc: `tui-sync-TASK.md` (to be written).

---

## 8. Quick reference — verification commands

```bash
cd /app/xbook
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```

**Manual list smoke (interactive terminal only):**

```bash
export XBOOK_CLIENT_ID="your-client-id"
export XBOOK_REDIRECT_URI="http://127.0.0.1"
# credentials already stored from prior auth
xbook sync
cargo run
# j/k to move selection, q to quit
```

**Empty-list smoke:**

```bash
# use a fresh XBOOK data dir or empty xbook.db, then:
cargo run
# expect empty-state message on List view
```