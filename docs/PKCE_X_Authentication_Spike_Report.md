# X PKCE Authentication Flow Spike Report

**Project:** `auth_spike` (throwaway vertical slice / proof-of-concept)  
**Goal:** Implement a minimal, complete PKCE (Proof Key for Code Exchange) OAuth 2.0 Authorization Code Flow with X (Twitter) API to validate the authentication mechanism before building a larger dependent application.  
**Date of run:** 2026-06-02  
**Status:** SPIKE SUCCESS — minimal vertical slice complete.

> **Redaction:** OAuth tokens, client IDs, user identifiers, and session-specific values in this report have been redacted. Field shapes and behavioral observations are unchanged.

> **Important:** This entire spike is confined to a single `src/main.rs`. It is explicitly marked as throwaway and will be discarded. The real application should use proper modules, configuration, error handling, secrets management, etc.

---

## 1. Packages / Dependencies Used

From `Cargo.toml`:

```toml
[dependencies]
serde = { version = "1.0.228", features = ["derive"] }
serde_json = "1.0.150"
chrono = { version = "0.4.44", features = ["serde"] }
ureq = { version = "3.3.0", features = ["json"] }
url = "2.5.8"
base64 = "0.22.1"
sha2 = "0.11.0"
rand = "0.10.1"
```

### Dependency Roles

| Crate       | Version     | Purpose |
|-------------|-------------|---------|
| `serde`     | 1.0.228     | Serialization/deserialization with derive macros for structs |
| `serde_json`| 1.0.150     | JSON parsing & pretty-printing (raw token bodies, credentials, headers) |
| `chrono`    | 0.4.44      | Date/time handling (`DateTime<Utc>`) for credential expiry; serde support for serialization |
| `ureq`      | 3.3.0       | Minimal HTTP client (POST for token exchange, GET for `/2/users/me`); form and JSON support |
| `url`       | 2.5.8       | URL building (auth URL with query params) and parsing (redirect callback) |
| `base64`    | 0.22.1      | URL-safe base64 encoding (no padding) for PKCE code challenge |
| `sha2`      | 0.11.0      | SHA-256 digest for PKCE code challenge (S256 method) |
| `rand`      | 0.10.1      | Cryptographically suitable random number generator for PKCE verifier + state |

**Build / Lint:** Strict Clippy lints (`complexity`, `correctness`, `pedantic`, `perf`, `style`, `suspicious` all deny).

---

## 2. Core Data Structures (Object Shapes)

### 2.1 `TokenResponse` (Received from `POST /2/oauth2/token`)

```rust
#[derive(serde::Deserialize, Debug)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
    token_type: String,
    scope: Option<String>,
    /// Captures any additional fields returned by X for exact shape recording.
    #[serde(flatten)]
    extra: std::collections::HashMap<String, serde_json::Value>,
}
```

**Exact shape observed (pretty-printed JSON value):**

```json
{
  "access_token": "[REDACTED]",
  "expires_in": 7200,
  "refresh_token": "[REDACTED]",
  "scope": "users.read tweet.read offline.access bookmark.read",
  "token_type": "bearer"
}
```

**Raw response body (shape as received; values redacted):**

```json
{"token_type":"bearer","expires_in":7200,"access_token":"[REDACTED]","scope":"users.read tweet.read offline.access bookmark.read","refresh_token":"[REDACTED]"}
```

**Key observations:**
- `expires_in` is a **numeric** `u64` (7200 seconds = 2 hours).
- `refresh_token` is present when `offline.access` scope is requested.
- `state` is **not** present in the token response body (expected per spec).
- `token_type` is always `"bearer"`.
- No additional unknown fields were returned (the `extra` map was empty).

### 2.2 `StoredCredentials` (Persisted to disk)

```rust
#[derive(serde::Serialize, serde::Deserialize, Debug)]
struct StoredCredentials {
    access_token: String,
    refresh_token: Option<String>,
    expires_at: chrono::DateTime<chrono::Utc>,
}
```

**Example persisted file (`xbook-spike-creds.json`):**

```json
{
  "access_token": "[REDACTED]",
  "refresh_token": "[REDACTED]",
  "expires_at": "2026-01-01T12:00:00Z"
}
```

