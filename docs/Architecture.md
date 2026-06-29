# XBook Architecture

**Status**: Accepted for MVP scope; sync default updated post-MVP per [`Roadmap.md`](Roadmap.md) **R-403**
**Date**: 2026-06 (sync policy: 2026-07)  
**Audience**: Development team (initially solo)  
**Related Documents**:
- `Draft-Description.md`
- `Features.md` (Gherkin specifications)
- `Roadmap.md` (post-MVP priorities, including R-403 sync policy)
- `X-API-Onboarding-Guide.md`
- `X-Bookmarks-API-Reference.md`

---

## 1. Introduction & Goals

XBook is a personal Rust terminal application for viewing and managing X (Twitter) bookmarks offline-first. It authenticates via OAuth 2.0 Authorization Code Flow with PKCE (terminal-friendly redirect URL paste method), fetches bookmarks via the X API v2, persists them locally in SQLite, and provides a keyboard-driven TUI for browsing.

**Primary Goals** (from Draft-Description and Features.md):
- Retrieve and display the user's private bookmarks.
- Work offline with previously cached data.
- Maintain authentication across runs with minimal friction (refresh tokens, re-auth when needed).
- Deliver a clean, discoverable keyboard-centric UI (list + detail views, command palette, j/k navigation, sorting).

**Non-Goals** (current):
- Public distribution or multi-user support.
- Bookmark creation/deletion (read-only for now).
- Folder management (deferred).
- Advanced search or full-text indexing (future consideration).

---

## 2. Constraints & Tradeoffs

| Constraint | Implication |
|------------|-------------|
| Language: Rust | Strong typing and safety are assets for credential and API handling. |
| HTTP: `ureq` (blocking) | No mandatory async runtime. Network calls must be isolated from the UI thread. |
| Persistence: `rusqlite` | Lightweight, no ORM. Migrations and queries are explicit. |
| Terminal-only OAuth | Must implement full PKCE flow with manual redirect URL pasting. No localhost callback server. |
| Personal tool only | Lower security bar than a distributed app, but token hygiene and least-privilege scopes remain important. |
| X API characteristics | No `bookmarked_at` timestamp returned. Results ordered by bookmark recency (newest first). Pay-per-use + rate limits apply. |
| Offline-first | Local DB is the source of truth for the UI. Network sync is best-effort. |
| Sync policy (R-403) | **Default:** TUI does **not** auto-sync on launch or after auth — show cached bookmarks immediately; operator fetches updates on demand (`xbook sync` CLI, or TUI command per R-401). **Opt-in:** `XBOOK_SYNC_ON_STARTUP=true` restores automatic background sync at launch and post-auth. Rationale: API calls incur cost; browsing cached data is the primary use case. |

**Key Tradeoff**: Simplicity vs. responsiveness. We accept a small amount of blocking risk for network calls in early phases in exchange for dramatically simpler code. A worker-thread + channel pattern will be introduced early to protect the TUI loop.

---

## 3. High-Level Architecture

```
┌─────────────────────────────────────────────────────────────────┐
│                        TUI Layer (ratatui)                      │
│  • Tabbed/region layout (Main content + Command palette)        │
│  • Views: Auth, Bookmark List, Tweet Detail                     │
│  • Components: CommandPalette, StatusBar, etc. TODO enumerate   │
│  • Keyboard input translation → Commands                        │
└─────────────────────────────────┬───────────────────────────────┘
                                  │ Commands / Events (std::sync::mpsc)
┌─────────────────────────────────▼───────────────────────────────┐
│                   Application Core / Orchestrator               │
│  • AppState (auth status, current view, selection, sort mode)   │
│  • Command dispatcher / reducer                                   │
│  • Coordinates on-demand background sync with UI updates        │
└───────────────────┬───────────────────────────┬─────────────────┘
                    │                           │
            ┌───────▼────────┐          ┌───────▼─────────────────┐
            │   Auth Module  │          │   Sync / API Client     │
            │   • PKCE flow  │          │   (ureq)                  │
            │   • Token mgmt │          │   • Pagination            │
            │   • Refresh    │          │   • Rate limit handling   │
            │   • Re-auth    │          │   • Incremental sync      │
            └───────┬────────┘          └───────┬───────────────────┘
                    │                           │
            ┌───────▼────────┐          ┌───────▼───────────────────┐
            │ Credential     │          │   Persistence Layer       │
            │ Storage        │          │   (rusqlite)              │
            │ (secure file)  │          │   • Bookmarks + users     │
            └────────────────┘          │   • Sync metadata         │
                                        │   • Schema/migrations     │
                                        └───────────────────────────┘
```

