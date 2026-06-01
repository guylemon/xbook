# Task: TUI Auth View (Architecture Phase 3.2)

**Crate root:** `/app/xbook` (run all `cargo` commands from here. Paths below are relative to `/app/xbook` unless otherwise noted.)

**Crate name:** `xbook` (see `Cargo.toml`).

**Prerequisite:** TUI skeleton complete — see [`complete/tui-skeleton-TASK.md`](complete/tui-skeleton-TASK.md). Application configuration complete — see [`complete/config-TASK.md`](complete/config-TASK.md). Credential storage complete — see [`complete/credentials-TASK.md`](complete/credentials-TASK.md). Authentication core complete — see [`complete/auth-TASK.md`](complete/auth-TASK.md). X API client complete — see [`complete/api-TASK.md`](complete/api-TASK.md). Architecture: [`Architecture.md`](../Architecture.md) §3, §5.1–§5.2, §7.1, §9 Phase 3 (second bullet), Appendix B. Error plan: [`Error-Enum-Plan.md`](../Error-Enum-Plan.md) §3.2 `UiError` and auth `user_message()` policy.

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement the full auth TUI stack in one pass.

---

## 1. High-level requirements

### Goal

Deliver **Architecture §9 Phase 3.2** — the second slice of Phase 3 (“Basic TUI”):

> **Auth view (URL + paste prompt)**

Wire the existing headless PKCE flow into the TUI so a first-time (or re-auth) user can authenticate without leaving the terminal UI:

- On TUI startup, load `Config` and construct `AuthService<FileCredentialStore>`.
- Check stored credentials via `ensure_valid_credentials()` (proactive refresh when possible).
- When credentials are missing or unrecoverable (`Error::needs_reauth()`), show the **Auth view** with instructions, the authorization URL, and a redirect-URL paste field.
- On valid paste + Enter, call `AuthService::complete_auth()`, then `api::users::get_me()` as proof; transition to an **Authenticated placeholder** view (bookmark list arrives in Phase 3.3).
- When credentials are already valid at startup, skip auth and land on the same Authenticated placeholder (optionally after `get_me` for a welcome line).
- Surface failures through `app.status_message` using `Error::user_message()`; offer **restart auth** (`r`) after recoverable paste/exchange failures.
- Preserve `q` / `Ctrl+C` quit from Phase 3.1 on all views; no partial credentials are written until `complete_auth` succeeds.

Deliver a **runnable vertical slice**: with no credentials file, `cargo run` shows the auth screen, operator completes browser OAuth, pastes redirect URL, sees an authenticated confirmation, and can quit cleanly.

### Phase 3 decomposition (context)

| Slice | Architecture §9 Phase 3 item | Task doc |
|-------|------------------------------|----------|
| 3.1 (done) | ratatui skeleton + event loop | [`complete/tui-skeleton-TASK.md`](complete/tui-skeleton-TASK.md) |
| 3.2 (done) | Auth view (URL + paste prompt) | [`complete/tui-auth-TASK.md`](complete/tui-auth-TASK.md) |
| 3.3 (next) | Read-only bookmark list + j/k navigation | to be written |
| 3.4 (next) | Background sync integration | to be written |

### Global success criteria (definition of done)

- [x] All phases complete (leaf checkboxes in §3).
- [x] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `/app/xbook`.
- [x] `src/ui/views/auth.rs` renders instructions, wrapped authorization URL, input buffer, and status line.
- [x] `AppView` includes `Auth` and `Authenticated` variants; splash is removed or only used for fatal bootstrap errors.
- [x] `run_tui()` loads `Config`, bootstraps auth routing, and passes dependencies into `App`.
- [x] Startup with no credentials → Auth view with live `start_auth()` URL.
- [x] Startup with valid credentials → Authenticated placeholder (no auth screen).
- [x] Startup with expired-but-refreshable credentials → transparent refresh → Authenticated placeholder.
- [x] Startup with `needs_reauth()` failure → fresh Auth view (new URL).
- [x] Paste field accepts printable input, Backspace, Enter to submit; `r` restarts auth after errors.
- [x] Successful `complete_auth` + `get_me` sets welcome status and switches to `Authenticated`.
- [x] Auth HTTP runs only on explicit submit (Enter), not in `draw` or idle `handle_key` paths.
- [x] Headless CLI subcommands (`auth`, `api`, `sync`) unchanged.
- [x] No SQLite reads, bookmark list, `SyncCoordinator`, or background worker thread in this task.

