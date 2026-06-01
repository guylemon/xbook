# Task: TUI Skeleton (Architecture Phase 3.1)

**Crate root:** `/app/xbook` (run all `cargo` commands from here. Paths below are relative to `/app/xbook` unless otherwise noted.)

**Crate name:** `xbook` (see `Cargo.toml`).

**Prerequisite:** Application configuration complete — see [`complete/config-TASK.md`](complete/config-TASK.md). Credential storage complete — see [`complete/credentials-TASK.md`](complete/credentials-TASK.md). Authentication core complete — see [`complete/auth-TASK.md`](complete/auth-TASK.md). Persistence layer complete — see [`complete/persistence-TASK.md`](complete/persistence-TASK.md). X API client complete — see [`complete/api-TASK.md`](complete/api-TASK.md). Sync engine complete — see [`complete/sync-TASK.md`](complete/sync-TASK.md). Architecture: [`Architecture.md`](../Architecture.md) §3, §5.1–§5.2, §9 Phase 3 (first bullet). Error plan: [`Error-Enum-Plan.md`](../Error-Enum-Plan.md) §3.2 `UiError`.

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement the full TUI stack in one pass.

---

## 1. High-level requirements

### Goal

Deliver **Architecture §9 Phase 3.1** — the first slice of Phase 3 (“Basic TUI”):

> **ratatui skeleton + event loop**

Add the terminal UI foundation that later phases (auth view, bookmark list, background sync) plug into:

- Add `ratatui` + `crossterm` dependencies and a `ui/` module.
- Expand `UiError` for terminal init and render failures.
- Introduce `app.rs` with top-level `App` state (view enum, status message, quit flag) — **no auth, sync, or DB I/O yet**.
- Implement `ui/tui.rs`: terminal setup/teardown, crossterm event polling, ratatui draw loop.
- Implement `ui/layout.rs`: two-region layout (main content + command-palette strip) per Architecture §3 and Appendix B.
- Implement a **placeholder** main view and static command-palette help strip (`q: quit`).
- Change default `xbook` (no args) to launch the TUI; **preserve** existing headless CLI subcommands (`auth`, `api`, `sync`) for debugging.

Deliver a **runnable vertical slice**: `cargo run` opens a terminal UI with the region layout, shows a placeholder main panel, accepts `q` / `Ctrl+C` to quit, and restores the terminal on exit.

### Phase 3 decomposition (context)

| Slice | Architecture §9 Phase 3 item | Task doc |
|-------|------------------------------|----------|
| **3.1 (this doc)** | ratatui skeleton + event loop | `tui-skeleton-TASK.md` |
| 3.2 (done) | Auth view (URL + paste prompt) | [`tui-auth-TASK.md`](tui-auth-TASK.md) |
| 3.3 (next) | Read-only bookmark list + j/k navigation | to be written |
| 3.4 (next) | Background sync integration | to be written |

### Global success criteria (definition of done)

- [x] All phases complete (leaf checkboxes in §3).
- [x] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `/app/xbook`.
- [x] `Cargo.toml` includes `ratatui` (crossterm backend) and `crossterm`.
- [x] `src/app.rs`, `src/ui/`, and updated `src/lib.rs` / `src/main.rs` match the layout in §1.
- [x] `UiError` has `Terminal` and `Render` variants per `Error-Enum-Plan.md`; `user_message()` maps UI errors to a safe generic line.
- [x] `cargo run` (no args) launches the TUI; `cargo run -- auth`, `api …`, `sync …` still work unchanged.
- [x] Event loop polls crossterm with a timeout (ready for future `try_recv` on sync channels in Phase 3.4).
- [x] Terminal is restored on normal quit and on `TerminalGuard` drop (raw mode off, alternate screen exited).
- [x] No HTTP (`ureq`), OAuth, SQLite, or `SyncCoordinator` calls from the UI draw/event path in this task.
- [x] No `tokio`, `clap`, or third-party channel crates.

### Out of scope