**Communication**:
- UI thread owns the ratatui event loop.
- A small number of worker threads (or a dedicated sync thread) own the `ureq` client and perform DB writes.
- Communication via `std::sync::mpsc` channels (commands down, events up). We deliberately use the standard library instead of a third-party channel crate.
- The orchestrator is the single source of truth for high-level state.

---

## 4. Recommended Project Structure

```
xbook/
├── Cargo.toml
├── src/
│   ├── main.rs
│   ├── app.rs                 # App struct, run loop, top-level state machine
│   ├── error.rs               # Unified Error enum (std::error)
│   ├── config.rs              # Paths, constants, env var handling (incl. sync policy)
│   │
│   ├── domain/                # Core business types (no I/O)
│   │   ├── bookmark.rs
│   │   ├── user.rs
│   │   └── sync.rs            # SyncResult, SyncStatus, etc.
│   │
│   ├── auth/                  # Authentication & credential lifecycle
│   │   ├── pkce.rs            # Code verifier/challenge generation, URL builder
│   │   ├── token.rs           # TokenResponse, StoredCredentials, expiry logic
│   │   └── service.rs         # High-level flows: start_auth, complete_auth, refresh, logout
│   │
│   ├── api/                   # X API client (thin HTTP + domain mapping)
│   │   ├── client.rs          # UreqClient wrapper, request builder, error mapping
│   │   ├── bookmarks.rs       # get_bookmarks(user_id, pagination, fields) → Page
│   │   ├── users.rs           # get_me(), get_user(...)
│   │   └── rate_limit.rs      # RateLimitInfo + backoff policy
│   │
│   ├── persistence/           # SQLite access (all SQL lives here or in migrations)
│   │   ├── db.rs              # Connection pool (or single connection), migration runner
│   │   ├── bookmarks.rs       # insert_bookmarks, list_bookmarks, get_by_id, ...
│   │   ├── users.rs
│   │   ├── sync_state.rs
│   │   └── schema.rs          # Or SQL files under /migrations
│   │
│   ├── storage/               # Higher-level storage abstractions
│   │   └── credentials.rs     # CredentialStore trait + secure file implementation (JSON)
│   │
│   ├── sync/                  # Orchestrates API calls + persistence
│   │   ├── coordinator.rs     # SyncCoordinator (runs on background thread)
│   │   └── incremental.rs     # Logic for deciding what to fetch next
│   │
│   ├── ui/
│   │   ├── tui.rs             # ratatui initialization, event loop, channel setup
│   │   ├── layout.rs          # Top-level layout calculations
│   │   ├── views/
│   │   │   ├── auth.rs        # Shows authorization URL + redirect prompt
│   │   │   ├── list.rs        # Bookmark list with selection + sort
│   │   │   └── tweet.rs       # Detail view with scrolling
│   │   ├── components/
│   │   │   └── command_palette.rs
│   │   └── theme.rs           # Colors, styles (simple for v1)
│   │
│   └── util/
│       └── time.rs            # Date formatting helpers, etc.
│
├── migrations/
│   ├── 0001_initial.sql
│   └── ...
├── README.md
└── docs/                      # Existing requirement documents
```

**Principles**:
- Keep I/O at the edges (`api/`, `persistence/`, `storage/`).
- Domain types are plain data with minimal behavior.
- One binary. No workspace crates until clear need arises.

---

## 5. Key Technical Decisions

### 5.1 TUI Framework
**ratatui** (with crossterm backend).

- Best maintained, rich widget and layout system.
- Excellent support for the required interaction model (list navigation, scrolling content, command palette).
- Avoids the need to write low-level terminal handling.

### 5.2 HTTP & Concurrency
- `ureq` as specified (blocking).
- Introduce a **worker thread + channel** pattern early (even in Phase 1) so the TUI never performs HTTP directly.
- Channels: `std::sync::mpsc` (`Command` sent UI → Sync, `Event` sent Sync → UI).
- We use the standard library `std::sync::mpsc` (no third-party channel crates such as `crossbeam-channel`). It is sufficient for our needs and keeps the dependency footprint minimal.

