# Authentication Flow Spike Plan

**Status**: Draft  
**Date**: 2026-06  
**Audience**: Development team (solo)  
**Related Documents**:
- `Architecture.md` (esp. §5.3, §7.1, §9 Phase 1, §11 Recommendations)
- `Features.md` (Authentication feature + Credential Reuse)
- `X-API-Onboarding-Guide.md`
- `X-Bookmarks-API-Reference.md`

---

## 1. Purpose

This document defines the plan for a **small, focused spike** that prototypes the core authentication flow (OAuth 2.0 Authorization Code + PKCE) against the live X API.

Per `Architecture.md` §11:

> 1. **Prototype the auth flow** (Phase 1) as a small spike against the real X API before building UI.
> 2. **Start with a minimal vertical slice**: "No credentials → show auth URL → paste redirect → store tokens → fetch user → show 'Authenticated!' message" before any TUI work.

The spike validates that the manual PKCE implementation, token exchange, redirect-paste mechanism (terminal-friendly), credential storage approach, and a first authenticated API call (`GET /2/users/me`) all work end-to-end with real X credentials and billing.

## 2. Guiding Principle: Minimal Proof of Concept Only

**The spike MUST be a minimal throwaway proof of concept.** It is explicitly **not** a full-fledged application and must not include robust application handling.

- Embrace "happy path + obvious failure" only. Use `unwrap()`, `.expect()`, `panic!`, or crude `if let` / `eprintln!` + exit for errors.
- No attempt to implement the full Gherkin scenarios or distinct error messages from `Features.md` (e.g., no special "code expired", "declined", "security validation" branches with tailored recovery).
- Hard-coded strings, minimal/no configuration module, and simplified storage are acceptable and encouraged for speed of learning.
- The spike is a learning vehicle. Its code will be **discarded or extracted/refactored heavily** once lessons are captured. Do not evolve the spike into the real `auth/` module.
- Per `Architecture.md` Appendix B (v1 Minimal Viable Feature Set), many auth error distinctions and recovery options are explicitly trimmed/relaxed for v1; the spike goes further and omits them entirely.

If the spike starts growing real error types, command dispatch, or UI concerns, **stop and strip back**.

## 3. Success Criteria (Minimal Vertical Slice)

Run the spike on a machine with:
- A properly configured X developer app (see §7).
- Network access and billing credits.

Expected observable behavior (no TUI, pure stdout/stdin):

1. First run (no creds): prints clear instructions + a well-formed, copy-pasteable authorization URL.
2. User opens the URL in a browser, grants the requested scopes, and is redirected (the landing page may 404 or fail to load; this is expected).
3. User copies the **full address bar URL** (containing `?code=...&state=...`) and pastes it when prompted.
4. Program accepts the paste, performs basic parsing/validation (state matches, code present), and successfully exchanges the code for tokens before the short-lived code expires.
5. Tokens (access + refresh) are written to a local credentials file with an attempt at restrictive permissions.
6. Program immediately uses the fresh access token to call `GET https://api.x.com/2/users/me`.
7. On success: prints a clear confirmation message including the authenticated identity, e.g.:
   ```
   Authenticated as @handle (id: 123456)! 
   Access token stored. Refresh token present. Expiry: ...
   ```
8. Program exits 0. Inspecting the credentials file shows plausible JSON.

Optional bonus (still minimal): a second invocation or flag that exercises refresh using the stored refresh token and confirms a new access token works for `/2/users/me`.

## 4. In Scope (Strictly Limited)

