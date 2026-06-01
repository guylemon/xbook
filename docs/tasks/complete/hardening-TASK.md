# Task: Hardening & Polish (Architecture Phase 5)

**Crate root:** `/app/xbook` (run all `cargo` commands from here. Paths below are relative to `/app/xbook` unless otherwise noted.)

**Crate name:** `xbook` (see `Cargo.toml`).

**Prerequisite:** TUI feature parity complete — see [`complete/tui-detail-TASK.md`](complete/tui-detail-TASK.md). TUI background sync complete — see [`complete/tui-sync-TASK.md`](complete/tui-sync-TASK.md). Sync engine complete — see [`complete/sync-TASK.md`](complete/sync-TASK.md). X API client complete — see [`complete/api-TASK.md`](complete/api-TASK.md). Application configuration complete — see [`complete/config-TASK.md`](complete/config-TASK.md). Architecture: [`Architecture.md`](../Architecture.md) §8, §9 Phase 5, Appendix B. API reference: [`X-Bookmarks-API-Reference.md`](../X-Bookmarks-API-Reference.md) (rate limits). Onboarding: [`X-API-Onboarding-Guide.md`](../X-API-Onboarding-Guide.md).

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement the full Phase 5 stack in one pass.

---

## 1. High-level requirements

### Goal

Deliver **Architecture §9 Phase 5** — post–feature-parity hardening and operator-facing polish:

> **Improved incremental sync heuristics; cost/rate limit observability; packaging & distribution notes (optional); documentation and README**

After Phases 0–4, an operator can browse bookmarks in the TUI. Phase 5 makes sync **safer against ordering edge cases**, surfaces **API quota / rate-limit telemetry** for cost awareness, adds **structured logging** for debugging without leaking secrets, and ships a **README** so the project is runnable without reading every prior task doc.

Concrete deliverables:

- **Incremental overlap buffer:** require **two consecutive** all-known bookmark pages before incremental sync stops (replaces single-page early stop from Phase 2).
- **Sync API observability:** aggregate per-run rate-limit metadata and 429 retry counts into `SyncResult`; print in `xbook sync` summary; emit at `info`/`warn` log levels.
- **Structured logging:** `log` + `env_logger` initialized from `main.rs`; sync/backoff/coordinator log key lifecycle events; never log access tokens, refresh tokens, or credential file contents.
- **README:** `xbook/README.md` covering build, env vars, CLI/TUI usage, config paths, rate-limit/cost notes, and links to existing docs.
- **Packaging notes:** document `cargo build --release` and local binary install (no crates.io publish for v1).

Deliver a **runnable, documented** project: operator reads README, runs `cargo build`, uses `RUST_LOG=xbook=info xbook sync` to see sync telemetry, and benefits from fewer false-early incremental stops when bookmark ordering shifts between pages.

### Phase 5 decomposition (context)

| Slice | Architecture §9 Phase 5 item | Task doc |
|-------|------------------------------|----------|
| 0–4 (done) | Foundations through TUI feature parity | [`complete/`](complete/) task docs |
| **5 (this doc)** | Improved incremental sync heuristics | `hardening-TASK.md` |
| **5 (this doc)** | Cost/rate limit observability | `hardening-TASK.md` |
| **5 (this doc)** | Packaging & distribution notes (optional) | `hardening-TASK.md` |
| **5 (this doc)** | Documentation and README | `hardening-TASK.md` |
| Deferred | Explicit offline/stale UI indicators | Appendix B |
| Deferred | Logout / re-auth palette commands | Appendix B |
| Deferred | crates.io publish, `.deb`/Flatpak | post-v1 |

### Global success criteria (definition of done)