**Alternative considered**: Adding Tokio + async `reqwest`. Rejected for now to honor the `ureq` constraint and keep cognitive load low.

### 5.3 Authentication
- Full manual PKCE implementation (no oauth2 crate dependency initially, unless maintenance burden justifies it).
- Required scopes (minimum): `bookmark.read`.
- Recommended: `users.read`, `tweet.read`, `offline.access`.
- Token storage: A JSON file at `~/.config/xbook/credentials.json` (0600 permissions). Config directory paths are resolved using only the standard library (`std::env` reading `HOME` / `XDG_CONFIG_HOME` etc. with conventional fallbacks); no `directories` (or similar) crate. A `CredentialStore` trait abstracts the storage (file implementation).
- Refresh logic: Proactive (check `expires_at` on startup and before API calls) + reactive (on 401).

Config directory resolution (for credentials and similar) is implemented directly with `std::env` (honoring `XDG_CONFIG_HOME` on Unix, with `~/.config/<app>` fallback). This keeps the dependency footprint minimal for a personal tool; the `config.rs` module owns the logic.

### 5.4 Persistence
- `rusqlite` with explicit migrations (simple version table + sequential `.sql` files or embedded strings).
- No ORM. Queries are small and reviewable.
- Store both raw API response shapes (for debugging) and normalized domain shapes.
- Sorting uses the `created_at` field on Tweet objects returned by the bookmarks endpoint (requested via `tweet.fields=created_at`). No local timestamp approximation is used for ordering.

### 5.5 Error Handling
- Single `Error` enum implementing `std::error::Error` (manual `impl` using only the standard library).
- Categories: `Auth`, `Api`, `Database`, `Ui`, `Config`.
- UI layer translates errors into user-facing messages that match the Gherkin scenarios.

### 5.6 Sync trigger policy (R-403)

The sync engine and `SyncCoordinator` remain available for background execution, but **when** sync runs is operator-controlled by default:

| Trigger | Default (R-403) | `XBOOK_SYNC_ON_STARTUP=true` |
|---------|-----------------|------------------------------|
| TUI launch with valid creds | Show cached list only | Queue incremental background sync after list loads |
| Post-auth transition to List | Show cached list only (may be empty on first auth) | Queue initial/incremental background sync |
| `xbook sync` / `xbook sync --full` (CLI) | Always available | Always available |
| TUI manual sync (R-401 / R-402) | Recommended once implemented | Same |

**First-time auth:** With manual-only default, the list may be empty until the operator runs `xbook sync` (or enables startup sync). The auth flow still fetches `users/me` for user identity; it does **not** imply a bookmark fetch.

**Implementation note:** `Config` reads `XBOOK_SYNC_ON_STARTUP` at load time; unset or any value other than `true`/`1` means manual-only. Document in `README.md`.

---

## 6. Data Model (Initial Sketch)

### Core Tables

```sql
-- Users (authors)
CREATE TABLE users (
    id TEXT PRIMARY KEY,
    username TEXT,
    name TEXT,
    profile_image_url TEXT,
    fetched_at TEXT
);

-- Bookmarks (the central entity)
CREATE TABLE bookmarks (
    tweet_id TEXT PRIMARY KEY,
    text TEXT NOT NULL,
    author_id TEXT NOT NULL REFERENCES users(id),
    created_at TEXT,                    -- Tweet creation timestamp (`created_at` field on Tweet objects from the /bookmarks response); used for user-facing sort
    lang TEXT,
    public_metrics TEXT,                -- JSON blob (retweet_count, etc.)
    referenced_tweets TEXT,             -- JSON array of {type, id}
    entities TEXT,                      -- Hashtags, mentions, urls, etc.
    raw_json TEXT                       -- Original API payload for debugging
);

-- Sync / operational state
CREATE TABLE sync_state (
    key TEXT PRIMARY KEY,
    value TEXT
);
```

