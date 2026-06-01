# Task: Unified Application Error Type

**Working directory:** `/app` (this is the Cargo crate root; run all commands from here.)

**Crate name:** `xbook` (see `Cargo.toml`).

---

## Goal

Add a single application-wide error type in `src/error.rs` that:

- Implements `std::error::Error` and `std::fmt::Display` **manually** (stdlib only — do **not** add `thiserror`, `anyhow`, or other error-derive crates).
- Exposes `pub type Result<T> = std::result::Result<T, Error>`.
- Groups errors into five categories: **Auth**, **Api**, **Database**, **Ui**, **Config**.
- Provides user-facing text via `user_message()` (separate from technical `Display` output).

This task delivers the error module only. Do not implement `config.rs`, SQLite, auth flows, HTTP client wiring, or TUI code.

---

## Success criteria

When you are done:

1. `cargo build` and `cargo test` succeed from `/app`.
2. `src/error.rs` exists with the structure described below.
3. `src/lib.rs` declares `pub mod error;`.
4. `src/main.rs` uses `fn main() -> xbook::error::Result<()>` and returns `Ok(())`.
5. **Config** and **Database** sub-enums are fully implemented (variants, `Display`, `Error`, tests).
6. **Auth**, **Api**, and **Ui** sub-enums exist as minimal stubs (one simple variant each) so the top-level shape is stable.
7. `Error::user_message()`, `Error::is_fatal()`, and `Error::needs_reauth()` exist with the behavior specified below.
8. Unit tests in `error.rs` cover the required cases.

---

## Out of scope

- Mapping `ureq`, `url`, or OAuth/auth logic into real `AuthError` / `ApiError` variants.
- Adding `thiserror` or `anyhow`.
- Implementing modules that *use* these errors (`config.rs`, persistence, UI, etc.).
- Logging setup.

---

## Required layout

```
/app/
├── Cargo.toml
└── src/
    ├── lib.rs          # pub mod error;
    ├── error.rs        # all error types (this task)
    └── main.rs         # main() -> xbook::error::Result<()>
```

---

## Type specification

### Top-level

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

Add a module-level doc comment stating that **user-visible** messages must come from `Error::user_message()`, not from `Display`.

Implement on `Error`:

- `impl std::fmt::Display` — delegate to the inner enum.
- `impl std::error::Error` — delegate `source()` to the inner enum where applicable.
- `impl From<AuthError> for Error` (and likewise for each sub-enum).
- `pub fn user_message(&self) -> String`
- `pub fn is_fatal(&self) -> bool`
- `pub fn needs_reauth(&self) -> bool` — always `false` for this task (stub until auth variants exist).

### `ConfigError` (full implementation)

| Variant | Purpose |
|---------|---------|
| `EnvVar { name: &'static str }` | Required environment variable missing |
| `Path(String)` | Config/data path cannot be resolved or created |
| `Io(std::io::Error)` | File permission or I/O failure on config paths |

- `Debug`, manual `Display`, manual `std::error::Error` with `source()` returning the inner `io::Error` for `Io`.
- `Error::is_fatal()` must be `true` for all `Error::Config(...)` variants.

### `DatabaseError` (full implementation)

| Variant | Purpose |
|---------|---------|
| `Sqlite(String)` | SQLite operation failed (use `String` unless `rusqlite` is already in `Cargo.toml`) |
| `Migration { version: u32, message: String }` | Schema migration failed |
| `Schema(String)` | Data invariant / schema logic violation |

- Same manual `Display` / `Error` pattern as `ConfigError`.
- `Error::is_fatal()` must be `true` for `Migration` and for `Sqlite` when it represents failing to open the database; `false` for other `Database` cases (document this distinction in a short comment in code).

**`rusqlite`:** If `rusqlite` is not listed in `Cargo.toml`, keep `Sqlite(String)` and do not add the dependency for this task.

### `AuthError`, `ApiError`, `UiError` (stubs only)

Each needs a minimal enum with one variant, for example `Other(String)`, plus `Debug`, `Display`, and `std::error::Error` impls. No `From` impls for external crates.

### `user_message()` mappings (this task)

| Category | Message |
|----------|---------|
| `Config` | Prefix with `"Cannot start: "` and include a brief, safe summary (may use inner `Display`; no stack traces). |
| `Database` + `Migration` | `"Database setup failed: "` plus brief summary. |
| `Database` (other) | `"A database error occurred."` |
| `Auth`, `Api`, `Ui` (stubs) | `"An internal error occurred."` |

---

## Task checklist

### 1. Library wiring (`p0-lib-wiring`)

- Create `src/lib.rs` with `pub mod error;`.
- Update `src/main.rs` to `fn main() -> xbook::error::Result<()>` returning `Ok(())`.
- **Acceptance:** `cargo build` from `/app`.

### 2. Root type (`p0-error-root`)

- Implement `Error`, `Result<T>`, and module doc comment in `src/error.rs`.
- **Acceptance:** Types compile and are reachable from `lib.rs`.

### 3. `ConfigError` (`p0-config-error`)

- Implement variants and traits as specified.
- **Acceptance:** Test that `ConfigError::Io` has `source()` pointing at the underlying `io::Error`.

### 4. `DatabaseError` (`p0-database-error`)

- Implement variants and traits as specified.
- **Acceptance:** Test that `Display` for `Migration { version: 1, ... }` includes the version.

### 5. Stub categories (`p0-placeholder-categories`)

- Implement minimal `AuthError`, `ApiError`, `UiError`.
- **Acceptance:** `Error::Auth(AuthError::Other("test".into()))` compiles.

### 6. Top-level delegation (`p0-top-traits`)

- `Display` and `std::error::Error` on `Error`; `From` for each sub-enum.
- **Acceptance:** `format!("{e}")` works in tests for at least one variant per category.

### 7. Helpers (`p0-user-message`)

- Implement `user_message()`, `is_fatal()`, `needs_reauth()` per spec above.
- **Acceptance:** Test that `ConfigError::EnvVar { name: "HOME" }` wrapped in `Error` yields `user_message()` containing `"Cannot start"`.

### 8. Tests (`p0-tests`)

In `#[cfg(test)] mod tests` at the bottom of `src/error.rs`:

- `ConfigError::Io` — `source()` is `Some`.
- `DatabaseError::Migration` — `Display` contains version number.
- `Error::from(ConfigError::...)` — `is_fatal()` is `true`.
- Config env error — `user_message()` is non-empty and contains no panic/backtrace-style content.

- **Acceptance:** `cargo test` from `/app`.

---

## Definition of done

- [ ] Tasks 1–8 complete
- [ ] `cargo build` and `cargo test` pass from `/app`
- [ ] No `thiserror` or `anyhow` in `Cargo.toml`
- [ ] Existing `Cargo.toml` Clippy lint settings still satisfied

---

## Verification commands

```bash
cd /app
cargo build
cargo test
cargo clippy --all-targets
```
