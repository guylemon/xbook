# XBook Roadmap (Post-MVP)

**Status**: Draft — awaiting prioritization  
**Date**: 2026-06-23  
**Baseline**: MVP complete per [`Architecture.md`](Architecture.md) Phases 0–5 and [Appendix B](Architecture.md#appendix-b-v1-minimal-viable-feature-set-confirmed) in-scope items. All implementation task docs are in [`tasks/complete/`](tasks/complete/).

**Related documents**:
- [`Architecture.md`](Architecture.md) — system design and original phase plan
- [`Features.md`](Features.md) — full Gherkin target behavior (post-MVP source of truth)
- [`Draft-Description.md`](Draft-Description.md) — original product sketch
- [`xbook/README.md`](../xbook/README.md) — operator onboarding (shipped in Phase 5)

**How to use this document**: Each item has a stable ID (`R-###`) and an empty **Priority** field for you to fill in (e.g. P0 / P1 / P2, or numeric rank). Items are grouped by theme, not execution order. Dependencies are noted where obvious.

---

## Summary

| Theme | Count | IDs |
|-------|------:|-----|
| [A. Appendix B trimmed / deferred](#a-appendix-b-trimmed--deferred-v1x) | 8 | R-001 – R-008 |
| [B. Appendix B out of scope](#b-appendix-b-out-of-scope-v2) | 6 | R-101 – R-106 |
| [C. Hardening & sync follow-ups](#c-hardening--sync-follow-ups) | 5 | R-201 – R-205 |
| [D. Features.md Gherkin gaps](#d-featuresmd-gherkin-gaps) | 4 | R-301 – R-304 |
| [E. TUI / operator convenience](#e-tui--operator-convenience) | 2 | R-401 – R-402 |
| [F. Non-functional / release engineering](#f-non-functional--release-engineering) | 8 | R-501 – R-508 |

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

### R-104 — Multi-account support

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Appendix B out of scope |
| **Description** | Switch between multiple X accounts; per-account DB namespaces or `user_id` partitioning; account picker in TUI. |

### R-105 — Production distribution packages

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Appendix B; hardening-TASK Phase 5 deferred |
| **Description** | Publish to **crates.io**, `.deb` / RPM, Flatpak, Homebrew formula, etc. README Packaging section covers local `cargo build --release` only. |
| **Workaround today** | `cargo install --path .` or copy `target/release/xbook`. |

### R-106 — Public / multi-user distribution model

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Architecture §1 Non-Goals |
| **Description** | Broader distribution, multi-user concerns, hardened security bar beyond personal-tool threat model. |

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
| **Priority** | _unset_ |
| **Source** | [`tui-sync-TASK.md`](tasks/complete/tui-sync-TASK.md) out of scope |
| **Description** | Keyboard shortcut or palette command to queue `SyncCommand::Run { force_full: false }` on demand (in addition to launch/post-auth automatic sync). |
| **Workaround today** | `xbook sync` in another terminal; relaunch TUI. |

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

### R-502 — CI pipeline (fmt, test, clippy)

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Appendix B out of scope; common pre-share step |
| **Description** | GitHub Actions / GitLab CI running `cargo fmt --check`, `cargo test`, `cargo clippy --all-targets` on push/PR. |
| **Workaround today** | Manual toolchain gate (Phase H). |

### R-503 — crates.io publish

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | hardening-TASK; Appendix B |
| **Description** | Publish `xbook` crate for `cargo install xbook`. Requires metadata polish, license file, README crates.io blurb, API key. Sub-item of R-105. |

### R-504 — Task doc hygiene in `tasks/complete/`

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Repo state (e.g. `credentials-TASK.md` top-level checkboxes still `[ ]`) |
| **Description** | Audit completed task docs; mark global success criteria `[x]` where implementation satisfied them; ensure cross-links point to `complete/` paths. |
| **Workaround today** | Implementation is done; docs are partially stale. |

### R-505 — Architecture.md pointer to this roadmap

| Field | Value |
|-------|-------|
| **Priority** | _unset_ |
| **Source** | Documentation consistency |
| **Description** | Add “Post-MVP roadmap” link under §11 or Appendix B in Architecture.md. |
| **Depends on** | This document (done) |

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

## Suggested dependency graph (optional)

```mermaid
flowchart TD
  R003[R-003 Dynamic palette]
  R001[R-001 TUI logout]
  R002[R-002 TUI re-auth]
  R007[R-007 Auth palette commands]
  R401[R-401 Manual sync]
  R402[R-402 Force full sync]
  R004[R-004 Stale indicators]
  R005[R-005 Detail metadata]
  R502[R-502 CI]
  R501[R-501 Version tag]
  R503[R-503 crates.io]

  R003 --> R001
  R003 --> R002
  R003 --> R401
  R003 --> R402
  R007 --> R003
  R001 --> R008
  R004 --> R302
  R006 --> R301
  R502 --> R501
  R501 --> R503
```

---

## Prioritization worksheet

Copy this table and fill **Priority** / **Target** when ready:

| ID | Title | Priority | Target | Notes |
|----|-------|----------|--------|-------|
| R-001 | TUI logout | | | |
| R-002 | TUI re-auth | | | |
| R-003 | Dynamic command palette | | | |
| R-004 | Offline / stale indicators | | | |
| R-005 | Detail metadata | | | |
| R-006 | Granular auth errors | | | |
| R-007 | Auth palette commands | | | |
| R-008 | Logout + cached list | | | |
| R-101 | Bookmark mutations | | | |
| R-102 | Folder management | | | |
| R-103 | Search / FTS | | | |
| R-104 | Multi-account | | | |
| R-105 | OS packages | | | |
| R-106 | Public distribution | | | |
| R-201 | Unbookmark detection | | | |
| R-202 | tracing migration | | | |
| R-203 | Log rotation | | | |
| R-204 | Live billing API | | | |
| R-205 | Account-switch purge | | | |
| R-301 | Auth Gherkin scenarios | | | |
| R-302 | Offline Gherkin copy | | | |
| R-303 | Auth palette Gherkin | | | |
| R-304 | Gherkin acceptance harness | | | |
| R-401 | Manual sync (TUI) | | | |
| R-402 | Force full sync (TUI) | | | |
| R-501 | Version tag & release | | | |
| R-502 | CI pipeline | | | |
| R-503 | crates.io publish | | | |
| R-504 | Task doc hygiene | | | |
| R-505 | Architecture roadmap link | | | |
| R-506 | Features traceability matrix | | | |
| R-507 | CHANGELOG | | | |
| R-508 | License / contributing | | | |

---

## Document maintenance

- When an item ships, move it to a **Completed** subsection with commit/task-doc reference, or strike through and link to the completing task doc in `tasks/complete/`.
- When scoping implementation, spawn a new `docs/tasks/<name>-TASK.md` from the [task breakdown template](tasks/complete/hardening-TASK.md) (§4 agent prompt / §5 handoff patterns).
- Appendix B remains the authority for what **was** MVP; this roadmap is the authority for what **is next** until you reprioritize.

---

*End of roadmap. Edit priorities in the worksheet above or inline per item.*