**Notes**:
- The `created_at` column is populated from the `created_at` field on the Tweet objects returned in the `data` array of the `GET /2/users/{id}/bookmarks` endpoint (when `tweet.fields=created_at` is included). This is the source of truth for the user-facing ascending/descending sort.
- `raw_json` is cheap insurance during early development.
- Consider a simple full-text search virtual table (`FTS5`) later if search becomes important.

---

## 7. Major Flows

### 7.1 Authentication Flow (matches Features.md scenarios)
1. No valid credentials → Show Auth view with generated authorization URL.
2. User opens URL in browser, authorizes, copies redirect URL.
3. Paste → parse & validate (state, code present, not expired).
4. Exchange code + verifier for tokens.
5. On success: store credentials, fetch `users/me` to learn user ID, transition to List view (load cached bookmarks from DB — may be empty on first auth). Queue background bookmark sync **only** when `XBOOK_SYNC_ON_STARTUP=true`; otherwise operator runs `xbook sync` or a TUI sync command (R-401).
6. Error paths: malformed URL, expired code, access denied, network failure during exchange → surface specific messages + offer "generate new URL".

### 7.2 Startup & Sync Flow
1. Load credentials from storage.
2. If none → enter Auth flow.
3. If present but expired → attempt refresh. On refresh failure → force re-auth.
4. If valid → load cached bookmarks from DB immediately (show list).
5. **Default (R-403):** Do **not** fetch bookmarks automatically. Operator updates data via `xbook sync` (CLI) or TUI manual sync (R-401 / R-402). **Opt-in:** When `XBOOK_SYNC_ON_STARTUP=true`, queue incremental background sync after step 4 (and after post-auth per §7.1 step 5).
6. **When sync runs** (operator-triggered or opt-in startup): fetch new bookmarks (incremental or full as needed) on the background worker; on network failure remain on cached data and surface a status-line message (explicit offline/stale indicators deferred per Appendix B).
7. **When sync completes successfully:** merge results — insert only new/updated bookmarks, update `sync_state`.

### 7.3 User Interaction Flow (List ↔ Detail)
- List view: j/k (or arrows) move selection; Enter opens detail; command palette for sort, sync (R-401), re-auth, logout, etc.
- Detail view: j/k scroll content; Esc returns to list (preserving selection).
- Command palette is context-sensitive (different commands available in Auth vs List vs Detail).

---

## 8. Error Handling & Resilience

- **Network / API errors**: Surface actionable messages. Respect rate limit headers. Implement exponential backoff with jitter for retries.
- **Auth errors**: Clear distinction between "token expired (refreshable)", "invalid/revoked (re-auth required)", and "user declined".
- **Partial data**: Never leave the UI in a broken state. Prefer showing stale-but-usable data over crashing or showing empty screens.
- **DB errors**: Treat as fatal for the current operation but attempt to keep the app running (e.g., sync fails but list still shows previous data).

---

## 9. Implementation Roadmap (Recommended Phases)

**Phase 0 – Project Foundations**
- Cargo project, error type, config paths, logging.
- SQLite connection + simple migration runner.
- Credential storage (secure file under config dir).

**Phase 1 – Authentication Core (headless testable)**
- PKCE code generation + authorization URL.
- Redirect URL parsing + validation.
- Token exchange and refresh.
- Re-auth and logout commands (via simple CLI entry points or a minimal REPL).

**Phase 2 – API Client + Sync Engine**
- `ureq` client with rate limit handling.
- `GET /2/users/me` and bookmark pagination.
- Full initial sync + basic incremental logic.
- Write path to database.
- SyncCoordinator using `std::sync::mpsc` channels.

**Phase 3 – Basic TUI**
- ratatui skeleton + event loop.
- Auth view (URL + paste prompt).
- Read-only bookmark list with j/k navigation.
- Background sync integration (`SyncCoordinator` + channels); list loads from cache immediately; fetch on demand by default (R-403), opt-in startup sync via `XBOOK_SYNC_ON_STARTUP`.

**Phase 4 – Feature Parity (v1 target)**
- Tweet detail view + internal scrolling.
- Command palette *region* (for v1 a minimal help/key-bindings area is sufficient; full contextual/selectable deferred).
- Sort asc/desc by post creation date (`created_at` from the API response) via keyboard shortcut.
- Offline startup behavior (cached data on launch; explicit stale indicators deferred per Appendix B).
- Logout + re-auth from palette (deferred per Appendix B; implicit re-auth on bad creds is in scope).
- Core auth flows + basic error handling (full per-scenario Gherkin error messaging and distinct recoveries relaxed per Appendix B).