- **PKCE primitives** (implemented directly in `auth_spike/src/main.rs` — the spike crate's only source file):
  - Generate `code_verifier`: 43–128 characters from unreserved set (`[A-Za-z0-9-._~]`), using `rand`.
  - Compute `code_challenge` via S256: `BASE64URL_NO_PAD( SHA256( verifier ) )` using `sha2` + `base64` (URL_SAFE_NO_PAD).
- **Authorization URL construction** (manual or via `url` crate):
  - `https://x.com/i/oauth2/authorize`
  - Required params: `response_type=code`, `client_id`, `redirect_uri`, `scope`, `state`, `code_challenge`, `code_challenge_method=S256`.
  - Scopes (space-separated, percent-encoded): `bookmark.read users.read offline.access` (minimum to match future bookmark work + user discovery + refresh tokens).
- **Simple interactive input**: print the URL and instructions, then read one line from stdin for the pasted redirect.
- **Redirect parsing + minimal validation**:
  - Use `url` crate to parse the pasted string as URL and extract `code` and `state` query params.
  - Confirm the `state` matches the one sent.
  - Confirm a `code` is present and non-empty.
  - (No deep expiry modeling for the auth code itself; the 30-second window is documented in instructions only.)
- **Token exchange**:
  - `POST https://api.x.com/2/oauth2/token` with `Content-Type: application/x-www-form-urlencoded`.
  - Body fields (public client): `grant_type=authorization_code`, `code`, `redirect_uri`, `client_id`, `code_verifier`.
  - Use `ureq` (blocking, with json feature if helpful for response).
  - Deserialize response (serde) into a simple struct capturing `access_token`, `refresh_token` (optional), `expires_in`, `token_type`, `scope`.
- **Credential storage (spike version)**:
  - Write a JSON file (e.g. `xbook-spike-creds.json` inside the `auth_spike/` directory).
  - Include `access_token`, `refresh_token`, `expires_at` (computed via `chrono` as now + expires_in minus a small skew).
  - Best-effort 0600 permissions on Unix (`std::fs::set_permissions`).
  - Print the file path on success. (This is a stand-in for the future `storage/credentials.rs` + XDG logic; do **not** implement full `CredentialStore` trait or config dir resolution yet.)
- **Verification API call**:
  - `GET https://api.x.com/2/users/me` with `Authorization: Bearer <access_token>`.
  - Minimal deserialization of `{ "data": { "id": "...", "username": "...", "name": "..." } }`.
  - Use the result only for the success message.
- **Dependencies**: Only those listed in `Architecture.md` Appendix A (or a strict subset). No `oauth2`, `thiserror`, `anyhow`, `directories`, etc.
- **Delivery mechanism**: Run the independent crate directly: `(cd auth_spike && cargo run)`. All implementation code lives in the single file `auth_spike/src/main.rs`. The entire `auth_spike/` directory is the self-contained, easily-deletable throwaway unit.
- **Headless / testable**: Pure CLI. No ratatui, no crossterm, no event loops.
- Inline comments throughout (in `auth_spike/src/main.rs`): `// SPIKE: minimal PoC only — delete the entire auth_spike/ directory after validation. Robust handling and structure belong in the real xbook crate.`

## 5. Explicitly Out of Scope

- Any of the detailed error paths in `Features.md` "Authentication" (malformed URL, expired code specific message + restart option, declined authorization specific message, security validation failure, network error during exchange with distinct messaging, etc.). A single generic failure path that prints the error and suggests "try again / generate new URL" is more than enough.
- Refresh token usage as a first-class path (optional one-off experiment only).
- Re-auth, logout, or "restart auth" commands inside the spike.
- Any persistence beyond the credentials file (no SQLite, no bookmarks, no sync_state).
- Any domain types (`domain/`, `bookmark.rs`, etc.).
- Rate-limit header inspection, backoff, or pagination (not needed for `/users/me`).
- Full XDG config directory logic or `config.rs` (spike can simply hardcode paths/values).
- Any TUI, views, command palette, layout, or keyboard handling.
- Comprehensive tests or integration test harness.
- Error enum / `std::error::Error` implementation (plain strings or a 3-variant spike enum at most).
- Support for confidential clients / client secret / Basic auth header on token endpoint (Native App public client only).
- Token revocation.
- Any "application handling" such as App struct, orchestrator, state machine, mpsc channels, worker threads.
- Production-grade security (the entire `auth_spike/` crate directory lives alongside `docs/` during the exercise; the whole directory is deleted afterward).
- Handling of every possible redirect URI edge case or percent-encoding quirk beyond what is required to make one successful run.

If any of the above start to appear, the spike is off-track.

## 6. Implementation Approach & Sketch

The spike lives in its **own independent crate** named `auth_spike`. This keeps it completely separate from the future main `xbook` application crate. All logic is implemented in a single `main.rs` — no libraries, no modules, no extra binaries or examples. The entire `auth_spike/` directory is the unit that will be deleted after the spike succeeds.

1. **Create the independent `auth_spike` crate** (first code in the repo):
   - Create directory `auth_spike/` at the repository root (alongside `docs/`).
   - Add a minimal `auth_spike/Cargo.toml`:
     - `name = "auth_spike"`
     - `[[bin]]` not needed (default `src/main.rs`)
     - Dependencies: a strict subset of those in `Architecture.md` Appendix A (e.g. `serde`, `serde_json`, `ureq` with json, `url`, `base64`, `sha2`, `rand`, `chrono`). No other crates.
   - Create `auth_spike/src/main.rs` — this single file contains *everything*.
   - Run `cargo check` (from inside `auth_spike/` or via `--manifest-path`) early.
   - The spike crate must not depend on, or be depended on by, any future xbook code.

2. **Spike entry point** (`auth_spike/src/main.rs`):
   ```rust
   // SPIKE: This is a minimal, throwaway proof-of-concept.
   // The entire auth_spike/ directory will be deleted after validation.
   // Do not evolve, copy, or grow this into the real application.
   // All code lives in this one main.rs file inside its own independent crate.

   fn main() {
       // 1. Load CLIENT_ID and REDIRECT_URI (hardcode for the spike run)
       // 2. If creds file exists, optionally offer a "refresh mode" (still minimal)
       // 3. Generate verifier + challenge
       // 4. Build + print auth URL + instructions (note the 30s code lifetime)
       // 5. Read pasted redirect from stdin
       // 6. Parse with `url::Url`, extract & validate state + code
       // 7. POST to token endpoint via ureq
       // 8. Deserialize, compute expiry, write JSON creds file + chmod 0600
       // 9. GET /2/users/me via ureq with Bearer
       // 10. Deserialize minimal user, print success banner
   }
   ```

3. **Key technical notes** (from X docs and Architecture):
   - Redirect URI must match **exactly** (including protocol, no trailing slash if not registered that way). Register e.g. `http://127.0.0.1` in the developer console (not `localhost`).
   - For public clients, `client_id` goes in the form body; no `Authorization: Basic` header.
   - Authorization code lifetime is short (~30 seconds after redirect). Instruct the user to paste promptly.
   - Access tokens typically last 2 hours; `offline.access` grants a refresh token.
   - Always URL-encode scopes and other params as needed.
   - `ureq` calls are blocking; this is fine and expected for the spike (and per Architecture constraints for the project).

4. **File layout during spike** (temporary and isolated):
   - `auth_spike/Cargo.toml` (standalone crate, not part of any workspace yet)
   - `auth_spike/src/main.rs` (the complete, simple implementation — nothing else in src/)
   - `auth_spike/xbook-spike-creds.json` (gitignored; created at runtime)
   - No other source files, no `lib.rs`, no submodules.
   - The rest of the repository (`docs/`, any future top-level `Cargo.toml` for the real xbook, etc.) is unaffected. The spike crate can be removed by simply deleting the `auth_spike/` directory.

5. **.gitignore** additions (temporary):
   - `auth_spike/xbook-spike-creds.json`
   - `auth_spike/*.json`
   - Any other credentials or temp files produced inside the spike crate.

## 7. Prerequisites & Environment

- Complete the steps in `X-API-Onboarding-Guide.md`:
  - X developer account + app created.
  - OAuth 2.0 enabled.
  - App type set to **Native App** (public client) or equivalent that supports PKCE without client secret.
  - At least one Callback URL registered that exactly matches the `redirect_uri` the spike will use (e.g., `http://127.0.0.1`).
  - Billing / credits purchased (even a small amount).
- Client ID obtained from the app's "Keys and Tokens".
- (Recommended) A secondary test X account or willingness to authorize the dev app with your primary account.
- Rust toolchain.

## 8. Execution Steps

1. Set up the X app and note the Client ID + exact redirect URI.
2. Implement the spike per sections 4–6.
3. `(cd auth_spike && cargo run)` (or equivalent using `--manifest-path`).
4. Follow the printed instructions exactly.
5. On success, record:
   - The exact token response shape (field names, types, whether `refresh_token` is always present with the chosen scopes).
   - Observed `expires_in` value.
   - Any required headers or quirks (e.g., User-Agent, Accept).
   - Whether the redirect URL from X includes `state` back verbatim.
   - Time pressure felt from the short auth-code window.
6. Optionally: delete the creds file, re-run, and note any randomness / URL uniqueness.
7. (Stretch) Manually corrupt the expiry or remove the access token and test a minimal refresh path.

## 9. Risks & Mitigations Specific to the Spike

- **30-second auth code window**: Document prominently in the printed instructions. User must not dawdle between browser redirect and paste.
- **Redirect URI mismatch**: "exact match" failures are common; make the printed instructions include the exact URI being used and a reminder to verify it in the developer console.
- **Credits / rate limits**: `/2/users/me` is inexpensive; still monitor the developer console during the spike.
- **Scope approval**: User must see and grant all requested scopes in the X consent screen; include `bookmark.read` even if not exercised in the spike.
- **Localhost vs 127.0.0.1**: X docs explicitly prefer `http://127.0.0.1` for local dev. Follow that.
- **Scope creep**: The single biggest risk. The plan owner must ruthlessly delete any code that adds "nice" error handling, structs, or features.

## 10. Post-Spike Actions & Cleanup

- **Capture learnings**: Add a short "Spike Retrospective" section (or a new file `docs/Auth-SPIKE-RETROSPECTIVE.md`) noting any X-specific behaviors, actual response payloads, timing, and surprises.
- **Delete the spike**: Delete the entire `auth_spike/` directory (and any creds files it produced). Do not leave the spike crate or its Cargo.toml in the tree. The main xbook crate will be initialized separately later.
- **Feed into real implementation**:
  - Port the verified PKCE logic into the planned structure: `auth/pkce.rs`, `auth/token.rs`, `auth/service.rs`.
  - Implement proper (but still v1-trimmed) credential storage under `storage/credentials.rs` using the real XDG-style paths from `config.rs`.
  - Introduce the project's `Error` enum at this point (still minimal categories).
  - Phase 1 proper can add a tiny bit more resilience than the spike (e.g., one or two actionable messages) but must still honor the "not full robust handling" spirit until later phases.
- Update `Architecture.md` §11 or the roadmap to mark the spike complete and record any adjustments.
- Only after a successful spike run should work begin on TUI skeleton (Phase 3) or heavier sync engine.

## 11. References & Sources

- X API OAuth 2.0 Authorization Code Flow with PKCE: https://docs.x.com/fundamentals/authentication/oauth-2-0/authorization-code and https://docs.x.com/fundamentals/authentication/oauth-2-0/user-access-token
- X API Authentication Mapping Guide (for scope → endpoint matrix)
- `Architecture.md` (the source of the spike recommendation and the "minimal vertical slice" description)
- `X-API-Onboarding-Guide.md` §5–§8 (app type, redirect registration, credentials, billing)
- RFC 7636 (PKCE) for verifier/challenge rules
- `Features.md` (for context on intended long-term behavior; not a checklist for the spike)

---

**Remember**: The entire point of this spike is rapid validation with the real service using the smallest possible amount of code. When in doubt, delete features, not add them.

*End of Authentication Flow Spike Plan.*
