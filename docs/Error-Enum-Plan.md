# Application Error Enum Plan

**Status**: Proposed  
**Date**: 2026-06  
**Audience**: Development team (solo)  
**Related Documents**:
- [Architecture.md](Architecture.md) (§4, §5.5, §8, §9 Phase 0)
- [Features.md](Features.md) (long-term user-facing messages)
- [Auth-Flow-Spike-Plan.md](Auth-Flow-Spike-Plan.md) (§10 — introduce Error after spike)
- [Error-Enum-Phase0-Tasks.md](Error-Enum-Phase0-Tasks.md) (minimal Phase 0 implementation tasks)

---

## 1. Context

[Architecture.md](Architecture.md) mandates Phase 0 foundations including a single application error type at `xbook/src/error.rs`:

- **§4** — `error.rs` is a top-level module beside `main.rs` / future `app.rs`.
- **§5.5** — One `Error` enum implementing `std::error::Error` via **manual** `impl` (no `thiserror`, `anyhow`, or proc macros).
- **Categories** — `Auth`, `Api`, `Database`, `Ui`, `Config`.
- **§8** — Auth must distinguish refreshable expiry vs revoked/invalid vs user decline; API/network errors should be actionable; DB errors are operation-fatal but the app should stay usable with cached data.
- **Appendix B (v1)** — Many Gherkin-specific auth messages may collapse to one generic user-facing line plus “try again / new URL”; the enum should still carry **typed** variants for logging and future UI polish.

**Current state:** `xbook/src/main.rs` is a hello-world binary; no `error.rs`, no `lib.rs`. The throwaway `spike.rs` uses `.expect()` / `eprintln!` — patterns to replace when porting auth.

```mermaid
flowchart TB
  subgraph edges [I/O edges]
    auth[auth/]
    api[api/]
    persist[persistence/]
    storage[storage/]
    config[config.rs]
    ui[ui/]
  end
  subgraph core [Application core]
    orch[app orchestrator]
  end
  auth --> Error
  api --> Error
  persist --> Error
  storage --> Error
  config --> Error
  ui --> Error
  orch -->|"user_message()"| TUI[TUI status / auth view]
  orch -->|"Display / log"| Log[stderr / tracing]
```

---

## 2. Design Decisions

| Decision | Choice | Rationale |
|----------|--------|-----------|
| Top-level shape | `enum Error { Auth(AuthError), Api(ApiError), ... }` | Matches Architecture categories; keeps orchestrator `match` small. |
| Detail level | Nested per-category enums, not bare `String` everywhere | Enables `needs_reauth()`, rate-limit handling, and later Gherkin messages without breaking the public type. |
| `Result` alias | `pub type Result<T> = std::result::Result<T, Error>` | Standard crate convention; all modules use `crate::error::Result`. |
| User vs developer text | `Display` + `Error::source()` for logs; separate `user_message(&self) -> String` | §5.5: UI translates errors; v1 can map many variants to one friendly string in one place. |
| Sync failures | Map to `Api` / `Database` at `sync/coordinator` | Architecture lists five categories only; coordinator composes with context if needed. |
| Dependencies | Std only for error traits; `From` for `std::io::Error`, `serde_json::Error`, `url::ParseError`, later `ureq::Error`, `rusqlite::Error` | No new crates; conversions in `error.rs` or thin boundary `impl From`. |
| Crate layout | Add `xbook/src/lib.rs` with `pub mod error;`; thin `main.rs` | Unit tests target `error` without the binary; aligns with future module tree. |

**Explicit non-goals for the enum skeleton task:** Implementing auth/api/db modules, wiring every `From`, or the full Gherkin message matrix (deferred per Appendix B).

---

## 3. Proposed Type Sketch

### 3.1 Top-level (`error.rs`)

```rust
#[derive(Debug)]
pub enum Error {
    Auth(AuthError),
    Api(ApiError),
    Database(DatabaseError),
    Ui(UiError),
    Config(ConfigError),
}

pub type Result<T> = std::result::Result<T, Error>;
```

Manual `impl std::fmt::Display for Error` and `impl std::error::Error for Error` delegating to inner variants and wiring `source()`.

### 3.2 Category enums (grow per phase)

**`AuthError`** (Phase 1 — port spike behaviors)

| Variant | Origin |
|---------|--------|
| `RedirectParse(url::ParseError)` | Invalid pasted URL |
| `RedirectMissingParam { param: &'static str }` | No `code` / `state` |
| `StateMismatch` | CSRF / copy error |
| `TokenExchange { status: Option<u16>, body: String }` | POST `/oauth2/token` failure |
| `TokenResponseInvalid(String)` | JSON shape / missing `access_token` |
| `RefreshFailed { reason: String }` | Proactive/reactive refresh |
| `ReauthRequired { reason: String }` | Revoked / unrecoverable creds (§8) |
| `AuthorizationDeclined` | `error=access_denied` in redirect |
| `CredentialsIo(std::io::Error)` | Read/write credentials file |

