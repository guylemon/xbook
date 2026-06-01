# Task: TUI Tweet Detail & Sort (Architecture Phase 4)

**Crate root:** `/app/xbook` (run all `cargo` commands from here. Paths below are relative to `/app/xbook` unless otherwise noted.)

**Crate name:** `xbook` (see `Cargo.toml`).

**Prerequisite:** TUI skeleton complete — see [`complete/tui-skeleton-TASK.md`](complete/tui-skeleton-TASK.md). TUI auth view complete — see [`complete/tui-auth-TASK.md`](complete/tui-auth-TASK.md). TUI bookmark list complete — see [`complete/tui-list-TASK.md`](complete/tui-list-TASK.md). TUI background sync complete — see [`complete/tui-sync-TASK.md`](complete/tui-sync-TASK.md). Application configuration complete — see [`complete/config-TASK.md`](complete/config-TASK.md). Persistence layer complete — see [`complete/persistence-TASK.md`](complete/persistence-TASK.md). Architecture: [`Architecture.md`](../Architecture.md) §3, §5.1, §7.3, §9 Phase 4, Appendix B. Error plan: [`Error-Enum-Plan.md`](../Error-Enum-Plan.md) §3.2 `UiError` and `user_message()` policy. Keyboard controls: [`Draft-Description.md`](../Draft-Description.md).

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement the full detail-view stack in one pass.

---

## 1. High-level requirements

### Goal

Deliver **Architecture §9 Phase 4** — the v1 “Feature Parity” TUI slice focused on reading and reordering bookmarks:

> **Tweet detail view + internal scrolling; sort asc/desc by post `created_at`; minimal command-palette help per view**

Extend the Phase 3 TUI so an authenticated operator can:

- Press **Enter** on a selected list row to open a **tweet detail view** showing the bookmark’s full text from the local SQLite cache (no live API call).
- Press **j / k / Down / Up** in the detail view to scroll when content exceeds the visible area.
- Press **Esc** to close the detail view and return to the list with the **same row still selected**.
- Press **`s`** on the list view to **toggle** sort order between `CreatedAtDesc` and `CreatedAtAsc` (post `created_at` from the API, via `list_bookmarks`).
- See **view-specific** static help text in the command-palette region (Auth / List / Detail).
- Continue using background sync (Phase 3.4): `SyncEvent::Completed` reloads the list using the active sort order; detail view keeps the snapshot opened until Esc.

Deliver a **runnable vertical slice**: operator runs `cargo run` with cached bookmarks, opens a tweet, scrolls long posts, toggles sort, and returns to the list — while sync and quit behavior from prior phases remain intact.

### Phase 4 decomposition (context)

| Slice | Architecture §9 Phase 4 item | Task doc |
|-------|------------------------------|----------|
| 3.1–3.4 (done) | Basic TUI: skeleton, auth, list, background sync | [`complete/tui-sync-TASK.md`](complete/tui-sync-TASK.md) |
| **4 (this doc)** | Tweet detail + scrolling | `tui-detail-TASK.md` |
| **4 (this doc)** | Sort asc/desc toggle (`created_at`) | `tui-detail-TASK.md` |
| **4 (this doc)** | Command palette region — minimal per-view help | `tui-detail-TASK.md` |
| 3.4 (done) | Offline startup with cached list (§7.2 step 4) | covered by `tui-sync-TASK.md` |
| Deferred | Logout / re-auth palette commands | Appendix B |
| Deferred | Explicit offline / stale indicators | Appendix B |
| Deferred | Dynamic / selectable command palette | Appendix B |
| Phase 5+ | Hardening, packaging, polish | future task docs |

### Global success criteria (definition of done)

