# XBook Roadmap (Post-MVP)

**Status**: Draft — awaiting prioritization  
**Date**: 2026-06-23  
**Baseline**: MVP complete per [`Architecture.md`](Architecture.md) Phases 0–5 and [Appendix B](Architecture.md#appendix-b-v1-minimal-viable-feature-set-confirmed) in-scope items. All implementation task docs are in [`tasks/complete/`](tasks/complete/).

**Related documents**:
- [`Architecture.md`](Architecture.md) — system design and original phase plan
- [`Features.md`](Features.md) — full Gherkin target behavior (post-MVP source of truth)
- [`xbook/README.md`](../xbook/README.md) — operator onboarding (shipped in Phase 5)

**How to use this document**: Each item has a stable ID (`R-###`) and an empty **Priority** field for you to fill in (e.g. P0 / P1 / P2, or numeric rank). Items are grouped by theme, not execution order. Dependencies are noted where obvious.

---

## Summary

| Theme | Count | IDs |
|-------|------:|-----|
| [A. Appendix B trimmed / deferred](#a-appendix-b-trimmed--deferred-v1x) | 8 | R-001 – R-008 |
| [B. Appendix B out of scope](#b-appendix-b-out-of-scope-v2) | 6 | R-101 – R-106 |
| [C. Hardening & sync follow-ups](#c-hardening--sync-follow-ups) | 6 | R-201 – R-206 |
| [D. Features.md Gherkin gaps](#d-featuresmd-gherkin-gaps) | 4 | R-301 – R-304 |
| [E. TUI / operator convenience](#e-tui--operator-convenience) | 2 | R-401 – R-402 |
| [F. Non-functional / release engineering](#f-non-functional--release-engineering) | 5 | R-501, R-504, R-506 – R-508 |
| [G. Completed (shipped)](#g-completed-shipped) | 3 | R-403, R-502, R-505 |

---

## A. Appendix B trimmed / deferred (v1.x)

Items explicitly **trimmed or deferred for v1** in Appendix B but intended for a future v1.x polish pass. These close the gap between the shipped MVP and the fuller [`Features.md`](Features.md) experience without requiring new backend primitives.

### R-001 — TUI logout command

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Architecture Appendix B (Credential lifecycle); Features.md “Logging Out” |
| **Description** | Add a discoverable **log out** action from the TUI (command palette or dedicated key). Clears stored credentials via `AuthService::logout` / `CredentialStore::clear`, returns to auth view. Cached bookmarks may remain visible per Features.md. |
| **Workaround today** | `xbook auth logout` (CLI) or manually delete the credentials file under the config dir (documented in README). |
| **Depends on** | R-003 (dynamic palette) *or* a minimal static palette entry + key binding |
| **Likely touch** | `app.rs`, `ui/views/*`, palette/help strings |

### R-002 — TUI re-authenticate command

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Architecture Appendix B; Features.md “User triggers re-authentication from the command palette” |
| **Description** | Explicit **re-authenticate** action: clear credentials (or invalidate session), show fresh authorization URL, return to auth flow without requiring app restart. Distinct from implicit re-auth on bootstrap failure. |
| **Workaround today** | `xbook auth logout` then `cargo run`, or delete credentials file; implicit re-auth when stored creds are rejected on launch. |
| **Depends on** | R-003 or minimal palette wiring |
| **Likely touch** | `app.rs`, `auth/service.rs`, auth view |

### R-003 — Dynamic / selectable command palette

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Architecture §9 Phase 4; Appendix B (Command Palette); Features.md “Command Palette and Tabbed User Interface” |
| **Description** | Replace static per-view help text with a **context-sensitive, selectable** command list (auth / list / detail). Commands include quit, sort, open detail, logout, re-auth, sync (if R-401), etc. Palette updates when view changes. |
| **Workaround today** | Static help region shows key bindings per view (Phase 4 minimal palette). |
| **Depends on** | — (enables R-001, R-002, R-401 cleanly) |
| **Likely touch** | `ui/` palette component (new or extended), `app.rs` input routing |

### R-004 — Offline / stale-data indicators

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Architecture Appendix B (Bookmark Synchronization); Features.md “Offline launch with cached bookmarks shows stale local data” |
| **Description** | Surface user-visible state when data may be stale: e.g. “showing cached bookmarks — sync unavailable” on offline launch, suppress “syncing” spinner when offline, optional last-sync timestamp in status line. |
| **Workaround today** | App shows last cached list silently; sync failure messages appear in status line from Phase 3.4. |
| **Depends on** | Network reachability detection (may be new) |
| **Likely touch** | `app.rs` status line, `sync/coordinator.rs` error classification |

### R-005 — Rich detail metadata (author, timestamp)

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Appendix B (Viewing Bookmark Contents — trimmed); Features.md “Bookmark content includes original post details” |
| **Description** | Show **author** and **timestamp** (and optionally handle) in tweet detail view when available from the data model / API fields already persisted. Full text remains primary. |
| **Workaround today** | Detail view shows bookmark text only. |
| **Depends on** | Verify `BookmarkRecord` / DB schema has or can store `author_id`, `created_at`; may need sync mapper extension if fields exist in API but are dropped |
| **Likely touch** | `persistence/`, `sync/mapper.rs`, `ui/views/tweet.rs` |

### R-006 — Granular auth error messages & recovery

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Appendix B (Authentication — collapsed errors); Features.md Authentication scenarios |
| **Description** | Distinguish user-facing errors: expired code, declined authorization, security validation failure, network/token-exchange failure — each with **specific copy** and recovery (e.g. “generate new URL”). Today many collapse to generic messages + `r` restart. |
| **Workaround today** | Generic actionable error + restart auth (`r`); `Error::user_message()` for TUI. |
| **Depends on** | — |
| **Likely touch** | `auth/pkce.rs`, `auth/token.rs`, `error.rs`, auth view status strings |

### R-007 — Auth palette commands during authentication

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Features.md “authentication-related commands are available in the command palette” |
| **Description** | Auth view palette lists actionable commands (restart auth, quit) rather than only static help. Subset of R-003 if palette is dynamic; can ship earlier as auth-specific static commands. |
| **Workaround today** | Static auth help text; `r` restart, `q` quit. |
| **Depends on** | R-003 (full solution) or standalone auth-only palette |
| **Likely touch** | `ui/views/auth.rs`, palette region |

### R-008 — Logout preserves cache semantics (Features.md)

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Features.md “Logout preserves cached bookmarks but prevents new sync without authentication” |
| **Description** | After logout, keep displaying cached bookmarks in list (if creds cleared but DB intact) while blocking background sync until re-auth. May overlap with R-001 behavior definition. |
| **Workaround today** | Logout via CLI clears creds; TUI bootstrap sends user to auth view (list not shown until re-auth). |
| **Depends on** | R-001 |
| **Likely touch** | `app.rs` bootstrap / post-logout view state |

---

## B. Appendix B out of scope (v2+)

Items listed under **“Out of Scope for v1”** in Appendix B. Larger efforts; not required by Draft-Description.md.

### R-101 — Bookmark mutations (unbookmark, etc.)

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Architecture §1 Non-Goals; Appendix B out of scope |
| **Description** | Write operations against X bookmarks API (remove bookmark, etc.). Read-only today. |
| **Workaround today** | Unbookmark on X.com; local cache updates on next sync (removed tweets may remain until unbookmark detection — see R-201). |

### R-102 — Folder management

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Architecture §1 (deferred) |
| **Description** | Organize bookmarks into folders / collections if X API supports applicable endpoints. |

### R-103 — Search, filter, FTS

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Architecture §1; Appendix B |
| **Description** | Full-text search and advanced filtering beyond `created_at` sort. Likely SQLite FTS5 + indexer. |

---

## C. Hardening & sync follow-ups

Deferred from Phase 5 ([`hardening-TASK.md`](tasks/complete/hardening-TASK.md)) or called out in Architecture §9 mapping.

### R-201 — Unbookmark / removed-tweet detection

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | hardening-TASK §7 mapping (incremental sync) |
| **Description** | Detect bookmarks removed on X since last sync; prune or mark stale rows in SQLite. Incremental overlap buffer (2-page) only stops early — it does not reconcile deletions. |
| **Workaround today** | Local DB may retain tweets user unbookmarked on X until manual DB maintenance or full re-sync strategy. |

### R-202 — `tracing` + structured spans (replace or augment `log`)

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | hardening-TASK out of scope; Architecture Phase 0 logging note |
| **Description** | Migrate or supplement `log` + `env_logger` with `tracing` for correlated spans across sync worker and API client. |
| **Workaround today** | `RUST_LOG=xbook=info` / `debug`; `Error::log_message()` redaction. |

### R-203 — Log rotation / file sink

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | hardening-TASK out of scope |
| **Description** | Optional log file with rotation (e.g. `flexi_logger` or `tracing-appender`) for long-running or daemonized use. |
| **Workaround today** | stderr only via `env_logger`. |

### R-204 — Live billing / quota API integration

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | hardening-TASK §7; X API pay-per-use model |
| **Description** | Surface live account billing or usage data (if X exposes suitable API) instead of static rate-limit header hints only. |
| **Workaround today** | `SyncApiStats` min remaining + retry count; static doc link when quota low. |

### R-205 — Account-switch DB purge

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | sync-TASK / Architecture implicit gap |
| **Description** | When authenticated `user_id` changes, purge or namespace local bookmarks so one account’s cache is not shown under another. |
| **Workaround today** | Single-account personal use; manual DB delete if switching accounts. |

### R-206 — `auth logout` without OAuth env vars

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Operator friction; [`xbook/README.md`](../xbook/README.md) env var requirements |
| **Description** | `xbook auth logout` should clear stored credentials **without** requiring `XBOOK_CLIENT_ID` or `XBOOK_REDIRECT_URI`. Logout only needs the credentials file path (XDG config dir resolution + `credentials.json`); it does not call the X API. Today `run_auth_logout` uses `auth_service()` → `Config::load()`, which fails when OAuth env vars are unset — forcing operators to export client credentials just to sign out, or to delete `~/.config/xbook/credentials.json` manually. |
| **Workaround today** | Set OAuth env vars before `xbook auth logout`, or manually delete the credentials file under the config dir. |
| **Depends on** | — |
| **Likely touch** | `main.rs` (`run_auth_logout`, possibly `run_auth_status`), `config.rs` (path-only resolution helper), `auth/service.rs` or `storage/` (logout via store without full `AuthService` bootstrap) |
| **Notes** | `auth status` has the same `Config::load()` coupling; consider the same path-only bootstrap for consistency, but scope this item to logout unless expanded deliberately. |

---

## D. Features.md Gherkin gaps

Scenarios in [`Features.md`](Features.md) not fully satisfied by Appendix B MVP (even after trimming). Useful when prioritizing **behavioral completeness** vs Appendix B items above.

### R-301 — Distinct auth failure scenarios (expired / declined / security)

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Features.md Authentication scenarios |
| **Description** | Map OAuth/token errors to distinct user messages and recovery paths. Overlaps R-006; tracked separately for Gherkin traceability. |

### R-302 — Offline stale messaging (Gherkin-explicit)

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Features.md “Offline launch with cached bookmarks shows stale local data” |
| **Description** | Exact copy: indicate bookmarks may not include recent changes. Subset of R-004. |

### R-303 — Command palette lists commands in auth state

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Features.md first-launch scenario |
| **Description** | “Authentication-related commands are available in the command palette.” Subset of R-007. |

### R-304 — Full Gherkin test suite / acceptance harness

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | hardening-TASK deferred “Full Features.md Gherkin” |
| **Description** | Executable acceptance tests or checklist derived from Features.md (not necessarily Cucumber — could be integration test matrix + manual operator script). |
| **Workaround today** | Per-phase `cargo test` + task-doc manual smoke gates. |

---

## E. TUI / operator convenience

Deferred from Phase 3.4 / 4 task docs; not in Appendix B but repeatedly noted as future work.

### R-401 — Manual “sync now” from TUI

| Field | Value |
|-------|-------|
| **Priority** | P1 |
| **Source** | [`tui-sync-TASK.md`](tasks/complete/tui-sync-TASK.md) out of scope |
| **Description** | Keyboard shortcut or palette command to queue `SyncCommand::Run { force_full: false }` on demand. **Primary in-app sync path** now that R-403 ships manual-only default (launch/post-auth sync is opt-in via `XBOOK_SYNC_ON_STARTUP`). |
| **Workaround today** | `xbook sync` in another terminal; or `XBOOK_SYNC_ON_STARTUP=true` to restore automatic background sync. |

### R-402 — Force full sync from TUI

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | [`tui-sync-TASK.md`](tasks/complete/tui-sync-TASK.md); [`tui-detail-TASK.md`](tasks/complete/tui-detail-TASK.md) |
| **Description** | Expose `SyncCommand::Run { force_full: true }` from TUI (palette or modifier+key). |
| **Workaround today** | `xbook sync --full` (CLI). |

---

## F. Non-functional / release engineering

Optional work to **ship, maintain, and document** the MVP — no new user-facing features.

### R-501 — Version tag & release checklist

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Post-MVP discussion |
| **Description** | Align `Cargo.toml` version with git tag (e.g. `0.1.0` / `1.0.0`); short `RELEASE.md` or README section: build, test, smoke, tag, artifacts. |
| **Workaround today** | `version = "0.1.0"` in crate; no tagged release. |

### R-504 — Task doc hygiene in `tasks/complete/`

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Repo state (e.g. `credentials-TASK.md` top-level checkboxes still `[ ]`) |
| **Description** | Audit completed task docs; mark global success criteria `[x]` where implementation satisfied them; ensure cross-links point to `complete/` paths. |
| **Workaround today** | Implementation is done; docs are partially stale. |

### R-506 — `Features.md` ↔ implementation traceability matrix

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Appendix B relation to Features.md |
| **Description** | Table mapping each Gherkin scenario to status: MVP / deferred (roadmap ID) / N/A. Aids prioritization and prevents rediscovery. |
| **Depends on** | R-304 (optional) |

### R-507 — CHANGELOG.md

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Release engineering |
| **Description** | Keep a user-facing changelog from v1.0.0 onward (Keep a Changelog format). MVP history can be a single “Initial release” entry referencing Phases 0–5. |

### R-508 — License & contribution files

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | R-503 / open-source readiness |
| **Description** | Add `LICENSE` (if not present), optional `CONTRIBUTING.md` if accepting external PRs. Required for crates.io and public repos. |

---

## G. Completed (shipped)

Items moved here when implementation and task-doc sign-off are done. Task docs live in [`tasks/complete/`](tasks/complete/).

### R-403 — Manual-only sync by default (no startup sync) ✓

| Field | Value |
|-------|-------|
| **Priority** | P0 (done) |
| **Shipped** | 2026-07-07 |
| **Task doc** | [`manual-sync-default-TASK.md`](tasks/complete/manual-sync-default-TASK.md) |
| **Summary** | TUI default is manual-only: cached bookmarks on launch/post-auth; no background sync unless `XBOOK_SYNC_ON_STARTUP=true`/`1`. Opt-in restores pre-R-403 autostart. Empty-list status hints `xbook sync`. |
| **Follow-up** | R-401 (TUI manual sync) recommended so operators need not use CLI while in the app. |

### R-505 — Architecture.md pointer to this roadmap ✓

| Field | Value |
|-------|-------|
| **Priority** | P0 (done) |
| **Shipped** | _prior to R-403_ |
| **Summary** | `Architecture.md` header, §9, §11, and Appendix B link to this roadmap. |

### R-502 — CI pipeline (fmt, test, clippy) ✓

| Field | Value |
|-------|-------|
| **Priority** | P0 (done) |
| **Shipped** | 2026-07-09 |
| **Summary** | GitHub Actions workflow (`.github/workflows/ci.yml`): `cargo fmt --check`, `clippy --all-targets --locked`, `test --locked` on push/PR. Standard `ubuntu-latest` only, path-filtered, cargo cache — GitHub Free–compliant. Root `rust-toolchain.toml` pins stable + rustfmt/clippy. |

---

## Prioritization worksheet

- P0 is high priority

Copy this table and fill **Priority** / **Target** when ready:

| ID | Title | Priority | Target | Notes |
|----|-------|----------|--------|-------|
| R-001 | TUI logout | P3 | | |
| R-002 | TUI re-auth | P3 | | |
| R-003 | Dynamic command palette | P3 | | |
| R-004 | Offline / stale indicators | P3 | | |
| R-005 | Detail metadata | P1 | | |
| R-006 | Granular auth errors | P3 | | |
| R-007 | Auth palette commands | P3 | | |
| R-008 | Logout + cached list | P3 | | |
| R-101 | Bookmark mutations | P2 | | |
| R-102 | Folder management | P2 | | |
| R-103 | Search / FTS | P1 | | |
| R-201 | Unbookmark detection | P3 | | |
| R-202 | tracing migration | P2 | | |
| R-203 | Log rotation | P2 | | |
| R-204 | Live billing API | P1 | | |
| R-205 | Account-switch purge | P3 | | |
| R-206 | `auth logout` without OAuth env | | | |
| R-301 | Auth Gherkin scenarios | P3 | | |
| R-302 | Offline Gherkin copy | P3 | | |
| R-303 | Auth palette Gherkin | P3 | | |
| R-304 | Gherkin acceptance harness | P1 | | |
| R-401 | Manual sync (TUI) | P1 | | |
| R-402 | Force full sync (TUI) | P2 | | |
| R-403 | Manual-only sync by default | P0 | done | [`manual-sync-default-TASK.md`](tasks/complete/manual-sync-default-TASK.md) |
| R-501 | Version tag & release | P0 | | |
| R-502 | CI pipeline | P0 | done | `.github/workflows/ci.yml`, `rust-toolchain.toml` |
| R-504 | Task doc hygiene | P0 | | |
| R-505 | Architecture roadmap link | P0 | done | Linked in Architecture.md header, §9, §11, Appendix B |
| R-506 | Features traceability matrix | P1 | | |
| R-507 | CHANGELOG | P0 | | |
| R-508 | License / contributing | P1 | | |

**Open P0 (release engineering):** R-501, R-504, R-507 — no sub-rank; pick by release goals (version tag often precedes changelog).

**Recommended next feature (P1):** **R-401** — TUI manual sync; primary in-app refresh path after R-403 manual-only default.

---

## Document maintenance

- When an item ships, move it to a **Completed** subsection with commit/task-doc reference, or strike through and link to the completing task doc in `tasks/complete/`.
- When scoping implementation, spawn a new `docs/tasks/<name>-TASK.md` from the [task breakdown template](tasks/complete/hardening-TASK.md) (§4 agent prompt / §5 handoff patterns).
- Appendix B remains the authority for what **was** MVP; this roadmap is the authority for what **is next** until you reprioritize.

---

*End of roadmap. Edit priorities in the worksheet above or inline per item.*