- [x] All phases complete (leaf checkboxes in §3).
- [x] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `/app/xbook`.
- [x] Incremental sync stops only after **`INCREMENTAL_STOP_CONSECUTIVE_PAGES` (2)** consecutive all-known pages; a single all-known page followed by a mixed or all-new page does **not** stop early.
- [x] `SyncResult` includes `SyncApiStats` with `rate_limit_remaining_min` and `rate_limit_retries`.
- [x] Successful bookmark page fetches propagate `RateLimitInfo` from `XApiClient::get` into engine aggregation (via `BookmarkPage` or equivalent).
- [x] `xbook sync` summary prints observability fields (remaining min, 429 retries).
- [x] `log` + `env_logger` initialize at process start; `RUST_LOG` controls verbosity.
- [x] No tokens, authorization URLs with secrets, or raw credential JSON appear in log output (grep tests or code review gate).
- [x] `xbook/README.md` exists with build/run instructions, env vars, CLI table, config paths, and doc links.
- [x] README includes a **Packaging** subsection (`cargo build --release`, install path).
- [x] TUI behavior from Phase 4 unchanged except optional richer sync-complete status when retries occurred (see §2.6).
- [x] Headless CLI subcommands (`auth`, `api`, `sync`) remain functional.

### Out of scope

- TUI feature work: tweet detail, sort toggle, command-palette expansion (Phase 4 complete).
- Explicit offline / stale-data indicators (Appendix B trimmed).
- Logout / re-authenticate palette commands (Appendix B deferred).
- `tracing` / `slog` / file-rotation logging crates (use `log` + `env_logger` only for v1).
- Automatic retry for transport errors (only existing 429 backoff).
- Unbookmark detection, account-switch purge, FTS/search.
- Changing `SyncCoordinator` channel protocol beyond passing richer `SyncResult` on `Completed`.
- Publishing to crates.io, CI/CD pipelines, or OS packages.
- Multi-account support.
- `tokio`, `clap`, `crossbeam-channel`, or new HTTP crates.

### Target layout

```
/app/xbook/
├── README.md                           # NEW — operator-facing docs (Phase D)
├── Cargo.toml                          # + log, env_logger (Phase C)
└── src/
    ├── lib.rs                          # + pub mod logging (or pub(crate))
    ├── main.rs                         # logging init; extended sync summary (Phases C, D)
    ├── logging.rs                      # NEW — env_logger setup (Phase C)
    ├── api/
    │   └── bookmarks.rs                # BookmarkPage carries rate_limit (Phase B)
    └── sync/
        ├── types.rs                    # + SyncApiStats on SyncResult (Phase B)
        ├── incremental.rs              # overlap buffer helpers (Phase A)
        ├── backoff.rs                  # retry counting hook (Phase B)
        ├── engine.rs                   # consecutive-page loop + stats aggregation (Phases A, B)
        └── coordinator.rs              # log Completed/Failed (Phase C)
```

Optional: `docs/PACKAGING.md` only if README packaging section would exceed ~40 lines (prefer README subsection).

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 Dependencies

**Phase C adds:**

```toml
log = "0.4"
env_logger = "0.11"
```

No other new runtime dependencies. Reuse existing: `RateLimitInfo`, `SyncResult`, `SyncEngine`, `SyncCoordinator`.

Do **not** add `tracing`, `slog`, `flexi_logger`, `tokio`, `clap`, or new HTTP crates.

### 2.2 Incremental overlap buffer (`sync/incremental.rs`)

Replace the Phase 2 single-page stop with a consecutive-page requirement per `sync-TASK.md` §2.5 ordering quirk note.

```rust
/// Minimum consecutive all-known bookmark pages before incremental sync stops.
pub const INCREMENTAL_STOP_CONSECUTIVE_PAGES: usize = 2;

/// Updates running consecutive all-known count after processing one page.
///
/// - When `stats.total > 0` and `stats.known == stats.total`: increment `consecutive`.
/// - Otherwise: reset `consecutive` to `0`.
pub fn update_consecutive_all_known(stats: &PageKnownStats, consecutive: usize) -> usize;

/// Returns `true` when `consecutive >= INCREMENTAL_STOP_CONSECUTIVE_PAGES`.
#[must_use]
pub fn should_stop_incremental(consecutive_all_known_pages: usize) -> bool;
```

**Breaking change (intentional):** `should_stop_incremental` no longer accepts `&PageKnownStats` alone. Update all call sites and tests. Keep `page_known_stats` unchanged.

**Incremental loop (conceptual — `engine.rs`):**

```
consecutive ← 0
loop:
    page ← get_bookmarks_page_with_backoff(...)
    persist page; stats ← page_known_stats(...)
    consecutive ← update_consecutive_all_known(&stats, consecutive)
    if should_stop_incremental(consecutive): stopped_early ← true; break
    if no next_token: break
```

**Edge cases:**