**`ApiError`** (Phase 2)

| Variant | Notes |
|---------|--------|
| `Transport(ureq::Error)` | Network / TLS |
| `HttpStatus { status: u16, endpoint: String, body: String }` | Non-success X API |
| `RateLimited { retry_after: Option<u64> }` | Rate-limit headers |
| `Json(serde_json::Error)` | Response deserialize |
| `Unauthorized` | 401 — often mapped to `Auth::ReauthRequired` at client boundary |

**`ConfigError`** (Phase 0)

| Variant | Notes |
|---------|--------|
| `EnvVar { name: &'static str }` | Missing `HOME` / invalid paths |
| `Path(String)` | Cannot create config dir |
| `Io(std::io::Error)` | Permission / read failures on config paths |

**`DatabaseError`** (Phase 0 when `rusqlite` added)

| Variant | Notes |
|---------|--------|
| `Sqlite(rusqlite::Error)` | Queries / connection |
| `Migration { version: u32, message: String }` | Migration runner |
| `Schema(String)` | Invariant violations |

**`UiError`** (Phase 3+)

| Variant | Notes |
|---------|--------|
| `Terminal(String)` | crossterm init failure |
| `Render(String)` | ratatui draw failures |

### 3.3 Behavioral helpers (on `Error`)

```rust
impl Error {
    pub fn user_message(&self) -> String { /* v1-collapsed copy */ }
    pub fn is_fatal(&self) -> bool { /* e.g. unresolvable config at startup */ }
    pub fn needs_reauth(&self) -> bool { /* ReauthRequired, Unauthorized, ... */ }
}
```

**v1 `user_message()` policy (Appendix B):**

- Auth paste/validation/token/network → one line, e.g. “Authentication failed. Check the URL and try again, or generate a new authorization link.”
- `needs_reauth()` true → “Session expired. Re-authenticate using the link below.”
- Api/sync during background work → “Could not sync bookmarks. Showing cached data.”
- Config fatal at startup → “Cannot start: …” with slightly more detail
- Database migration failure at startup → fatal; query failure during sync → non-fatal sync message

Full per-scenario Gherkin strings from Features.md can replace mappings later without changing call sites if variants stay stable.

---

## 4. Module Boundary Rules

1. **Domain** (`domain/`) — No `Error`; plain types only (Architecture: no I/O).
2. **Edge modules** (`auth/`, `api/`, `persistence/`, `storage/`, `config/`) — Return `crate::error::Result<T>`; map foreign errors at the boundary.
3. **Orchestrator / TUI** — Only layer that calls `user_message()`; logs `Display` + `source()` for debugging.
4. **Background sync** — Never panic the UI thread on sync DB errors (§8); surface `user_message()` or derived status text.

---

## 5. Example Usage (target pattern)

```rust
// auth/service.rs
pub fn complete_auth(pasted: &str, expected_state: &str) -> crate::error::Result<StoredCredentials> {
    let url = url::Url::parse(pasted).map_err(AuthError::RedirectParse)?;
    // ...
}

// ui/views/auth.rs
if let Err(e) = app.complete_auth(&paste) {
    view.set_status(e.user_message());
}
```

---

## 6. Incremental Adoption

| Phase | Wire-up |
|-------|---------|
| Phase 0 | `config.rs` → `ConfigError`; migration runner → `DatabaseError` (when SQLite lands) |
| Phase 1 | Replace spike `expect` paths in `auth/` |
| Phase 2 | `api/client.rs` maps `ureq` + HTTP status |
| Phase 3 | `ui/tui.rs` → `UiError`; auth view uses `user_message()` |
| Phase 4+ | Refine `user_message()` per Gherkin where scope allows |

See [Error-Enum-Phase0-Tasks.md](Error-Enum-Phase0-Tasks.md) for the minimal Phase 0 slice.

---

## 7. Verification

- `cargo build` / `cargo test` in `xbook/` with existing strict Clippy lints.
- No `thiserror` / `anyhow` in `Cargo.toml`.
- Module comment in `error.rs`: UI must use `user_message()`, not `Display`, for user-visible text.

---

## 8. Risks and Mitigations

| Risk | Mitigation |
|------|------------|
| Enum grows too fast in Phase 1 | Ship Auth + Config variants first; stub or minimal Api/Database/Ui until modules exist. |
| Duplication between `Display` and `user_message()` | Technical `Display`; all friendly copy in `user_message()`. |
| `ureq` error type churn | Map only in `api/client.rs`; `ApiError::Transport` is the single touchpoint. |
| Over-engineering v1 Gherkin | Enforce Appendix B: one auth failure string until product requests splits. |

---

*End of Application Error Enum Plan.*