### Out of scope

- Bookmark list view, `list_bookmarks`, j/k navigation (Phase 3.3).
- Initial or background sync after auth (Phase 3.4).
- Tweet detail view (Phase 4).
- Dynamic/contextual command palette beyond auth-specific static help (Phase 4).
- Explicit logout / re-auth palette commands (deferred per Appendix B).
- Per-scenario Gherkin error distinctions (collapsed to `user_message()` + restart).
- Worker-thread channel refactor for auth HTTP (acceptable synchronous submit in 3.2; sync coordinator pattern remains Phase 3.4).
- `tokio`, `clap`, or third-party channel crates.
- Opening the browser from the TUI (operator copies URL manually, same as CLI).

### Target layout

```
/app/xbook/
└── src/
    ├── app.rs                          # AppView::{Auth, Authenticated}, bootstrap, key dispatch
    ├── main.rs                         # run_tui loads Config + constructs App
    └── ui/
        ├── tui.rs                      # draw_ui matches Auth + Authenticated
        ├── views/
        │   ├── mod.rs                  # + pub mod auth;
        │   ├── auth.rs                 # NEW — auth screen render
        │   ├── splash.rs               # unchanged or removed from routing
        │   └── authenticated.rs        # NEW — post-auth placeholder until 3.3
        └── components/
            └── command_palette.rs      # context help for auth vs authenticated
```

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 Dependencies

No new runtime dependencies. Reuse existing: `ratatui`, `crossterm`, `auth`, `api`, `config`, `storage`.

Do **not** add `tokio`, `clap`, `crossbeam-channel`, or new HTTP crates.

### 2.2 `AppView` and auth state (`app.rs`)

Replace the Phase 3.1-only `Splash` routing with auth-aware views:

```rust
/// High-level view routing (grows in Phases 3.3–3.4 and Phase 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppView {
    /// OAuth URL display + redirect paste input.
    Auth,
    /// Credentials valid; bookmark list deferred to Phase 3.3.
    Authenticated,
}

/// In-progress OAuth session and paste buffer (only meaningful in `AppView::Auth`).
#[derive(Debug, Clone)]
pub struct AuthUiState {
    pub session: crate::auth::AuthSession,
    /// User-typed redirect URL before Enter.
    pub input: String,
    /// When true, ignore printable key input until the in-flight submit finishes.
    pub busy: bool,
}

/// Optional authenticated user summary for the placeholder view.
#[derive(Debug, Clone)]
pub struct AuthenticatedUserSummary {
    pub name: String,
    pub username: String,
}
```

**`App` fields (extend Phase 3.1):**

```rust
pub struct App {
    pub view: AppView,
    pub status_message: String,
    pub should_quit: bool,
    auth: Option<AuthUiState>,
    user: Option<AuthenticatedUserSummary>,
    service: crate::auth::AuthService<crate::storage::FileCredentialStore>,
}
```

Keep `service` private; expose behavior through methods (`handle_key`, `submit_redirect`, `restart_auth`, `bootstrap` helpers) rather than public fields.

**Construction:**

```rust
impl App {
    /// Builds app state after config/credential bootstrap (see §2.4).
    pub fn new(service: AuthService<FileCredentialStore>, initial: AppBootstrap) -> Self;
}
```

`AppBootstrap` (private enum or struct) captures the outcome of startup credential check: either `NeedsAuth(AuthSession)`, `Authenticated(AuthenticatedUserSummary)`, or `Fatal(Error)` — fatal errors propagate from `run_tui` before `run_app`.

### 2.3 Auth view render (`ui/views/auth.rs`)