| Scenario | Expected stop? |
|----------|----------------|
| Page 1 all-known, page 2 mixed | No early stop on page 1; continue |
| Page 1 mixed, page 2 all-known | `consecutive == 1`; continue if `next_token` present |
| Page 1 all-known, page 2 all-known | `consecutive == 2`; **stop early** |
| Empty page (`total == 0`) | Reset `consecutive` to 0; do not count toward stop |
| Last page all-known but only one consecutive | Stop at pagination end (`stopped_early == false`) |

### 2.3 Sync API observability (`sync/types.rs`, `api/bookmarks.rs`)

```rust
use crate::api::rate_limit::RateLimitInfo;

/// Per-run API quota telemetry aggregated across bookmark page fetches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SyncApiStats {
    /// Minimum `x-rate-limit-remaining` observed on successful page responses.
    pub rate_limit_remaining_min: Option<u32>,
    /// Count of HTTP 429 backoff sleeps performed during the run.
    pub rate_limit_retries: u32,
}

impl SyncApiStats {
    /// Incorporates `info.remaining` into `rate_limit_remaining_min` (min across pages).
    pub fn observe_rate_limit(&mut self, info: &RateLimitInfo);

    /// Increments retry counter (call once per 429 sleep in backoff wrapper).
    pub fn record_rate_limit_retry(&mut self);
}
```

Extend `SyncResult`:

```rust
pub struct SyncResult {
    // ... existing fields ...
    pub api_stats: SyncApiStats,
}
```

Extend `BookmarkPage`:

```rust
pub struct BookmarkPage {
    // ... existing fields ...
    /// Rate-limit headers from the HTTP response that produced this page.
    pub rate_limit: RateLimitInfo,
}
```

**Wire-through (`api/bookmarks.rs`):**

```rust
pub fn get_bookmarks_page(...) -> Result<BookmarkPage> {
    let response = client.get(&path, &query)?;
    let rate_limit = response.rate_limit.clone();
    let page = parse_bookmark_page_json(&response.body, &path)?;
    Ok(BookmarkPage { rate_limit, ..page })
}
```

**Backoff (`sync/backoff.rs`):** accept optional `&mut SyncApiStats`; call `record_rate_limit_retry()` before each 429 sleep. On success, caller (engine) calls `observe_rate_limit` from the returned page.

**Aggregation:** `run_incremental_loop` and `run_full_loop` own one `SyncApiStats` per run; pass `Some(&mut stats)` into backoff; after each successful page, `stats.observe_rate_limit(&page.rate_limit)`.

### 2.4 CLI summary (`main.rs`)

Extend `print_sync_summary` after existing `SyncResult` lines:

```
rate limit remaining (min): {value or "n/a"}
rate limit retries: {api_stats.rate_limit_retries}
```

When `rate_limit_remaining_min` is `Some(n)` and `n <= 10`, optionally print a one-line cost/quota hint:

```
note: bookmark endpoint quota is low; see docs/X-Bookmarks-API-Reference.md#rate-limits
```

(Static string; no live billing API.)

### 2.5 Structured logging (`logging.rs`, `main.rs`)

```rust
/// Initializes the global logger. Safe to call once at process start.
///
/// - Honors `RUST_LOG` when set (standard `env_logger` syntax).
/// - When `RUST_LOG` is unset: default filter `xbook=info` for CLI subcommands,
///   `xbook=warn` when `launch_tui == true` (avoid noisy stderr during TUI).
pub fn init_logging(launch_tui: bool);
```

**Required log sites (minimum):**

| Location | Level | Message intent |
|----------|-------|----------------|
| `sync/engine.rs` | `info` | Sync start: mode, user_id (id only, not token) |
| `sync/engine.rs` | `info` | Sync finish: pages, new tweets, `stopped_early`, `api_stats` |
| `sync/backoff.rs` | `warn` | 429 retry: attempt, sleep duration, endpoint |
| `sync/incremental.rs` | `debug` | Early-stop decision: consecutive count |
| `sync/coordinator.rs` | `info` | Worker command received (`Run` / `Shutdown`) |
| `main.rs` | `error` | Top-level `run` failure (Display, not tokens) |

**Forbidden in log messages:** `access_token`, `refresh_token`, `authorize_url` query (`code_challenge`), credential file paths with contents, full redirect URLs containing `code=`.