- Auth view, redirect URL paste, `AuthService` integration (Phase 3.2).
- Bookmark list, `list_bookmarks`, selection, j/k navigation (Phase 3.3).
- `SyncCoordinator`, background sync, `mpsc` app events (Phase 3.4).
- Tweet detail view, scrolling content (Phase 4).
- Sort toggle, dynamic command palette, logout/re-auth palette commands (Phase 4 / Appendix B deferred items).
- `domain/` module split.
- Mouse support, tabs widget, or full Gherkin command-palette scenarios.
- Logging crate setup.
- Replacing CLI subcommands entirely (they remain for operator debugging).

### Target layout

```
/app/xbook/
├── Cargo.toml                          # + ratatui, crossterm
└── src/
    ├── lib.rs                          # pub mod app; pub mod ui;
    ├── main.rs                         # default → TUI; keep CLI subcommands
    ├── app.rs                          # App, AppView, run_tick / handle_key
    ├── error.rs                        # UiError expansion (Phase B)
    └── ui/
        ├── mod.rs                      # re-exports + module doc
        ├── tui.rs                      # TerminalGuard, run_app loop
        ├── layout.rs                   # main + palette region rects
        ├── theme.rs                    # shared Style constants
        ├── components/
        │   ├── mod.rs
        │   └── command_palette.rs      # static help strip (v1 minimal)
        └── views/
            ├── mod.rs
            └── splash.rs               # placeholder main content for 3.1
```

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 Dependencies (`Cargo.toml`)

Add runtime dependencies (review versions at implementation time; Architecture Appendix A suggests `ratatui = "0.26"`, `crossterm = "0.28"` — newer compatible releases are acceptable if `cargo build` / `cargo clippy` pass):

```toml
ratatui = { version = "0.29", features = ["crossterm"] }
crossterm = "0.28"
```

Use the `crossterm` backend feature on `ratatui` (or equivalent for the chosen `ratatui` version). Do **not** add `tokio`, `clap`, or `crossbeam-channel`.

### 2.2 `UiError` expansion (`error.rs`)

Replace the stub `UiError::Other`-only surface with:

```rust
/// Terminal UI failures (crossterm / ratatui).
#[derive(Debug)]
pub enum UiError {
    /// Terminal initialization or mode change failed (raw mode, alternate screen, etc.).
    Terminal(String),
    /// Frame draw or backend flush failed.
    Render(String),
    /// Unclassified UI failure (retain for forward compatibility).
    Other(String),
}
```

| Situation | Variant |
|-----------|---------|
| `crossterm` enable/disable raw mode or alternate screen errors | `Terminal` |
| `ratatui::Terminal::draw` or `draw_mut` error | `Render` |
| Unclassified | `Other` |

**`Display`:**

- `Terminal(msg)` → `"terminal error: {msg}"`
- `Render(msg)` → `"render error: {msg}"`
- `Other(msg)` → `"ui error: {msg}"`

**`Error` trait updates for `Error::Ui`:**

| Method | `Error::Ui` behavior |
|--------|----------------------|
| `user_message()` | `"Could not display the interface. Check terminal size and try again."` for all `UiError` variants (v1 collapsed per Appendix B) |
| `needs_reauth()` | `false` |
| `is_fatal()` | `true` at startup (terminal init failure); `false` for render errors during loop (caller may exit gracefully) — document in `is_fatal` match arm comment |

Update existing `UiError::Other` unit tests; add tests for `Terminal` / `Render` `Display` and `user_message()`.

### 2.3 Application core (`app.rs`)

```rust
/// High-level view routing (grows in Phases 3.2–3.4 and Phase 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppView {
    /// Placeholder startup screen for Phase 3.1.
    Splash,
    // Auth, List, Detail — added in later task docs
}

/// Top-level application state owned by the TUI loop.
pub struct App {
    pub view: AppView,
    /// User-facing status line (footer / splash); use `Error::user_message()` when surfacing errors in later phases.
    pub status_message: String,
    pub should_quit: bool,
}

impl App {
    pub fn new() -> Self;

    /// Handles one crossterm key event. Returns `true` when the app should exit.
    pub fn handle_key(&mut self, key: crossterm::event::KeyEvent) -> bool;

    /// Optional per-tick hook (no-op in 3.1; later phases drain `mpsc` receivers here).
    pub fn on_tick(&mut self) {}
}
```

**`handle_key` bindings for 3.1:**