```rust
use ratatui::layout::Rect;
use ratatui::Frame;

use crate::app::{App, AuthUiState};

/// Renders the auth view: title, numbered steps, wrapped authorize URL, input line, status.
pub fn render(frame: &mut Frame<'_>, area: Rect, app: &App, auth: &AuthUiState);
```

**Content requirements:**

| Block | Text / behavior |
|-------|-----------------|
| Title | `Authenticate with X` (or similar) |
| Steps | 1) Open URL in browser 2) Authorize 3) Paste redirect URL below 4) Press Enter |
| URL | `auth.session.authorize_url` — wrap with `ratatui::widgets::Paragraph` + `wrap` |
| Input prompt | `Redirect URL:` + current `auth.input` + cursor indicator (`▌` or underscore) when not `busy` |
| Busy | When `auth.busy`, show `Exchanging authorization code…` in status area |
| Status | `app.status_message` below input (dim style via `theme::status_style`) |

Do not truncate the URL in a way that hides the query string; wrap instead. On very narrow terminals, clipping is acceptable but must not panic on zero-width `area`.

### 2.4 Authenticated placeholder (`ui/views/authenticated.rs`)

```rust
pub fn render(frame: &mut Frame<'_>, area: Rect, app: &App);
```

Minimal post-auth screen until Phase 3.3:

- Title: `XBook`
- Line: `Authenticated as {name} (@{username})` from `app.user`
- Subtitle: `Bookmark list coming soon` (or `Press q to quit`)
- Status: `app.status_message`

No database or API calls in `render`.

### 2.5 Startup bootstrap (`main.rs` + `app.rs`)

**`run_tui` (replace Phase 3.1 one-liner):**

```rust
fn run_tui() -> Result<(), Error> {
    let config = Config::load()?;
    let store = FileCredentialStore::new(config.credentials_path());
    let service = AuthService::new(config, store);
    let app = App::bootstrap(service)?;  // or App::new after bootstrap helper
    ui::run_app(&mut app)
}
```

**Bootstrap algorithm** (mirror `run_auth_interactive` in `main.rs`):

```
creds_result ← service.ensure_valid_credentials()
match creds_result:
  Ok(creds):
    client ← XApiClient::new(creds.access_token)
    user ← get_me(&client)
    → AppView::Authenticated + AuthenticatedUserSummary
  Err(e) if e.needs_reauth():
    session ← service.start_auth()
    → AppView::Auth + AuthUiState { input: "", busy: false }
  Err(e):
    return Err(e)  // missing env, I/O, etc. — run_tui fails before TUI starts
```

**Config missing:** `Config::load()` failure exits before alternate screen (same as CLI). `format_run_error` already uses `user_message()` for TUI launches.

**Note:** `RefreshUnavailable` and token 401/403 on refresh set `needs_reauth() == true` — start fresh browser flow, do not show stale tokens.

### 2.6 Key handling (`app.rs`)

Extend `handle_key` (still only `KeyEventKind::Press`):

| View | Input | Action |
|------|-------|--------|
| any | `q` (no modifiers) | `should_quit = true`, return `true` |
| any | `Ctrl+c` | same as `q` |
| Auth | printable `Char` | append to `auth.input` if `!busy` |
| Auth | `Backspace` | pop `auth.input` if `!busy` |
| Auth | `Enter` | if `!busy` && input non-empty → `submit_redirect()` |
| Auth | `r` | if `!busy` → `restart_auth()` (new `start_auth()`, clear input, reset status) |
| Authenticated | other | no-op |

`submit_redirect()`:

1. Set `auth.busy = true`; status `"Authorizing…"`.
2. Call `service.complete_auth(&session, input.trim())`.
3. On `Err`: set `status_message` from `err.user_message()`; clear `busy`; keep `Auth` view; append hint `"Press r to try again."` when `!err.needs_reauth()` OR always offer restart for paste/exchange failures in 3.2.
4. On `Ok`: `get_me(XApiClient::new(creds.access_token))`; on success set `user`, `view = Authenticated`, clear `auth`, status welcome line; on `get_me` failure set status from `user_message()` and remain on Auth with `restart_auth` available.