**Creation logic (with skew):**

```rust
let expires_at =
    chrono::Utc::now() + chrono::Duration::seconds(token.expires_in.cast_signed() - 30); // small skew
```

### 2.3 User Profile Response (`GET /2/users/me`)

```rust
#[derive(serde::Deserialize, Debug)]
struct UsersMeResponse {
    data: UserData,
}

#[derive(serde::Deserialize, Debug)]
struct UserData {
    id: String,
    username: String,
    name: String,
}
```

**Runtime example output:**

```
Authenticated as Example User (@example_user) (id: 1234567890123456789)!
```

### 2.4 PKCE & State Values (Transient)

- **Code Verifier:** 64-character string from the unreserved set (`A-Z a-z 0-9 - . _ ~`).
- **Code Challenge:** `base64url(sha256(verifier))` (no padding) — S256 method.
- **State:** 32-character alphanumeric random string (CSRF protection). Echoed verbatim in the redirect.

---

## 3. Important Code Snippets

### 3.1 PKCE Generation (RFC 7636 compliant)

```rust
fn generate_pkce() -> (String, String) {
    const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
    let mut rng = rand::rng();
    let verifier: String = (0..64)
        .map(|_| {
            let idx = rng.random_range(0..CHARSET.len());
            CHARSET[idx] as char
        })
        .collect();

    let digest = Sha256::digest(verifier.as_bytes());
    let challenge = general_purpose::URL_SAFE_NO_PAD.encode(digest);
    (verifier, challenge)
}
```

### 3.2 State Generation

```rust
fn generate_state() -> String {
    const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::rng();
    (0..32)
        .map(|_| {
            let idx = rng.random_range(0..CHARSET.len());
            CHARSET[idx] as char
        })
        .collect()
}
```

### 3.3 Building the Authorization URL

```rust
fn build_auth_url(state: &str, code_challenge: &str) -> String {
    let mut auth_url = url::Url::parse(AUTH_URL_BASE).expect("base auth url");
    {
        let mut pairs = auth_url.query_pairs_mut();
        pairs.append_pair("response_type", "code");
        pairs.append_pair("client_id", CLIENT_ID);
        pairs.append_pair("redirect_uri", REDIRECT_URI);
        pairs.append_pair("scope", SCOPES);
        pairs.append_pair("state", state);
        pairs.append_pair("code_challenge", code_challenge);
        pairs.append_pair("code_challenge_method", "S256");
    }
    auth_url.to_string()
}
```

**Example generated URL (from run):**

```
https://x.com/i/oauth2/authorize?response_type=code&client_id=[REDACTED_CLIENT_ID]&redirect_uri=http%3A%2F%2F127.0.0.1&scope=tweet.read+users.read+bookmark.read+offline.access&state=[REDACTED_STATE]&code_challenge=[REDACTED_CODE_CHALLENGE]&code_challenge_method=S256
```

### 3.4 Parsing the Redirect Callback & State Verification

```rust
fn parse_redirect_for_code(pasted: &str, expected_state: &str) -> String {
    let parsed = url::Url::parse(pasted).expect("pasted value is not a valid URL");
    let query: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();

    let returned_state = query.get("state").expect("no state in redirect");
    let code = query.get("code").expect("no code in redirect");

    // ... prints state observation ...
    if returned_state != expected_state { /* error */ }
    code.clone()
}
```

**Observed during run:**

```
=== Redirect state observation ===
  expected_state: [REDACTED_STATE]
  returned_state: [REDACTED_STATE]
  state echoed verbatim: true
```

### 3.5 Token Exchange (Critical: `state` is deliberately omitted)

```rust
fn perform_token_exchange(code: &str, code_verifier: &str) -> TokenResponse {
    let form = [
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", REDIRECT_URI),
        ("client_id", CLIENT_ID),
        ("code_verifier", code_verifier),
    ];
    // NOTE: `state` is NOT sent in the token exchange (per OAuth 2.0 PKCE spec).
    // State is only used/verified in the authorize redirect step.

    let mut token_resp = ureq::post(TOKEN_URL)
        .header("Accept", "application/json")
        .header("User-Agent", "xbook-spike/0.1 (rust; +https://example)")
        .send_form(form)
        .expect("token exchange POST failed");
    // ... header logging, raw body capture, JSON parsing ...
}
```