- [x] All phases complete (leaf checkboxes in §3).
- [x] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `/app/xbook`.
- [x] `AppView` includes `Detail` alongside `Auth` and `List`.
- [x] `src/ui/views/tweet.rs` renders full bookmark text with vertical scrolling.
- [x] List: **Enter** opens detail for the selected row; no-op when the list is empty.
- [x] Detail: **Esc** returns to List; previously selected index unchanged.
- [x] Detail: **j / k / arrows** scroll content; boundaries are no-ops (no wrap).
- [x] List: **`s`** toggles `BookmarkSortOrder` between `CreatedAtDesc` and `CreatedAtAsc` and reloads from SQLite, preserving selection by `tweet_id`.
- [x] Default sort on first launch remains `CreatedAtDesc` (newest `created_at` first), matching Phase 3.3.
- [x] `reload_list_preserving_selection` and `fresh_list_state` use the app’s active sort order (not a hard-coded enum variant).
- [x] Opening detail uses the **in-memory** `BookmarkRecord` from the list (no SQLite read on Enter).
- [x] Background sync (`on_tick` / `SyncEvent::Completed`) still reloads the list; operator may remain in Detail with the opened snapshot until Esc.
- [x] Command palette shows distinct help strings for Auth, List, and Detail.
- [x] `q` / `Ctrl+C` quit from all views; headless CLI subcommands unchanged.
- [x] No author-name resolution, rich metadata panels, logout palette commands, or offline/stale UI chrome (Appendix B trimmed).

### Out of scope

- Explicit **logout** or **re-authenticate** palette commands (Appendix B deferred; implicit re-auth on bad creds at bootstrap remains).
- **Rich metadata** in detail view (author display name, profile image, metrics) — Appendix B: full text is sufficient; optional `created_at` prefix is acceptable but not required for definition of done.
- **Dynamic / selectable** command palette (Gherkin “Command Palette…” full feature).
- **Explicit offline / stale-data** indicators (Appendix B trimmed; status-line sync messages from 3.4 remain).
- Manual “sync now” shortcut or `SyncCommand::Run { force_full: true }` from the TUI.
- Live X API fetches from `handle_key`, `draw_ui`, or detail open.
- SQLite reads in `draw_ui` or per-frame; list reload only via existing load helpers, sort toggle, and `SyncEvent::Completed`.
- `tokio`, `clap`, `crossbeam-channel`, or new HTTP crates.
- Phase 5 hardening (incremental sync heuristics, packaging, README polish).

### Target layout

```
/app/xbook/
└── src/
    ├── app.rs                          # AppView::Detail, DetailUiState, sort_order, Enter/Esc/s handlers
    └── ui/
        ├── tui.rs                      # draw_ui matches Detail; import tweet view
        ├── views/
        │   ├── mod.rs                  # + pub mod tweet
        │   ├── tweet.rs                # NEW — detail render + visible line helper
        │   └── list.rs                 # unchanged except tests if needed
        └── components/
            └── command_palette.rs      # List + Detail help strings
```

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 Dependencies

No new runtime dependencies. Reuse existing: `ratatui`, `crossterm`, `persistence::{BookmarkRecord, BookmarkSortOrder, list_bookmarks}`.

Do **not** add `tokio`, `clap`, `crossbeam-channel`, `textwrap`, or new HTTP crates.

### 2.2 `AppView` and detail state (`app.rs`)

Extend Phase 3.4 routing:

```rust
/// High-level view routing (Phase 4 adds detail).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppView {
    /// OAuth URL display + redirect paste input.
    Auth,
    /// Read-only bookmark list from local SQLite.
    List,
    /// Full-text view of one bookmarked post (Phase 4).
    Detail,
}

/// Scroll state for the tweet detail view (only meaningful in `AppView::Detail`).
#[derive(Debug, Clone, PartialEq)]
pub struct DetailUiState {
    /// Snapshot of the opened bookmark (cloned from list selection; not re-fetched on open).
    pub bookmark: crate::persistence::BookmarkRecord,
    /// Number of display rows scrolled from the top of the wrapped body text.
    pub scroll_offset: usize,
}
```

**`App` fields (extend Phase 3.4):**

```rust
pub struct App {
    // ... existing fields ...
    /// Opened bookmark when `view == Detail`.
    detail: Option<DetailUiState>,
    /// Active list sort order (toggled with `s` on List view).
    sort_order: BookmarkSortOrder,
    /// Detail body height from the last draw; used by detail scroll key handlers.
    last_detail_visible_rows: usize,
}
```

**Defaults:**

- `sort_order: BookmarkSortOrder::CreatedAtDesc` (same as Phase 3.3 default).
- `detail: None` on all bootstrap paths until Enter opens a row.
- `last_detail_visible_rows: usize` — same pattern as `last_visible_rows`; initialize to a conservative constant (e.g. `18`).

**New accessors (crate-private unless tests need them):**

