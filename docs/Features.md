# XBook Features

This document describes the high-level, user-visible features and use cases for XBook as Gherkin specifications. These features capture the intended behavior from the user's perspective and avoid implementation details.

The application requires the user to authenticate with X using the OAuth 2.0 Authorization Code Flow with PKCE. Because it is a terminal application that may run without a browser, authentication is completed by the user opening an authorization URL in a browser, authorizing access, and pasting the resulting redirect URL (from the browser address bar) back into the application.

### Relation to Architecture.md

[`Architecture.md`](Architecture.md) is the **system-design authority**. Where this document and Architecture describe the same behavior, they must agree. In particular:

- **Sync policy (R-403):** By default, the TUI shows **locally cached** bookmarks on launch and after auth and does **not** automatically fetch from X. The operator triggers sync manually (CLI `xbook sync`, or TUI sync per roadmap R-401). Setting `XBOOK_SYNC_ON_STARTUP=true` restores automatic background sync at launch and post-auth. See Architecture §5.6 and §7.2.
- **MVP vs target:** Scenarios tagged **(deferred)** match Appendix B trims or [`Roadmap.md`](Roadmap.md) items (e.g. distinct auth errors, dynamic palette, detail metadata, stale-data copy). The **opt-in automatic sync** scenario documents `XBOOK_SYNC_ON_STARTUP=true` behavior. Untagged scenarios are the current intended default unless implementation is still pending.

---

## Feature: Authentication

```gherkin
Feature: Authentication
  As a user
  I want to connect the application to my X account
  So that it can retrieve my private bookmarks

  Scenario: First launch with no stored credentials starts authentication
    Given the application has never been run before
    And no credentials are stored on the system
    When the user launches the application
    Then the main view displays instructions for authenticating with X
    And the application displays a unique authorization URL
    And the application prompts for the redirect URL
    And authentication-related commands are available in the command palette (deferred)

  Scenario: Pasting a valid redirect URL completes authentication
    Given the application is displaying an authorization URL and waiting for the redirect URL
    When the user pastes a valid redirect URL obtained after authorizing in the browser
    Then the application accepts the redirect URL
    And the application obtains and securely stores credentials
    And the authentication view is replaced by the bookmark list view
    And the command palette updates to show normal list and view commands

  Scenario: Pasting a malformed or unrelated URL shows an error and keeps the prompt available
    Given the application is waiting for the redirect URL to be pasted
    When the user pastes text that is not a valid redirect URL from X
    Then the application displays a clear error message
    And the authorization URL remains available for the user to try again

  Scenario: Pasting an expired authorization code shows an error and recovery option (deferred)
    Given the application is waiting for the redirect URL to be pasted
    And the generated authorization URL has expired
    When the user pastes the redirect URL containing the expired code
    Then the application displays an error that the authorization code has expired
    And the application offers an option to generate a new authorization URL

  Scenario: Declining authorization does not authenticate the application (deferred)
    Given the application is waiting for authentication input
    When the user pastes a redirect URL indicating that authorization was declined
    Then the application displays a message that authorization was not granted
    And the application offers an option to generate a new authorization URL
    And no credentials are stored

  Scenario: Network or server error during token exchange displays an error
    Given the application has received a valid redirect URL from the user
    When the application attempts to exchange the code for tokens
    And a network error or server error occurs
    Then the application displays an appropriate error message

  Scenario: Security validation failure rejects the redirect URL (deferred)
    Given the application is processing a pasted redirect URL
    When the pasted URL fails internal validation
    Then the application displays a security-related error
    And no credentials are stored

  Scenario: Restarting authentication from an error state generates a fresh URL
    Given the application is in any authentication error state
    When the user chooses to restart or request a new link
    Then previous partial state is cleared
    And a fresh authorization URL is generated and displayed

  Scenario: User can quit from the authentication screen
    Given the application is showing authentication instructions
    When the user activates the quit command
    Then the application exits without storing any partial credentials
```

---

## Feature: Credential Reuse, Refresh, and Re-authentication

```gherkin
Feature: Credential Reuse, Refresh, and Re-authentication
  As a user
  I want the application to maintain or reset authentication as needed
  So that I can use it over time without unnecessary browser authorization

  Scenario: Launching with valid stored credentials loads cached bookmarks without prompting
    Given the application has been authenticated previously
    And valid credentials are stored on the system
    When the user launches the application
    Then the application uses the stored credentials without prompting for authentication
    And locally cached bookmarks are loaded and displayed in the main content list view
    And the application does not automatically fetch bookmarks from X unless startup sync is enabled

  Scenario: Expired access token is refreshed transparently
    Given the application has stored credentials including a refresh token
    And the access token has expired since the last run
    When the user launches the application
    Then the application automatically uses the refresh token to obtain a new access token
    And the updated credentials are saved
    And locally cached bookmarks are loaded and displayed successfully
    And the user does not see an authentication prompt

  Scenario: Invalid stored credentials require re-authentication
    Given the application has stored credentials
    When the user launches the application
    And the stored credentials are rejected by X
    Then the application informs the user that re-authentication is required
    And the application displays a fresh authorization URL

  Scenario: User triggers re-authentication from the command palette (deferred)
    Given the application is running with valid credentials
    And the user is viewing the bookmark list
    When the user activates the command palette
    And the user selects the re-authenticate command
    Then the application clears the current credentials
    And the application displays a new authorization URL
```