**HTTP placement:** `complete_auth` and `get_me` run inside `submit_redirect` triggered by Enter — **not** inside `draw_ui` or generic key handling. The event loop may block briefly during submit; that is acceptable for 3.2.

**Quit during auth:** If user quits before Enter, `AuthSession` is dropped and no credentials are persisted (matches Appendix B).

### 2.7 Command palette (`ui/components/command_palette.rs`)

Add a view-aware render signature:

```rust
use crate::app::AppView;

pub fn render(frame: &mut Frame<'_>, area: Rect, view: AppView);
```

| `AppView` | Help text (single line or two lines within `PALETTE_HEIGHT`) |
|-----------|---------------------------------------------------------------|
| `Auth` | `Enter: submit URL  Backspace: edit  r: new URL  q: quit` |
| `Authenticated` | `q: quit` (bookmark keys added in 3.3) |

### 2.8 Draw routing (`ui/tui.rs`)

```rust
fn draw_ui(frame: &mut ratatui::Frame<'_>, app: &App) {
    let viewport = split_vertical(frame.area());
    match app.view {
        AppView::Auth => {
            if let Some(ref auth) = app.auth_state() {  // accessor or public field policy per impl
                auth_view::render(frame, viewport.main, app, auth);
            }
        }
        AppView::Authenticated => authenticated::render(frame, viewport.main, app),
    }
    command_palette::render(frame, viewport.palette, app.view);
}
```

Remove `AppView::Splash` from the match (delete variant or stop routing to it). `splash.rs` may remain unused until removed in a later cleanup — prefer removing `Splash` variant entirely.

### 2.9 Test strategy

Automated tests (no real TTY, no real network):

| Test | Location | Asserts |
|------|----------|---------|
| Auth input append / backspace | `app.rs` | chars mutate `input`; backspace pops |
| Enter ignored when busy or empty input | `app.rs` | no submit side effects |
| `restart_auth` clears input | `app.rs` | with mock or stub service |
| `needs_reauth` routing | `app.rs` or `main.rs` | reuse `should_start_browser_flow` pattern |
| Auth view render smoke | `ui/views/auth.rs` | optional `TestBackend` frame render does not panic on 80×24 |
| Existing quit-key tests | `app.rs` | still pass on `Authenticated` |
| CLI argv tests | `main.rs` | unchanged |

**Service integration tests:** Prefer testing `App` keyboard logic with a test double if feasible; otherwise unit-test pure input helpers and rely on manual smoke for full OAuth. Do **not** require live X API in `cargo test`.

**Manual smoke (§3 Phase I):** Requires `XBOOK_CLIENT_ID` and `XBOOK_REDIRECT_URI` env vars and interactive terminal — same as CLI auth proof.

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  A[Phase A: AppView + state] --> B[Phase B: auth render]
  A --> C[Phase C: authenticated render]
  B --> D[Phase D: key handling]
  C --> D
  D --> E[Phase E: bootstrap + run_tui]
  E --> F[Phase F: draw + palette]
  F --> G[Phase G: Integration gate]
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — App types | `A.*` | — | — |
| B — Auth view render | `B.*` | A | C (after A) |
| C — Authenticated placeholder | `C.*` | A | B |
| D — Key handling + submit | `D.*` | A | — |
| E — Startup bootstrap | `E.*` | D | — |
| F — tui draw + palette | `F.*` | B, C, E | — |
| G — Integration gate | `G.*` | F | — |

**Recommended serial path:** `A → B → C → D → E → F → G`.

---

### Phase A — App types and view enum

**Phase goal:** `AppView::{Auth, Authenticated}`, `AuthUiState`, and extended `App` compile.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | A.1 | Replace `Splash` with `Auth` / `Authenticated` | — |
| [x] | A.2 | Add `AuthUiState`, `AuthenticatedUserSummary`, service field | A.1 |
| [x] | A.3 | Phase A gate: `cargo build` | A.2 |

#### A.1 — View enum

- [x] **Leaf done** — `app.rs` updates `AppView` per §2.2; remove `Splash` variant; verify: `cargo build` pass (temporary stubs OK).