```rust
impl App {
    /// Returns detail scroll state when [`AppView::Detail`] is active.
    pub(crate) fn detail_state(&self) -> Option<&DetailUiState>;

    /// Updates the detail body row count measured during draw (see `ui/tui.rs`).
    pub(crate) fn set_last_detail_visible_rows(&mut self, rows: usize);
}
```

### 2.3 Opening and closing detail (`app.rs`)

```rust
impl App {
    /// Opens detail for the currently selected list row. No-op when list is empty or unset.
    fn open_detail_from_selection(&mut self);

    /// Returns to list view, preserving list selection and sort order.
    fn close_detail(&mut self);
}
```

**`open_detail_from_selection` algorithm:**

```
if list is None or list.items is empty:
    return
if let Some(bookmark) = list.items.get(list.selected):
    detail ← DetailUiState { bookmark: bookmark.clone(), scroll_offset: 0 }
    view ← Detail
```

**`close_detail` algorithm:**

```
if view != Detail:
    return
detail ← None
view ← List
(list selection and scroll_offset unchanged)
```

**Placement:** No database I/O. HTTP forbidden.

### 2.4 Detail scrolling (`app.rs`)

Pure helpers (testable without ratatui), mirroring list navigation:

```rust
/// Scrolls detail content down by one row when more content exists below the viewport.
pub(crate) fn detail_move_down(state: &mut DetailUiState, visible_rows: usize, total_display_rows: usize);

/// Scrolls detail content up by one row when `scroll_offset > 0`.
pub(crate) fn detail_move_up(state: &mut DetailUiState);
```

**`total_display_rows`:** count of wrapped display rows for `bookmark.text` at the last measured body width. Compute in `tweet.rs` via a shared helper used by both render and key dispatch:

```rust
// ui/views/tweet.rs
#[must_use]
pub fn wrapped_line_count(text: &str, width: u16) -> usize;

#[must_use]
pub fn visible_rows_for_area(area: Rect) -> usize;
```

**Boundary rules (Appendix B / §7.3):**

- `scroll_offset == 0`: `k` / `Up` no-op.
- `scroll_offset + visible_rows >= total_display_rows`: `j` / `Down` no-op.
- Short content (`total_display_rows <= visible_rows`): all scroll keys no-op.

**Scroll update (down):**

```
if scroll_offset + visible_rows < total_display_rows:
    scroll_offset += 1
```

**Scroll update (up):**

```
if scroll_offset > 0:
    scroll_offset -= 1
```

**Wrapping policy:** Word-wrap `bookmark.text` to the detail body width using ratatui’s layout at render time. `wrapped_line_count` must use the **same** wrapping rules as `tweet::render` so scroll bounds match what the operator sees. Prefer a single function that returns wrapped lines (e.g. `wrap_text_lines(text, width) -> Vec<Line>`) used by both render and count.

### 2.5 Sort toggle (`app.rs`)

**v1 sort key:** `s` (lowercase, no modifiers) on **List view only**.

Rationale: `Draft-Description.md` requires “a keyboard shortcut” but does not name a key; `s` is conventional, does not conflict with existing bindings (`j`/`k`/`q`/`r` on auth), and is documented here as the v1 binding.

```rust
impl App {
    /// Toggles between [`BookmarkSortOrder::CreatedAtDesc`] and [`BookmarkSortOrder::CreatedAtAsc`],
    /// then reloads the list preserving selection by `tweet_id`.
    ///
    /// # Errors
    ///
    /// Returns [`Error`] when the database mutex is poisoned or `list_bookmarks` fails.
    fn toggle_sort_order(&mut self) -> Result<(), Error>;
}
```

**Toggle algorithm:**

```
sort_order ← match sort_order {
    CreatedAtDesc → CreatedAtAsc,
    CreatedAtAsc → CreatedAtDesc,
}
reload_list_preserving_selection()  // uses self.sort_order
```

**`reload_list_preserving_selection` change:** replace hard-coded `BookmarkSortOrder::CreatedAtDesc` with `self.sort_order`. Same `tweet_id` preservation logic as Phase 3.4.

**`fresh_list_state` (tests):** accept `sort_order: BookmarkSortOrder` parameter or read from a test `App` — do not hard-code `CreatedAtDesc` in new tests after Phase E.

**Status message (optional):** brief copy such as `"Sorted oldest first"` / `"Sorted newest first"` — not required for definition of done.

### 2.6 Key handling (`app.rs`)

Extend `handle_key` (still only `KeyEventKind::Press`):