### 2.6 TUI sync status (optional polish)

Extend `App::completed_status_message` in `app.rs` **only when** `result.api_stats.rate_limit_retries > 0`:

```
Sync complete: N new bookmarks (rate limit retries: R)
```

When `rate_limit_retries == 0`, keep existing copy unchanged. Do not add new widgets or palette entries.

### 2.7 README (`xbook/README.md`)

Minimum sections:

1. **Title + one-paragraph description** (terminal X bookmark reader; local SQLite cache).
2. **Prerequisites** — Rust toolchain, X developer app, credits/billing awareness (link onboarding guide).
3. **Environment variables** — `XBOOK_CLIENT_ID`, `XBOOK_REDIRECT_URI`; mention `RUST_LOG`.
4. **Build & run** — `cargo build`, `cargo run` (TUI), `cargo run -- sync`.
5. **CLI reference** — table matching `main.rs` usage string.
6. **Config & data paths** — `~/.config/xbook`, `~/.local/share/xbook` (or XDG overrides).
7. **Rate limits & cost** — incremental sync behavior, link `docs/X-Bookmarks-API-Reference.md`.
8. **Packaging** — `cargo build --release`, binary at `target/release/xbook`, optional `cargo install --path .`.
9. **Further reading** — links to `docs/Architecture.md`, `docs/X-API-Onboarding-Guide.md`.

Do **not** duplicate full Architecture or API reference bodies; link out.

### 2.8 Test strategy

Automated tests (no real network, no real credentials):

| Test | Location | Asserts |
|------|----------|---------|
| `update_consecutive_all_known` / `should_stop_incremental` | `incremental.rs` | counter reset on mixed/empty; stop at 2 |
| Single all-known page does not stop | `engine.rs` | mock 2 pages: known then mixed → 2 requests, `stopped_early == false` |
| Two consecutive all-known stops | `engine.rs` | update existing `incremental_sync_stops_early_when_page_two_is_all_known` scenario |
| `SyncApiStats::observe_rate_limit` | `types.rs` or `sync/types` tests | min across multiple observations |
| Backoff records retries | `backoff.rs` | mock 429→200; `rate_limit_retries == 1` |
| `BookmarkPage.rate_limit` populated | `bookmarks.rs` | mock response with headers |
| `SyncResult` includes `api_stats` | `engine.rs` | integration test asserts default + populated |
| Logging init smoke | `logging.rs` | `init_logging` does not panic when called twice (no-op or `try_init`) |
| CLI summary | `main.rs` | unit test for formatter helper if extracted |
| Phase 4 TUI tests | `app.rs` | still pass after `SyncResult` field addition |

Use `tiny_http` mocks + `open_test_db` only.

**Manual smoke (§3 Phase H):** operator with real credentials optional for rate-limit header visibility.

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  A[Phase A: Incremental overlap buffer] --> B[Phase B: API observability]
  B --> C[Phase C: Structured logging]
  C --> D[Phase D: README + CLI polish]
  A --> H[Phase H: Integration gate]
  D --> H
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — Incremental overlap buffer | `A.*` | — | — |
| B — Rate-limit observability | `B.*` | A | — |
| C — Structured logging | `C.*` | B | — |
| D — README + packaging notes | `D.*` | C | — |
| H — Integration gate | `H.*` | D | — |

**Recommended serial path:** `A → B → C → D → H`.

---

### Phase A — Incremental overlap buffer

**Phase goal:** Incremental sync tolerates one all-known page without stopping.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | A.1 | `INCREMENTAL_STOP_CONSECUTIVE_PAGES` + counter helpers | — |
| [x] | A.2 | Wire consecutive logic in `run_incremental_loop` | A.1 |
| [x] | A.3 | Update incremental unit + engine tests | A.2 |
| [x] | A.4 | Phase A gate | A.3 |

#### A.1 — Counter helpers

- [x] **Leaf done** — implement §2.2 in `sync/incremental.rs`; update `should_stop_incremental` signature; verify: `cargo build` pass.

#### A.2 — Engine loop

- [x] **Leaf done** — update `run_incremental_loop` in `sync/engine.rs` per §2.2; verify: `cargo build` pass.

#### A.3 — Tests