| Input | Action |
|-------|--------|
| `q` | set `should_quit = true`, return `true` |
| `Ctrl+c` | same as `q` |
| other keys | no-op, return `false` |

Do **not** call `AuthService`, `Database`, or `SyncCoordinator` from `app.rs` in this task.

### 2.4 Terminal lifecycle (`ui/tui.rs`)

```rust
/// Owns ratatui terminal + restores crossterm state on drop.
pub struct TerminalGuard {
    // private: ratatui::Terminal<CrosstermBackend<Stdout>>
}

impl TerminalGuard {
    /// Enables raw mode, enters alternate screen, creates ratatui terminal.
    pub fn new() -> crate::error::Result<Self>;
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        // disable_raw_mode, leave alternate screen, show_cursor — best-effort
    }
}

/// Poll interval for the event loop (milliseconds). Short enough for responsive UI;
/// future sync events are drained in `app.on_tick()` without blocking draw.
pub const EVENT_POLL_TIMEOUT_MS: u64 = 250;

/// Runs the main TUI loop until `app.should_quit` or terminal error.
pub fn run_app(app: &mut App) -> crate::error::Result<()>;
```

**`run_app` loop (conceptual):**

```
guard ← TerminalGuard::new()?
loop while !app.should_quit:
    terminal.draw(|frame| draw_ui(frame, app))?
    if event::poll(timeout):
        if let Event::Key(key) = event::read()?:
            if app.handle_key(key): break
    app.on_tick()
return Ok(())
```

**`draw_ui`:** compute layout via `layout::split_vertical(frame.area())`, render `views::splash::render` in main rect, `components::command_palette::render` in palette rect.

Map crossterm init errors → `UiError::Terminal`. Map draw errors → `UiError::Render`.

### 2.5 Layout (`ui/layout.rs`)

```rust
use ratatui::layout::{Constraint, Layout, Rect};

/// Height reserved for the command-palette / help strip (lines).
pub const PALETTE_HEIGHT: u16 = 3;

/// Splits the frame into main content (top) and palette region (bottom).
pub struct Viewport {
    pub main: Rect,
    pub palette: Rect,
}

pub fn split_vertical(area: Rect) -> Viewport;
```

Use `Layout::vertical([Constraint::Min(1), Constraint::Length(PALETTE_HEIGHT)])` per Architecture §3 tabbed/region layout. Main area gets all remaining height.

### 2.6 Theme (`ui/theme.rs`)

Minimal shared styles (no color dependency on terminal beyond defaults):

```rust
use ratatui::style::{Modifier, Style};

pub fn title_style() -> Style;
pub fn status_style() -> Style;
pub fn help_style() -> Style;
```

Keep styles simple (e.g. bold title, dim help text). No external theme files.

### 2.7 Placeholder views and components

#### `ui/views/splash.rs`

Renders a centered/block layout in `main`:

- Title: `XBook`
- Subtitle: `Bookmarks for X` (or similar)
- Status line from `app.status_message` (default: `"Press q to quit"`)

No data loading.

#### `ui/components/command_palette.rs`

Renders the bottom strip with static v1 help text (Appendix B: minimal key-binding summary):

```
q: quit
```

Later phases append bindings (`j/k`, `Enter`, etc.). For 3.1, one line is sufficient.

### 2.8 Entry point (`main.rs`)

**Dispatch rules:**

| Args | Behavior |
|------|----------|
| none | `run_tui()` — load not required; `App::new()` + `ui::tui::run_app` |
| `auth …`, `api …`, `sync …` | existing CLI paths unchanged |
| unknown | `print_usage()` + exit 1 |

**`run_tui`:**

```rust
fn run_tui() -> Result<(), Error> {
    let mut app = App::new();
    ui::tui::run_app(&mut app)
}
```

Update `print_usage()` to mention default TUI:

```
usage: xbook                    # launch terminal UI
       xbook auth [status|logout]
       ...
```

**Config loading:** not required for 3.1 splash. Do not fail startup when `XBOOK_CLIENT_ID` is unset (operator may still use CLI subcommands). Phase 3.2 will load `Config` when entering auth.

### 2.9 Module surface (`ui/mod.rs`, `lib.rs`)

`lib.rs`:

```rust
pub mod app;
pub mod ui;
```

`ui/mod.rs` re-exports:

- `pub use tui::run_app;`
- `pub use layout::{split_vertical, Viewport, PALETTE_HEIGHT};`

Keep `components` and `views` private unless tests need `pub(crate)`.

### 2.10 Test strategy

Automated tests in this task (no integration test requiring a real TTY):

| Test | Location | Asserts |
|------|----------|---------|
| `UiError` display + `user_message` | `error.rs` | §2.2 strings |
| `split_vertical` geometry | `ui/layout.rs` | `main.height + palette.height == area.height`, `palette.height == PALETTE_HEIGHT` |
| `App::handle_key` quit keys | `app.rs` | `q` and `Ctrl+c` set `should_quit` |
| `parse_*` unchanged | `main.rs` | existing CLI argv tests still pass |

Do **not** require `cargo test` to open `/dev/tty`. Optional `#[ignore]` manual smoke: `cargo run` in an interactive terminal.

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  A[Phase A: Dependencies] --> B[Phase B: UiError]
  B --> C[Phase C: ui wiring]
  C --> D[Phase D: layout + theme]
  D --> E[Phase E: splash + palette]
  E --> F[Phase F: app.rs]
  F --> G[Phase G: tui event loop]
  G --> H[Phase H: main entry]
  H --> I[Phase I: Integration gate]
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — Dependencies | `A.*` | — | — |
| B — UiError | `B.*` | A | — |
| C — ui module wiring | `C.*` | B | — |
| D — Layout + theme | `D.*` | C | — |
| E — Placeholder render | `E.*` | D | — |
| F — App state | `F.*` | C | E (after D) |
| G — Event loop | `G.*` | E, F | — |
| H — main.rs entry | `H.*` | G | — |
| I — Integration gate | `I.*` | H | — |

**Recommended serial path:** `A → B → C → D → E → F → G → H → I`.

---

### Phase A — Dependencies

**Phase goal:** `ratatui` and `crossterm` resolve; project still compiles.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | A.1 | Add `ratatui` + `crossterm` to `Cargo.toml` | — |
| [x] | A.2 | `cargo build` gate | A.1 |

#### A.1 — Cargo dependencies

- [x] **Leaf done** — `Cargo.toml` adds dependencies per §2.1; verify: `cargo build` pass (no UI code yet).

#### A.2 — Phase A gate

- [x] **Leaf done** — `cargo build` from `/app/xbook` exits 0.

**Phase A gate:** `cargo build` ✓

---

### Phase B — UiError expansion

**Phase goal:** UI failures have typed variants; error behavior tests updated.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | B.1 | `UiError` variants + `Display` | A |
| [x] | B.2 | `user_message`, `is_fatal`, tests | B.1 |

#### B.1 — Variants

- [x] **Leaf done** — `error.rs` expands `UiError` per §2.2; verify: `cargo build` pass.

#### B.2 — Behavior + tests

- [x] **Leaf done** — update `user_message`, `is_fatal` for `UiError::Terminal` / `Render`; fix existing `UiError` tests; add `user_message` test; verify: `cargo test` pass.

**Phase B gate:** UiError tests pass ✓

---

### Phase C — ui module wiring

**Phase goal:** `ui/` and `app` modules exist as stubs.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | C.1 | `lib.rs` adds `app`, `ui` | B |
| [x] | C.2 | Stub `ui/mod.rs` + child module files | C.1 |
| [x] | C.3 | Phase C gate: `cargo build` | C.2 |

#### C.1 — lib.rs

- [x] **Leaf done** — `pub mod app;` and `pub mod ui;`; `app.rs` stub with `App` struct; verify: `cargo build` pass.

#### C.2 — ui tree

- [x] **Leaf done** — `ui/mod.rs`, `tui.rs`, `layout.rs`, `theme.rs`, `components/mod.rs`, `components/command_palette.rs`, `views/mod.rs`, `views/splash.rs` exist with module doc comments per §1 layout; verify: `cargo build` pass.

#### C.3 — Phase C gate

- [x] **Leaf done** — `cargo build` exits 0.

**Phase C gate:** `cargo build` ✓

---

### Phase D — Layout + theme

