# xbook

Terminal bookmark reader for X (Twitter). xbook caches your bookmarks in a local SQLite database so you can browse them in a TUI or sync from the command line without hitting the API on every page view.

## Prerequisites

- **Rust toolchain** — install via [rustup](https://rustup.rs/) (stable channel).
- **X developer app** — create an app with OAuth 2.0 PKCE, bookmark read scopes, and a registered redirect URI. See the [X API Onboarding Guide](../docs/X-API-Onboarding-Guide.md).
- **API credits / billing** — bookmark endpoints consume paid API quota. Understand rate limits and costs before syncing large libraries.

## Environment variables

| Variable | Required | Description |
|----------|----------|-------------|
| `XBOOK_CLIENT_ID` | yes | OAuth 2.0 client ID from the X developer portal |
| `XBOOK_REDIRECT_URI` | yes | Registered callback URL (e.g. `http://127.0.0.1`) |
| `XBOOK_SYNC_ON_STARTUP` | no | When `true` or `1`, TUI launch and post-auth queue background bookmark sync (legacy automatic behavior). Default: manual-only — browse cache without API fetch. |
| `RUST_LOG` | no | Log filter for `log` / `env_logger` (e.g. `xbook=info`, `xbook=debug`) |

`RUST_LOG` is optional. When unset, CLI subcommands default to `xbook=info`; the TUI defaults to `xbook=warn` to keep stderr quiet.

## Build & run

From this directory (`/app/xbook` or the crate root):

```bash
cargo build
cargo run                              # launch terminal UI
cargo run -- sync                      # incremental sync
cargo run -- sync --full               # full re-sync
RUST_LOG=xbook=info cargo run -- sync  # sync with lifecycle logs on stderr
```

Authenticate first if you have no stored credentials:

```bash
cargo run -- auth
cargo run -- auth status
```

## CI

![CI](https://github.com/guylemon/xbook/actions/workflows/ci.yml/badge.svg)

On push and pull request (when `xbook/` or the workflow changes), GitHub Actions runs:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --locked
cargo test --locked
```

Use the same commands locally before opening a PR. The workflow uses a standard `ubuntu-latest` runner only (GitHub Free–friendly).

## CLI reference

| Command | Description |
|---------|-------------|
| `xbook` | Launch the terminal UI |
| `xbook auth` | Interactive OAuth (browser + paste redirect URL) |
| `xbook auth status` | Show whether credentials exist and are valid |
| `xbook auth logout` | Clear stored credentials |
| `xbook api me` | Print authenticated user name and handle |
| `xbook api bookmarks` | Fetch one bookmark page (raw API smoke test) |
| `xbook api bookmarks --all` | Paginate through all bookmark pages |
| `xbook sync` | Incremental sync into the local database |
| `xbook sync --full` | Full sync from page 1 |

## Config & data paths

xbook follows XDG-style paths on Unix:

| Path | Contents |
|------|----------|
| `~/.config/xbook/credentials.json` | OAuth access/refresh tokens |
| `~/.local/share/xbook/xbook.db` | SQLite bookmark cache |

Override with standard XDG variables:

- `XDG_CONFIG_HOME` — config directory (default `~/.config`)
- `XDG_DATA_HOME` — data directory (default `~/.local/share`)

## Rate limits & cost

Sync uses the X bookmarks API. Each page fetch counts against your endpoint quota. xbook:

- **Incremental sync** — fetches from page 1 and stops after two consecutive pages where every tweet is already in the local database (reduces API calls for routine updates).
- **429 handling** — backs off on rate-limit responses and records retry counts.
- **Observability** — `xbook sync` prints minimum remaining quota and retry count; logs emit the same stats at `info` when `RUST_LOG=xbook=info`.

For endpoint limits, reset windows, and billing context, see [X Bookmarks API Reference — Rate Limits](../docs/X-Bookmarks-API-Reference.md#rate-limits).

### Sync policy

By default, the TUI shows bookmarks already stored in the local SQLite cache. It does **not** fetch from the X API on launch or after auth unless you opt in. To refresh data:

- Run `xbook sync` (incremental) or `xbook sync --full` (full re-sync) from another terminal, or
- Enable automatic background sync: `export XBOOK_SYNC_ON_STARTUP=true` before `cargo run` (restores pre-R-403 launch and post-auth behavior).

After first-time auth with the manual-only default, the bookmark list may be empty until you run `xbook sync` once.

## Packaging

Build an optimized binary:

```bash
cargo build --release
```

The executable is at `target/release/xbook`. Copy it to a directory on your `PATH`, or install locally from the crate root:

```bash
cargo install --path .
```

v1 does not publish to crates.io; use a release build or `cargo install --path .` for a local install.

## Further reading

- [Architecture](../docs/Architecture.md) — system design, sync engine, and TUI layout
- [X API Onboarding Guide](../docs/X-API-Onboarding-Guide.md) — developer account, app setup, and credentials
- [X Bookmarks API Reference](../docs/X-Bookmarks-API-Reference.md) — endpoints, fields, and rate limits