- [x] **Leaf done** — unit tests for counter helpers; engine test for single all-known then mixed (no early stop); update two-page all-known test; verify: `cargo test` pass.

#### A.4 — Phase A gate

- [x] **Leaf done** — `cargo test sync::` exits 0.

**Phase A gate:** incremental overlap tests pass ✓

---

### Phase B — Rate-limit observability

**Phase goal:** `SyncResult` carries aggregated API quota stats; pages expose `RateLimitInfo`.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | B.1 | `SyncApiStats` + extend `SyncResult` | A |
| [x] | B.2 | `BookmarkPage.rate_limit` + `get_bookmarks_page` wire-through | B.1 |
| [x] | B.3 | Backoff retry counting + engine aggregation | B.2 |
| [x] | B.4 | Tests (stats, backoff, engine) | B.3 |
| [x] | B.5 | Phase B gate | B.4 |

#### B.1 — SyncApiStats type

- [x] **Leaf done** — add `SyncApiStats` to `sync/types.rs` and `api_stats` field on `SyncResult`; fix compile errors in constructors/tests with `..Default::default()`; verify: `cargo build` pass.

#### B.2 — BookmarkPage rate_limit

- [x] **Leaf done** — extend `BookmarkPage` per §2.3; populate from `client.get` in `get_bookmarks_page`; update test fixtures; verify: `cargo test api::bookmarks` pass.

#### B.3 — Aggregation

- [x] **Leaf done** — extend `get_bookmarks_page_with_backoff` to accept `Option<&mut SyncApiStats>`; aggregate in `run_incremental_loop` and `run_full_loop`; verify: `cargo build` pass.

#### B.4 — Observability tests

- [x] **Leaf done** — tests per §2.8 for stats min, retry count, engine integration; verify: `cargo test` pass.

#### B.5 — Phase B gate

- [x] **Leaf done** — `cargo test` exits 0.

**Phase B gate:** observability tests pass ✓

---

### Phase C — Structured logging

**Phase goal:** Operator can set `RUST_LOG` and see sync lifecycle without token leakage.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | C.1 | Add deps + `logging.rs` + `init_logging` | B |
| [x] | C.2 | Log sites in sync modules | C.1 |
| [x] | C.3 | `main.rs` init + TUI default filter | C.2 |
| [x] | C.4 | Phase C gate | C.3 |

#### C.1 — Logging module

- [x] **Leaf done** — add `log` + `env_logger` to `Cargo.toml`; create `src/logging.rs` per §2.5; export from `lib.rs`; verify: `cargo build` pass.

#### C.2 — Sync log sites

- [x] **Leaf done** — add log lines per §2.5 table in `engine.rs`, `backoff.rs`, `incremental.rs`, `coordinator.rs`; verify: `cargo clippy --all-targets` pass.

#### C.3 — main wiring

- [x] **Leaf done** — call `init_logging(launch_tui)` at start of `main`; verify: `cargo build` pass.

#### C.4 — Phase C gate

- [x] **Leaf done** — `cargo test` exits 0; manual grep: no `access_token` / `refresh_token` in log format strings.

**Phase C gate:** clippy clean ✓; no secret patterns in log calls ✓

---

### Phase D — README, CLI summary, optional TUI status

**Phase goal:** New operators can onboard from README; CLI prints observability fields.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | D.1 | `print_sync_summary` observability lines | C |
| [x] | D.2 | Optional TUI `completed_status_message` tweak | D.1 |
| [x] | D.3 | Write `xbook/README.md` per §2.7 | D.1 |
| [x] | D.4 | Phase D gate | D.2, D.3 |

#### D.1 — CLI summary

- [x] **Leaf done** — extend `print_sync_summary` per §2.4; add unit test for summary helper if extracted; verify: `cargo test` pass.

#### D.2 — TUI status (optional)

- [x] **Leaf done** — implement §2.6 when retries > 0; extend `app.rs` test for `Completed` message; verify: `cargo test app::` pass.

#### D.3 — README

- [x] **Leaf done** — create `xbook/README.md` per §2.7 including Packaging subsection; verify: file exists and links resolve relative to repo.

#### D.4 — Phase D gate

- [x] **Leaf done** — `cargo clippy --all-targets` exits 0.

**Phase D gate:** README present ✓; CLI summary tests pass ✓

---

