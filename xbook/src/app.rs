//! Top-level application state for the TUI event loop.

use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use crate::api::{
    XApiClient,
    users::{ApiUser, get_me},
};
use crate::auth::{AuthService, AuthSession};
use crate::error::{Error, SyncError, UiError};
use crate::persistence::{BookmarkSortOrder, Database, list_bookmarks};
use crate::storage::FileCredentialStore;
use crate::sync::{SyncCommand, SyncCoordinator, SyncEvent, SyncMode, SyncResult};

/// High-level view routing (Phase 4 adds detail).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppView {
    /// OAuth URL display + redirect paste input.
    Auth,
    /// Read-only bookmark list from local `SQLite` (Phase 3.3).
    List,
    /// Full-text view of one bookmarked post (Phase 4).
    Detail,
}

/// Scroll state for the tweet detail view (only meaningful in `AppView::Detail`).
#[derive(Clone, PartialEq)]
pub struct DetailUiState {
    /// Snapshot of the opened bookmark (cloned from list selection; not re-fetched on open).
    pub bookmark: crate::persistence::BookmarkRecord,
    /// Number of display rows scrolled from the top of the wrapped body text.
    pub scroll_offset: usize,
}

impl std::fmt::Debug for DetailUiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DetailUiState")
            .field(
                "bookmark",
                &format!("[tweet_id={}]", self.bookmark.tweet_id),
            )
            .field("scroll_offset", &self.scroll_offset)
            .finish()
    }
}

/// Cached bookmark rows and list navigation state (only meaningful in `AppView::List`).
#[derive(Clone, PartialEq)]
pub struct ListUiState {
    /// Rows loaded from `list_bookmarks` (default sort: newest `created_at` first).
    pub items: Vec<crate::persistence::BookmarkRecord>,
    /// Highlighted row index into `items`.
    pub selected: usize,
    /// Index of the first visible row when the list scrolls within the viewport.
    pub scroll_offset: usize,
}

impl std::fmt::Debug for ListUiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ListUiState")
            .field("items", &format!("[{} bookmarks]", self.items.len()))
            .field("selected", &self.selected)
            .field("scroll_offset", &self.scroll_offset)
            .finish()
    }
}

/// In-progress OAuth session and paste buffer (only meaningful in `AppView::Auth`).
#[derive(Clone)]
pub struct AuthUiState {
    pub session: AuthSession,
    /// User-typed redirect URL before Enter.
    pub input: String,
    /// When true, ignore printable key input until the in-flight submit finishes.
    pub busy: bool,
}

impl std::fmt::Debug for AuthUiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthUiState")
            .field("session", &self.session)
            .field("input", &"[redacted]")
            .field("busy", &self.busy)
            .finish()
    }
}

/// Optional authenticated user summary for welcome status / list header context.
#[derive(Debug, Clone, PartialEq)]
pub struct AuthenticatedUserSummary {
    pub name: String,
    pub username: String,
}

/// Default visible row count before the first draw updates [`App::last_visible_rows`].
const DEFAULT_LIST_VISIBLE_ROWS: usize = 18;

/// Default detail body row count before the first draw updates [`App::last_detail_visible_rows`].
const DEFAULT_DETAIL_VISIBLE_ROWS: usize = 18;

/// Default detail body width before the first draw updates [`App::last_detail_body_width`].
const DEFAULT_DETAIL_BODY_WIDTH: u16 = 78;

#[cfg(test)]
static SYNC_START_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Owns the background sync worker and the UI-facing channel ends.
pub(crate) struct SyncHandle {
    coordinator: SyncCoordinator,
    command_tx: Sender<SyncCommand>,
    event_rx: Receiver<SyncEvent>,
    /// Keeps a test event channel open until shutdown (avoids spurious `Disconnected`).
    #[cfg(test)]
    _test_event_tx_keepalive: Option<Sender<SyncEvent>>,
}

impl SyncHandle {
    /// Spawns the worker. Caller provides shared `db`, API client, and authenticated [`ApiUser`].
    pub(crate) fn start(db: Arc<Mutex<Database>>, client: XApiClient, user: ApiUser) -> Self {
        let mut coordinator = SyncCoordinator::start(db, client, user);
        let command_tx = coordinator.command_sender();
        let event_rx = coordinator.take_event_receiver();
        Self {
            coordinator,
            command_tx,
            event_rx,
            #[cfg(test)]
            _test_event_tx_keepalive: None,
        }
    }

    /// Returns a clone of the command sender for other threads.
    pub(crate) fn command_sender(&self) -> Sender<SyncCommand> {
        self.command_tx.clone()
    }

    /// Returns the event receiver for non-blocking [`Receiver::try_recv`] in the TUI loop.
    pub(crate) fn event_receiver(&self) -> &Receiver<SyncEvent> {
        &self.event_rx
    }

    /// Sends [`SyncCommand::Shutdown`] and joins the worker (blocking).
    ///
    /// # Errors
    ///
    /// Returns [`Error`] when the worker thread panicked.
    pub(crate) fn shutdown(self) -> Result<(), Error> {
        self.coordinator.shutdown()
    }

    /// Handle whose event receiver is disconnected (for `on_tick` disconnect tests).
    #[cfg(test)]
    fn with_disconnected_event_rx_for_test() -> Self {
        use crate::api::client::XApiClient;
        use crate::api::test_support::sample_access_token;

        let (_dir, db) = crate::persistence::open_test_db();
        let db = Arc::new(Mutex::new(db));
        let client = XApiClient::with_base_url(sample_access_token(), "http://127.0.0.1:1");
        let keeper = Self::start(
            db,
            client,
            ApiUser {
                id: "1234567890123456789".to_string(),
                username: "testuser".to_string(),
                name: "Test User".to_string(),
                profile_image_url: None,
            },
        );
        let (tx, rx) = std::sync::mpsc::channel();
        drop(tx);
        let SyncHandle {
            coordinator,
            command_tx,
            ..
        } = keeper;
        Self {
            coordinator,
            command_tx,
            event_rx: rx,
            #[cfg(test)]
            _test_event_tx_keepalive: None,
        }
    }

    /// Handle with pre-queued events on a test channel (for single-tick drain tests).
    #[cfg(test)]
    fn with_queued_events_for_test(events: Vec<SyncEvent>) -> Self {
        use crate::api::client::XApiClient;
        use crate::api::test_support::sample_access_token;

        let (_dir, db) = crate::persistence::open_test_db();
        let db = Arc::new(Mutex::new(db));
        let client = XApiClient::with_base_url(sample_access_token(), "http://127.0.0.1:1");
        let keeper = Self::start(
            db,
            client,
            ApiUser {
                id: "1234567890123456789".to_string(),
                username: "testuser".to_string(),
                name: "Test User".to_string(),
                profile_image_url: None,
            },
        );
        let (tx, rx) = std::sync::mpsc::channel();
        for event in events {
            let _ = tx.send(event);
        }
        let SyncHandle {
            coordinator,
            command_tx,
            ..
        } = keeper;
        Self {
            coordinator,
            command_tx,
            event_rx: rx,
            #[cfg(test)]
            _test_event_tx_keepalive: Some(tx),
        }
    }

    /// Handle with a disconnected command channel for send-failure tests.
    #[cfg(test)]
    fn with_disconnected_command_tx_for_test(disconnected_tx: Sender<SyncCommand>) -> Self {
        use crate::api::client::XApiClient;
        use crate::api::test_support::sample_access_token;

        let (_dir, db) = crate::persistence::open_test_db();
        let db = Arc::new(Mutex::new(db));
        let client = XApiClient::with_base_url(sample_access_token(), "http://127.0.0.1:1");
        let keeper = Self::start(
            db,
            client,
            ApiUser {
                id: "1234567890123456789".to_string(),
                username: "testuser".to_string(),
                name: "Test User".to_string(),
                profile_image_url: None,
            },
        );
        let SyncHandle {
            coordinator,
            event_rx,
            ..
        } = keeper;
        Self {
            coordinator,
            command_tx: disconnected_tx,
            event_rx,
            #[cfg(test)]
            _test_event_tx_keepalive: None,
        }
    }
}

/// Outcome of startup credential check before the TUI event loop runs.
pub(crate) enum AppBootstrap {
    /// Stored credentials are missing or unrecoverable; browser OAuth is required.
    NeedsAuth(AuthSession),
    /// Credentials are valid (possibly after proactive refresh) and the user profile was loaded.
    Authenticated {
        summary: AuthenticatedUserSummary,
        api_user: ApiUser,
    },
}

/// Top-level application state owned by the TUI loop.
pub struct App {
    pub view: AppView,
    /// User-facing status line (footer / views); use [`crate::error::Error::user_message()`]
    /// when surfacing errors.
    pub status_message: String,
    pub should_quit: bool,
    auth: Option<AuthUiState>,
    list: Option<ListUiState>,
    /// Opened bookmark when `view == Detail`.
    detail: Option<DetailUiState>,
    /// Active list sort order (toggled with `s` on List view).
    sort_order: BookmarkSortOrder,
    user: Option<AuthenticatedUserSummary>,
    /// Authenticated X user id + profile for [`SyncCoordinator`] (set when entering List).
    api_user: Option<ApiUser>,
    /// Background sync worker; `None` on Auth view or before first authenticated transition.
    sync: Option<SyncHandle>,
    /// When true, a [`SyncCommand::Run`] is in flight on the worker (avoid duplicate queue spam).
    sync_in_progress: bool,
    service: AuthService<FileCredentialStore>,
    db: Arc<Mutex<Database>>,
    /// List body height from the last draw; used by list navigation key handlers.
    last_visible_rows: usize,
    /// Detail body height from the last draw; used by detail scroll key handlers (Phase D).
    #[allow(dead_code)]
    last_detail_visible_rows: usize,
    /// Detail body width from the last draw; used by detail scroll key handlers (Phase D).
    #[allow(dead_code)]
    last_detail_body_width: u16,
    /// When true, launch/post-auth may autostart background sync (R-403 opt-in).
    sync_on_startup: bool,
    /// Monotonic id assigned when the sync worker is first started (tests only).
    #[cfg(test)]
    sync_start_generation: Option<u64>,
}

impl App {
    /// Loads credentials and returns an app routed to auth or the bookmark list.
    ///
    /// Mirrors the headless `run_auth_interactive` startup algorithm: proactively refreshes
    /// expired credentials, starts a fresh OAuth session when [`Error::needs_reauth`] is
    /// true, and returns fatal errors before the TUI starts.
    ///
    /// Fatal bootstrap failures (missing env vars, credential I/O, non-recoverable refresh
    /// errors) are returned as [`Err`] rather than an in-app view variant — the binary
    /// exits before entering the alternate screen, matching §2.5 `AppBootstrap::Fatal`
    /// intent via `Result` propagation.
    ///
    /// # Errors
    ///
    /// Returns [`Error`] when credential load/refresh fails with a non-recoverable error,
    /// when `start_auth` fails, when `get_me` fails for already-valid credentials, or when
    /// bookmark list load fails on the authenticated path.
    pub fn bootstrap(
        service: AuthService<FileCredentialStore>,
        db: Arc<Mutex<Database>>,
    ) -> Result<Self, Error> {
        let creds_result = service.ensure_valid_credentials();
        match creds_result {
            Ok(creds) => {
                let client = XApiClient::new(creds.access_token);
                let user = get_me(&client)?;
                let ApiUser {
                    id,
                    username,
                    name,
                    profile_image_url,
                } = user;
                Self::new(
                    service,
                    db,
                    AppBootstrap::Authenticated {
                        summary: AuthenticatedUserSummary {
                            name: name.clone(),
                            username: username.clone(),
                        },
                        api_user: ApiUser {
                            id,
                            username,
                            name,
                            profile_image_url,
                        },
                    },
                )
            }
            Err(err) if err.needs_reauth() => {
                let session = service.start_auth()?;
                Self::new(service, db, AppBootstrap::NeedsAuth(session))
            }
            Err(err) => Err(err),
        }
    }

    /// Builds app state after config/credential bootstrap (see task spec §2.5).
    ///
    /// # Errors
    ///
    /// Returns [`Error`] when bookmark list load fails on the authenticated bootstrap path.
    pub(crate) fn new(
        service: AuthService<FileCredentialStore>,
        db: Arc<Mutex<Database>>,
        initial: AppBootstrap,
    ) -> Result<Self, Error> {
        match initial {
            AppBootstrap::NeedsAuth(session) => {
                let sync_on_startup = service.sync_on_startup();
                Ok(Self {
                    view: AppView::Auth,
                    status_message: String::new(),
                    should_quit: false,
                    auth: Some(AuthUiState {
                        session,
                        input: String::new(),
                        busy: false,
                    }),
                    list: None,
                    detail: None,
                    sort_order: BookmarkSortOrder::CreatedAtDesc,
                    user: None,
                    api_user: None,
                    sync: None,
                    sync_in_progress: false,
                    service,
                    db,
                    last_visible_rows: DEFAULT_LIST_VISIBLE_ROWS,
                    last_detail_visible_rows: DEFAULT_DETAIL_VISIBLE_ROWS,
                    last_detail_body_width: DEFAULT_DETAIL_BODY_WIDTH,
                    sync_on_startup,
                    #[cfg(test)]
                    sync_start_generation: None,
                })
            }
            AppBootstrap::Authenticated { summary, api_user } => {
                let sync_on_startup = service.sync_on_startup();
                let mut app = Self {
                    view: AppView::List,
                    status_message: String::new(),
                    should_quit: false,
                    auth: None,
                    list: None,
                    detail: None,
                    sort_order: BookmarkSortOrder::CreatedAtDesc,
                    user: Some(summary),
                    api_user: Some(api_user),
                    sync: None,
                    sync_in_progress: false,
                    service,
                    db,
                    last_visible_rows: DEFAULT_LIST_VISIBLE_ROWS,
                    last_detail_visible_rows: DEFAULT_DETAIL_VISIBLE_ROWS,
                    last_detail_body_width: DEFAULT_DETAIL_BODY_WIDTH,
                    sync_on_startup,
                    #[cfg(test)]
                    sync_start_generation: None,
                };
                app.load_list_from_db()?;
                app.status_message = app.list_status_for_user();
                Ok(app)
            }
        }
    }