**Form parameters sent (sanitized in logs):**

`grant_type=authorization_code, code=..., redirect_uri=http://127.0.0.1, client_id=..., code_verifier=... (pkce hidden)`

### 3.6 Credential Storage

```rust
fn save_credentials(creds: &StoredCredentials) {
    let json = serde_json::to_string_pretty(creds).expect("serialize creds");
    std::fs::write(CREDENTIALS_FILE, json).expect("write creds file");
    // ... best-effort 0o600 permissions on Unix ...
}
```

---

## 4. Full PKCE Flow Steps (as Implemented)

1. Generate `state` (32 random alphanum) and PKCE pair (`code_verifier`, `code_challenge` via SHA-256 + base64url).
2. Construct authorization URL with required query parameters (`response_type=code`, `client_id`, `redirect_uri`, `scope`, `state`, `code_challenge`, `code_challenge_method=S256`).
3. Instruct user to open URL in browser; after X authorization, copy the full redirect URL (which will be `http://127.0.0.1/?code=...&state=...`).
4. Parse redirect URL, verify `state` matches exactly (CSRF protection), extract `code`.
5. POST form to `https://api.x.com/2/oauth2/token` with `grant_type=authorization_code`, `code`, `redirect_uri`, `client_id`, `code_verifier` (**no `state`**).
6. Deserialize exact `TokenResponse`.
7. Compute `expires_at = now + expires_in - 30s` (clock skew buffer) and create `StoredCredentials`.
8. Persist credentials (pretty JSON + restrictive permissions).
9. Use `access_token` to call `GET https://api.x.com/2/users/me` (Bearer auth) to prove success.

---

## 5. HTTP Details & Quirks Observed

### Token Response Headers (selected / notable)

- `content-type: application/json; charset=utf-8`
- Multiple `set-cookie` for `guest_id*`, `personalization_id`, `__cf_bm`
- `cache-control: no-cache, no-store, must-revalidate...`
- `x-twitter-response-tags: BouncerCompliant`
- `content-disposition: attachment; filename=json.json` (unusual)
- Cloudflare / X-specific headers (`cf-ray`, `x-transaction-id`, `perf`, `x-served-by`, etc.)
- `strict-transport-security`, `x-content-type-options: nosniff`, etc.

Full headers were written to `x-token-response-headers.json`.

### Scopes Used

`tweet.read users.read bookmark.read offline.access`

---

## 6. Generated Artifact Files

| File                              | Contents |
|-----------------------------------|----------|
| `x-token-response-raw.json`       | Exact raw JSON body from token endpoint |
| `x-token-response-headers.json`   | All response headers as a map |
| `xbook-spike-creds.json`          | Serialized `StoredCredentials` (600 perms) |

---

## 7. Key Observations & Lessons (from code comments + run output)

- `state` is echoed verbatim by X in the redirect and must be verified client-side. It is **not** sent during token exchange.
- `expires_in` is numeric seconds; application must convert to absolute `expires_at` (with skew).
- `offline.access` scope is required to receive a `refresh_token`.
- Redirect URI `http://127.0.0.1` (no port, no path) worked for local testing (expected 404 on landing page is normal).
- The authorization code is short-lived (~30s).
- `ureq` + `serde` + `url` provided a very lightweight stack sufficient for the spike.
- All transient secrets (verifier, state, code) are kept only in memory.

---

## 8. Next Steps for Real Application

- Extract reusable PKCE + OAuth client into a proper library/module.
- Add proper secret management (env vars, keychain, etc.).
- Implement token refresh logic using the stored `refresh_token`.
- Add robust error handling, retry, and logging.
- Use a real redirect server or loopback listener instead of manual copy/paste.
- Add configuration for `CLIENT_ID`, scopes, redirect URI.
- Consider `oauth2` crate or a dedicated X/Twitter client library for production.

---

**Report generated from:** `src/main.rs` + `cargo run` output + generated JSON artifacts.  
Code and data shapes reflect the spike implementation and execution; sensitive values are redacted.