| View | Input | Action |
|------|-------|--------|
| any | `q` (no modifiers) | `should_quit = true`, return `true` |
| any | `Ctrl+c` | same as `q` |
| Auth | (unchanged from Phase 3.2) | paste buffer, Enter submit, `r` restart |
| List | `j` or `Down` | `list_move_down` |
| List | `k` or `Up` | `list_move_up` |
| List | `Enter` | `open_detail_from_selection` |
| List | `s` (no modifiers) | `toggle_sort_order` (set `status_message` on `Err`) |
| List | other | no-op |
| Detail | `j` or `Down` | `detail_move_down` with `last_detail_visible_rows` + wrapped line count |
| Detail | `k` or `Up` | `detail_move_up` |
| Detail | `Esc` | `close_detail` |
| Detail | other | no-op |

**While in Detail:** list navigation and sort are inactive. Background `on_tick` sync drain continues unchanged.

**`total_display_rows` in `handle_detail_key`:** use the last body width stored on `App` during draw (add `last_detail_body_width: u16`, updated in `draw_ui` alongside `last_detail_visible_rows`) so key handlers match render without re-querying the terminal.

### 2.7 Tweet detail render (`ui/views/tweet.rs`)

```rust
use ratatui::layout::Rect;
use ratatui::Frame;
use crate::app::{App, DetailUiState};

/// Renders the tweet detail view: optional header, scrollable wrapped body, status line.
///
/// Does not perform I/O and does not panic on empty or small `area` values.
pub fn render(frame: &mut Frame<'_>, area: Rect, app: &App, detail: &DetailUiState);
```

**Layout (mirror `list.rs` three-band split):**

1. **Header** (1 row): optional `created_at` prefix when present; otherwise `"Tweet"` or truncated `tweet_id` — keep minimal per Appendix B.
2. **Body** (`Constraint::Min(0)`): wrapped full `bookmark.text`; show lines `[scroll_offset .. scroll_offset + visible_rows)`.
3. **Status** (`Constraint::Min(1)`): `app.status_message` (same as list view).

**Content rules:**

- Show **full** `bookmark.text` (not truncated like list rows).
- Preserve intentional newlines in the source text; wrap long lines to `body_area.width`.
- No author-name lookup (Appendix B trimmed). Showing raw `author_id` is discouraged; prefer text-only body.

### 2.8 Command palette (`ui/components/command_palette.rs`)

Extend view-aware help:

| `AppView` | Help text |
|-----------|-----------|
| `Auth` (busy) | `Please wait…` |
| `Auth` | `Enter: submit URL  Backspace: edit  r: new URL  q: quit` |
| `List` | `j/k: move  Enter: open  s: sort  q: quit` |
| `Detail` | `j/k: scroll  Esc: back  q: quit` |

Static strings only — no selectable commands (Appendix B minimal palette).

### 2.9 Draw routing (`ui/tui.rs`)

```rust
use crate::ui::views::{auth, list as list_view, tweet as tweet_view};

fn draw_ui(frame: &mut ratatui::Frame<'_>, app: &mut App) {
    let viewport = split_vertical(frame.area());
    match app.view {
        AppView::Auth => { /* unchanged */ }
        AppView::List => {
            app.set_last_visible_rows(list_view::visible_rows_for_area(viewport.main));
            /* list render */
        }
        AppView::Detail => {
            app.set_last_detail_visible_rows(tweet_view::visible_rows_for_area(viewport.main));
            // also set last_detail_body_width from tweet layout body area
            if let Some(detail) = app.detail_state() {
                tweet_view::render(frame, viewport.main, app, detail);
            } else {
                /* debug_assert + fallback paragraph */
            }
        }
    }
    command_palette::render(frame, viewport.palette, app);
}
```

**Invariant:** `view == Detail` implies `detail.is_some()` after Phase C; fallback arm is for defensive coding only.

### 2.10 Sync interaction (Phase 3.4 — unchanged semantics)

- `on_tick` continues to drain `SyncEvent` values on all views.
- `SyncEvent::Completed` calls `reload_list_preserving_selection` using `self.sort_order`.
- When `view == Detail`, do **not** auto-close detail or mutate `DetailUiState` on sync complete — operator sees the opened snapshot until Esc. List data behind the detail view may refresh for when they return.
- `SyncEvent::Failed` behavior unchanged (status message only).

### 2.11 Test strategy