    /// Returns the in-progress auth UI state when [`AppView::Auth`] is active.
    #[must_use]
    pub fn auth_state(&self) -> Option<&AuthUiState> {
        self.auth.as_ref()
    }

    /// Returns the bookmark list state when [`AppView::List`] is active.
    #[must_use]
    pub fn list_state(&self) -> Option<&ListUiState> {
        self.list.as_ref()
    }

    /// Returns detail scroll state when [`AppView::Detail`] is active.
    #[must_use]
    pub(crate) fn detail_state(&self) -> Option<&DetailUiState> {
        self.detail.as_ref()
    }

    /// Returns the authenticated user summary when on the list view.
    #[must_use]
    pub fn user(&self) -> Option<&AuthenticatedUserSummary> {
        self.user.as_ref()
    }

    /// Returns the full authenticated profile for tests asserting Phase A `api_user` wiring.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn api_user_for_test(&self) -> Option<&ApiUser> {
        self.api_user.as_ref()
    }

    /// Starts the background sync worker and queues incremental sync when
    /// [`Self::sync_on_startup`] is true and the app is on [`AppView::List`].
    ///
    /// No-op when policy is manual-only (default). On worker start failure, sets
    /// `status_message` from [`Error::user_message()`] (same as current `submit_redirect` path).
    pub fn maybe_autostart_sync(&mut self) {
        if !self.sync_on_startup || self.view != AppView::List {
            return;
        }
        if let Err(err) = self.ensure_sync_started() {
            self.status_message = err.user_message();
        } else {
            self.request_background_sync(false);
        }
    }

    /// Starts the sync worker when authenticated and not already running.
    ///
    /// Uses [`AuthService::ensure_valid_credentials`] for a fresh access token and
    /// the stored [`ApiUser`] for the worker's [`SyncEngine`](crate::sync::SyncEngine) user id.
    ///
    /// # Errors
    ///
    /// Returns [`Error`] when the app is not on [`AppView::List`], when `api_user` is unset,
    /// or when [`AuthService::ensure_valid_credentials`] fails.
    ///
    /// Coordinator thread spawn panics are not caught here.
    pub fn ensure_sync_started(&mut self) -> Result<(), Error> {
        // Idempotent: the worker keeps the bearer token from first spawn. Phase C clears
        // `self.sync` on `SyncEvent::Failed` when `err.needs_reauth()` so the next call
        // refreshes credentials and spawns a fresh client.
        if self.sync.is_some() {
            return Ok(());
        }
        if self.view != AppView::List {
            return Err(UiError::Other("sync requires list view".to_string()).into());
        }
        let api_user = self
            .api_user
            .as_ref()
            .ok_or_else(|| UiError::Other("authenticated user profile not loaded".to_string()))?;
        let creds = self.service.ensure_valid_credentials()?;
        let client = XApiClient::new(creds.access_token);
        let handle = SyncHandle::start(Arc::clone(&self.db), client, api_user.clone());
        #[cfg(test)]
        {
            let generation =
                SYNC_START_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.sync_start_generation = Some(generation);
        }
        self.sync = Some(handle);
        Ok(())
    }

    /// Queues background sync when the worker is running and no sync is in flight.
    ///
    /// No-op when `sync` is [`None`] or [`Self::sync_in_progress`] is true.
    /// [`Self::sync_in_progress`] is set on [`SyncEvent::Started`] in [`Self::on_tick`] (Phase C).
    ///
    /// When the worker channel is disconnected, clears `sync` and sets a recoverable
    /// `status_message` so the next [`Self::ensure_sync_started`] can re-spawn.
    pub fn request_background_sync(&mut self, force_full: bool) {
        if self.sync_in_progress {
            return;
        }
        let Some(sync) = self.sync.as_ref() else {
            return;
        };
        if sync
            .command_sender()
            .send(SyncCommand::Run { force_full })
            .is_err()
        {
            self.clear_sync_worker();
            self.status_message = Error::from(SyncError::Other(
                "sync worker channel disconnected".to_string(),
            ))
            .user_message();
        }
    }

    /// Joins the sync worker. Safe to call when `sync` is [`None`].
    ///
    /// # Errors
    ///
    /// Returns [`Error`] when the worker thread panicked.
    pub fn shutdown_sync(&mut self) -> Result<(), Error> {
        if let Some(handle) = self.sync.take() {
            handle.shutdown()?;
        }
        Ok(())
    }

    /// Takes and shuts down the background sync worker (best-effort join).
    fn clear_sync_worker(&mut self) {
        let _ = self.shutdown_sync();
    }

    /// Updates the list body row count measured during draw (see `ui/tui.rs`).
    pub(crate) fn set_last_visible_rows(&mut self, rows: usize) {
        self.last_visible_rows = rows.max(1);
    }

    /// Updates the detail body row count measured during draw (see `ui/tui.rs`).
    pub(crate) fn set_last_detail_visible_rows(&mut self, rows: usize) {
        self.last_detail_visible_rows = rows.max(1);
    }

    /// Updates the detail body width measured during draw (see `ui/tui.rs`).
    pub(crate) fn set_last_detail_body_width(&mut self, width: u16) {
        self.last_detail_body_width = width.max(1);
    }

    /// Reads bookmarks from `SQLite` and resets list navigation state.
    ///
    /// Delegates to [`Self::reload_list_preserving_selection`] with no prior selection
    /// when the list is unset (bootstrap / post-auth).
    ///
    /// # Errors
    ///
    /// Returns [`Error`] when the database mutex is poisoned or `list_bookmarks` fails.
    fn load_list_from_db(&mut self) -> Result<(), Error> {
        self.reload_list_preserving_selection()
    }

    /// Reloads list items from `SQLite`, preserving selection by `tweet_id` when possible.
    ///
    /// Uses the app's active [`Self::sort_order`].
    ///
    /// # Errors
    ///
    /// Returns [`Error`] when the database mutex is poisoned or `list_bookmarks` fails.
    fn reload_list_preserving_selection(&mut self) -> Result<(), Error> {
        let selected_id = self
            .list
            .as_ref()
            .and_then(|list| list.items.get(list.selected))
            .map(|bookmark| bookmark.tweet_id.clone());

        let db = Self::lock_db(&self.db)?;
        let items = list_bookmarks(&db, self.sort_order)?;
        drop(db);

        let mut selected = 0;
        let mut scroll_offset = 0;
        if let Some(id) = selected_id
            && let Some(idx) = items.iter().position(|bookmark| bookmark.tweet_id == id)
        {
            selected = idx;
            scroll_offset = Self::scroll_offset_for_selection(selected, self.last_visible_rows);
        }

        self.list = Some(ListUiState {
            items,
            selected,
            scroll_offset,
        });
        Ok(())
    }

    /// Toggles between [`BookmarkSortOrder::CreatedAtDesc`] and [`BookmarkSortOrder::CreatedAtAsc`],
    /// then reloads the list preserving selection by `tweet_id`.
    ///
    /// # Errors
    ///
    /// Returns [`Error`] when the database mutex is poisoned or `list_bookmarks` fails.
    fn toggle_sort_order(&mut self) -> Result<(), Error> {
        self.sort_order = match self.sort_order {
            BookmarkSortOrder::CreatedAtDesc => BookmarkSortOrder::CreatedAtAsc,
            BookmarkSortOrder::CreatedAtAsc => BookmarkSortOrder::CreatedAtDesc,
        };
        self.reload_list_preserving_selection()
    }

    /// Scroll offset so `selected` stays within the last measured visible row window.
    fn scroll_offset_for_selection(selected: usize, visible_rows: usize) -> usize {
        if selected >= visible_rows {
            selected + 1 - visible_rows
        } else {
            0
        }
    }

    /// Builds a fresh [`ListUiState`] from the database (unit tests only).
    ///
    /// # Errors
    ///
    /// Returns [`Error`] when `list_bookmarks` fails.
    #[cfg(test)]
    fn fresh_list_state(
        db: &Database,
        sort_order: BookmarkSortOrder,
    ) -> Result<ListUiState, Error> {
        let items = list_bookmarks(db, sort_order)?;
        Ok(ListUiState {
            items,
            selected: 0,
            scroll_offset: 0,
        })
    }

    fn lock_db(db: &Arc<Mutex<Database>>) -> Result<std::sync::MutexGuard<'_, Database>, Error> {
        db.lock().map_err(|_| {
            Error::from(crate::error::UiError::Other(
                "database mutex poisoned".to_string(),
            ))
        })
    }

    fn list_status_for_user(&self) -> String {
        if self.list.as_ref().is_some_and(|list| list.items.is_empty()) {
            if self.sync_on_startup {
                "No bookmarks stored yet.".to_string()
            } else {
                "No bookmarks stored yet. Run xbook sync to fetch from X.".to_string()
            }
        } else if let Some(user) = self.user.as_ref() {
            format!("Welcome, {} (@{})!", user.name, user.username)
        } else {
            String::new()
        }
    }

    fn sync_mode_label(mode: SyncMode) -> &'static str {
        match mode {
            SyncMode::Full => "full",
            SyncMode::FullResume => "full resume",
            SyncMode::Incremental => "incremental",
        }
    }

    fn completed_status_message(&self, result: &SyncResult) -> String {
        if result.tweets_new > 0 {
            if result.api_stats.rate_limit_retries > 0 {
                format!(
                    "Sync complete: {} new bookmark{} (rate limit retries: {})",
                    result.tweets_new,
                    if result.tweets_new == 1 { "" } else { "s" },
                    result.api_stats.rate_limit_retries
                )
            } else {
                format!(
                    "Sync complete: {} new bookmark{}",
                    result.tweets_new,
                    if result.tweets_new == 1 { "" } else { "s" }
                )
            }
        } else {
            self.list_status_for_user()
        }
    }

    /// Applies one background-sync event to UI state.
    pub(crate) fn apply_sync_event(&mut self, event: SyncEvent) {
        match event {
            SyncEvent::Started { mode } => {
                self.sync_in_progress = true;
                self.status_message =
                    format!("Syncing bookmarks ({})…", Self::sync_mode_label(mode));
            }
            SyncEvent::Progress {
                pages_fetched,
                tweets_new,
            } => {
                self.sync_in_progress = true;
                self.status_message = format!("Syncing… {pages_fetched} pages, {tweets_new} new");
            }
            SyncEvent::Completed(result) => {
                self.sync_in_progress = false;
                self.status_message = self.completed_status_message(&result);
                if let Err(err) = self.reload_list_preserving_selection() {
                    self.status_message = err.user_message();
                }
            }
            SyncEvent::Failed(err) => {
                self.sync_in_progress = false;
                self.status_message = err.user_message();
                if err.needs_reauth() {
                    // Review P9: deliberate deviation from §2.4 prose — clear worker so
                    // `ensure_sync_started` re-spawns with a fresh token on next sync attempt.
                    self.clear_sync_worker();
                }
            }
        }
    }

    fn handle_sync_channel_disconnected(&mut self) {
        self.clear_sync_worker();
        self.sync_in_progress = false;
        self.status_message = Error::from(SyncError::Other(
            "sync worker channel disconnected".to_string(),
        ))
        .user_message();
    }

    /// Drains pending [`SyncEvent`] values from the background worker (non-blocking).
    pub fn on_tick(&mut self) {
        while let Some(sync) = self.sync.as_ref() {
            let event = match sync.event_receiver().try_recv() {
                Ok(event) => event,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.handle_sync_channel_disconnected();
                    break;
                }
            };
            self.apply_sync_event(event);
            if self.sync.is_none() {
                break;
            }
        }
    }

    /// Handles one crossterm key event. Returns `true` when the app should exit.
    ///
    /// Only [`crossterm::event::KeyEventKind::Press`] events are handled; release/repeat
    /// events are ignored.
    ///
    /// Global bindings apply on every view before view-specific routing.
    ///
    /// | Input | Action |
    /// |-------|--------|
    /// | Any view: `q` (no modifiers) | set `should_quit = true`, return `true` |
    /// | Any view: `Ctrl+c` | same as `q` |
    /// | Auth: printable `Char` | append to redirect input when not busy |
    /// | Auth: `Backspace` | pop redirect input when not busy |
    /// | Auth: `Enter` | submit redirect URL when not busy and trimmed input non-empty |
    /// | Auth: `r` | restart OAuth session when not busy and input is empty |
    /// | List: `j` / `Down` | move selection down |
    /// | List: `k` / `Up` | move selection up |
    /// | List: `Enter` | open detail for selected bookmark |
    /// | List: `s` | toggle sort order and reload list |
    /// | List: other keys | no-op, return `false` |
    /// | Detail: `j` / `Down` | scroll detail down |
    /// | Detail: `k` / `Up` | scroll detail up |
    /// | Detail: `Esc` | close detail, return to list |
    /// | Detail: other keys | no-op, return `false` |
    pub fn handle_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};

        if key.kind != KeyEventKind::Press {
            return false;
        }

        match key.code {
            KeyCode::Char('q') if key.modifiers.is_empty() => {
                self.should_quit = true;
                true
            }
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.should_quit = true;
                true
            }
            _ if self.view == AppView::Auth => self.handle_auth_key(key),
            _ if self.view == AppView::List => self.handle_list_key(key),
            _ if self.view == AppView::Detail => self.handle_detail_key(key),
            _ => false,
        }
    }

    fn handle_list_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::KeyCode;

        let Some(list) = self.list.as_mut() else {
            return false;
        };

        match key.code {
            KeyCode::Char('j') if key.modifiers.is_empty() => {
                list_move_down(list, self.last_visible_rows);
                false
            }
            KeyCode::Down => {
                list_move_down(list, self.last_visible_rows);
                false
            }
            KeyCode::Char('k') if key.modifiers.is_empty() => {
                list_move_up(list);
                false
            }
            KeyCode::Up => {
                list_move_up(list);
                false
            }
            KeyCode::Enter => {
                self.open_detail_from_selection();
                false
            }
            KeyCode::Char('s') if key.modifiers.is_empty() => {
                if let Err(err) = self.toggle_sort_order() {
                    self.status_message = err.user_message();
                }
                false
            }
            _ => false,
        }
    }

    fn handle_detail_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::KeyCode;

        match key.code {
            KeyCode::Esc => {
                self.close_detail();
                false
            }
            KeyCode::Char('j') if key.modifiers.is_empty() => {
                self.detail_scroll_down();
                false
            }
            KeyCode::Down => {
                self.detail_scroll_down();
                false
            }
            KeyCode::Char('k') if key.modifiers.is_empty() => {
                self.detail_scroll_up();
                false
            }
            KeyCode::Up => {
                self.detail_scroll_up();
                false
            }
            _ => false,
        }
    }

    fn detail_scroll_down(&mut self) {
        let Some(detail) = self.detail.as_mut() else {
            return;
        };
        let total_display_rows = crate::ui::views::tweet::wrapped_line_count(
            &detail.bookmark.text,
            self.last_detail_body_width,
        );
        detail_move_down(detail, self.last_detail_visible_rows, total_display_rows);
    }

    fn detail_scroll_up(&mut self) {
        let Some(detail) = self.detail.as_mut() else {
            return;
        };
        detail_move_up(detail);
    }

    /// Opens detail for the currently selected list row. No-op when list is empty or unset.
    fn open_detail_from_selection(&mut self) {
        let Some(list) = self.list.as_ref() else {
            return;
        };
        if list.items.is_empty() {
            return;
        }
        if let Some(bookmark) = list.items.get(list.selected) {
            self.detail = Some(DetailUiState {
                bookmark: bookmark.clone(),
                scroll_offset: 0,
            });
            self.view = AppView::Detail;
        }
    }

    /// Returns to list view, preserving list selection and sort order.
    fn close_detail(&mut self) {
        if self.view != AppView::Detail {
            return;
        }
        self.detail = None;
        self.view = AppView::List;
    }

    fn handle_auth_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::KeyCode;

        let Some(auth) = self.auth.as_mut() else {
            return false;
        };

        if auth.busy {
            return false;
        }

        match key.code {
            KeyCode::Char(ch) if key.modifiers.is_empty() => {
                if ch == 'r' && auth.input.is_empty() {
                    self.restart_auth();
                } else if !ch.is_control() {
                    auth.input.push(ch);
                }
                false
            }
            KeyCode::Backspace => {
                auth.input.pop();
                false
            }
            KeyCode::Enter if !auth.input.trim().is_empty() => {
                self.submit_redirect();
                false
            }
            _ => false,
        }
    }

    /// Exchanges the pasted redirect URL for credentials and transitions to
    /// [`AppView::List`] on success.
    ///
    /// HTTP runs only here (triggered by Enter), not during draw or idle key handling.
    /// The event loop blocks until the exchange and `get_me` complete; quit keys are
    /// unavailable during this window — acceptable for Phase 3.2 per task spec §2.6.
    ///
    /// When `complete_auth` succeeds but `get_me` fails, credentials remain persisted
    /// on disk while the UI stays on [`AppView::Auth`] so the operator can quit and
    /// relaunch (bootstrap will use the saved token) or press `r` with an empty input
    /// to start a fresh OAuth session.
    ///
    /// When `get_me` succeeds but bookmark load fails, credentials remain persisted
    /// while the UI stays on [`AppView::Auth`] with a recoverable status message so
    /// the operator can quit and relaunch (bootstrap will retry the load) or press `r`
    /// to start a fresh OAuth session. This path uses in-app recovery rather than
    /// returning [`Err`] because `submit_redirect` is synchronous inside the event loop.
    fn submit_redirect(&mut self) {
        let (session, redirect_url) = match self.auth.as_mut() {
            Some(auth) => {
                let redirect_url = auth.input.trim().to_string();
                auth.busy = true;
                (auth.session.clone(), redirect_url)
            }
            None => return,
        };
        self.status_message = "Exchanging authorization code…".to_string();

        match self.service.complete_auth(&session, redirect_url.as_str()) {
            Ok(creds) => match get_me(&XApiClient::new(creds.access_token)) {
                Ok(user) => {
                    let ApiUser {
                        id,
                        username,
                        name,
                        profile_image_url,
                    } = user;
                    let summary = AuthenticatedUserSummary {
                        name: name.clone(),
                        username: username.clone(),
                    };
                    match self.load_list_from_db() {
                        Ok(()) => {
                            self.user = Some(summary);
                            self.api_user = Some(ApiUser {
                                id,
                                username,
                                name,
                                profile_image_url,
                            });
                            self.status_message = self.list_status_for_user();
                            self.view = AppView::List;
                            self.auth = None;
                            self.maybe_autostart_sync();
                        }
                        Err(err) => {
                            self.user = None;
                            self.api_user = None;
                            self.status_message = err.user_message();
                            if let Some(auth) = self.auth.as_mut() {
                                auth.input.clear();
                                auth.busy = false;
                            }
                        }
                    }
                }
                Err(_err) => {
                    self.status_message = "Signed in, but could not load profile. Quit and relaunch, or press r to start over.".to_string();
                    if let Some(auth) = self.auth.as_mut() {
                        auth.input.clear();
                        auth.busy = false;
                    }
                }
            },
            Err(err) => {
                self.status_message = format!("{} Press r to try again.", err.user_message());
                if let Some(auth) = self.auth.as_mut() {
                    auth.input.clear();
                    auth.busy = false;
                }
            }
        }
    }

    /// Appends bracketed-paste text to the redirect input when on the auth view.
    pub fn handle_paste(&mut self, text: &str) {
        if self.view != AppView::Auth {
            return;
        }
        let Some(auth) = self.auth.as_mut() else {
            return;
        };
        if auth.busy {
            return;
        }
        for ch in text.chars() {
            if !ch.is_control() {
                auth.input.push(ch);
            }
        }
    }

    /// Starts a fresh OAuth session, clearing the redirect input and status line.
    fn restart_auth(&mut self) {
        match self.service.start_auth() {
            Ok(session) => {
                if let Some(auth) = self.auth.as_mut() {
                    auth.session = session;
                    auth.input.clear();
                    auth.busy = false;
                }
                self.status_message.clear();
            }
            Err(err) => {
                self.status_message = err.user_message();
            }
        }
    }

    #[cfg(test)]
    fn sync_is_some_for_test(&self) -> bool {
        self.sync.is_some()
    }

    #[cfg(test)]
    fn sync_start_generation_for_test(&self) -> Option<u64> {
        self.sync_start_generation
    }

    #[cfg(test)]
    fn sync_in_progress_for_test(&self) -> bool {
        self.sync_in_progress
    }

    #[cfg(test)]
    fn set_sync_in_progress_for_test(&mut self, in_progress: bool) {
        self.sync_in_progress = in_progress;
    }

    #[cfg(test)]
    fn clear_api_user_for_test(&mut self) {
        self.api_user = None;
    }

    #[cfg(test)]
    fn inject_disconnected_sync_for_test(&mut self) {
        let (tx, rx) = std::sync::mpsc::channel();
        drop(rx);
        self.sync = Some(SyncHandle::with_disconnected_command_tx_for_test(tx));
    }

    #[cfg(test)]
    fn inject_disconnected_event_sync_for_test(&mut self) {
        self.sync = Some(SyncHandle::with_disconnected_event_rx_for_test());
    }

    #[cfg(test)]
    fn inject_queued_sync_events_for_test(&mut self, events: Vec<SyncEvent>) {
        self.sync = Some(SyncHandle::with_queued_events_for_test(events));
    }

    #[cfg(test)]
    fn sync_event_recv_timeout_for_test(
        &self,
        timeout: std::time::Duration,
    ) -> Result<SyncEvent, std::sync::mpsc::RecvTimeoutError> {
        self.sync
            .as_ref()
            .expect("sync worker should be started")
            .event_receiver()
            .recv_timeout(timeout)
    }

    #[cfg(test)]
    fn sync_event_try_recv_for_test(&self) -> Result<SyncEvent, std::sync::mpsc::TryRecvError> {
        self.sync
            .as_ref()
            .expect("sync worker should be started")
            .event_receiver()
            .try_recv()
    }

    #[cfg(test)]
    fn reload_list_preserving_selection_for_test(&mut self) -> Result<(), Error> {
        self.reload_list_preserving_selection()
    }

    #[cfg(test)]
    fn last_detail_visible_rows_for_test(&self) -> usize {
        self.last_detail_visible_rows
    }

    #[cfg(test)]
    fn last_detail_body_width_for_test(&self) -> u16 {
        self.last_detail_body_width
    }

    #[cfg(test)]
    fn sort_order_for_test(&self) -> BookmarkSortOrder {
        self.sort_order
    }

    #[cfg(test)]
    fn set_sort_order_for_test(&mut self, order: BookmarkSortOrder) {
        self.sort_order = order;
    }

    #[cfg(test)]
    fn toggle_sort_order_for_test(&mut self) -> Result<(), Error> {
        self.toggle_sort_order()
    }

    #[cfg(test)]
    fn open_detail_from_selection_for_test(&mut self) {
        self.open_detail_from_selection();
    }

    #[cfg(test)]
    fn close_detail_for_test(&mut self) {
        self.close_detail();
    }
}