**Phase goal:** Region split and shared styles are testable without a TTY.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | D.1 | `layout::split_vertical` + `Viewport` | C |
| [x] | D.2 | Layout unit tests | D.1 |
| [x] | D.3 | `theme.rs` style helpers | D.1 |

#### D.1 — Layout

- [x] **Leaf done** — `ui/layout.rs` per §2.5; re-export from `ui/mod.rs`; verify: `cargo build` pass.

#### D.2 — Layout tests

- [x] **Leaf done** — test with `Rect::new(0, 0, 80, 24)`; assert main/palette heights; verify: `cargo test` pass.

#### D.3 — Theme

- [x] **Leaf done** — `theme.rs` per §2.6; verify: `cargo build` pass.

**Phase D gate:** layout tests pass ✓

---

### Phase E — Placeholder render

**Phase goal:** Splash view and command palette render functions compile.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | E.1 | `views/splash.rs::render` | D |
| [x] | E.2 | `components/command_palette.rs::render` | D |

#### E.1 — Splash render

- [x] **Leaf done** — `render(frame, area, app)` draws title + status per §2.7; verify: `cargo build` pass.

#### E.2 — Palette render

- [x] **Leaf done** — `render(frame, area)` draws static `q: quit` help per §2.7; verify: `cargo build` pass.

**Phase E gate:** `cargo build` ✓

---

### Phase F — App state

**Phase goal:** `App` handles quit keys; no I/O.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | F.1 | `AppView`, `App::new`, `handle_key` | C |
| [x] | F.2 | Key handling unit tests | F.1 |

#### F.1 — App struct

- [x] **Leaf done** — `app.rs` per §2.3; verify: `cargo build` pass.

#### F.2 — Tests

- [x] **Leaf done** — tests for `q` and `Ctrl+c` set `should_quit`; verify: `cargo test app` pass.

**Phase F gate:** app tests pass ✓

---

### Phase G — Event loop

**Phase goal:** Fullscreen TUI runs until quit.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | G.1 | `TerminalGuard` + `Drop` restore | E, F |
| [x] | G.2 | `run_app` poll/draw loop | G.1 |
| [x] | G.3 | Wire `draw_ui` to splash + palette | G.2 |

#### G.1 — Terminal guard

- [x] **Leaf done** — `TerminalGuard::new` per §2.4; errors map to `UiError::Terminal`; `Drop` restores terminal; verify: `cargo build` pass.

#### G.2 — Event loop

- [x] **Leaf done** — `run_app` per §2.4 with `EVENT_POLL_TIMEOUT_MS`; verify: `cargo build` pass.

#### G.3 — Draw wiring

- [x] **Leaf done** — `draw_ui` uses `split_vertical`, calls splash + palette renders; verify: `cargo build` pass.

**Phase G gate:** `cargo build` ✓ (manual `cargo run` smoke optional)

---

### Phase H — main.rs entry

**Phase goal:** Default binary launches TUI; CLI preserved.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | H.1 | `run_tui` + default dispatch | G |
| [x] | H.2 | Update `print_usage` | H.1 |
| [x] | H.3 | CLI regression tests still pass | H.2 |

#### H.1 — TUI entry

- [x] **Leaf done** — `main.rs` empty args call `run_tui()` per §2.8; subcommands unchanged; verify: `cargo build` pass.

#### H.2 — Usage string

- [x] **Leaf done** — `print_usage` documents default TUI; verify: `cargo build` pass.

#### H.3 — CLI tests

- [x] **Leaf done** — existing `parse_sync_args` and auth flow tests pass; verify: `cargo test` pass.

**Phase H gate:** `cargo test` ✓

---

### Phase I — Integration gate

**Phase goal:** Full toolchain green; manual TUI smoke documented.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | I.1 | `cargo fmt && cargo build && cargo test && cargo clippy --all-targets` | H |
| [x] | I.2 | Module / re-export audit | I.1 |
| [x] | I.3 | Manual TUI smoke (operator) | I.2 |

#### I.1 — Toolchain

- [x] **Leaf done** — all four commands exit 0 from `/app/xbook`.

#### I.2 — Public API audit