Automated tests (no real TTY, no live network):

| Test | Location | Asserts |
|------|----------|---------|
| `open_detail_from_selection` | `app.rs` | sets `Detail` + clones selected bookmark; empty list no-op |
| `close_detail` | `app.rs` | returns to `List`; selection unchanged; clears `detail` |
| `detail_move_down` / `detail_move_up` boundaries | `app.rs` | clamp at ends; no wrap |
| `wrap_text_lines` / `wrapped_line_count` | `ui/views/tweet.rs` | consistent wrap at width; empty text → 1 row min |
| `toggle_sort_order` | `app.rs` | flips enum; reload preserves `tweet_id` index |
| `reload_list_preserving_selection` uses `sort_order` | `app.rs` | asc vs desc order from seeded DB |
| Enter on List | `app.rs` | transitions to Detail |
| Esc on Detail | `app.rs` | returns to List with same `selected` |
| `s` on Detail | `app.rs` | no-op (sort is List-only) |
| Tweet view render smoke | `ui/views/tweet.rs` | `TestBackend` 80×24 does not panic |
| Sync `Completed` while Detail | `app.rs` | list reloads; detail snapshot unchanged |
| Quit keys on Detail | `app.rs` | `q` / `Ctrl+C` set `should_quit` |
| Existing Phase 3.4 sync tests | `app.rs` | still pass after sort_order refactor |
| CLI argv tests | `main.rs` | unchanged |

Use `persistence::db::open_test_db` + `upsert_bookmark` with varied `created_at` for sort tests. Do **not** require live X API in `cargo test`.

**Manual smoke (§3 Phase H):** Requires populated SQLite and interactive terminal.

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  A[Phase A: Detail types + sort_order] --> B[Phase B: tweet.rs render]
  B --> C[Phase C: Enter / Esc navigation]
  C --> D[Phase D: Detail scroll]
  A --> E[Phase E: Sort toggle]
  D --> F[Phase F: Palette + draw routing]
  E --> F
  F --> H[Phase H: Integration gate]
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — Detail types + sort_order field | `A.*` | — | — |
| B — Tweet detail render | `B.*` | A | — |
| C — Enter open / Esc close | `C.*` | B | — |
| D — Detail scroll j/k | `D.*` | C | E (after A) |
| E — Sort toggle | `E.*` | A | D |
| F — Palette + draw routing | `F.*` | C, D, E | — |
| H — Integration gate | `H.*` | F | — |

**Recommended serial path:** `A → B → C → D → E → F → H` (E may run in parallel with D after A).

---

### Phase A — Detail types and sort order field

**Phase goal:** `AppView::Detail`, `DetailUiState`, `sort_order`, and reload helpers compile.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | A.1 | Add `DetailUiState` + `AppView::Detail` | — |
| [x] | A.2 | Extend `App` with `detail`, `sort_order`, detail metrics fields | A.1 |
| [x] | A.3 | Refactor `reload_list_preserving_selection` to use `sort_order` | A.2 |
| [x] | A.4 | Phase A gate | A.3 |

#### A.1 — AppView and DetailUiState

- [x] **Leaf done** — add `Detail` variant and `DetailUiState` per §2.2; verify: `cargo build` pass.

#### A.2 — App fields

- [x] **Leaf done** — extend `App` per §2.2 (`detail`, `sort_order`, `last_detail_visible_rows`, `last_detail_body_width`); default `sort_order` to `CreatedAtDesc`; verify: `cargo build` pass.

#### A.3 — Reload uses sort_order

- [x] **Leaf done** — `reload_list_preserving_selection` and `fresh_list_state` use `self.sort_order` / parameter (not hard-coded `CreatedAtDesc`); verify: `cargo test` pass (update existing reload tests if needed).

#### A.4 — Phase A gate

- [x] **Leaf done** — `cargo build` exits 0.

**Phase A gate:** `cargo build` ✓

---

### Phase B — Tweet detail render

**Phase goal:** `ui/views/tweet.rs` renders wrapped full text (not yet reachable from keys).

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | B.1 | Add `wrap_text_lines` + `wrapped_line_count` helpers | A |
| [x] | B.2 | Implement `tweet::render` | B.1 |
| [x] | B.3 | Export `tweet` module + render smoke test | B.2 |
| [x] | B.4 | Phase B gate | B.3 |

#### B.1 — Text wrap helpers