---

## Feature: Logging Out

```gherkin
Feature: Logging Out
  As a user
  I want to log out of the application
  So that my credentials are removed from the local machine

  Scenario: User logs out via command palette (deferred)
    Given the application is running with stored credentials
    And the bookmark list is visible
    When the user activates the command palette
    And the user selects the log out command
    Then the application removes all stored credentials
    And the user is returned to the authentication instructions view

  Scenario: After logout the next launch requires authentication
    Given the user has logged out
    When the user launches the application again
    Then the application requires authentication

  Scenario: Logout preserves cached bookmarks but prevents new sync without authentication (deferred)
    Given the application has previously synced bookmarks
    And the user logs out
    Then previously loaded bookmarks may still be visible
    When any attempt to sync new data is made
    Then the authentication flow is triggered
```

---

## Feature: Bookmark Synchronization and Offline Startup

```gherkin
Feature: Bookmark Synchronization and Offline Startup
  As a user
  I want to see my cached bookmarks when I open the application and fetch updates when I choose
  So that I can browse offline-first without incurring API cost on every launch

  Scenario: Launch and post-auth show cached bookmarks without automatic fetch
    Given the user is authenticated with valid stored credentials
    And zero or more bookmarks are stored locally
    When the user launches the application or completes authentication
    Then the main content list view displays locally cached bookmarks immediately
    And the application does not automatically connect to X to fetch bookmarks
    And the user may trigger a bookmark sync when they want updates

  Scenario: First-time authentication may show an empty list until the user syncs
    Given the user has just completed authentication by pasting a valid redirect URL for the first time
    And no bookmarks have been synced to the local store yet
    When the application transitions to the bookmark list view
    Then the main content list view may show no bookmarks
    And appropriate messaging indicates how to load bookmarks from X

  Scenario: User triggers bookmark sync manually
    Given the user is authenticated
    When the user activates a sync command from the TUI or CLI
    Then the application connects to X and fetches bookmarks
    And new or updated bookmarks are merged into the local store
    And the main content list view reflects the updated data

  Scenario: Startup with opt-in automatic sync refreshes the local list
    Given automatic sync on startup is enabled
    And the application has previously loaded bookmarks
    And the user has authenticated in a prior session
    And the user has added new bookmarks on X since the last run
    When the user launches the application
    Then the application uses stored credentials, refreshing if necessary
    And the application displays previously saved bookmarks immediately
    And the application fetches any new bookmarks from X in the background
    And the main content list view shows the complete updated list when the sync completes

  Scenario: Offline launch with cached bookmarks shows local data
    Given the application has not been used for a long time
    And previously retrieved bookmarks are stored locally
    And there is no internet connection
    When the user launches the application
    Then the main content list view displays the previously cached bookmarks
    And no automatic fetch from X is attempted

  Scenario: Offline launch indicates stale data (deferred)
    Given the application has not been used for a long time
    And previously retrieved bookmarks are stored locally
    And there is no internet connection
    When the user launches the application
    Then the application indicates that the displayed bookmarks may not include recent changes

  Scenario: User can navigate and view cached bookmarks while offline
    Given the application is running with previously cached bookmarks
    And there is no internet connection
    When the user navigates the list and opens a selected bookmark
    Then the selection moves through the cached bookmark list
    And the application displays the cached content of the bookmark
```

---

## Feature: Viewing the Bookmark List

```gherkin
Feature: Viewing the Bookmark List
  As a user
  I want to see my bookmarked posts in a list
  So that I can browse and find specific bookmarks

  Scenario: Bookmarks are displayed in the main view
    Given the user is authenticated
    And the application has loaded the user's bookmarks
    When the main view is shown
    Then the bookmarks appear in the main content list view
    And a command palette is visible below the list

  Scenario: Empty bookmark list after sync shows appropriate empty-state messaging
    Given the user is authenticated
    And the user has synced and has no bookmarks on X
    When the main content list view is shown
    Then the main content list view shows no bookmarks
    And appropriate messaging is displayed

  Scenario: Empty cache before first sync shows appropriate messaging
    Given the user is authenticated
    And the user has not yet synced bookmarks to the local store
    When the main content list view is shown
    Then the main content list view shows no bookmarks
    And appropriate messaging indicates how to sync bookmarks from X
```

