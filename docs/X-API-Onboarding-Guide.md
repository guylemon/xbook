# X API Onboarding Guide

**For developers building applications that access X (Twitter) user data, such as bookmarks.**

This document provides the complete prerequisites and step-by-step instructions a developer must follow to gain access to the official X API. It focuses exclusively on account setup, app creation, authentication configuration, and billing.

> **Important**: This guide covers **only** the steps required to onboard to the X API as a developer. It does **not** include any code, implementation details, or architecture for a bookmark application.

---

## Table of Contents

- [Overview](#overview)
- [Prerequisites](#prerequisites)
- [Step-by-Step Onboarding](#step-by-step-onboarding)
  - [1. Prepare Your X Account](#1-prepare-your-x-account)
  - [2. Access the X Developer Console](#2-access-the-x-developer-console)
  - [3. Accept the Developer Agreement and Complete Your Profile](#3-accept-the-developer-agreement-and-complete-your-profile)
  - [4. Create a Developer App](#4-create-a-developer-app)
  - [5. Configure Authentication Settings](#5-configure-authentication-settings)
  - [6. Register Callback / Redirect URIs](#6-register-callback--redirect-uris)
  - [7. Set Up Billing and Purchase Credits](#7-set-up-billing-and-purchase-credits)
  - [8. Retrieve and Secure Your Credentials](#8-retrieve-and-secure-your-credentials)
  - [9. Verify Access with a Basic Test Call](#9-verify-access-with-a-basic-test-call)
- [Bookmark-Specific Requirements](#bookmark-specific-requirements)
- [Security Best Practices](#security-best-practices)
- [Key Resources](#key-resources)
- [Troubleshooting](#troubleshooting)

---

## Overview

The X API (formerly Twitter API) uses a **pay-per-use, credit-based** billing model with no fixed monthly subscriptions. Access is granted through the Developer Console at [console.x.com](https://console.x.com).

Applications that read private user data (such as bookmarks) require **user-context authentication** using OAuth 2.0 Authorization Code Flow with PKCE. App-only (Bearer token) authentication is insufficient for these endpoints.

---

## Prerequisites

Before beginning, ensure you have:

- A personal X account (x.com) that you control.
- A valid email address associated with the account.
- The ability to receive emails from X (for verification and important notices).
- A clear understanding of how your application will use the API (you will be asked to describe the use case).
- A plan for securely storing secrets (environment variables, secrets manager, etc.).
- (Recommended) A password manager or secure vault for credentials.

**Note**: You do **not** need a Premium X subscription for basic API access, although Bookmark Folders are a Premium user feature on the X platform.

---

## Step-by-Step Onboarding

### 1. Prepare Your X Account

1. Log in to [x.com](https://x.com) with the account you will use to manage the developer app.
2. Ensure the account is in good standing (not suspended or restricted).
3. Review X's [Developer Agreement and Policy](https://developer.x.com/en/developer-terms) (linked during signup).

### 2. Access the X Developer Console

1. Navigate to the Developer Console: [https://console.x.com](https://console.x.com)
2. Sign in with your X account.
3. You will be redirected to the new Developer Console (consumption-based / pay-per-use experience).

### 3. Accept the Developer Agreement and Complete Your Profile

1. Review and **accept** the Developer Agreement and Developer Policy.
2. Provide basic information about how you intend to use the API when prompted.
3. Complete any required profile fields (use case description, etc.).

Once complete, you will have a developer account and access to the console.

### 4. Create a Developer App

1. In the Developer Console, navigate to **Apps** (or look for a **Create App** / **New App** button on the dashboard).
2. Click **Create App**.
3. Fill in the required details:
   - **App Name** — A clear, unique name (this may be shown to users during OAuth authorization).
   - **Description** — Brief explanation of what the app does.
   - **Use Case** — Select the most appropriate category (e.g., "Personal tools", "Data analysis", "Automation").
4. Submit the form.

The app will be created immediately.

### 5. Configure Authentication Settings

This is the most important step for applications that access bookmarks.

1. Open your newly created app and go to its **Settings** or **Authentication** section.
2. Under **Authentication Settings**, choose **OAuth 2.0** (recommended for new applications).
   - You may also enable both OAuth 1.0a and OAuth 2.0 if needed.
3. Select the appropriate **App Type**:
   - **Web App** (Confidential) — if your backend can securely store a Client Secret.
   - **Native App** or **Single Page App** (Public) — use PKCE only (no Client Secret).
   - **Automated App / Bot** — for server-side automated processes.
4. Enable the OAuth 2.0 Authorization Code Flow with PKCE.

**Important for Bookmarks**:
- Bookmarks endpoints require **user context** (the authenticated X user must authorize your app).
- App-only Bearer tokens will **not** work for `GET /2/users/{id}/bookmarks`.

### 6. Register Callback / Redirect URIs

1. In the app settings, locate the **Callback URLs** (Redirect URIs) section.
2. Add all URLs where users will be sent after authorizing your application.
3. Rules:
   - URLs must match **exactly** (including protocol, port, and trailing slashes).
   - Maximum of 10 callback URLs per app.
   - Production: must use `https://`.
   - Local development: use `http://127.0.0.1` (not `localhost`).
4. Save the changes.

### 7. Set Up Billing and Purchase Credits

The X API is pay-per-use. You must purchase credits before making requests that consume resources.

1. In the Developer Console, navigate to the **Billing** or **Pricing** section (or the main dashboard).
2. Purchase an initial amount of credits (start small for development, e.g., $25–$100).
3. (Strongly recommended) Configure:
   - **Auto-recharge** — Set a threshold and recharge amount to avoid service interruptions.
   - **Spending limit** — Set a monthly cap, especially useful during development and testing.
4. Review current rates:
   - Most "Posts: Read" operations are **$0.005 per resource**.
   - **Owned Reads** (your own bookmarks via your own app) are discounted to **$0.001 per resource**.
   - Bookmark *write* actions (create/delete) are charged per request.

**Owned Reads Note**: When your app calls `GET /2/users/{id}/bookmarks` where `{id}` matches the authenticated user who owns the app, you receive the lower Owned Reads rate.

### 8. Retrieve and Secure Your Credentials

After creating the app and configuring OAuth 2.0, generate and copy your credentials immediately.

Typical credentials you will need:

| Credential       | Purpose                                      | Notes |
|------------------|----------------------------------------------|-------|
| **Client ID**    | Identifies your app for OAuth 2.0            | Always visible |
| **Client Secret**| Used by confidential clients (Web App, Bot)  | Shown only once |
| **API Key & Secret** | For OAuth 1.0a (if enabled)               | Shown only once |
| **Bearer Token** | App-only authentication (public data only)   | Regeneratable |

**Critical Security Steps**:
- Copy credentials **immediately** — they are often shown only once.
- Store them using environment variables or a secrets manager.
- **Never** commit credentials to version control.
- Add credential files to `.gitignore`.
- Rotate keys periodically.

### 9. Verify Access with a Basic Test Call

Before writing application logic, confirm everything works:

1. Use the **API Playground** in the Developer Console (if available) or a tool like curl / Postman.
2. Perform a simple user-context call such as:
   - `GET https://api.x.com/2/users/me`
3. Use your OAuth 2.0 user access token (obtained via the PKCE flow with at least `users.read` scope).

Successful response confirms your authentication and app configuration are correct.

---

## Bookmark-Specific Requirements

When building an application that lists X bookmarks, pay special attention to the following:

- **Authentication**: Must use **OAuth 2.0 Authorization Code Flow with PKCE** and user authorization. The user must grant the `bookmark.read` scope.
- **Required Scope**: `bookmark.read` (to read bookmarks). Add `users.read` and `tweet.read` for richer data.
- **User Context Only**: You can only retrieve bookmarks for the authenticated user. The `{id}` in the URL must match the token owner.
- **Owned Reads Pricing**: Bookmark lookups qualify for the reduced **$0.001 per resource** rate.
- **Rate Limits**: `GET /2/users/:id/bookmarks` has a per-user limit of 180 requests per 15 minutes.
- **Pagination**: Use `max_results` (up to 100) and `pagination_token` to retrieve all bookmarks.
- **Folders**: Separate endpoints exist for listing bookmark folders and fetching bookmarks within a specific folder (`/bookmarks/folders` and `/bookmarks/folders/{folder_id}`).

---

## Security Best Practices

- Use the principle of least privilege: request only the scopes you actually need.
- Store all secrets outside of source code.
- Implement proper token storage and refresh logic (use `offline.access` scope to obtain refresh tokens).
- Monitor usage and set spending limits in the Developer Console.
- Rotate credentials on a regular schedule and immediately if a compromise is suspected.
- Validate all callback URLs and state parameters during the OAuth flow to prevent CSRF and open redirect attacks.

---

## Key Resources

- **Developer Console**: [https://console.x.com](https://console.x.com)
- **Main Documentation Hub**: [https://docs.x.com](https://docs.x.com)
- **Apps Documentation**: [https://docs.x.com/fundamentals/developer-apps](https://docs.x.com/fundamentals/developer-apps)
- **Getting Access**: [https://docs.x.com/x-api/getting-started/getting-access](https://docs.x.com/x-api/getting-started/getting-access)
- **OAuth 2.0 Authorization Code + PKCE**: [https://docs.x.com/fundamentals/authentication/oauth-2-0/authorization-code](https://docs.x.com/fundamentals/authentication/oauth-2-0/authorization-code)
- **Authentication Mapping Guide** (scopes → endpoints)
- **Pricing & Billing**: [https://docs.x.com/x-api/getting-started/pricing](https://docs.x.com/x-api/getting-started/pricing)
- **Rate Limits**: [https://docs.x.com/x-api/fundamentals/rate-limits](https://docs.x.com/x-api/fundamentals/rate-limits)

---

## Troubleshooting

- **"Callback URL not approved"**: Ensure the redirect URI matches exactly (including slashes and protocol).
- **client-not-enrolled or similar errors**: Ensure the app is properly created in the current pay-per-use console and that you have purchased credits.
- **Missing Client ID / Secret**: Confirm OAuth 2.0 is enabled in the app's authentication settings.
- **403 / 401 on bookmarks endpoint**: Verify you are using a valid user access token (not Bearer token) and that the `bookmark.read` scope was granted.
- **Rate limit (429)**: Respect the `x-rate-limit-*` response headers. Implement backoff/retry logic.
- **Credits exhausted**: Add more credits or configure auto-recharge in the console.

---

**Document Version**: 2026-06  
**Purpose**: Developer onboarding prerequisites only. Implementation of bookmark retrieval logic is outside the scope of this guide.

---

*This guide is based on official X Developer Platform documentation (docs.x.com and console.x.com) as of June 2026. Always verify the latest details directly in the Developer Console, as the platform evolves.*