**Phase 5 – Hardening & Polish**
- Improved incremental sync heuristics.
- Cost/rate limit observability.
- Packaging & distribution notes (optional).
- Documentation and README.

**Post-MVP (see [`Roadmap.md`](Roadmap.md))**
- **R-403** — Manual-only sync by default; `XBOOK_SYNC_ON_STARTUP` opt-in (architecture updated in §5.6, §7).
- **R-401 / R-402** — Discoverable TUI sync commands (recommended companion to R-403).
- Appendix B trimmed items, Gherkin gaps, release engineering — per roadmap worksheet.

---

## 10. Risks & Open Questions

1. **Exact scope set for v1**: Resolved — see **Appendix B: v1 Minimal Viable Feature Set (Confirmed)**. The appendix defines the trimmed-for-minimal scope that takes precedence over the full Gherkin scenarios in `Features.md` for v1 completion.

---

## 11. Recommendations & Next Steps

MVP (Phases 0–5) is complete. Post-MVP work is tracked in [`Roadmap.md`](Roadmap.md).

1. **Implement R-403** — Change TUI default to manual-only sync; add `XBOOK_SYNC_ON_STARTUP` to `config.rs`; update `README.md` operator notes.
2. **Implement R-401** — TUI manual sync command so operators need not leave the app or use CLI.
3. **Prioritize** remaining roadmap items via the worksheet in `Roadmap.md` (P0/P1/P2).

---

## Appendix A: Proposed Initial `Cargo.toml` Dependencies (Illustrative)

```toml
[package]
name = "xbook"
version = "0.1.0"
edition = "2021"

[dependencies]
# Core
serde = { version = "1", features = ["derive"] }
serde_json = "1"
chrono = { version = "0.4", features = ["serde"] }

# HTTP
ureq = { version = "2", features = ["json"] }

# Persistence
rusqlite = { version = "0.31", features = ["bundled", "chrono"] }

# TUI
ratatui = "0.26"
crossterm = "0.28"

# Utilities
url = "2"
base64 = "0.22"
sha2 = "0.10"
rand = "0.8"

[dev-dependencies]
# testing utilities as needed
```

**Note**: Exact versions should be reviewed at implementation time. Prefer well-maintained crates with recent releases.

---

## Appendix B: v1 Minimal Viable Feature Set (Confirmed)

**Rationale**: The full set of behaviors in `Features.md` describes the complete intended experience. For an initial v1 focused on delivering core personal utility as quickly as possible, the following is the agreed minimal viable feature set. Items trimmed here may be added in v1.x or v2.

### Core Value Delivered in v1
A solo user can:
- Authenticate their X account (using the terminal-friendly OAuth PKCE redirect-paste method).
- On subsequent launches, see their bookmarked posts in a keyboard-navigable terminal UI.
- Browse previously seen bookmarks immediately (offline or not), with new bookmarks from X incorporated when the operator chooses to sync (CLI or TUI; opt-in automatic sync via `XBOOK_SYNC_ON_STARTUP`).
- Open individual bookmarks to read full text.
- Use the documented keyboard controls from Draft-Description.md for navigation and viewing.
- Have their credentials persisted securely across runs, with refresh where possible.

### In Scope for v1 (Trimmed for Minimalism)

**Authentication (core flow only)**
- First-launch: no creds → display auth instructions + unique authorization URL + prompt for redirect URL paste.
- Paste valid redirect URL → complete auth, store credentials, proceed to bookmark list.
- Basic error on obviously bad paste (re-prompt / option to restart auth).
- On launch with stored creds: use them (refresh transparently if access token expired and refresh token present). On unrecoverable auth failure, surface that re-auth is needed and show fresh URL.
- No requirement to implement every distinct error message or recovery option from the "Authentication" Gherkin scenarios (e.g., specific "expired code", "declined", "security validation" distinctions can be collapsed to a generic actionable error + restart option).

**Credential lifecycle (implicit only)**
- Automatic refresh on startup/expiry.
- Re-auth triggered automatically when stored creds are invalid.
- **Deferred for v1**: Explicit "log out" and "re-authenticate" commands in the UI/command palette. (User may manually remove the credentials file under the config dir if logout is required before v1.x.)