- [x] **Leaf done** — implement `wrap_text_lines` / `wrapped_line_count` per §2.4; unit tests for short, long, and multiline text; verify: `cargo test` pass.

#### B.2 — tweet::render

- [x] **Leaf done** — implement §2.7 layout (header, scrollable body slice, status); verify: `cargo build` pass.

#### B.3 — Module export + smoke test

- [x] **Leaf done** — `views/mod.rs` exports `tweet`; `TestBackend` render smoke per §2.11; verify: `cargo test` pass.

#### B.4 — Phase B gate

- [x] **Leaf done** — `cargo test` exits 0.

**Phase B gate:** wrap + render tests pass ✓

---

### Phase C — Enter open / Esc close

**Phase goal:** List ↔ Detail navigation preserves list selection.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | C.1 | Implement `open_detail_from_selection` / `close_detail` | B |
| [x] | C.2 | Wire `handle_key` Enter (List) and Esc (Detail) | C.1 |
| [x] | C.3 | Phase C gate | C.2 |

#### C.1 — Open / close helpers

- [x] **Leaf done** — implement §2.3 algorithms; verify: `cargo test` pass for open, close, empty-list no-op.

#### C.2 — Key wiring

- [x] **Leaf done** — extend `handle_key` / `handle_list_key` / new `handle_detail_key` per §2.6; verify: `cargo test` pass for Enter and Esc flows.

#### C.3 — Phase C gate

- [x] **Leaf done** — `cargo test` exits 0.

**Phase C gate:** navigation tests pass ✓

---

### Phase D — Detail scroll

**Phase goal:** j/k scroll wrapped tweet body within bounds.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | D.1 | Implement `detail_move_down` / `detail_move_up` | C |
| [x] | D.2 | Wire Detail j/k/arrows in `handle_detail_key` | D.1 |
| [x] | D.3 | `draw_ui` sets `last_detail_visible_rows` + body width | D.2 |
| [x] | D.4 | Phase D gate | D.3 |

#### D.1 — Scroll helpers

- [x] **Leaf done** — implement §2.4 pure helpers; verify: `cargo test` pass for boundary cases.

#### D.2 — Key wiring

- [x] **Leaf done** — Detail view j/k/Down/Up call helpers with wrapped line count; verify: `cargo test` pass.

#### D.3 — Draw metrics

- [x] **Leaf done** — `draw_ui` `Detail` arm sets detail metrics (even before Phase F full routing if split); verify: `cargo build` pass.

#### D.4 — Phase D gate

- [x] **Leaf done** — `cargo test` exits 0.

**Phase D gate:** scroll tests pass ✓

---

### Phase E — Sort toggle

**Phase goal:** `s` on List toggles asc/desc and reloads with selection preserved.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | E.1 | Implement `toggle_sort_order` | A |
| [x] | E.2 | Wire `s` in `handle_list_key` | E.1 |
| [x] | E.3 | Phase E gate | E.2 |

#### E.1 — toggle_sort_order

- [x] **Leaf done** — implement §2.5; verify: `cargo test` pass with seeded bookmarks (asc vs desc ordering, selection preserved).

#### E.2 — Key wiring

- [x] **Leaf done** — `s` on List calls `toggle_sort_order`; `s` on Detail is no-op; verify: `cargo test` pass.

#### E.3 — Phase E gate

- [x] **Leaf done** — `cargo test` exits 0.

**Phase E gate:** sort tests pass ✓

---

### Phase F — Palette and draw routing

**Phase goal:** Operator sees Detail view on Enter; palette documents all bindings.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | F.1 | `draw_ui` Detail arm + `tweet::render` | C, D |
| [x] | F.2 | Command palette List + Detail help strings | E |
| [x] | F.3 | Phase F gate | F.1, F.2 |

#### F.1 — draw_ui routing

- [x] **Leaf done** — complete §2.9 `Detail` arm in `ui/tui.rs`; verify: `cargo build` pass.

#### F.2 — Command palette

- [x] **Leaf done** — update §2.8 help strings; verify: `cargo build` pass.

#### F.3 — Phase F gate

- [x] **Leaf done** — `cargo clippy --all-targets` exits 0.

**Phase F gate:** `cargo clippy --all-targets` ✓

---

### Phase H — Integration gate