#### A.2 — State structs

- [x] **Leaf done** — add `AuthUiState`, `AuthenticatedUserSummary`, private `service` field; adjust `App::new` signature to accept service + initial view state; verify: `cargo build` pass.

#### A.3 — Phase A gate

- [x] **Leaf done** — `cargo build` exits 0.

**Phase A gate:** `cargo build` ✓

---

### Phase B — Auth view render

**Phase goal:** Auth screen draws instructions, URL, and input without I/O.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | B.1 | Create `ui/views/auth.rs` + `mod.rs` export | A |
| [x] | B.2 | Phase B gate: render test or build | B.1 |

#### B.1 — auth.rs

- [x] **Leaf done** — implement `auth::render` per §2.3; verify: `cargo build` pass.

#### B.2 — Phase B gate

- [x] **Leaf done** — optional `TestBackend` smoke test; `cargo test` pass.

**Phase B gate:** `cargo test` ✓

---

### Phase C — Authenticated placeholder render

**Phase goal:** Post-auth screen renders welcome line.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | C.1 | Create `ui/views/authenticated.rs` | A |
| [x] | C.2 | Phase C gate | C.1 |

#### C.1 — authenticated.rs

- [x] **Leaf done** — implement `authenticated::render` per §2.4; verify: `cargo build` pass.

#### C.2 — Phase C gate

- [x] **Leaf done** — `cargo build` exits 0.

**Phase C gate:** `cargo build` ✓

---

### Phase D — Key handling and submit

**Phase goal:** Paste buffer editing, Enter submit, `r` restart, and `complete_auth` + `get_me` wiring.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | D.1 | Auth key input (chars, backspace) | A |
| [x] | D.2 | `submit_redirect` + `restart_auth` | D.1 |
| [x] | D.3 | Unit tests for input + quit keys | D.2 |

#### D.1 — Input keys

- [x] **Leaf done** — extend `handle_key` for Auth view per §2.6; verify: `cargo test` pass for input tests.

#### D.2 — Submit flow

- [x] **Leaf done** — implement `submit_redirect` and `restart_auth` per §2.6; verify: `cargo build` pass.

#### D.3 — Tests

- [x] **Leaf done** — tests per §2.9; verify: `cargo test` pass.

**Phase D gate:** auth input tests pass ✓

---

### Phase E — Startup bootstrap

**Phase goal:** `run_tui` loads config, checks credentials, lands on Auth or Authenticated.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | E.1 | `App::bootstrap` / startup routing | D |
| [x] | E.2 | Update `run_tui` in `main.rs` | E.1 |
| [x] | E.3 | Phase E gate | E.2 |

#### E.1 — Bootstrap helper

- [x] **Leaf done** — implement startup algorithm per §2.5 on `App`; verify: `cargo build` pass.

#### E.2 — main.rs wiring

- [x] **Leaf done** — `run_tui` loads `Config`, constructs service, calls bootstrap; verify: `cargo build` pass.

#### E.3 — Phase E gate

- [x] **Leaf done** — `cargo test` exits 0 (existing + new tests).

**Phase E gate:** `cargo test` ✓

---

### Phase F — Draw routing and palette

**Phase goal:** Event loop renders correct view; palette shows auth bindings.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | F.1 | `tui.rs` draw match for Auth + Authenticated | B, C, E |
| [x] | F.2 | Context-aware command palette | F.1 |
| [x] | F.3 | Phase F gate | F.2 |

#### F.1 — draw_ui

- [x] **Leaf done** — update `ui/tui.rs` per §2.8; remove Splash arm; verify: `cargo build` pass.

#### F.2 — Palette

- [x] **Leaf done** — `command_palette::render` takes `AppView` per §2.7; verify: `cargo build` pass.

#### F.3 — Phase F gate

- [x] **Leaf done** — `cargo clippy --all-targets` exits 0.

**Phase F gate:** `cargo clippy --all-targets` ✓

---

### Phase G — Integration gate

**Phase goal:** Full toolchain green; manual auth smoke documented.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | G.1 | Toolchain gate | F |
| [x] | G.2 | Manual smoke checklist | G.1 |