**Bookmark Synchronization & Offline** (default updated post-MVP per **R-403**; see §5.6, §7.2)
- After auth or on launch with creds: load any locally persisted bookmarks and display them immediately in the list view.
- **Default:** Do **not** automatically fetch bookmarks from X on TUI launch or post-auth. Operator runs `xbook sync` (CLI) or a TUI sync command (R-401) when updates are wanted. First-time auth may show an empty list until the first manual sync.
- **Opt-in:** When `XBOOK_SYNC_ON_STARTUP=true`, queue background fetch (incremental or full) after the cached list is shown, merging newly bookmarked items when connectivity allows.
- On launch with no network: display the last cached set of bookmarks (unchanged).
- **Trimmed for v1**: No requirement for explicit staleness messaging such as "the displayed bookmarks may not include recent changes" or dedicated "offline" indicators. (The data is simply what was last successfully synced.)

**Viewing the Bookmark List**
- Main content area shows the list of bookmarks (or empty state).
- Empty bookmark list shows appropriate (basic) messaging.
- Navigation: j / k / down / up arrow keys move selection. Boundary conditions have no effect (no wrap or error).

**Viewing Bookmark Contents (Detail View)**
- Enter on selected bookmark opens the tweet/detail view showing the full content (text) of the bookmarked post.
- **Trimmed for v1**: "Relevant metadata such as author and timestamp" display is not required in the detail view for v1 (may show if readily available from the data model, but not mandated for the feature scenarios).

**Navigating Within Tweet View**
- j/k / arrows scroll the content when it exceeds the visible area.

**Closing the Bookmark View**
- Esc closes the detail view and returns to list view; previously selected item remains selected.

**Sorting the Bookmark List**
- A keyboard shortcut (as described in Draft-Description.md) reorders the displayed list ascending or descending by the post's creation date (`created_at` from the tweet objects).
- Toggling reverses the order.

**Command Palette and Tabbed User Interface**
- The primary view uses a tabbed/region layout structure: main content (list or detail or auth) + a command palette *region* below the main content area.
- **Trimmed / Minimal for v1**: The command palette region may present as a compact help / key-binding summary area rather than a full dynamic, selectable, context-sensitive command list. It is sufficient that the palette region exists and orients the user to available actions. Full discoverable command list (per the Gherkin "Command Palette..." feature) can be introduced post-v1.

**Quit**
- User can quit the application from the authentication screen (and generally); no partial credentials are left behind on explicit quit during auth.

### Out of Scope for v1 (and not required by Draft-Description)
- Any bookmark write operations, folder management, or mutations.
- Advanced search, filtering (beyond the creation-date sort), or FTS.
- Rich metadata display in detail view (author/timestamp/etc. as must-have).
- Explicit logout / re-auth palette commands.
- Full-fidelity error messaging and per-scenario recovery flows for every auth failure mode.
- Dynamic/contextual command palette with selectable actions.
- Explicit offline/stale data user-facing indicators.
- Multi-account support, distribution, or production packaging.

### Relation to Other Documents
- This appendix took precedence over the full Gherkin scenarios in `Features.md` for determining **v1 (MVP) completion criteria**. Features.md remains the source of truth for the *eventual* complete behavior and for post-v1 work.
- The implementation roadmap (section 9) targeted a vertical slice covering the "In Scope" items above by the end of Phase 4. Some Phase 4 bullets (e.g., "Logout + re-auth from palette", certain error messages, full command palette) were relaxed or re-prioritized for v1.
- **Post-MVP behavior changes** (e.g., R-403 manual-only sync default) are tracked in [`Roadmap.md`](Roadmap.md) and reflected in the main architecture sections they affect (§5.6, §7). MVP shipped with automatic startup/post-auth sync; R-403 changes the *default* going forward.
- Section 10 Risk #1 ("Exact scope set for v1") is resolved by this appendix.

### Non-Goals (unchanged)
See section 1.

This set focuses the v1 effort on the essential read/browse/offline/auth experience described in the original Draft-Description while deferring secondary polish and robustness features.

---

*End of Architecture document. Iterate by editing this file or opening issues against specific sections.*