**Phase goal:** Full toolchain green; manual detail + sort smoke documented.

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
| 1 | Populated SQLite (`xbook sync` optional) | Cached rows exist |
| 2 | `cargo run` | List view |
| 3 | `j`/`k` to select a bookmark, press `Enter` | Detail view shows full text |
| 4 | Long tweet: `j`/`k` in detail | Content scrolls; stops at ends |
| 5 | `Esc` | Returns to list; same row highlighted |
| 6 | `s` on list | Order toggles (newest ↔ oldest by `created_at`); selection stays on same tweet |
| 7 | `s` again | Order toggles back |
| 8 | Open detail, wait for background sync (network) | Detail text unchanged; Esc → list may reflect new rows |
| 9 | `q` | Clean exit; sync worker joined (Phase 3.4) |
| 10 | `cargo run -- sync` | Headless CLI still works |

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
- Read ONLY: tui-detail-TASK.md §2.{n} and §3.{phase} for {ID}
- Reference: Architecture.md §7.3, §9 Phase 4, Appendix B detail + sort scope; Draft-Description.md keyboard controls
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

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full tui-detail-TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Agent fetches bookmark from API or SQLite on Enter | Forbidden; clone from `list.items[selected]`. |
| Agent clears list selection on Esc | Selection must remain unchanged per §7.3 and Appendix B. |
| Agent implements sort toggle in Detail view | Sort is **List-only** (`s` no-op in Detail). |
| Agent adds author-name HTTP lookup for detail header | Out of scope per Appendix B; text-only body. |
| Agent adds logout / re-auth palette commands | Deferred per Appendix B. |
| Agent builds dynamic/selectable command palette | Static help strings only for v1. |
| Agent queries SQLite every frame | Reload only via sort toggle, bootstrap, post-auth, and `SyncEvent::Completed`. |
| Scroll bounds mismatch (wrap vs keys) | Single `wrap_text_lines` helper shared by render and `wrapped_line_count`. |
| Agent auto-closes Detail on `SyncEvent::Completed` | Keep detail snapshot until Esc; reload list only. |
| Agent removes or breaks Phase 3.4 sync wiring | Preserve `on_tick` drain and `shutdown_sync`. |
| Agent removes CLI `sync` subcommand | Preserve headless `xbook sync`. |
| Terminal left in raw mode after panic | `TerminalGuard` RAII from Phase 3.1 still applies. |
| Context feels full | End session; hand off with §5 template. |

---

## 7. Mapping to Architecture.md Phase 4

| Architecture item | This task | Deferred |
|-------------------|-----------|----------|
| Tweet detail view (§3, §7.3, Appendix B) | `ui/views/tweet.rs` + `AppView::Detail` | Rich metadata |
| Enter opens detail (§7.3, Draft-Description) | `open_detail_from_selection` | — |
| Esc returns to list (§7.3, Appendix B) | `close_detail` preserves selection | — |
| j/k scroll in detail (§7.3, Appendix B) | `detail_move_*` + wrap helpers | — |
| Sort asc/desc by `created_at` (§9 Phase 4, Appendix B) | `s` toggle + `BookmarkSortOrder` | — |
| Command palette region (§3, Appendix B minimal) | Static per-view help strings | Dynamic/selectable palette |
| Offline cached list on launch (§7.2 step 4) | Already Phase 3.4 | Explicit stale indicators |
| Background sync (§7.2 steps 5–7) | Unchanged from 3.4 | Manual sync from TUI |
| Logout + re-auth from palette (§9 Phase 4) | — | Appendix B deferred |
| Per-scenario Gherkin auth errors (§9 Phase 4) | — | Appendix B collapsed |
| Headless CLI | Preserved | — |

**Next task after this doc:** Phase 5 — hardening & polish per Architecture §9. Task doc: [`hardening-TASK.md`](hardening-TASK.md) (complete).

---

## 8. Quick reference — verification commands

```bash
cd /app/xbook
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```

**Manual detail + sort smoke (interactive terminal only):**

```bash
export XBOOK_CLIENT_ID="your-client-id"
export XBOOK_REDIRECT_URI="http://127.0.0.1"
xbook sync          # optional: pre-populate cache
cargo run
# j/k select row, Enter to open, j/k scroll, Esc back, s to sort, q to quit
```

**Long-text scroll smoke:**

```bash
# seed or sync a bookmark with multi-line or long single-line text, then:
cargo run
# Enter → verify j/k scroll stops at top/bottom
```