- [x] **Leaf done** — `ui/mod.rs` re-exports match §2.9; `app` exports `App`, `AppView`; no unintended `pub` on internal view modules; verify: `cargo doc --no-deps` optional.

#### I.3 — Manual smoke

- [x] **Leaf done** — in an interactive terminal:

```bash
cargo run              # shows splash + palette; q quits cleanly
cargo run -- auth status   # still prints credential status
cargo run -- sync          # still runs headless sync (when creds present)
```

Confirm terminal is usable after quit (no garbled shell). Document pass/fail in handoff.

**Operator checklist (required when CI has no TTY):**

| Step | Command | Expected |
|------|---------|----------|
| 1 | `cargo run` | Splash + palette visible; `q` quits; shell prompt normal |
| 2 | `cargo run -- auth status` | Credential status line (or "no credentials") |
| 3 | `cargo run -- sync` | Headless sync summary when creds present |
| 4 | After step 1 | No raw mode / garbled terminal |

**Non-interactive probe (CI/no TTY):** `timeout 2 cargo run` should exit non-zero and print the safe
`user_message()` line (not internal crossterm details). Ignored test:
`cargo test terminal_guard_smoke -- --ignored` requires a real TTY.

**Phase I gate:** all four toolchain commands exit 0 ✓

---

## 4. Agent prompt template (per leaf subtask)

Copy into a new session. Replace `{ID}`, `{TITLE}`, and the scope lines.

```markdown
## Subtask {ID}: {TITLE}

**Crate root:** /app/xbook
**Prerequisite:** {list completed IDs, e.g. "A.1–A.2, B.1"}

### Scope (strict)
- Modify ONLY: {file list}
- Read ONLY: tui-skeleton-TASK.md §2.{n} and §3.{phase} for {ID}
- Reference: Architecture.md §3 (TUI layer), §5.1–§5.2 (ratatui + worker-thread pattern — worker deferred to 3.4)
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

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full tui-skeleton-TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Same test failing ≥3 times | Stop; report failing test name and last `cargo test` output; do not rewrite entire `ui/`. |
| Agent implements auth view or bookmark list | Out of scope until Phase 3.2/3.3; stay on skeleton/placeholder. |
| Agent calls `ureq` / `AuthService` / `SyncCoordinator` from `draw` or `handle_key` | Forbidden in 3.1; network/sync belongs in later phases via `on_tick` + channels. |
| Agent removes CLI subcommands | Preserve `auth`, `api`, `sync` per §2.8. |
| Terminal left in raw mode after panic | Ensure `TerminalGuard::drop` runs; consider `std::panic::set_hook` only if needed — prefer RAII guard. |
| Tests try to open a real TTY | Use pure logic tests for `App` and `layout`; manual smoke only for I.3. |
| Agent adds `tokio` / `clap` / `crossbeam` | Use `std::sync::mpsc` in Phase 3.4 only; not in this task. |
| Context feels full | End session; hand off with §5 template; next agent takes one new leaf only. |

---

## 7. Mapping to Architecture.md Phase 3.1

| Architecture item | This task | Deferred |
|-------------------|-----------|----------|
| `ui/tui.rs` — ratatui init, event loop | Full delivery | — |
| `ui/layout.rs` — region layout | Full delivery | — |
| `app.rs` — AppState, view enum | Skeleton only (`Splash`) | Command dispatcher grows in 3.2+ |
| `ui/views/auth.rs` | — | Phase 3.2 |
| `ui/views/list.rs` | — | Phase 3.3 |
| `SyncCoordinator` + `mpsc` in UI loop | — | Phase 3.4 |
| `ui/views/tweet.rs` | — | Phase 4 |
| `components/command_palette.rs` | Static help strip | Dynamic/contextual commands Phase 4 |
| Worker thread + channels (§5.2) | Event poll timeout only | Channel drain in 3.4 |
| Headless CLI | Preserved in `main.rs` | — |

**Next task after this doc:** Phase 3.2 — see [`tui-auth-TASK.md`](../tui-auth-TASK.md).

---

## 8. Quick reference — verification commands

```bash
cd /app/xbook
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```

**Manual TUI smoke (interactive terminal only):**

```bash
cargo run
# press q to quit; confirm shell prompt is normal
```