/// Moves list selection down, scrolling when the selection leaves the viewport.
pub(crate) fn list_move_down(state: &mut ListUiState, visible_rows: usize) {
    if state.items.is_empty() {
        return;
    }
    let last = state.items.len().saturating_sub(1);
    if state.selected >= last {
        return;
    }
    state.selected += 1;
    if state.selected >= state.scroll_offset + visible_rows {
        state.scroll_offset = state.selected + 1 - visible_rows;
    }
}

/// Moves list selection up, scrolling when the selection leaves the viewport.
pub(crate) fn list_move_up(state: &mut ListUiState) {
    if state.items.is_empty() || state.selected == 0 {
        return;
    }
    state.selected -= 1;
    if state.selected < state.scroll_offset {
        state.scroll_offset = state.selected;
    }
}

/// Scrolls detail content down by one row when more content exists below the viewport.
pub(crate) fn detail_move_down(
    state: &mut DetailUiState,
    visible_rows: usize,
    total_display_rows: usize,
) {
    if state.scroll_offset + visible_rows < total_display_rows {
        state.scroll_offset += 1;
    }
}

/// Scrolls detail content up by one row when `scroll_offset > 0`.
pub(crate) fn detail_move_up(state: &mut DetailUiState) {
    if state.scroll_offset > 0 {
        state.scroll_offset -= 1;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::thread;

    use chrono::Utc;
    use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
    use tiny_http::{Response as HttpResponse, Server, StatusCode as HttpStatusCode};

    use crate::api::client::with_test_api_base_url;
    use crate::api::test_support::{json_content_type_header, mock_api_server};
    use crate::auth::service::with_force_start_auth_fail;
    use crate::auth::test_support::{
        sample_config, sample_config_with_sync_on_startup, temp_store,
    };

    const MANUAL_ONLY_EMPTY_LIST_STATUS: &str =
        "No bookmarks stored yet. Run xbook sync to fetch from X.";
    use crate::auth::token::with_test_token_url;
    use crate::error::{ApiError, AuthError, Error, SyncError, UiError};
    use crate::persistence::{
        BookmarkRecord, BookmarkSortOrder, UserRecord, list_bookmarks, open_test_db,
        upsert_bookmark, upsert_user,
    };
    use crate::storage::{CredentialStore, StoredCredentials};

    use crate::sync::{SyncApiStats, SyncEvent, SyncMode, SyncResult};

    use super::{
        App, AppBootstrap, AppView, AuthUiState, AuthenticatedUserSummary, DetailUiState,
        ListUiState, SyncHandle, detail_move_down, detail_move_up, list_move_down, list_move_up,
    };

    const FIXTURE_TOKEN_JSON: &str = r#"{"token_type":"bearer","expires_in":7200,"access_token":"test-access-token-example","scope":"users.read tweet.read offline.access bookmark.read","refresh_token":"test-refresh-token-example"}"#;
    const FIXTURE_USERS_ME_JSON: &str =
        r#"{"data":{"id":"1234567890123456789","username":"example_user","name":"Example User"}}"#;

    fn key_event(kind: KeyEventKind, code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers,
            kind,
            state: crossterm::event::KeyEventState::NONE,
        }
    }

    fn test_db_arc() -> (tempfile::TempDir, Arc<Mutex<crate::persistence::Database>>) {
        let (dir, db) = open_test_db();
        (dir, Arc::new(Mutex::new(db)))
    }

    fn sample_author() -> UserRecord {
        UserRecord {
            id: "author1".to_string(),
            username: Some("author".to_string()),
            name: Some("Author One".to_string()),
            profile_image_url: None,
            fetched_at: None,
        }
    }

    fn sample_bookmark(tweet_id: &str, created_at: Option<&str>) -> BookmarkRecord {
        BookmarkRecord {
            tweet_id: tweet_id.to_string(),
            text: format!("Tweet text for {tweet_id}"),
            author_id: "author1".to_string(),
            created_at: created_at.map(str::to_string),
            lang: Some("en".to_string()),
            public_metrics: None,
            referenced_tweets: None,
            entities: None,
            raw_json: None,
        }
    }

    fn test_app_auth() -> App {
        let (_temp, store) = temp_store();
        let service = crate::auth::AuthService::new(sample_config(), store);
        let session = service.start_auth().expect("start_auth");
        let (_dir, db) = test_db_arc();
        App::new(service, db, AppBootstrap::NeedsAuth(session)).expect("new app")
    }

    fn test_app_auth_with_sync_on_startup() -> App {
        let (_temp, store) = temp_store();
        let service = crate::auth::AuthService::new(sample_config_with_sync_on_startup(), store);
        let session = service.start_auth().expect("start_auth");
        let (_dir, db) = test_db_arc();
        App::new(service, db, AppBootstrap::NeedsAuth(session)).expect("new app")
    }

    const TEST_API_USER_ID: &str = "1234567890123456789";

    fn mock_users_me_api_user() -> crate::api::users::ApiUser {
        crate::api::users::ApiUser {
            id: TEST_API_USER_ID.to_string(),
            username: "example_user".to_string(),
            name: "Example User".to_string(),
            profile_image_url: None,
        }
    }

    fn authenticated_bootstrap(summary: AuthenticatedUserSummary, id: &str) -> AppBootstrap {
        AppBootstrap::Authenticated {
            api_user: crate::api::users::ApiUser {
                id: id.to_string(),
                username: summary.username.clone(),
                name: summary.name.clone(),
                profile_image_url: None,
            },
            summary,
        }
    }

    fn test_app_list() -> App {
        let (_temp, store) = temp_store();
        let service = crate::auth::AuthService::new(sample_config(), store);
        let (_dir, db) = test_db_arc();
        App::new(
            service,
            db,
            authenticated_bootstrap(
                AuthenticatedUserSummary {
                    name: "Test User".to_string(),
                    username: "testuser".to_string(),
                },
                TEST_API_USER_ID,
            ),
        )
        .expect("new app")
    }

    fn test_app_list_with_credentials() -> (tempfile::TempDir, App) {
        let (temp, store) = temp_store();
        store.save(&fresh_credentials()).expect("seed creds");
        let service = crate::auth::AuthService::new(sample_config(), store);
        let (_dir, db) = test_db_arc();
        let app = App::new(
            service,
            db,
            authenticated_bootstrap(
                AuthenticatedUserSummary {
                    name: "Test User".to_string(),
                    username: "testuser".to_string(),
                },
                TEST_API_USER_ID,
            ),
        )
        .expect("new app");
        (temp, app)
    }

    struct MockTokenServer {
        token_url: String,
        _handle: thread::JoinHandle<()>,
    }

    impl MockTokenServer {
        fn start_success() -> Self {
            let server = Server::http("127.0.0.1:0").expect("bind mock token server");
            let token_url = format!("http://{}", server.server_addr());
            let handle = thread::spawn(move || {
                for mut request in server.incoming_requests() {
                    let mut body = String::new();
                    let _ = std::io::Read::read_to_string(&mut request.as_reader(), &mut body);
                    let response = HttpResponse::from_string(FIXTURE_TOKEN_JSON)
                        .with_status_code(HttpStatusCode(200))
                        .with_header(
                            tiny_http::Header::from_bytes(
                                &b"Content-Type"[..],
                                &b"application/json"[..],
                            )
                            .expect("content-type header"),
                        );
                    let _ = request.respond(response);
                }
            });
            Self {
                token_url,
                _handle: handle,
            }
        }

        fn token_url(&self) -> &str {
            &self.token_url
        }
    }

    fn fresh_credentials() -> StoredCredentials {
        StoredCredentials {
            access_token: "valid-access".to_string(),
            refresh_token: Some("refresh-token".to_string()),
            expires_at: chrono::DateTime::parse_from_rfc3339("2099-01-01T00:00:00Z")
                .expect("parse future timestamp")
                .with_timezone(&Utc),
        }
    }

    fn expired_credentials() -> StoredCredentials {
        StoredCredentials {
            access_token: "expired-access".to_string(),
            refresh_token: Some("refresh-token-value".to_string()),
            expires_at: chrono::DateTime::parse_from_rfc3339("2020-01-01T00:00:00Z")
                .expect("parse past timestamp")
                .with_timezone(&Utc),
        }
    }

    fn users_me_mock() -> crate::api::test_support::MockApiServer {
        mock_api_server(|request| {
            let response = HttpResponse::from_string(FIXTURE_USERS_ME_JSON)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        })
    }

    fn type_string(app: &mut App, value: &str) {
        for ch in value.chars() {
            app.handle_key(key_event(
                KeyEventKind::Press,
                KeyCode::Char(ch),
                KeyModifiers::NONE,
            ));
        }
    }

    fn set_redirect_input_and_submit(app: &mut App, url: &str) {
        app.auth.as_mut().expect("auth").input = url.to_string();
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Enter,
            KeyModifiers::NONE,
        ));
    }

    #[test]
    fn handle_key_q_sets_should_quit() {
        let mut app = test_app_auth();
        assert!(!app.should_quit);

        let should_exit = app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('q'),
            KeyModifiers::NONE,
        ));

        assert!(should_exit);
        assert!(app.should_quit);
    }

    #[test]
    fn handle_key_ctrl_c_sets_should_quit() {
        let mut app = test_app_auth();
        assert!(!app.should_quit);

        let should_exit = app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('c'),
            KeyModifiers::CONTROL,
        ));

        assert!(should_exit);
        assert!(app.should_quit);
    }

    #[test]
    fn handle_key_other_keys_no_op() {
        let mut app = test_app_auth();

        let should_exit = app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('j'),
            KeyModifiers::NONE,
        ));

        assert!(!should_exit);
        assert!(!app.should_quit);
    }

    #[test]
    fn handle_key_uppercase_q_is_no_op() {
        let mut app = test_app_auth();

        let should_exit = app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('Q'),
            KeyModifiers::NONE,
        ));

        assert!(!should_exit);
        assert!(!app.should_quit);
    }

    #[test]
    fn handle_key_ctrl_q_is_no_op() {
        let mut app = test_app_auth();

        let should_exit = app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('q'),
            KeyModifiers::CONTROL,
        ));

        assert!(!should_exit);
        assert!(!app.should_quit);
    }

    #[test]
    fn handle_key_release_q_is_no_op() {
        let mut app = test_app_auth();

        let should_exit = app.handle_key(key_event(
            KeyEventKind::Release,
            KeyCode::Char('q'),
            KeyModifiers::NONE,
        ));

        assert!(!should_exit);
        assert!(!app.should_quit);
    }

    #[test]
    fn handle_key_q_sets_should_quit_on_list_view() {
        let mut app = test_app_list();
        assert_eq!(app.view, AppView::List);

        let should_exit = app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('q'),
            KeyModifiers::NONE,
        ));

        assert!(should_exit);
        assert!(app.should_quit);
    }

    #[test]
    fn auth_input_append_and_backspace() {
        let mut app = test_app_auth();

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('h'),
            KeyModifiers::NONE,
        ));
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('i'),
            KeyModifiers::NONE,
        ));
        assert_eq!(app.auth_state().expect("auth").input, "hi");

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Backspace,
            KeyModifiers::NONE,
        ));
        assert_eq!(app.auth_state().expect("auth").input, "h");
    }

    #[test]
    fn auth_enter_ignored_when_input_empty() {
        let mut app = test_app_auth();
        assert!(app.auth_state().expect("auth").input.is_empty());

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Enter,
            KeyModifiers::NONE,
        ));

        assert_eq!(app.view, AppView::Auth);
        assert!(!app.auth_state().expect("auth").busy);
    }

    #[test]
    fn auth_enter_ignored_when_input_whitespace_only() {
        let mut app = test_app_auth();
        app.auth.as_mut().expect("auth").input = "   ".to_string();

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Enter,
            KeyModifiers::NONE,
        ));

        assert_eq!(app.view, AppView::Auth);
        assert!(!app.auth_state().expect("auth").busy);
    }

    #[test]
    fn auth_enter_ignored_when_busy() {
        let mut app = test_app_auth();
        {
            let auth = app.auth.as_mut().expect("auth");
            auth.input = "http://127.0.0.1/?code=x".to_string();
            auth.busy = true;
        }

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Enter,
            KeyModifiers::NONE,
        ));

        assert_eq!(app.view, AppView::Auth);
        assert!(app.auth_state().expect("auth").busy);
    }

    #[test]
    fn auth_busy_ignores_char_backspace_and_restart() {
        let mut app = test_app_auth();
        let original_url = app
            .auth_state()
            .expect("auth")
            .session
            .authorize_url
            .clone();
        {
            let auth = app.auth.as_mut().expect("auth");
            auth.input = "keep-me".to_string();
            auth.busy = true;
        }

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('x'),
            KeyModifiers::NONE,
        ));
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Backspace,
            KeyModifiers::NONE,
        ));
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('r'),
            KeyModifiers::NONE,
        ));

        let auth = app.auth_state().expect("auth");
        assert_eq!(auth.input, "keep-me");
        assert!(auth.busy);
        assert_eq!(auth.session.authorize_url, original_url);
    }

    #[test]
    fn auth_ui_state_debug_redacts_input() {
        let state = AuthUiState {
            session: test_app_auth().auth_state().expect("auth").session.clone(),
            input: "http://127.0.0.1?code=secret".to_string(),
            busy: false,
        };
        let debug = format!("{state:?}");

        assert!(debug.contains("input"));
        assert!(debug.contains("[redacted]"));
        assert!(!debug.contains("secret"));
    }

    #[test]
    fn auth_r_in_url_does_not_restart() {
        let mut app = test_app_auth();
        type_string(&mut app, "http://redirect.example/path");

        assert_eq!(
            app.auth_state().expect("auth").input,
            "http://redirect.example/path"
        );
    }

    #[test]
    fn auth_paste_appends_to_input() {
        let mut app = test_app_auth();
        app.handle_paste("http://127.0.0.1?code=abc&state=xyz");

        assert_eq!(
            app.auth_state().expect("auth").input,
            "http://127.0.0.1?code=abc&state=xyz"
        );
    }

    #[test]
    fn auth_paste_ignored_when_busy() {
        let mut app = test_app_auth();
        app.auth.as_mut().expect("auth").busy = true;
        app.handle_paste("http://127.0.0.1");

        assert!(app.auth_state().expect("auth").input.is_empty());
    }

    #[test]
    fn auth_bare_r_restarts_when_input_empty() {
        let mut app = test_app_auth();
        app.auth.as_mut().expect("auth").input = "stale".to_string();
        app.status_message = "Failed.".to_string();

        app.auth.as_mut().expect("auth").input.clear();
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('r'),
            KeyModifiers::NONE,
        ));

        assert!(app.auth_state().expect("auth").input.is_empty());
        assert!(app.status_message.is_empty());
    }

    #[test]
    fn submit_redirect_failure_sets_status_from_user_message() {
        let mut app = test_app_auth();
        set_redirect_input_and_submit(&mut app, "http://127.0.0.1?code=test&state=wrong-state");

        assert_eq!(app.view, AppView::Auth);
        assert!(!app.auth_state().expect("auth").busy);
        let expected = format!(
            "{} Press r to try again.",
            Error::from(AuthError::StateMismatch).user_message()
        );
        assert_eq!(app.status_message, expected);
        assert!(app.auth_state().expect("auth").input.is_empty());
    }

    #[test]
    fn submit_redirect_failure_clears_input_so_r_restarts() {
        let mut app = test_app_auth();
        let old_authorize_url = app
            .auth_state()
            .expect("auth")
            .session
            .authorize_url
            .clone();
        set_redirect_input_and_submit(&mut app, "http://127.0.0.1?code=test&state=wrong-state");

        assert!(app.auth_state().expect("auth").input.is_empty());

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('r'),
            KeyModifiers::NONE,
        ));

        let auth = app.auth_state().expect("auth");
        assert!(auth.input.is_empty());
        assert!(app.status_message.is_empty());
        assert_ne!(auth.session.authorize_url, old_authorize_url);
    }

    #[test]
    fn submit_redirect_success_transitions_to_list() {
        let mut app = test_app_auth();
        let session_state = app.auth_state().expect("auth").session.state.clone();
        let token_mock = MockTokenServer::start_success();
        let api_mock = users_me_mock();

        with_test_token_url(token_mock.token_url(), || {
            with_test_api_base_url(api_mock.base_url(), || {
                set_redirect_input_and_submit(
                    &mut app,
                    &format!("http://127.0.0.1?code=test-auth-code&state={session_state}"),
                );
            });
        });

        assert_eq!(app.view, AppView::List);
        assert!(app.auth_state().is_none());
        assert_eq!(
            app.user().expect("user"),
            &AuthenticatedUserSummary {
                name: "Example User".to_string(),
                username: "example_user".to_string(),
            }
        );
        assert_eq!(app.status_message, MANUAL_ONLY_EMPTY_LIST_STATUS);
        assert!(app.list_state().expect("list").items.is_empty());
        assert_eq!(app.api_user_for_test(), Some(&mock_users_me_api_user()));
        assert!(
            !app.sync_is_some_for_test(),
            "manual-only default should not start background sync worker"
        );

        app.shutdown_sync().expect("shutdown");
    }

    #[test]
    fn submit_redirect_success_queues_background_sync_when_opt_in() {
        use std::time::Duration;

        let mut app = test_app_auth_with_sync_on_startup();
        let session_state = app.auth_state().expect("auth").session.state.clone();
        let token_mock = MockTokenServer::start_success();
        let api_mock = users_me_mock();

        with_test_token_url(token_mock.token_url(), || {
            with_test_api_base_url(api_mock.base_url(), || {
                set_redirect_input_and_submit(
                    &mut app,
                    &format!("http://127.0.0.1?code=test-auth-code&state={session_state}"),
                );
            });
        });

        assert_eq!(app.view, AppView::List);
        assert!(app.sync_is_some_for_test());

        let event = app
            .sync_event_recv_timeout_for_test(Duration::from_secs(5))
            .expect("post-auth should queue background sync Run");
        assert!(
            matches!(event, SyncEvent::Started { .. }),
            "expected Started after Run queued, got {event:?}"
        );

        app.shutdown_sync().expect("shutdown");
    }

    #[test]
    fn submit_redirect_get_me_failure_keeps_auth_view_and_persists_credentials() {
        let (_temp, store) = temp_store();
        let cred_path = store.path().to_path_buf();
        let service = crate::auth::AuthService::new(sample_config(), store);
        let session = service.start_auth().expect("start_auth");
        let session_state = session.state.clone();
        let (_dir, db) = test_db_arc();
        let mut app = App::new(service, db, AppBootstrap::NeedsAuth(session)).expect("new app");
        let token_mock = MockTokenServer::start_success();
        let api_mock = mock_api_server(|request| {
            let response = HttpResponse::from_string(r#"{"title":"Unauthorized"}"#)
                .with_status_code(HttpStatusCode(401))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond");
        });

        with_test_token_url(token_mock.token_url(), || {
            with_test_api_base_url(api_mock.base_url(), || {
                set_redirect_input_and_submit(
                    &mut app,
                    &format!("http://127.0.0.1?code=test-auth-code&state={session_state}"),
                );
            });
        });

        assert_eq!(app.view, AppView::Auth);
        assert!(!app.auth_state().expect("auth").busy);
        assert!(
            cred_path.exists(),
            "credentials should persist after complete_auth"
        );
        assert_eq!(
            app.status_message,
            "Signed in, but could not load profile. Quit and relaunch, or press r to start over."
        );
    }

    #[test]
    fn bootstrap_needs_reauth_routes_to_auth_view() {
        let (_temp, store) = temp_store();
        let service = crate::auth::AuthService::new(sample_config(), store);
        let (_dir, db) = test_db_arc();
        let app = App::bootstrap(service, db).expect("bootstrap");
        assert_eq!(app.view, AppView::Auth);
        assert!(app.auth_state().is_some());
        assert!(app.user().is_none());
    }

    #[test]
    fn bootstrap_valid_credentials_routes_to_list() {
        let (_temp, store) = temp_store();
        store.save(&fresh_credentials()).expect("seed creds");
        let service = crate::auth::AuthService::new(sample_config(), store);
        let api_mock = users_me_mock();
        let (_dir, db) = test_db_arc();

        let app = with_test_api_base_url(api_mock.base_url(), || {
            App::bootstrap(service, db).expect("bootstrap")
        });

        assert_eq!(app.view, AppView::List);
        assert_eq!(app.user().expect("user").username.as_str(), "example_user");
        assert!(app.auth_state().is_none());
        assert_eq!(app.status_message, MANUAL_ONLY_EMPTY_LIST_STATUS);
        assert_eq!(app.api_user_for_test(), Some(&mock_users_me_api_user()));
    }

    #[test]
    fn bootstrap_valid_credentials_routes_to_list_with_seeded_bookmarks() {
        let (_temp, store) = temp_store();
        store.save(&fresh_credentials()).expect("seed creds");
        let service = crate::auth::AuthService::new(sample_config(), store);
        let api_mock = users_me_mock();
        let (_dir, db) = open_test_db();
        upsert_user(&db, &sample_author()).expect("upsert author");
        upsert_bookmark(
            &db,
            &sample_bookmark("tweet1", Some("2024-06-01T10:00:00Z")),
        )
        .expect("upsert bookmark");
        let db_arc = Arc::new(Mutex::new(db));

        let app = with_test_api_base_url(api_mock.base_url(), || {
            App::bootstrap(service, db_arc).expect("bootstrap")
        });

        assert_eq!(app.view, AppView::List);
        let list = app.list_state().expect("list");
        assert_eq!(list.items.len(), 1);
        assert_eq!(list.items[0].tweet_id, "tweet1");
        assert_eq!(app.status_message, "Welcome, Example User (@example_user)!");
    }

    #[test]
    fn bootstrap_get_me_failure_returns_err() {
        let (_temp, store) = temp_store();
        store.save(&fresh_credentials()).expect("seed creds");
        let service = crate::auth::AuthService::new(sample_config(), store);
        let api_mock = mock_api_server(|request| {
            let response = HttpResponse::from_string(r#"{"title":"Unauthorized"}"#)
                .with_status_code(HttpStatusCode(401))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond");
        });

        let (_dir, db) = test_db_arc();
        let result = with_test_api_base_url(api_mock.base_url(), || App::bootstrap(service, db));
        let Err(err) = result else {
            panic!("get_me failure should propagate");
        };

        assert!(matches!(err, Error::Api(ApiError::Unauthorized { .. })));
    }

    #[test]
    fn bootstrap_refresh_success_routes_to_list() {
        let (_temp, store) = temp_store();
        store
            .save(&expired_credentials())
            .expect("seed expired creds");
        let service = crate::auth::AuthService::new(sample_config(), store);
        let token_mock = MockTokenServer::start_success();
        let api_mock = users_me_mock();
        let (_dir, db) = test_db_arc();

        let app = with_test_token_url(token_mock.token_url(), || {
            with_test_api_base_url(api_mock.base_url(), || {
                App::bootstrap(service, db).expect("bootstrap after refresh")
            })
        });

        assert_eq!(app.view, AppView::List);
        assert_eq!(app.user().expect("user").name.as_str(), "Example User");
    }

    #[test]
    fn handle_key_ctrl_c_sets_should_quit_on_list_view() {
        let mut app = test_app_list();

        let should_exit = app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('c'),
            KeyModifiers::CONTROL,
        ));

        assert!(should_exit);
        assert!(app.should_quit);
    }

    #[test]
    fn handle_key_q_sets_should_quit_on_detail_view() {
        let mut app = test_app_detail_with_text("detail body", 0);
        assert_eq!(app.view, AppView::Detail);

        let should_exit = app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('q'),
            KeyModifiers::NONE,
        ));

        assert!(should_exit);
        assert!(app.should_quit);
    }

    #[test]
    fn handle_key_ctrl_c_sets_should_quit_on_detail_view() {
        let mut app = test_app_detail_with_text("detail body", 0);
        assert_eq!(app.view, AppView::Detail);

        let should_exit = app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('c'),
            KeyModifiers::CONTROL,
        ));

        assert!(should_exit);
        assert!(app.should_quit);
    }

    #[test]
    fn restart_auth_failure_sets_status_from_user_message() {
        let mut app = test_app_auth();
        assert!(app.auth_state().expect("auth").input.is_empty());

        with_force_start_auth_fail(|| {
            app.handle_key(key_event(
                KeyEventKind::Press,
                KeyCode::Char('r'),
                KeyModifiers::NONE,
            ));
        });

        assert_eq!(
            app.status_message,
            Error::from(AuthError::Other("simulated start_auth failure".into())).user_message()
        );
        assert!(app.auth_state().expect("auth").input.is_empty());
    }

    #[test]
    fn restart_auth_clears_input_and_status() {
        let mut app = test_app_auth();
        app.status_message = "Something failed.".to_string();
        assert!(app.auth_state().expect("auth").input.is_empty());

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('r'),
            KeyModifiers::NONE,
        ));

        let auth = app.auth_state().expect("auth");
        assert!(auth.input.is_empty());
        assert!(!auth.busy);
        assert!(app.status_message.is_empty());
        assert!(!auth.session.authorize_url.is_empty());
    }

    fn sample_list_state(item_count: usize) -> ListUiState {
        let items: Vec<BookmarkRecord> = (0..item_count)
            .map(|i| sample_bookmark(&format!("tweet{i}"), Some("2024-01-01T10:00:00Z")))
            .collect();
        ListUiState {
            items,
            selected: 0,
            scroll_offset: 0,
        }
    }

    #[test]
    fn list_move_down_clamps_at_bottom() {
        let mut state = sample_list_state(3);
        state.selected = 2;
        list_move_down(&mut state, 10);
        assert_eq!(state.selected, 2);
    }

    #[test]
    fn list_move_up_clamps_at_top() {
        let mut state = sample_list_state(3);
        list_move_up(&mut state);
        assert_eq!(state.selected, 0);
    }

    #[test]
    fn list_move_down_advances_selection() {
        let mut state = sample_list_state(3);
        list_move_down(&mut state, 10);
        assert_eq!(state.selected, 1);
    }

    #[test]
    fn list_move_up_decrements_selection() {
        let mut state = sample_list_state(3);
        state.selected = 2;
        list_move_up(&mut state);
        assert_eq!(state.selected, 1);
    }

    #[test]
    fn list_move_down_updates_scroll_offset_when_leaving_viewport() {
        let mut state = sample_list_state(10);
        state.selected = 4;
        state.scroll_offset = 0;
        list_move_down(&mut state, 5);
        assert_eq!(state.selected, 5);
        assert_eq!(state.scroll_offset, 1);
    }

    #[test]
    fn list_move_down_scrolls_with_short_viewport_after_six_moves() {
        let mut state = sample_list_state(10);
        for _ in 0..6 {
            list_move_down(&mut state, 5);
        }
        assert_eq!(state.selected, 6);
        assert_eq!(state.scroll_offset, 2);
    }

    #[test]
    fn list_move_up_updates_scroll_offset_when_leaving_viewport() {
        let mut state = sample_list_state(10);
        state.selected = 5;
        state.scroll_offset = 5;
        list_move_up(&mut state);
        assert_eq!(state.selected, 4);
        assert_eq!(state.scroll_offset, 4);
    }

    #[test]
    fn list_navigation_no_op_on_empty_list() {
        let mut state = ListUiState {
            items: vec![],
            selected: 0,
            scroll_offset: 0,
        };
        list_move_down(&mut state, 10);
        list_move_up(&mut state);
        assert_eq!(state.selected, 0);
        assert_eq!(state.scroll_offset, 0);
    }

    fn test_app_list_with_bookmarks(count: usize) -> App {
        test_app_list_with_bookmarks_retained(count).1
    }

    fn test_app_list_with_bookmarks_retained(count: usize) -> (tempfile::TempDir, App) {
        let (_temp, store) = temp_store();
        let service = crate::auth::AuthService::new(sample_config(), store);
        let (dir, db) = open_test_db();
        upsert_user(&db, &sample_author()).expect("upsert author");
        for i in 0..count {
            upsert_bookmark(
                &db,
                &sample_bookmark(&format!("tweet{i}"), Some("2024-01-01T10:00:00Z")),
            )
            .expect("upsert bookmark");
        }
        let db_arc = Arc::new(Mutex::new(db));
        let app = App::new(
            service,
            db_arc,
            authenticated_bootstrap(
                AuthenticatedUserSummary {
                    name: "Test User".to_string(),
                    username: "testuser".to_string(),
                },
                TEST_API_USER_ID,
            ),
        )
        .expect("new app");
        (dir, app)
    }

    #[test]
    fn handle_key_j_moves_selection_down_on_list_view() {
        let mut app = test_app_list_with_bookmarks(3);
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('j'),
            KeyModifiers::NONE,
        ));
        assert_eq!(app.list_state().expect("list").selected, 1);
    }

    #[test]
    fn handle_key_k_moves_selection_up_on_list_view() {
        let mut app = test_app_list_with_bookmarks(3);
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('j'),
            KeyModifiers::NONE,
        ));
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('j'),
            KeyModifiers::NONE,
        ));
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('k'),
            KeyModifiers::NONE,
        ));
        assert_eq!(app.list_state().expect("list").selected, 1);
    }

    #[test]
    fn handle_key_down_arrow_moves_selection_down_on_list_view() {
        let mut app = test_app_list_with_bookmarks(3);
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Down,
            KeyModifiers::NONE,
        ));
        assert_eq!(app.list_state().expect("list").selected, 1);
    }

    #[test]
    fn handle_key_up_arrow_moves_selection_up_on_list_view() {
        let mut app = test_app_list_with_bookmarks(3);
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('j'),
            KeyModifiers::NONE,
        ));
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('j'),
            KeyModifiers::NONE,
        ));
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Up,
            KeyModifiers::NONE,
        ));
        assert_eq!(app.list_state().expect("list").selected, 1);
    }

    #[test]
    fn handle_key_j_clamped_at_bottom_on_list_view() {
        let mut app = test_app_list_with_bookmarks(3);
        for _ in 0..10 {
            app.handle_key(key_event(
                KeyEventKind::Press,
                KeyCode::Char('j'),
                KeyModifiers::NONE,
            ));
        }
        assert_eq!(app.list_state().expect("list").selected, 2);
    }

    #[test]
    fn handle_key_uses_last_visible_rows_for_scroll() {
        let mut app = test_app_list_with_bookmarks(10);
        app.set_last_visible_rows(5);
        for _ in 0..6 {
            app.handle_key(key_event(
                KeyEventKind::Press,
                KeyCode::Char('j'),
                KeyModifiers::NONE,
            ));
        }
        let list = app.list_state().expect("list");
        assert_eq!(list.selected, 6);
        assert_eq!(list.scroll_offset, 2);
    }

    #[test]
    fn bootstrap_db_load_failure_returns_err() {
        let (_temp, store) = temp_store();
        store.save(&fresh_credentials()).expect("seed creds");
        let service = crate::auth::AuthService::new(sample_config(), store);
        let api_mock = users_me_mock();
        let (_dir, db) = open_test_db();
        db.connection()
            .execute("DROP TABLE bookmarks", [])
            .expect("drop bookmarks");
        let db_arc = Arc::new(Mutex::new(db));

        let result =
            with_test_api_base_url(api_mock.base_url(), || App::bootstrap(service, db_arc));
        let Err(err) = result else {
            panic!("bootstrap should fail when bookmark load fails");
        };
        assert!(!err.user_message().is_empty());
    }

    #[test]
    fn submit_redirect_db_load_failure_stays_on_auth_view() {
        let mut app = test_app_auth();
        let (_dir, broken_db) = open_test_db();
        broken_db
            .connection()
            .execute("DROP TABLE bookmarks", [])
            .expect("drop bookmarks");
        app.db = Arc::new(Mutex::new(broken_db));

        let session_state = app.auth_state().expect("auth").session.state.clone();
        let token_mock = MockTokenServer::start_success();
        let api_mock = users_me_mock();

        with_test_token_url(token_mock.token_url(), || {
            with_test_api_base_url(api_mock.base_url(), || {
                set_redirect_input_and_submit(
                    &mut app,
                    &format!("http://127.0.0.1?code=test-auth-code&state={session_state}"),
                );
            });
        });

        assert_eq!(app.view, AppView::Auth);
        assert!(app.auth_state().is_some());
        assert!(!app.auth_state().expect("auth").busy);
        assert!(app.user().is_none());
        assert!(app.api_user_for_test().is_none());
        assert!(!app.status_message.is_empty());
    }

    #[test]
    fn sync_handle_start_and_shutdown_succeeds() {
        use crate::api::client::XApiClient;
        use crate::api::test_support::sample_access_token;

        let (_dir, db) = open_test_db();
        let db = Arc::new(Mutex::new(db));
        let client = XApiClient::with_base_url(sample_access_token(), "http://127.0.0.1:1");
        let user = mock_users_me_api_user();

        let handle = SyncHandle::start(db, client, user);
        handle.shutdown().expect("shutdown sync handle");
    }

    #[test]
    fn shutdown_sync_without_worker_returns_ok() {
        let mut app = test_app_list();

        app.shutdown_sync()
            .expect("shutdown without worker should succeed");
        assert!(!app.sync_is_some_for_test());
    }

    #[test]
    fn shutdown_sync_after_worker_started_joins_thread() {
        let (_temp, mut app) = test_app_list_with_credentials();

        app.ensure_sync_started().expect("start sync");
        assert!(app.sync_is_some_for_test());

        app.shutdown_sync()
            .expect("shutdown should join worker thread");
        assert!(!app.sync_is_some_for_test());

        app.shutdown_sync()
            .expect("second shutdown should be a no-op");
    }

    #[test]
    fn ensure_sync_started_is_idempotent() {
        let (_temp, mut app) = test_app_list_with_credentials();

        app.ensure_sync_started().expect("first start");
        let first_generation = app
            .sync_start_generation_for_test()
            .expect("sync worker should be started");
        assert!(app.sync_is_some_for_test());

        app.ensure_sync_started().expect("second start");
        assert_eq!(
            app.sync_start_generation_for_test(),
            Some(first_generation),
            "second call must not spawn another worker"
        );

        app.shutdown_sync().expect("shutdown");
    }

    #[test]
    fn request_background_sync_no_op_when_sync_in_progress() {
        let (_temp, mut app) = test_app_list_with_credentials();
        app.ensure_sync_started().expect("start sync");
        app.set_sync_in_progress_for_test(true);

        app.request_background_sync(false);

        assert!(
            app.sync_event_try_recv_for_test().is_err(),
            "no sync events should be queued while sync_in_progress is true"
        );
        assert!(
            app.sync_in_progress_for_test(),
            "request_background_sync must not clear sync_in_progress"
        );

        app.shutdown_sync().expect("shutdown");
    }

    #[test]
    fn ensure_sync_started_rejects_auth_view() {
        let mut app = test_app_auth();

        let result = app.ensure_sync_started();

        let Err(err) = result else {
            panic!("ensure_sync_started should fail on auth view");
        };
        assert!(matches!(err, Error::Ui(UiError::Other(_))));
        assert!(!app.sync_is_some_for_test());
    }

    #[test]
    fn ensure_sync_started_rejects_missing_api_user() {
        let mut app = test_app_list();
        app.clear_api_user_for_test();

        let result = app.ensure_sync_started();

        let Err(err) = result else {
            panic!("ensure_sync_started should fail without api_user");
        };
        assert!(matches!(err, Error::Ui(UiError::Other(_))));
        assert!(!app.sync_is_some_for_test());
    }

    #[test]
    fn ensure_sync_started_rejects_missing_credentials() {
        let mut app = test_app_list();

        let result = app.ensure_sync_started();

        let Err(err) = result else {
            panic!("ensure_sync_started should fail without stored credentials");
        };
        assert!(matches!(err, Error::Auth(AuthError::RefreshUnavailable)));
        assert!(!app.sync_is_some_for_test());
    }

    #[test]
    fn request_background_sync_no_op_when_sync_none() {
        let mut app = test_app_list();

        app.request_background_sync(false);

        assert!(!app.sync_is_some_for_test());
        assert!(!app.sync_in_progress_for_test());
    }

    #[test]
    fn request_background_sync_leaves_sync_in_progress_false_when_queuing() {
        let (_temp, mut app) = test_app_list_with_credentials();
        app.ensure_sync_started().expect("start sync");
        assert!(!app.sync_in_progress_for_test());

        app.request_background_sync(false);

        assert!(
            !app.sync_in_progress_for_test(),
            "Phase B must not set sync_in_progress; Phase C sets it on Started"
        );

        app.shutdown_sync().expect("shutdown");
    }

    #[test]
    fn request_background_sync_queues_run_when_worker_ready() {
        use std::time::Duration;

        let (_temp, mut app) = test_app_list_with_credentials();
        app.ensure_sync_started().expect("start sync");

        app.request_background_sync(false);

        let event = app
            .sync_event_recv_timeout_for_test(Duration::from_secs(5))
            .expect("worker should emit Started within timeout");
        assert!(
            matches!(event, SyncEvent::Started { .. }),
            "expected Started after Run queued, got {event:?}"
        );

        app.shutdown_sync().expect("shutdown");
    }

    #[test]
    fn request_background_sync_clears_sync_on_send_failure() {
        let (_temp, mut app) = test_app_list_with_credentials();
        app.inject_disconnected_sync_for_test();

        app.request_background_sync(false);

        assert!(!app.sync_is_some_for_test());
        assert_eq!(
            app.status_message,
            Error::from(SyncError::Other(
                "sync worker channel disconnected".to_string()
            ))
            .user_message()
        );
    }

    #[test]
    fn apply_sync_event_started_sets_sync_in_progress_and_status() {
        let mut app = test_app_list();

        app.apply_sync_event(SyncEvent::Started {
            mode: SyncMode::Incremental,
        });

        assert!(app.sync_in_progress_for_test());
        assert_eq!(app.status_message, "Syncing bookmarks (incremental)…");
    }

    #[test]
    fn apply_sync_event_started_full_mode_status_label() {
        let mut app = test_app_list();

        app.apply_sync_event(SyncEvent::Started {
            mode: SyncMode::Full,
        });

        assert!(app.sync_in_progress_for_test());
        assert_eq!(app.status_message, "Syncing bookmarks (full)…");
    }

    #[test]
    fn apply_sync_event_started_full_resume_mode_status_label() {
        let mut app = test_app_list();

        app.apply_sync_event(SyncEvent::Started {
            mode: SyncMode::FullResume,
        });

        assert!(app.sync_in_progress_for_test());
        assert_eq!(app.status_message, "Syncing bookmarks (full resume)…");
    }

    #[test]
    fn apply_sync_event_progress_updates_status_and_keeps_sync_in_progress() {
        let mut app = test_app_list();

        app.apply_sync_event(SyncEvent::Progress {
            pages_fetched: 2,
            tweets_new: 5,
        });

        assert!(app.sync_in_progress_for_test());
        assert_eq!(app.status_message, "Syncing… 2 pages, 5 new");
    }

    #[test]
    fn apply_sync_event_failed_keeps_list_and_sets_status() {
        let mut app = test_app_list_with_bookmarks(3);
        app.inject_queued_sync_events_for_test(vec![]);
        assert!(app.sync_is_some_for_test());
        let items_before: Vec<_> = app
            .list_state()
            .expect("list")
            .items
            .iter()
            .map(|b| b.tweet_id.clone())
            .collect();
        let err = Error::from(SyncError::Other("network unreachable".to_string()));

        app.apply_sync_event(SyncEvent::Failed(err));

        assert!(!app.sync_in_progress_for_test());
        assert!(
            app.sync_is_some_for_test(),
            "non-reauth failures must retain the sync worker for retry"
        );
        assert_eq!(
            app.status_message,
            Error::from(SyncError::Other("network unreachable".to_string())).user_message()
        );
        let items_after: Vec<_> = app
            .list_state()
            .expect("list")
            .items
            .iter()
            .map(|b| b.tweet_id.clone())
            .collect();
        assert_eq!(items_after, items_before);

        app.shutdown_sync().expect("shutdown");
    }

    #[test]
    fn apply_sync_event_failed_needs_reauth_clears_sync() {
        let (_temp, mut app) = test_app_list_with_credentials();
        app.ensure_sync_started().expect("start sync");
        assert!(app.sync_is_some_for_test());
        let expected_status = Error::Api(ApiError::Unauthorized {
            endpoint: "/2/users/me".to_string(),
        })
        .user_message();

        app.apply_sync_event(SyncEvent::Failed(Error::Api(ApiError::Unauthorized {
            endpoint: "/2/users/me".to_string(),
        })));

        assert!(!app.sync_is_some_for_test());
        assert!(!app.sync_in_progress_for_test());
        assert_eq!(app.status_message, expected_status);
    }

    #[test]
    fn apply_sync_event_completed_while_detail_preserves_detail_snapshot() {
        let long_text = "word ".repeat(100);
        let (_dir, mut app) = test_app_list_with_bookmarks_retained(2);
        app.list.as_mut().expect("list").items[0].text = long_text;
        app.open_detail_from_selection_for_test();
        assert_eq!(app.view, AppView::Detail);
        app.set_last_detail_visible_rows(5);
        app.set_last_detail_body_width(20);
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('j'),
            KeyModifiers::NONE,
        ));
        let detail_snapshot = app.detail_state().expect("detail").bookmark.clone();
        let scroll_offset_before = app.detail_state().expect("detail").scroll_offset;
        assert_ne!(scroll_offset_before, 0);

        {
            let db = app.db.lock().expect("db lock");
            upsert_bookmark(
                &db,
                &sample_bookmark("tweet_new", Some("2025-01-01T10:00:00Z")),
            )
            .expect("upsert new bookmark");
        }

        app.apply_sync_event(SyncEvent::Completed(SyncResult {
            mode: SyncMode::Incremental,
            pages_fetched: 1,
            tweets_upserted: 3,
            tweets_new: 1,
            stopped_early: false,
            completed: true,
            ..Default::default()
        }));

        assert_eq!(app.list_state().expect("list").items.len(), 3);
        assert_eq!(
            app.list_state().expect("list").items[0].tweet_id,
            "tweet_new"
        );
        assert_eq!(app.view, AppView::Detail);
        let detail = app.detail_state().expect("detail");
        assert_eq!(detail.bookmark, detail_snapshot);
        assert_eq!(detail.scroll_offset, scroll_offset_before);
    }

    #[test]
    fn apply_sync_event_completed_reloads_list_from_db() {
        let (_dir, mut app) = test_app_list_with_bookmarks_retained(2);
        assert_eq!(app.list_state().expect("list").items.len(), 2);

        {
            let db = app.db.lock().expect("db lock");
            upsert_bookmark(
                &db,
                &sample_bookmark("tweet_new", Some("2025-01-01T10:00:00Z")),
            )
            .expect("upsert new bookmark");
        }

        app.apply_sync_event(SyncEvent::Completed(SyncResult {
            mode: SyncMode::Incremental,
            pages_fetched: 1,
            tweets_upserted: 3,
            tweets_new: 2,
            stopped_early: false,
            completed: true,
            ..Default::default()
        }));

        assert!(!app.sync_in_progress_for_test());
        assert_eq!(app.status_message, "Sync complete: 2 new bookmarks");
        let list = app.list_state().expect("list");
        assert_eq!(list.items.len(), 3);
        assert_eq!(list.items[0].tweet_id, "tweet_new");
    }

    #[test]
    fn apply_sync_event_completed_includes_rate_limit_retries_in_status() {
        let mut app = test_app_list_with_bookmarks(1);

        app.apply_sync_event(SyncEvent::Completed(SyncResult {
            mode: SyncMode::Incremental,
            pages_fetched: 2,
            tweets_upserted: 3,
            tweets_new: 2,
            stopped_early: false,
            completed: true,
            api_stats: SyncApiStats {
                rate_limit_remaining_min: Some(5),
                rate_limit_retries: 3,
            },
        }));

        assert_eq!(
            app.status_message,
            "Sync complete: 2 new bookmarks (rate limit retries: 3)"
        );
    }

    #[test]
    fn reload_list_preserving_selection_keeps_selected_tweet_id() {
        let (_dir, mut app) = test_app_list_with_bookmarks_retained(5);
        for _ in 0..2 {
            app.handle_key(key_event(
                KeyEventKind::Press,
                KeyCode::Char('j'),
                KeyModifiers::NONE,
            ));
        }
        let selected_id = app.list_state().expect("list").items[2].tweet_id.clone();
        app.set_last_visible_rows(3);

        {
            let db = app.db.lock().expect("db lock");
            upsert_bookmark(
                &db,
                &sample_bookmark("tweet_newer", Some("2025-06-01T10:00:00Z")),
            )
            .expect("upsert newer bookmark");
        }

        app.reload_list_preserving_selection_for_test()
            .expect("reload list");

        let list = app.list_state().expect("list");
        assert_eq!(list.items.len(), 6);
        assert_eq!(list.items[0].tweet_id, "tweet_newer");
        assert_eq!(list.items[list.selected].tweet_id, selected_id);
        assert_eq!(list.selected, 3);
        assert_eq!(list.scroll_offset, 1);
    }

    #[test]
    fn reload_list_preserving_selection_falls_back_to_zero_when_id_gone() {
        let (_dir, mut app) = test_app_list_with_bookmarks_retained(3);
        for _ in 0..2 {
            app.handle_key(key_event(
                KeyEventKind::Press,
                KeyCode::Char('j'),
                KeyModifiers::NONE,
            ));
        }
        assert_eq!(app.list_state().expect("list").selected, 2);

        {
            let db = app.db.lock().expect("db lock");
            db.connection()
                .execute("DELETE FROM bookmarks WHERE tweet_id = 'tweet2'", [])
                .expect("delete selected bookmark");
        }

        app.reload_list_preserving_selection_for_test()
            .expect("reload list");

        let list = app.list_state().expect("list");
        assert_eq!(list.items.len(), 2);
        assert_eq!(list.selected, 0);
        assert_eq!(list.scroll_offset, 0);
    }

    #[test]
    fn apply_sync_event_completed_zero_new_falls_back_to_welcome_status() {
        let mut app = test_app_list_with_bookmarks(1);

        app.apply_sync_event(SyncEvent::Completed(SyncResult {
            mode: SyncMode::Incremental,
            pages_fetched: 1,
            tweets_upserted: 1,
            tweets_new: 0,
            stopped_early: true,
            completed: true,
            ..Default::default()
        }));

        assert_eq!(app.status_message, "Welcome, Test User (@testuser)!");
    }

    #[test]
    fn list_status_manual_only_empty_list_mentions_sync_cli() {
        let app = test_app_list();
        assert_eq!(app.status_message, MANUAL_ONLY_EMPTY_LIST_STATUS);
    }

    #[test]
    fn apply_sync_event_completed_zero_new_falls_back_to_empty_list_status() {
        let mut app = test_app_list();

        app.apply_sync_event(SyncEvent::Completed(SyncResult {
            mode: SyncMode::Incremental,
            pages_fetched: 0,
            tweets_upserted: 0,
            tweets_new: 0,
            stopped_early: false,
            completed: true,
            ..Default::default()
        }));

        assert_eq!(app.status_message, MANUAL_ONLY_EMPTY_LIST_STATUS);
    }

    #[test]
    fn maybe_autostart_sync_no_op_when_manual_only() {
        let (_temp, mut app) = test_app_list_with_credentials();
        app.maybe_autostart_sync();
        assert!(!app.sync_is_some_for_test());
    }

    #[test]
    fn maybe_autostart_sync_queues_when_opt_in() {
        use std::time::Duration;

        let (temp, store) = temp_store();
        store.save(&fresh_credentials()).expect("seed creds");
        let service = crate::auth::AuthService::new(sample_config_with_sync_on_startup(), store);
        let (_dir, db) = test_db_arc();
        let mut app = App::new(
            service,
            db,
            authenticated_bootstrap(
                AuthenticatedUserSummary {
                    name: "Test User".to_string(),
                    username: "testuser".to_string(),
                },
                TEST_API_USER_ID,
            ),
        )
        .expect("new app");
        let _keep_temp = temp;

        app.maybe_autostart_sync();
        assert!(app.sync_is_some_for_test());

        let event = app
            .sync_event_recv_timeout_for_test(Duration::from_secs(5))
            .expect("opt-in autostart should queue background sync Run");
        assert!(
            matches!(event, SyncEvent::Started { .. }),
            "expected Started after Run queued, got {event:?}"
        );

        app.shutdown_sync().expect("shutdown");
    }

    #[test]
    fn on_tick_is_no_op_when_sync_is_none() {
        let mut app = test_app_list();
        app.status_message = "unchanged".to_string();

        app.on_tick();

        assert_eq!(app.status_message, "unchanged");
        assert!(!app.sync_in_progress_for_test());
    }

    #[test]
    fn on_tick_clears_sync_on_event_channel_disconnect() {
        let mut app = test_app_list();
        app.inject_disconnected_event_sync_for_test();
        app.set_sync_in_progress_for_test(true);

        app.on_tick();

        assert!(!app.sync_is_some_for_test());
        assert!(!app.sync_in_progress_for_test());
        assert_eq!(
            app.status_message,
            Error::from(SyncError::Other(
                "sync worker channel disconnected".to_string()
            ))
            .user_message()
        );
    }

    #[test]
    fn on_tick_drains_multiple_queued_events_in_one_call() {
        let mut app = test_app_list();
        app.inject_queued_sync_events_for_test(vec![
            SyncEvent::Started {
                mode: SyncMode::Incremental,
            },
            SyncEvent::Progress {
                pages_fetched: 2,
                tweets_new: 3,
            },
            SyncEvent::Completed(SyncResult {
                mode: SyncMode::Incremental,
                pages_fetched: 2,
                tweets_upserted: 3,
                tweets_new: 3,
                stopped_early: false,
                completed: true,
                ..Default::default()
            }),
        ]);

        app.on_tick();

        assert!(!app.sync_in_progress_for_test());
        assert_eq!(app.status_message, "Sync complete: 3 new bookmarks");

        app.shutdown_sync().expect("shutdown");
    }

    #[test]
    fn on_tick_drains_sync_events_from_worker() {
        use std::thread;
        use std::time::Duration;

        let mock = mock_api_server(|request| {
            let response = HttpResponse::from_string(r#"{"data":[],"meta":{"result_count":0}}"#)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to bookmarks");
        });

        with_test_api_base_url(mock.base_url(), || {
            let (_temp, mut app) = test_app_list_with_credentials();
            app.ensure_sync_started().expect("start sync");
            app.request_background_sync(false);

            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while std::time::Instant::now() < deadline {
                app.on_tick();
                if !app.sync_in_progress_for_test()
                    && app.status_message == MANUAL_ONLY_EMPTY_LIST_STATUS
                {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }

            assert!(!app.sync_in_progress_for_test());
            assert_eq!(app.status_message, MANUAL_ONLY_EMPTY_LIST_STATUS);

            app.shutdown_sync().expect("shutdown");
        });
    }

    #[test]
    fn request_background_sync_no_op_after_started_via_apply_sync_event() {
        let mut app = test_app_list();
        app.apply_sync_event(SyncEvent::Started {
            mode: SyncMode::Full,
        });

        app.request_background_sync(false);

        assert!(app.sync_in_progress_for_test());
    }

    #[test]
    fn detail_state_is_none_on_list_bootstrap() {
        let app = test_app_list();
        assert!(app.detail_state().is_none());
    }

    #[test]
    fn detail_state_is_none_and_sort_order_default_on_auth_bootstrap() {
        let app = test_app_auth();
        assert!(app.detail_state().is_none());
        assert_eq!(app.sort_order_for_test(), BookmarkSortOrder::CreatedAtDesc);
    }

    #[test]
    fn set_last_detail_layout_metrics_stores_values_for_test() {
        let mut app = test_app_list();
        app.set_last_detail_visible_rows(10);
        app.set_last_detail_body_width(72);
        assert_eq!(app.last_detail_visible_rows_for_test(), 10);
        assert_eq!(app.last_detail_body_width_for_test(), 72);
    }

    #[test]
    fn set_last_detail_layout_metrics_clamps_zero_to_one() {
        let mut app = test_app_list();
        app.set_last_detail_visible_rows(0);
        app.set_last_detail_body_width(0);
        assert_eq!(app.last_detail_visible_rows_for_test(), 1);
        assert_eq!(app.last_detail_body_width_for_test(), 1);
    }

    #[test]
    fn reload_list_preserving_selection_uses_created_at_asc_order() {
        let (_temp, store) = temp_store();
        let service = crate::auth::AuthService::new(sample_config(), store);
        let (dir, db) = open_test_db();
        upsert_user(&db, &sample_author()).expect("upsert author");
        upsert_bookmark(&db, &sample_bookmark("older", Some("2024-01-01T10:00:00Z")))
            .expect("upsert older");
        upsert_bookmark(&db, &sample_bookmark("newer", Some("2024-06-01T10:00:00Z")))
            .expect("upsert newer");
        let db_arc = Arc::new(Mutex::new(db));
        let mut app = App::new(
            service,
            db_arc,
            authenticated_bootstrap(
                AuthenticatedUserSummary {
                    name: "Test User".to_string(),
                    username: "testuser".to_string(),
                },
                TEST_API_USER_ID,
            ),
        )
        .expect("new app");

        // Default CreatedAtDesc: newer first; select the older row at index 1.
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('j'),
            KeyModifiers::NONE,
        ));
        let selected_id = app.list_state().expect("list").items[1].tweet_id.clone();
        assert_eq!(selected_id, "older");

        app.set_sort_order_for_test(BookmarkSortOrder::CreatedAtAsc);
        app.reload_list_preserving_selection_for_test()
            .expect("reload list");

        let list = app.list_state().expect("list");
        assert_eq!(list.items.len(), 2);
        assert_eq!(list.items[0].tweet_id, "older");
        assert_eq!(list.items[1].tweet_id, "newer");
        assert_eq!(list.items[list.selected].tweet_id, selected_id);
        assert_eq!(list.selected, 0);
        drop(dir);
    }

    #[test]
    fn fresh_list_state_uses_created_at_desc_order() {
        let (_dir, db) = open_test_db();
        upsert_user(&db, &sample_author()).expect("upsert author");
        upsert_bookmark(&db, &sample_bookmark("older", Some("2024-01-01T10:00:00Z")))
            .expect("upsert older");
        upsert_bookmark(&db, &sample_bookmark("newer", Some("2024-06-01T10:00:00Z")))
            .expect("upsert newer");

        let listed = list_bookmarks(&db, BookmarkSortOrder::CreatedAtDesc).expect("list");
        assert_eq!(listed[0].tweet_id, "newer");
        assert_eq!(listed[1].tweet_id, "older");

        let state =
            App::fresh_list_state(&db, BookmarkSortOrder::CreatedAtDesc).expect("fresh list state");
        assert_eq!(state.selected, 0);
        assert_eq!(state.scroll_offset, 0);
        assert_eq!(state.items.len(), 2);
        assert_eq!(state.items[0].tweet_id, "newer");
    }

    #[test]
    fn fresh_list_state_uses_created_at_asc_order() {
        let (_dir, db) = open_test_db();
        upsert_user(&db, &sample_author()).expect("upsert author");
        upsert_bookmark(&db, &sample_bookmark("older", Some("2024-01-01T10:00:00Z")))
            .expect("upsert older");
        upsert_bookmark(&db, &sample_bookmark("newer", Some("2024-06-01T10:00:00Z")))
            .expect("upsert newer");

        let listed = list_bookmarks(&db, BookmarkSortOrder::CreatedAtAsc).expect("list");
        assert_eq!(listed[0].tweet_id, "older");
        assert_eq!(listed[1].tweet_id, "newer");

        let state =
            App::fresh_list_state(&db, BookmarkSortOrder::CreatedAtAsc).expect("fresh list state");
        assert_eq!(state.selected, 0);
        assert_eq!(state.scroll_offset, 0);
        assert_eq!(state.items.len(), 2);
        assert_eq!(state.items[0].tweet_id, "older");
        assert_eq!(state.items[1].tweet_id, "newer");
    }

    #[test]
    fn detail_ui_state_debug_redacts_bookmark_text() {
        let state = DetailUiState {
            bookmark: sample_bookmark("tweet-secret", Some("2024-01-01T10:00:00Z")),
            scroll_offset: 3,
        };
        let debug = format!("{state:?}");

        assert!(debug.contains("tweet_id=tweet-secret"));
        assert!(debug.contains("scroll_offset"));
        assert!(!debug.contains("Tweet text for tweet-secret"));
    }

    #[test]
    fn open_detail_from_selection_sets_detail_and_clones_bookmark() {
        let mut app = test_app_list_with_bookmarks(3);
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('j'),
            KeyModifiers::NONE,
        ));
        let list = app.list_state().expect("list");
        let expected_bookmark = list.items[list.selected].clone();
        let selected_before = list.selected;

        app.open_detail_from_selection_for_test();

        assert_eq!(app.view, AppView::Detail);
        let detail = app.detail_state().expect("detail");
        assert_eq!(detail.bookmark, expected_bookmark);
        assert_eq!(detail.scroll_offset, 0);
        assert_eq!(app.list_state().expect("list").selected, selected_before);
    }

    #[test]
    fn open_detail_clone_independent_of_list_mutations() {
        let mut app = test_app_list_with_bookmarks(2);
        app.open_detail_from_selection_for_test();
        let detail_snapshot = app.detail_state().expect("detail").bookmark.clone();

        {
            let list = app.list.as_mut().expect("list");
            let idx = list.selected;
            list.items[idx].text = "mutated after open".to_string();
            list.items[idx].tweet_id = "mutated_id".to_string();
            list.items[idx].author_id = "mutated_author".to_string();
        }

        let detail = app.detail_state().expect("detail");
        assert_eq!(detail.bookmark, detail_snapshot);
        let list_item =
            &app.list_state().expect("list").items[app.list_state().expect("list").selected];
        assert_ne!(detail.bookmark.text, list_item.text);
        assert_ne!(detail.bookmark.tweet_id, list_item.tweet_id);
        assert_ne!(detail.bookmark.author_id, list_item.author_id);
    }

    #[test]
    fn open_detail_from_selection_no_op_on_empty_list() {
        let mut app = test_app_list();

        app.open_detail_from_selection_for_test();

        assert_eq!(app.view, AppView::List);
        assert!(app.detail_state().is_none());
    }

    #[test]
    fn handle_key_enter_on_empty_list_is_no_op() {
        let mut app = test_app_list();

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Enter,
            KeyModifiers::NONE,
        ));

        assert_eq!(app.view, AppView::List);
        assert!(app.detail_state().is_none());
    }

    #[test]
    fn close_detail_returns_to_list_preserves_selection_and_clears_detail() {
        let mut app = test_app_list_with_bookmarks(3);
        app.set_last_visible_rows(1);
        for _ in 0..2 {
            app.handle_key(key_event(
                KeyEventKind::Press,
                KeyCode::Char('j'),
                KeyModifiers::NONE,
            ));
        }
        let list_before = app.list_state().expect("list");
        let selected_before = list_before.selected;
        let scroll_offset_before = list_before.scroll_offset;
        assert!(
            scroll_offset_before > 0,
            "test setup should scroll the list"
        );
        app.open_detail_from_selection_for_test();
        assert_eq!(app.view, AppView::Detail);

        app.close_detail_for_test();

        assert_eq!(app.view, AppView::List);
        assert!(app.detail_state().is_none());
        let list_after = app.list_state().expect("list");
        assert_eq!(list_after.selected, selected_before);
        assert_eq!(list_after.scroll_offset, scroll_offset_before);
    }

    #[test]
    fn close_detail_no_op_when_not_in_detail() {
        let mut app = test_app_list_with_bookmarks(2);
        assert_eq!(app.view, AppView::List);
        assert!(app.detail_state().is_none());

        app.close_detail_for_test();

        assert_eq!(app.view, AppView::List);
        assert!(app.detail_state().is_none());
        assert_eq!(app.list_state().expect("list").selected, 0);
    }

    #[test]
    fn open_detail_from_selection_no_op_when_selected_out_of_bounds() {
        let mut app = test_app_list_with_bookmarks(2);
        app.list.as_mut().expect("list").selected = 99;

        app.open_detail_from_selection_for_test();

        assert_eq!(app.view, AppView::List);
        assert!(app.detail_state().is_none());
    }

    #[test]
    fn handle_key_enter_on_list_transitions_to_detail() {
        let mut app = test_app_list_with_bookmarks(2);
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('j'),
            KeyModifiers::NONE,
        ));
        let expected_id = app.list_state().expect("list").items[1].tweet_id.clone();

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Enter,
            KeyModifiers::NONE,
        ));

        assert_eq!(app.view, AppView::Detail);
        assert_eq!(
            app.detail_state().expect("detail").bookmark.tweet_id,
            expected_id
        );
    }

    #[test]
    fn toggle_sort_order_flips_order_and_preserves_tweet_id() {
        let (_temp, store) = temp_store();
        let service = crate::auth::AuthService::new(sample_config(), store);
        let (dir, db) = open_test_db();
        upsert_user(&db, &sample_author()).expect("upsert author");
        upsert_bookmark(&db, &sample_bookmark("older", Some("2024-01-01T10:00:00Z")))
            .expect("upsert older");
        upsert_bookmark(&db, &sample_bookmark("newer", Some("2024-06-01T10:00:00Z")))
            .expect("upsert newer");
        let db_arc = Arc::new(Mutex::new(db));
        let mut app = App::new(
            service,
            db_arc,
            authenticated_bootstrap(
                AuthenticatedUserSummary {
                    name: "Test User".to_string(),
                    username: "testuser".to_string(),
                },
                TEST_API_USER_ID,
            ),
        )
        .expect("new app");

        assert_eq!(app.sort_order_for_test(), BookmarkSortOrder::CreatedAtDesc);
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('j'),
            KeyModifiers::NONE,
        ));
        let selected_id = app.list_state().expect("list").items[1].tweet_id.clone();
        assert_eq!(selected_id, "older");

        app.toggle_sort_order_for_test().expect("toggle sort");

        assert_eq!(app.sort_order_for_test(), BookmarkSortOrder::CreatedAtAsc);
        let list = app.list_state().expect("list");
        assert_eq!(list.items[0].tweet_id, "older");
        assert_eq!(list.items[1].tweet_id, "newer");
        assert_eq!(list.items[list.selected].tweet_id, selected_id);
        assert_eq!(list.selected, 0);

        app.toggle_sort_order_for_test().expect("toggle sort again");

        assert_eq!(app.sort_order_for_test(), BookmarkSortOrder::CreatedAtDesc);
        let list = app.list_state().expect("list");
        assert_eq!(list.items[0].tweet_id, "newer");
        assert_eq!(list.items[1].tweet_id, "older");
        assert_eq!(list.items[list.selected].tweet_id, selected_id);
        assert_eq!(list.selected, 1);
        drop(dir);
    }

    #[test]
    fn handle_key_s_on_list_toggles_sort_order() {
        let (_temp, store) = temp_store();
        let service = crate::auth::AuthService::new(sample_config(), store);
        let (dir, db) = open_test_db();
        upsert_user(&db, &sample_author()).expect("upsert author");
        upsert_bookmark(&db, &sample_bookmark("older", Some("2024-01-01T10:00:00Z")))
            .expect("upsert older");
        upsert_bookmark(&db, &sample_bookmark("newer", Some("2024-06-01T10:00:00Z")))
            .expect("upsert newer");
        let db_arc = Arc::new(Mutex::new(db));
        let mut app = App::new(
            service,
            db_arc,
            authenticated_bootstrap(
                AuthenticatedUserSummary {
                    name: "Test User".to_string(),
                    username: "testuser".to_string(),
                },
                TEST_API_USER_ID,
            ),
        )
        .expect("new app");

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('j'),
            KeyModifiers::NONE,
        ));
        let selected_id = app.list_state().expect("list").items[1].tweet_id.clone();

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('s'),
            KeyModifiers::NONE,
        ));

        assert_eq!(app.sort_order_for_test(), BookmarkSortOrder::CreatedAtAsc);
        let list = app.list_state().expect("list");
        assert_eq!(list.items[0].tweet_id, "older");
        assert_eq!(list.items[list.selected].tweet_id, selected_id);
        drop(dir);
    }

    #[test]
    fn handle_key_s_on_detail_is_no_op() {
        let mut app = test_app_list_with_bookmarks(2);
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Enter,
            KeyModifiers::NONE,
        ));
        assert_eq!(app.view, AppView::Detail);
        let sort_before = app.sort_order_for_test();
        let detail_id = app
            .detail_state()
            .expect("detail")
            .bookmark
            .tweet_id
            .clone();

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('s'),
            KeyModifiers::NONE,
        ));

        assert_eq!(app.view, AppView::Detail);
        assert_eq!(app.sort_order_for_test(), sort_before);
        assert_eq!(
            app.detail_state().expect("detail").bookmark.tweet_id,
            detail_id
        );
    }

    fn sample_detail_bookmark(tweet_id: &str, text: &str) -> BookmarkRecord {
        BookmarkRecord {
            tweet_id: tweet_id.to_string(),
            text: text.to_string(),
            author_id: "author1".to_string(),
            created_at: Some("2024-01-01T10:00:00Z".to_string()),
            lang: Some("en".to_string()),
            public_metrics: None,
            referenced_tweets: None,
            entities: None,
            raw_json: None,
        }
    }

    fn test_app_detail_with_text(text: &str, scroll_offset: usize) -> App {
        let mut app = test_app_list_with_bookmarks(1);
        app.detail = Some(DetailUiState {
            bookmark: sample_detail_bookmark("tweet0", text),
            scroll_offset,
        });
        app.view = AppView::Detail;
        app
    }

    #[test]
    fn detail_move_down_clamps_at_bottom() {
        let mut state = DetailUiState {
            bookmark: sample_detail_bookmark("tweet1", "long body"),
            scroll_offset: 5,
        };
        detail_move_down(&mut state, 3, 8);
        assert_eq!(state.scroll_offset, 5);
    }

    #[test]
    fn detail_move_down_advances_when_more_content_below() {
        let mut state = DetailUiState {
            bookmark: sample_detail_bookmark("tweet1", "long body"),
            scroll_offset: 2,
        };
        detail_move_down(&mut state, 3, 10);
        assert_eq!(state.scroll_offset, 3);
    }

    #[test]
    fn detail_move_up_clamps_at_top() {
        let mut state = DetailUiState {
            bookmark: sample_detail_bookmark("tweet1", "body"),
            scroll_offset: 0,
        };
        detail_move_up(&mut state);
        assert_eq!(state.scroll_offset, 0);
    }

    #[test]
    fn detail_move_up_decrements_when_scrolled() {
        let mut state = DetailUiState {
            bookmark: sample_detail_bookmark("tweet1", "body"),
            scroll_offset: 3,
        };
        detail_move_up(&mut state);
        assert_eq!(state.scroll_offset, 2);
    }

    #[test]
    fn detail_move_down_no_op_when_content_fits_viewport() {
        let mut state = DetailUiState {
            bookmark: sample_detail_bookmark("tweet1", "short"),
            scroll_offset: 0,
        };
        detail_move_down(&mut state, 10, 3);
        assert_eq!(state.scroll_offset, 0);
    }

    #[test]
    fn handle_key_j_on_detail_scrolls_down() {
        let long_text = "word ".repeat(100);
        let mut app = test_app_detail_with_text(&long_text, 0);
        app.set_last_detail_visible_rows(5);
        app.set_last_detail_body_width(20);

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('j'),
            KeyModifiers::NONE,
        ));

        assert_eq!(app.detail_state().expect("detail").scroll_offset, 1);
    }

    #[test]
    fn handle_key_k_on_detail_scrolls_up() {
        let long_text = "word ".repeat(100);
        let mut app = test_app_detail_with_text(&long_text, 3);
        app.set_last_detail_visible_rows(5);
        app.set_last_detail_body_width(20);

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('k'),
            KeyModifiers::NONE,
        ));

        assert_eq!(app.detail_state().expect("detail").scroll_offset, 2);
    }

    #[test]
    fn handle_key_j_on_detail_no_op_at_bottom() {
        let long_text = "word ".repeat(100);
        let mut app = test_app_detail_with_text(&long_text, 0);
        app.set_last_detail_visible_rows(5);
        app.set_last_detail_body_width(20);
        let total = crate::ui::views::tweet::wrapped_line_count(&long_text, 20);
        let bottom_offset = total.saturating_sub(5);
        app.detail.as_mut().expect("detail").scroll_offset = bottom_offset;

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('j'),
            KeyModifiers::NONE,
        ));

        assert_eq!(
            app.detail_state().expect("detail").scroll_offset,
            bottom_offset
        );
    }

    #[test]
    fn handle_key_k_on_detail_no_op_at_top() {
        let long_text = "word ".repeat(100);
        let mut app = test_app_detail_with_text(&long_text, 0);
        app.set_last_detail_visible_rows(5);
        app.set_last_detail_body_width(20);

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Char('k'),
            KeyModifiers::NONE,
        ));

        assert_eq!(app.detail_state().expect("detail").scroll_offset, 0);
    }

    #[test]
    fn handle_key_esc_on_detail_returns_to_list_with_same_selected() {
        let mut app = test_app_list_with_bookmarks(3);
        for _ in 0..2 {
            app.handle_key(key_event(
                KeyEventKind::Press,
                KeyCode::Char('j'),
                KeyModifiers::NONE,
            ));
        }
        let selected_before = app.list_state().expect("list").selected;
        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Enter,
            KeyModifiers::NONE,
        ));
        assert_eq!(app.view, AppView::Detail);

        app.handle_key(key_event(
            KeyEventKind::Press,
            KeyCode::Esc,
            KeyModifiers::NONE,
        ));

        assert_eq!(app.view, AppView::List);
        assert!(app.detail_state().is_none());
        assert_eq!(app.list_state().expect("list").selected, selected_before);
    }
}