---

## Feature: Navigating the Bookmark List

```gherkin
Feature: Navigating the Bookmark List
  As a user
  I want to scroll through my list of bookmarks using the keyboard
  So that I can review them efficiently without using a mouse

  Scenario: Moving selection down
    Given the bookmark list is displayed
    And the list contains multiple bookmarks
    When the user presses the "J" key or the down arrow key
    Then the selection moves down one item

  Scenario: Moving selection up
    Given the bookmark list is displayed
    And the selection is not at the top
    When the user presses the "K" key or the up arrow key
    Then the selection moves up one item

  Scenario: Moving above the top boundary has no effect
    Given the selection is at the first bookmark
    When the user presses the "K" key or the up arrow key
    Then the selection remains at the first item

  Scenario: Moving below the bottom boundary has no effect
    Given the selection is at the last bookmark
    When the user presses the "J" key or the down arrow key
    Then the selection remains at the last item
```

---

## Feature: Viewing Bookmark Contents

```gherkin
Feature: Viewing Bookmark Contents
  As a user
  I want to open a selected bookmark to read its full content
  So that I can review the original post

  Scenario: Opening a bookmark
    Given the bookmark list is displayed
    And a bookmark is selected
    When the user presses the Enter key
    Then the application displays the contents of the bookmark
    And the user is shown the tweet view

  Scenario: Bookmark content includes original post details (deferred)
    Given the user has opened a bookmark
    Then the tweet view shows the full content of the bookmarked post
    And relevant metadata such as author and timestamp is visible
```

---

## Feature: Navigating Within the Tweet View

```gherkin
Feature: Navigating Within the Tweet View
  As a user
  I want to scroll through the content of a long bookmark
  So that I can read the entire post when it exceeds the visible area

  Scenario: Scrolling down in the tweet view
    Given the user is viewing a bookmark's contents
    And the content is longer than the visible area
    When the user presses the "J" key or the down arrow key
    Then the content scrolls down

  Scenario: Scrolling up in the tweet view
    Given the user is viewing a bookmark's contents
    And the view has been scrolled down
    When the user presses the "K" key or the up arrow key
    Then the content scrolls up
```

---

## Feature: Closing the Bookmark View

```gherkin
Feature: Closing the Bookmark View
  As a user
  I want to dismiss the bookmark content view and return to the list
  So that I can continue browsing other bookmarks

  Scenario: Closing the view with Escape
    Given the user is viewing a bookmark's contents
    When the user presses the Escape key
    Then the tweet view is closed
    And the user returns to the main bookmark list view
    And the previously selected bookmark remains selected
```

---

## Feature: Sorting the Bookmark List

```gherkin
Feature: Sorting the Bookmark List
  As a user
  I want to change the sort order of bookmarks by the creation date of the original post
  So that I can view bookmarks in chronological or reverse chronological order of when the posts were created

  Scenario: Sorting bookmarks by post creation date
    Given the bookmark list is displayed
    When the user activates an ascending or descending sort shortcut
    Then the list is reordered by the post's creation date (the `created_at` field on Tweet objects returned by the `/2/users/{id}/bookmarks` endpoint) in the selected direction

  Scenario: Toggling between sort directions
    Given the list is sorted in one direction by post creation date
    When the user activates the sort shortcut for the opposite direction
    Then the list order is reversed
```

---

## Feature: Command Palette and Tabbed User Interface

```gherkin
Feature: Command Palette and Tabbed User Interface
  As a user
  I want discoverable commands in an organized interface
  So that I know what actions are available at each step

  Scenario: Main content is presented in the primary tab view
    Given the application has launched successfully
    Then the primary view shows the bookmark list as the main content area
    And the interface uses a tabbed layout structure

  Scenario: Command palette shows context-specific selectable commands (deferred)
    Given the application is running
    When the user is in the bookmark list, tweet view, or authentication view
    Then the command palette is displayed below the main content area
    And it shows commands relevant to the current view

  Scenario: Command palette region shows view-appropriate key guidance
    Given the application is running
    When the user is in the bookmark list, tweet view, or authentication view
    Then a command palette region is displayed below the main content area
    And it orients the user to key bindings available in the current view
```

---

*These features are derived from Draft-Description.md and describe observable end-user behavior. Authentication features describe the redirect-URL paste method for OAuth 2.0 Authorization Code Flow with PKCE. Sync defaults follow [`Architecture.md`](Architecture.md) §5.6 / §7.2 (R-403); deferred scenarios are tagged and tracked on [`Roadmap.md`](Roadmap.md).*