#### G.1 — Toolchain

- [x] **Leaf done** — from `/app/xbook`: `cargo fmt`, `cargo build`, `cargo test`, `cargo clippy --all-targets` all exit 0.

#### G.2 — Manual smoke (operator)

- [x] **Leaf done** — operator confirms in an interactive terminal:

| Step | Command / action | Expected |
|------|------------------|----------|
| 1 | Remove credentials file (or use fresh config dir) | — |
| 2 | `export XBOOK_CLIENT_ID=…` and `XBOOK_REDIRECT_URI=…` | — |
| 3 | `cargo run` | Auth view with authorization URL |
| 4 | Complete browser OAuth; paste redirect URL; Enter | Authenticated placeholder with `@username` |
| 5 | `q` | Clean exit, credentials file exists |
| 6 | `cargo run` again | Skips auth; lands on Authenticated |
| 7 | `cargo run -- auth status` | Still works headlessly |

**Phase G gate:** all toolchain commands exit 0 ✓; operator sign-off on G.2 ✓

---

## 4. Agent prompt template (per leaf subtask)

Copy into a new session. Replace `{ID}`, `{TITLE}`, and the scope lines.

```markdown
## Subtask {ID}: {TITLE}

**Crate root:** /app/xbook
**Prerequisite:** {list completed IDs, e.g. "A.1–A.2, B.1"}

### Scope (strict)
- Modify ONLY: {file list}
- Read ONLY: tui-auth-TASK.md §2.{n} and §3.{phase} for {ID}
- Reference: Architecture.md §7.1, §5.2 (HTTP only on submit in 3.2), Appendix B auth scope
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

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full tui-auth-TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Agent implements bookmark list or sync | Out of scope until Phase 3.3/3.4. |
| Agent calls HTTP in `draw` or on every key | Forbidden; only `submit_redirect` on Enter. |
| Agent removes CLI subcommands | Preserve `auth`, `api`, `sync` per §2.5. |
| Agent skips `Config::load` in TUI | Required in 3.2; missing env vars fail before TUI. |
| Agent shows raw `Display` errors in status | Use `Error::user_message()` per error plan. |
| Tests hit real X API | Use unit tests for input logic; manual smoke only for E2E. |
| Terminal left in raw mode after panic | `TerminalGuard` RAII from Phase 3.1 still applies. |
| Context feels full | End session; hand off with §5 template. |

---

## 7. Mapping to Architecture.md Phase 3.2

| Architecture item | This task | Deferred |
|-------------------|-----------|----------|
| `ui/views/auth.rs` — URL + paste prompt | Full delivery | — |
| `app.rs` — view routing + auth state | Auth + Authenticated | List/detail in 3.3/4 |
| Startup credential check (§7.2 step 1–3) | `ensure_valid_credentials` in bootstrap | DB load in 3.3 |
| `get_me` after auth (§7.1 step 5) | Welcome line only | Persist user id in sync (3.4) |
| Transition to List view (§7.1 step 5) | Authenticated placeholder | Phase 3.3 |
| Initial sync after auth | — | Phase 3.4 |
| `ui/views/list.rs` | — | Phase 3.3 |
| Worker thread + `mpsc` (§5.2) | Sync blocking submit OK for auth | Full channel pattern 3.4 |
| Headless CLI | Preserved | — |

**Next task after this doc:** Phase 3.3 — read-only bookmark list (`ui/views/list.rs`), `list_bookmarks`, j/k navigation per `Architecture.md` §7.3 and Appendix B. Task doc: `tui-list-TASK.md` (to be written).

---

## 8. Quick reference — verification commands

```bash
cd /app/xbook
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```

**Manual auth smoke (interactive terminal only):**

```bash
export XBOOK_CLIENT_ID="your-client-id"
export XBOOK_REDIRECT_URI="http://127.0.0.1"
rm -f ~/.config/xbook/credentials.json   # or your XDG config path
cargo run
# paste redirect URL, Enter, confirm authenticated screen, press q
cargo run   # should skip auth
```