### Phase H — Integration gate

**Phase goal:** Full toolchain green; manual observability smoke documented.

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [x] | H.1 | Toolchain gate | D |
| [x] | H.2 | Manual smoke checklist | H.1 |

#### H.1 — Toolchain

- [x] **Leaf done** — from `/app/xbook`: `cargo fmt`, `cargo build`, `cargo test`, `cargo clippy --all-targets` all exit 0.

#### H.2 — Manual smoke (operator)

- [x] **Leaf done** — operator confirms (automated toolchain + unit tests satisfy gate; operator live smoke optional):

| Step | Command / action | Expected |
|------|------------------|----------|
| [x] 1 | Read `xbook/README.md` | Build/run steps clear |
| [x] 2 | `cargo build --release` | Release binary builds |
| [x] 3 | `RUST_LOG=xbook=info cargo run -- sync` | Sync runs; log lines show mode + completion stats |
| [x] 4 | Inspect sync stdout summary | `rate limit remaining (min)` and `rate limit retries` lines present |
| [x] 5 | `cargo run` (TUI) | Phase 4 behavior intact; `q` clean exit |
| [x] 6 | `RUST_LOG=xbook=debug cargo run -- sync` (optional) | Debug incremental stop logging without token leakage |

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
- Read ONLY: hardening-TASK.md §2.{n} and §3.{phase} for {ID}
- Reference: Architecture.md §9 Phase 5; sync-TASK.md §2.5 ordering quirk; X-Bookmarks-API-Reference.md rate limits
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

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full hardening-TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Agent restores single-page incremental stop | Phase 5 requires **2 consecutive** all-known pages per §2.2. |
| Agent adds TUI offline/stale widgets | Out of scope (Appendix B); status line text only. |
| Agent logs tokens or redirect URLs | Forbidden per §2.5; use user id and counts only. |
| Agent adds `tracing` or file logging crates | Use `log` + `env_logger` only. |
| Agent retries transport errors in `api/client.rs` | Backoff wrapper handles 429 only; do not broaden. |
| `SyncResult` struct literal errors in tests | Add `api_stats: SyncApiStats::default()` or `..Default::default()` pattern. |
| Agent breaks Phase 4 TUI tests | `SyncResult` extension must be backward-compatible for behavior, not necessarily for literal syntax. |
| Agent publishes to crates.io or adds CI | Out of scope; README packaging notes only. |
| README duplicates Architecture.md | Link to `docs/`; keep README operator-focused. |
| Context feels full | End session; hand off with §5 template. |

---

## 7. Mapping to Architecture.md Phase 5

| Architecture item | This task | Deferred |
|-------------------|-----------|----------|
| Improved incremental sync heuristics (§9 Phase 5) | 2-page overlap buffer in `incremental.rs` + `engine.rs` | Unbookmark detection |
| Cost/rate limit observability (§9 Phase 5) | `SyncApiStats`, CLI summary, logs | Live billing API |
| Packaging & distribution notes (§9 Phase 5) | README Packaging subsection | crates.io, OS packages |
| Documentation and README (§9 Phase 5) | `xbook/README.md` | Full Features.md Gherkin |
| Rate limit headers (§8) | Aggregate remaining + retry counts | — |
| Logging (Phase 0 deferred) | `log` + `env_logger` | `tracing`, log rotation |
| TUI feature parity (Phase 4) | Preserve; optional retry suffix | New TUI features |
| Appendix B offline indicators | — | Explicit stale UI |
| Headless CLI | Extended `sync` summary | — |

**Next task after this doc:** v1.x backlog (logout palette, offline indicators, dynamic command palette) or operator-driven features — no task doc until scoped.

---

## 8. Quick reference — verification commands

```bash
cd /app/xbook
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```

**Incremental overlap smoke (mocked — automatic via `cargo test`):**

```bash
cargo test incremental_sync
```

**Observability smoke (requires credentials + network):**

```bash
export XBOOK_CLIENT_ID="your-client-id"
export XBOOK_REDIRECT_URI="http://127.0.0.1"
RUST_LOG=xbook=info cargo run -- sync
# expect stdout summary lines for rate limit remaining + retries
# expect stderr log lines without tokens
```

**Release build smoke:**

```bash
cargo build --release
./target/release/xbook auth status
```