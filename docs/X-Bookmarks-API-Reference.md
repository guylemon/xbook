# X Bookmarks API Reference

**For applications that list, export, or manage a user's X (Twitter) bookmarks.**

This document summarizes the bookmark-related endpoints available in the X API v2, based on official documentation and details discussed in this development conversation. It focuses on the information needed to build applications that retrieve ("make a list of") all bookmarks for an authenticated user.

> **Scope**: This document records endpoint details, authentication requirements, rate limits, pricing, and high-level usage patterns. It does **not** contain implementation code for any bookmark application.

---

## Table of Contents

- [Overview](#overview)
- [Available Bookmark Endpoints](#available-bookmark-endpoints)
- [Primary Endpoint: Get Bookmarks](#primary-endpoint-get-bookmarks)
- [Bookmark Folders](#bookmark-folders)
- [Manage Bookmarks (Create / Delete)](#manage-bookmarks-create--delete)
- [Authentication Requirements](#authentication-requirements)
- [Rate Limits](#rate-limits)
- [Pricing and Cost Model](#pricing-and-cost-model)
- [Basic Usage Patterns for Bookmark Applications](#basic-usage-patterns-for-bookmark-applications)
- [Limitations and Considerations](#limitations-and-considerations)
- [Key Resources](#key-resources)

---

## Overview

X provides a set of Bookmarks endpoints under the v2 API that allow an authenticated user to:

- Retrieve their bookmarked posts (the primary use case for "listing all bookmarks").
- Organize bookmarks into folders.
- Programmatically add or remove bookmarks.

Bookmarks are **private** to the user. The API only permits access to the authenticated user's own bookmarks.

The main listing endpoint returns results in the platform's default order (typically newest bookmarks first). There is no server-side parameter to sort by bookmark creation date ascending.

---

## Available Bookmark Endpoints

| Method | Endpoint Path                                      | Description                              | Category  |
|--------|----------------------------------------------------|------------------------------------------|-----------|
| GET    | `/2/users/{id}/bookmarks`                          | Retrieve bookmarked Posts                | Lookup    |
| GET    | `/2/users/{id}/bookmarks/folders`                  | List the user's bookmark folders         | Folders   |
| GET    | `/2/users/{id}/bookmarks/folders/{folder_id}`      | Retrieve Posts inside a specific folder  | Folders   |
| POST   | `/2/users/{id}/bookmarks`                          | Bookmark a Post                          | Manage    |
| DELETE | `/2/users/{id}/bookmarks/{tweet_id}`               | Remove a bookmark                        | Manage    |

All endpoints require the `{id}` path parameter to match the authenticated user.

---

## Primary Endpoint: Get Bookmarks

**`GET https://api.x.com/2/users/{id}/bookmarks`**

Retrieves a list of Posts that the authenticated user has bookmarked.

### Path Parameters
- `id` (required): The user ID of the authenticated source user. Must match the owner of the access token.

### Query Parameters (Key Ones)
- `max_results`: Integer (1–100). Maximum number of results per page. Default is lower.
- `pagination_token`: String. Used to fetch the next page of results.
- `tweet.fields`: Comma-separated list of fields to return for each Tweet (e.g., `text,created_at,author_id,public_metrics,referenced_tweets`).
- `expansions`: Comma-separated list to expand related objects (e.g., `author_id`, `attachments.media_keys`, `referenced_tweets.id`).
- `user.fields`, `media.fields`, `poll.fields`, `place.fields`: Additional fields for expanded objects.

### Response Structure
```json
{
  "data": [ /* array of Tweet objects */ ],
  "includes": { /* expanded objects (users, media, etc.) */ },
  "meta": {
    "result_count": 100,
    "next_token": "b26v5..."
  }
}
```

### Pagination
- Use the `next_token` value from the `meta` object in subsequent requests.
- Continue until `next_token` is absent or null.
- Typical pattern for "get all bookmarks": loop with `max_results=100`.

**Important**: The API does not return a separate `bookmarked_at` timestamp. Results are ordered by when the user bookmarked the item (newest first on the platform), but only the tweet's `created_at` is available in the response.

---

## Bookmark Folders

Folders allow users to organize bookmarks on the X platform (available to Premium users in the web/app UI).

### List Folders
**`GET /2/users/{id}/bookmarks/folders`**

Returns folder objects with `id` and `name`.

Supports pagination (`max_results`, `pagination_token`).

Rate limit is lower than the main bookmarks endpoint.

### Get Bookmarks in a Folder
**`GET /2/users/{id}/bookmarks/folders/{folder_id}`**

Retrieves the Posts inside one specific folder.

Supports the same pagination and field expansion parameters as the main bookmarks endpoint.

---

## Manage Bookmarks (Create / Delete)

These endpoints allow adding and removing bookmarks programmatically.

- `POST /2/users/{id}/bookmarks` — Body: `{ "tweet_id": "..." }`
- `DELETE /2/users/{id}/bookmarks/{tweet_id}`

These are not required for a read-only "list all bookmarks" application but may be useful for full-featured tools.

---

## Authentication Requirements

**User context authentication is mandatory.**

- **Supported flows**: OAuth 2.0 Authorization Code Flow with PKCE (recommended) or 3-legged OAuth 1.0a.
- **App-only Bearer tokens do not work** for any bookmark endpoints.
- The `{id}` in all paths must correspond to the user who authorized the token.

### Required / Recommended Scopes (OAuth 2.0)
- `bookmark.read` — Required to read bookmarks.
- `users.read` — Recommended (to resolve user info).
- `tweet.read` — Recommended (to read full tweet content and metadata).
- `offline.access` — Recommended if you need long-lived refresh tokens.

The authenticated user must explicitly authorize the application and grant the `bookmark.read` scope.

---

## Rate Limits

All limits are **per-user** (tied to the authorizing user) in 15-minute windows:

- `GET /2/users/:id/bookmarks`: **180 requests / 15 min**
- `GET /2/users/:id/bookmarks/folders`: **50 requests / 15 min**
- `GET /2/users/:id/bookmarks/folders/{folder_id}`: **50 requests / 15 min**
- Manage endpoints (POST/DELETE bookmark): **50 requests / 15 min**

With `max_results=100`, one can theoretically retrieve up to ~18,000 bookmarks per 15-minute window (subject to actual number of bookmarks and other limits).

Always respect the `x-rate-limit-*` response headers.

---

## Pricing and Cost Model

The X API uses **pay-per-use** credit-based billing (no fixed monthly fees for standard access).

### Key Points for Bookmark Applications
- Charged **per resource returned** (i.e., per unique bookmarked Post), **not** per HTTP request.
- **Owned Reads discount** (when applicable):
  - `GET /2/users/{id}/bookmarks` qualifies for **$0.001 per resource** when the authenticated user is also the owner of the developer app.
  - This is significantly cheaper than the standard "Posts: Read" rate of **$0.005 per resource**.
- Bookmark write operations (create/delete): **$0.005 per request**.
- **Deduplication**: Resources are generally deduplicated within a 24-hour UTC window. Re-fetching the same bookmark the same day usually does not incur duplicate charges.
- Expanded objects (users, media, etc.) may incur additional charges at their respective rates.

**Example**: Fetching 5,000 bookmarks (50 pages of 100) would cost approximately **$5** at the Owned Reads rate (before deduplication benefits).

Monitor usage and set spending limits in the Developer Console.

---

## Basic Usage Patterns for Bookmark Applications

For an application whose goal is to "make a list of all X bookmarks" (export, backup, search, or organize), the typical high-level flow is:

1. **Onboard the developer** (see the companion `X-API-Onboarding-Guide.md`).
2. **Obtain user authorization** via OAuth 2.0 PKCE with at least the `bookmark.read` scope.
3. **Discover the user's ID** (via `GET /2/users/me` if not already known).
4. **Fetch bookmarks** using the primary `GET /2/users/{id}/bookmarks` endpoint.
5. **Paginate fully** until no `next_token` remains.
6. **Optionally**:
   - Fetch folder list first.
   - Fetch contents per folder using the folder-specific endpoint.
7. **Enrich data** by requesting appropriate `tweet.fields` and `expansions` (author, media, metrics, etc.).
8. **Store or export** the results (JSON, CSV, database, etc.).
9. **Handle operational concerns**:
   - Rate limit backoff using response headers.
   - Cost tracking (especially for users with very large bookmark libraries).
   - Incremental syncs (future runs can start from recent bookmarks to reduce cost).

### Recommended Fields for Most Export Use Cases
- `text`, `created_at`, `author_id`, `public_metrics`, `referenced_tweets`, `entities`
- Expand `author_id` and `attachments.media_keys` when full context is desired.

### Cost & Efficiency Tips
- Start with minimal fields during initial development.
- Leverage the Owned Reads pricing by ensuring the app owner is the same as the bookmark owner.
- Use deduplication behavior for repeated syncs.
- Consider fetching folders separately if the user wants organized output.

---

## Limitations and Considerations

- **No bookmark timestamp**: The API does not expose when a bookmark was created (only the original tweet's `created_at`).
- **No server-side filtering by bookmark date**: To filter recent bookmarks, the full list (or a large portion) must be fetched and filtered client-side.
- **Pagination behavior**: Some users have reported that pagination can terminate earlier than expected in certain accounts.
- **Web UI differences**: The official X website also lacks easy ascending sort by bookmark date. Folders exist but do not provide advanced sorting controls.
- **Scale**: Very large bookmark collections (tens of thousands) will consume both rate limit quota and credits. Plan for incremental approaches.
- **Privacy**: All bookmark data is private. Applications must handle it securely and respect user revocation of authorization.

---

## Key Resources

- Official Bookmarks Introduction: https://docs.x.com/x-api/posts/bookmarks/introduction
- Get Bookmarks Endpoint: https://docs.x.com/x-api/users/get-bookmarks
- Get Bookmark Folders: https://docs.x.com/x-api/users/get-bookmark-folders
- Get Bookmarks by Folder: https://docs.x.com/x-api/users/get-bookmarks-by-folder-id
- Rate Limits: https://docs.x.com/x-api/fundamentals/rate-limits
- Pricing (Owned Reads): https://docs.x.com/x-api/getting-started/pricing
- OAuth 2.0 PKCE Guide: https://docs.x.com/fundamentals/authentication/oauth-2-0/authorization-code

---

**Related Document in This Project**
- `X-API-Onboarding-Guide.md` — Covers the developer account, app creation, authentication setup, and billing prerequisites.

---

*This document captures the bookmark endpoint details, authentication rules, costs, and usage considerations discussed during the conversation about building an X bookmarks listing/export application. Information is current as of the 2026 X API documentation referenced in the chat.*