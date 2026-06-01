//! `SyncEngine`: full, resume, and incremental bookmark sync loops.

use std::sync::{Arc, Mutex};

use chrono::Utc;

use crate::api::bookmarks::{BookmarkPage, BookmarkRequest};
use crate::api::client::XApiClient;
use crate::api::users::ApiUser;
use crate::error::{Result, SyncError};
use crate::persistence::{
    Database, KEY_AUTHENTICATED_USER_ID, KEY_LAST_SYNC_AT, KEY_LAST_SYNC_PAGINATION_TOKEN,
    delete_sync_value, get_sync_value, set_sync_value, upsert_user,
};

use super::backoff::{DEFAULT_MAX_RETRIES, get_bookmarks_page_with_backoff};
use super::incremental::{
    page_known_stats, resolve_sync_mode, should_stop_incremental, update_consecutive_all_known,
};
use super::mapper::{api_user_to_record, persist_bookmark_page};
use super::types::{PageKnownStats, SyncApiStats, SyncMode, SyncResult};

/// Orchestrates bookmark pagination, persistence, and sync-state updates.
pub struct SyncEngine<'a> {
    db: &'a Database,
    client: &'a XApiClient,
    user_id: &'a str,
}

impl<'a> SyncEngine<'a> {
    /// Builds an engine bound to an open database, API client, and authenticated user id.
    #[must_use]
    pub fn new(db: &'a Database, client: &'a XApiClient, user_id: &'a str) -> Self {
        Self {
            db,
            client,
            user_id,
        }
    }

    /// Resolves sync mode from DB state and CLI intent, then runs sync.
    ///
    /// # Errors
    ///
    /// Propagates [`SyncError::MissingUserId`], database errors, API errors, and mapping failures.
    pub fn run_auto_with_user(&self, user: &ApiUser, force_full: bool) -> Result<SyncResult> {
        self.run_auto_with_user_progress(user, force_full, None)
    }

    /// Resolves sync mode from DB state and CLI intent, then runs sync with optional per-page progress.
    ///
    /// # Errors
    ///
    /// Propagates [`SyncError::MissingUserId`], database errors, API errors, and mapping failures.
    pub fn run_auto_with_user_progress(
        &self,
        user: &ApiUser,
        force_full: bool,
        progress: Option<&mut dyn FnMut(usize, usize)>,
    ) -> Result<SyncResult> {
        let mode = resolve_sync_mode(self.db, force_full)?;
        self.run_with_user_progress(user, mode, progress)
    }

    /// Runs sync in the given mode after upserting the authenticated user record.
    ///
    /// On success, clears `KEY_LAST_SYNC_PAGINATION_TOKEN`, sets `KEY_LAST_SYNC_AT`, and
    /// `KEY_AUTHENTICATED_USER_ID`. On error after partial progress, leaves upserted rows and
    /// any full-sync resume token in place.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::MissingUserId`] when `user_id` is empty after trimming.
    /// Propagates database, API, and mapping errors from pagination or persistence.
    pub fn run_with_user(&self, user: &ApiUser, mode: SyncMode) -> Result<SyncResult> {
        self.run_with_user_progress(user, mode, None)
    }

    /// Runs sync in the given mode with optional per-page progress after each persist.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::MissingUserId`] when `user_id` is empty after trimming.
    /// Propagates database, API, and mapping errors from pagination or persistence.
    pub fn run_with_user_progress(
        &self,
        user: &ApiUser,
        mode: SyncMode,
        progress: Option<&mut dyn FnMut(usize, usize)>,
    ) -> Result<SyncResult> {
        let user_id = validate_user_ids(user, Some(self.user_id))?;

        log::info!("sync start: mode={mode:?} user_id={user_id}");

        upsert_user(self.db, &api_user_to_record(user))?;

        let result = match mode {
            SyncMode::Incremental => {
                run_incremental_loop(self.client, user_id, progress, |page| {
                    let stats = page_known_stats(self.db, &page.tweets)?;
                    let counts = persist_bookmark_page(self.db, page)?;
                    Ok((counts, stats))
                })?
            }
            SyncMode::Full => run_full_loop(self.client, user_id, None, progress, |page| {
                let counts = persist_bookmark_page(self.db, page)?;
                checkpoint_full_page(self.db, page)?;
                Ok(counts)
            })?,
            SyncMode::FullResume => {
                let token = get_sync_value(self.db, KEY_LAST_SYNC_PAGINATION_TOKEN)?
                    .filter(|value| !value.is_empty());
                run_full_loop(self.client, user_id, token, progress, |page| {
                    let counts = persist_bookmark_page(self.db, page)?;
                    checkpoint_full_page(self.db, page)?;
                    Ok(counts)
                })?
            }
        };

        finalize_successful_sync(self.db, user_id)?;

        let final_result = SyncResult {
            completed: true,
            ..result
        };
        log_sync_finish(&final_result);
        Ok(final_result)
    }
}

impl SyncEngine<'_> {
    /// Runs sync against a shared database, locking the mutex only for DB operations per page.
    ///
    /// Network fetches and rate-limit backoff run without holding the database lock.
    ///
    /// # Errors
    ///
    /// Propagates [`SyncError::MissingUserId`], database errors, API errors, and mapping failures.
    pub fn run_auto_with_shared_db(
        db: &Arc<Mutex<Database>>,
        client: &XApiClient,
        user: &ApiUser,
        force_full: bool,
        progress: Option<&mut dyn FnMut(usize, usize)>,
    ) -> Result<SyncResult> {
        let mode = {
            let db = lock_shared_db(db)?;
            resolve_sync_mode(&db, force_full)?
        };
        Self::run_with_shared_db(db, client, user, mode, progress)
    }

    /// Runs sync in the given mode against a shared database with optional per-page progress.
    ///
    /// # Errors
    ///
    /// Propagates [`SyncError::MissingUserId`], database errors, API errors, and mapping failures.
    pub fn run_with_shared_db(
        db: &Arc<Mutex<Database>>,
        client: &XApiClient,
        user: &ApiUser,
        mode: SyncMode,
        progress: Option<&mut dyn FnMut(usize, usize)>,
    ) -> Result<SyncResult> {
        let user_id = validate_user_ids(user, None)?;

        log::info!("sync start: mode={mode:?} user_id={user_id}");

        {
            let db = lock_shared_db(db)?;
            upsert_user(&db, &api_user_to_record(user))?;
        }

        let result = match mode {
            SyncMode::Incremental => run_incremental_loop(client, user_id, progress, |page| {
                let db = lock_shared_db(db)?;
                let stats = page_known_stats(&db, &page.tweets)?;
                let counts = persist_bookmark_page(&db, page)?;
                Ok((counts, stats))
            })?,
            SyncMode::Full => run_full_loop(client, user_id, None, progress, |page| {
                let db = lock_shared_db(db)?;
                let counts = persist_bookmark_page(&db, page)?;
                checkpoint_full_page(&db, page)?;
                Ok(counts)
            })?,
            SyncMode::FullResume => {
                let token = {
                    let db = lock_shared_db(db)?;
                    get_sync_value(&db, KEY_LAST_SYNC_PAGINATION_TOKEN)?
                        .filter(|value| !value.is_empty())
                };
                run_full_loop(client, user_id, token, progress, |page| {
                    let db = lock_shared_db(db)?;
                    let counts = persist_bookmark_page(&db, page)?;
                    checkpoint_full_page(&db, page)?;
                    Ok(counts)
                })?
            }
        };

        {
            let db = lock_shared_db(db)?;
            finalize_successful_sync(&db, user_id)?;
        }

        let final_result = SyncResult {
            completed: true,
            ..result
        };
        log_sync_finish(&final_result);
        Ok(final_result)
    }
}

fn log_sync_finish(result: &SyncResult) {
    log::info!(
        "sync finish: pages={} tweets_new={} stopped_early={} api_stats={:?}",
        result.pages_fetched,
        result.tweets_new,
        result.stopped_early,
        result.api_stats
    );
}

fn validate_user_ids<'a>(user: &'a ApiUser, engine_user_id: Option<&'a str>) -> Result<&'a str> {
    let user_id = user.id.trim();

    if let Some(engine_user_id) = engine_user_id.map(str::trim) {
        if user_id.is_empty() || engine_user_id.is_empty() {
            return Err(SyncError::MissingUserId.into());
        }
        if user_id != engine_user_id {
            return Err(SyncError::Other(
                "user id mismatch between engine and ApiUser".to_string(),
            )
            .into());
        }
    } else if user_id.is_empty() {
        return Err(SyncError::MissingUserId.into());
    }

    Ok(user_id)
}

fn lock_shared_db(db: &Arc<Mutex<Database>>) -> Result<std::sync::MutexGuard<'_, Database>> {
    db.lock()
        .map_err(|_| SyncError::Other("database mutex poisoned".to_string()).into())
}

fn finalize_successful_sync(db: &Database, user_id: &str) -> Result<()> {
    delete_sync_value(db, KEY_LAST_SYNC_PAGINATION_TOKEN)?;
    set_sync_value(db, KEY_LAST_SYNC_AT, &Utc::now().to_rfc3339())?;
    set_sync_value(db, KEY_AUTHENTICATED_USER_ID, user_id)?;
    Ok(())
}

fn checkpoint_full_page(db: &Database, page: &BookmarkPage) -> Result<()> {
    if let Some(next_token) = page.next_token.as_ref().filter(|token| !token.is_empty()) {
        set_sync_value(db, KEY_LAST_SYNC_PAGINATION_TOKEN, next_token)?;
    } else {
        delete_sync_value(db, KEY_LAST_SYNC_PAGINATION_TOKEN)?;
    }
    Ok(())
}

fn run_incremental_loop(
    client: &XApiClient,
    user_id: &str,
    mut progress: Option<&mut dyn FnMut(usize, usize)>,
    mut persist_page: impl FnMut(&BookmarkPage) -> Result<((usize, usize), PageKnownStats)>,
) -> Result<SyncResult> {
    let mut request = BookmarkRequest::default();
    let mut pages_fetched = 0usize;
    let mut tweets_upserted = 0usize;
    let mut tweets_new = 0usize;
    let mut stopped_early = false;
    let mut consecutive_all_known_pages = 0usize;
    let mut api_stats = SyncApiStats::default();

    loop {
        let page = get_bookmarks_page_with_backoff(
            client,
            user_id,
            &request,
            DEFAULT_MAX_RETRIES,
            Some(&mut api_stats),
        )?;
        pages_fetched += 1;
        api_stats.observe_rate_limit(&page.rate_limit);

        let ((upserted, new), stats) = persist_page(&page)?;
        tweets_upserted += upserted;
        tweets_new += new;

        if let Some(callback) = progress.as_deref_mut() {
            callback(pages_fetched, tweets_new);
        }

        consecutive_all_known_pages =
            update_consecutive_all_known(&stats, consecutive_all_known_pages);
        if should_stop_incremental(consecutive_all_known_pages) {
            stopped_early = true;
            break;
        }

        if let Some(next_token) = page.next_token.filter(|token| !token.is_empty()) {
            request.pagination_token = Some(next_token);
        } else {
            break;
        }
    }

    Ok(SyncResult {
        mode: SyncMode::Incremental,
        pages_fetched,
        tweets_upserted,
        tweets_new,
        stopped_early,
        completed: false,
        api_stats,
    })
}

fn run_full_loop(
    client: &XApiClient,
    user_id: &str,
    initial_token: Option<String>,
    mut progress: Option<&mut dyn FnMut(usize, usize)>,
    mut persist_page: impl FnMut(&BookmarkPage) -> Result<(usize, usize)>,
) -> Result<SyncResult> {
    let mode = if initial_token.is_some() {
        SyncMode::FullResume
    } else {
        SyncMode::Full
    };

    let mut request = BookmarkRequest {
        pagination_token: initial_token,
        ..Default::default()
    };

    let mut pages_fetched = 0usize;
    let mut tweets_upserted = 0usize;
    let mut tweets_new = 0usize;
    let mut api_stats = SyncApiStats::default();

    loop {
        let page = get_bookmarks_page_with_backoff(
            client,
            user_id,
            &request,
            DEFAULT_MAX_RETRIES,
            Some(&mut api_stats),
        )?;
        pages_fetched += 1;
        api_stats.observe_rate_limit(&page.rate_limit);

        let (upserted, new) = persist_page(&page)?;
        tweets_upserted += upserted;
        tweets_new += new;

        if let Some(callback) = progress.as_deref_mut() {
            callback(pages_fetched, tweets_new);
        }

        if let Some(next_token) = page.next_token.filter(|token| !token.is_empty()) {
            request.pagination_token = Some(next_token);
        } else {
            break;
        }
    }

    Ok(SyncResult {
        mode,
        pages_fetched,
        tweets_upserted,
        tweets_new,
        stopped_early: false,
        completed: false,
        api_stats,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tiny_http::{Header, Response as HttpResponse, StatusCode as HttpStatusCode};

    use super::*;
    use crate::api::client::XApiClient;
    use crate::api::test_support::{
        json_content_type_header, mock_api_server, sample_access_token,
    };
    use crate::error::Error;
    use crate::persistence::{
        BookmarkRecord, UserRecord, count_bookmarks, get_bookmark, get_sync_value, open_test_db,
        set_sync_value, upsert_bookmark, upsert_user,
    };
    use crate::sync::backoff::set_test_sleep_override;

    const USER_ID: &str = "1234567890123456789";

    const PAGE_ONE_WITH_NEXT_TOKEN_JSON: &str = r#"{
  "data": [
    {
      "id": "page1-tweet",
      "text": "Page one tweet",
      "author_id": "1234567890123456789"
    }
  ],
  "meta": {
    "result_count": 1,
    "next_token": "page2token"
  }
}"#;

    const PAGE_TWO_FINAL_JSON: &str = r#"{
  "data": [
    {
      "id": "page2-tweet",
      "text": "Page two tweet",
      "author_id": "1234567890123456789"
    }
  ],
  "meta": {
    "result_count": 1
  }
}"#;

    const PAGE_ONE_MIXED_WITH_NEXT_TOKEN_JSON: &str = r#"{
  "data": [
    {
      "id": "page1-known",
      "text": "Page one known tweet",
      "author_id": "1234567890123456789"
    },
    {
      "id": "page1-new",
      "text": "Page one new tweet",
      "author_id": "1234567890123456789"
    }
  ],
  "meta": {
    "result_count": 2,
    "next_token": "page2token"
  }
}"#;

    const PAGE_TWO_ALL_KNOWN_WITH_NEXT_TOKEN_JSON: &str = r#"{
  "data": [
    {
      "id": "page2-tweet",
      "text": "Page two tweet",
      "author_id": "1234567890123456789"
    }
  ],
  "meta": {
    "result_count": 1,
    "next_token": "page3token"
  }
}"#;

    const PAGE_THREE_FINAL_NEW_JSON: &str = r#"{
  "data": [
    {
      "id": "page3-new",
      "text": "Page three new tweet",
      "author_id": "1234567890123456789"
    }
  ],
  "meta": {
    "result_count": 1
  }
}"#;

    const PAGE_TWO_MIXED_FINAL_JSON: &str = r#"{
  "data": [
    {
      "id": "page2-known",
      "text": "Page two known tweet",
      "author_id": "1234567890123456789"
    },
    {
      "id": "page2-new",
      "text": "Page two new tweet",
      "author_id": "1234567890123456789"
    }
  ],
  "meta": {
    "result_count": 2
  }
}"#;

    fn sample_api_user() -> ApiUser {
        ApiUser {
            id: USER_ID.to_string(),
            username: "example_user".to_string(),
            name: "Example User".to_string(),
            profile_image_url: None,
        }
    }

    fn sample_author() -> UserRecord {
        UserRecord {
            id: USER_ID.to_string(),
            username: Some("example_user".to_string()),
            name: Some("Example User".to_string()),
            profile_image_url: None,
            fetched_at: None,
        }
    }

    fn sample_bookmark(tweet_id: &str) -> BookmarkRecord {
        BookmarkRecord {
            tweet_id: tweet_id.to_string(),
            text: format!("Tweet text for {tweet_id}"),
            author_id: USER_ID.to_string(),
            created_at: Some("2024-01-01T10:00:00Z".to_string()),
            lang: Some("en".to_string()),
            public_metrics: None,
            referenced_tweets: None,
            entities: None,
            raw_json: Some(format!(r#"{{"id":"{tweet_id}"}}"#)),
        }
    }

    fn seed_bookmark(db: &Database, tweet_id: &str) {
        upsert_user(db, &sample_author()).expect("upsert author");
        upsert_bookmark(db, &sample_bookmark(tweet_id)).expect("upsert bookmark");
    }

    fn rate_limit_headers(remaining: &str) -> Vec<Header> {
        vec![
            Header::from_bytes(&b"x-rate-limit-limit"[..], &b"300"[..]).expect("rate limit header"),
            Header::from_bytes(&b"x-rate-limit-remaining"[..], remaining.as_bytes())
                .expect("remaining header"),
        ]
    }

    fn two_page_full_sync_mock() -> (crate::api::test_support::MockApiServer, Arc<AtomicUsize>) {
        let request_count = Arc::new(AtomicUsize::new(0));
        let request_count_for_handler = Arc::clone(&request_count);

        let mock = mock_api_server(move |request| {
            let url = request.url();
            let call = request_count_for_handler.fetch_add(1, Ordering::SeqCst);

            let body = match call {
                0 => {
                    assert!(!url.contains("pagination_token="));
                    PAGE_ONE_WITH_NEXT_TOKEN_JSON
                }
                1 => {
                    assert!(url.contains("pagination_token="));
                    assert!(url.contains("page2token"));
                    PAGE_TWO_FINAL_JSON
                }
                other => panic!("unexpected extra request #{other}"),
            };

            let response = HttpResponse::from_string(body)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        (mock, request_count)
    }

    #[test]
    fn full_sync_aggregates_rate_limit_stats_across_pages() {
        let (_dir, db) = open_test_db();
        let request_count = Arc::new(AtomicUsize::new(0));
        let request_count_for_handler = Arc::clone(&request_count);

        let mock = mock_api_server(move |request| {
            let url = request.url();
            let call = request_count_for_handler.fetch_add(1, Ordering::SeqCst);

            let (body, remaining) = match call {
                0 => {
                    assert!(!url.contains("pagination_token="));
                    (PAGE_ONE_WITH_NEXT_TOKEN_JSON, "50")
                }
                1 => {
                    assert!(url.contains("pagination_token="));
                    assert!(url.contains("page2token"));
                    (PAGE_TWO_FINAL_JSON, "12")
                }
                other => panic!("unexpected extra request #{other}"),
            };

            let mut response = HttpResponse::from_string(body)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header());
            for header in rate_limit_headers(remaining) {
                response = response.with_header(header);
            }
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let engine = SyncEngine::new(&db, &client, USER_ID);

        let result = engine
            .run_with_user(&sample_api_user(), SyncMode::Full)
            .expect("full sync should succeed");

        assert_eq!(request_count.load(Ordering::SeqCst), 2);
        assert_eq!(
            result.api_stats,
            SyncApiStats {
                rate_limit_remaining_min: Some(12),
                rate_limit_retries: 0,
            }
        );
    }

    #[test]
    fn full_sync_records_rate_limit_retries_in_api_stats() {
        let (_dir, db) = open_test_db();
        set_test_sleep_override(Some(|_| {}));

        let request_count = Arc::new(AtomicUsize::new(0));
        let request_count_for_handler = Arc::clone(&request_count);

        let mock = mock_api_server(move |request| {
            let call = request_count_for_handler.fetch_add(1, Ordering::SeqCst);
            let response = match call {
                0 => HttpResponse::from_string(r#"{"title":"Too Many Requests"}"#)
                    .with_status_code(HttpStatusCode(429))
                    .with_header(json_content_type_header())
                    .with_header(
                        Header::from_bytes(&b"Retry-After"[..], &b"1"[..])
                            .expect("retry-after header"),
                    ),
                1 => {
                    let mut response = HttpResponse::from_string(PAGE_TWO_FINAL_JSON)
                        .with_status_code(HttpStatusCode(200))
                        .with_header(json_content_type_header());
                    for header in rate_limit_headers("25") {
                        response = response.with_header(header);
                    }
                    response
                }
                other => panic!("unexpected extra request #{other}"),
            };
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let engine = SyncEngine::new(&db, &client, USER_ID);

        let result = engine
            .run_with_user(&sample_api_user(), SyncMode::Full)
            .expect("full sync should succeed after rate limit retry");

        assert_eq!(request_count.load(Ordering::SeqCst), 2);
        assert_eq!(
            result.api_stats,
            SyncApiStats {
                rate_limit_remaining_min: Some(25),
                rate_limit_retries: 1,
            }
        );

        set_test_sleep_override(None);
    }

    #[test]
    fn run_with_user_rejects_empty_user_id() {
        let (_dir, db) = open_test_db();
        let client = XApiClient::with_base_url(sample_access_token(), "http://127.0.0.1:1");
        let engine = SyncEngine::new(&db, &client, "  ");
        let user = sample_api_user();

        let err = engine
            .run_with_user(&user, SyncMode::Full)
            .expect_err("empty user id");

        match err {
            Error::Sync(SyncError::MissingUserId) => {}
            other => panic!("expected MissingUserId, got {other:?}"),
        }
    }

    #[test]
    fn full_sync_persists_two_pages_and_updates_sync_state() {
        let (_dir, db) = open_test_db();
        let (mock, request_count) = two_page_full_sync_mock();
        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let engine = SyncEngine::new(&db, &client, USER_ID);

        let result = engine
            .run_with_user(&sample_api_user(), SyncMode::Full)
            .expect("full sync should succeed");

        assert_eq!(request_count.load(Ordering::SeqCst), 2);
        assert_eq!(result.mode, SyncMode::Full);
        assert_eq!(result.pages_fetched, 2);
        assert_eq!(result.tweets_upserted, 2);
        assert_eq!(result.tweets_new, 2);
        assert!(!result.stopped_early);
        assert!(result.completed);
        assert_eq!(result.api_stats, SyncApiStats::default());

        assert_eq!(count_bookmarks(&db).expect("count bookmarks"), 2);
        assert!(
            get_bookmark(&db, "page1-tweet")
                .expect("get page1")
                .is_some()
        );
        assert!(
            get_bookmark(&db, "page2-tweet")
                .expect("get page2")
                .is_some()
        );

        let token = get_sync_value(&db, KEY_LAST_SYNC_PAGINATION_TOKEN).expect("get token");
        assert_eq!(token, None);

        let last_sync_at = get_sync_value(&db, KEY_LAST_SYNC_AT).expect("get last sync at");
        assert!(last_sync_at.is_some());
        chrono::DateTime::parse_from_rfc3339(last_sync_at.as_ref().expect("timestamp"))
            .expect("last sync at should be RFC3339");

        let authenticated_user_id =
            get_sync_value(&db, KEY_AUTHENTICATED_USER_ID).expect("get authenticated user id");
        assert_eq!(authenticated_user_id.as_deref(), Some(USER_ID));
    }

    #[test]
    fn incremental_sync_aggregates_rate_limit_stats_across_pages() {
        let (_dir, db) = open_test_db();
        seed_bookmark(&db, "seed-tweet");
        seed_bookmark(&db, "page1-tweet");
        seed_bookmark(&db, "page2-tweet");

        let request_count = Arc::new(AtomicUsize::new(0));
        let request_count_for_handler = Arc::clone(&request_count);

        let mock = mock_api_server(move |request| {
            let url = request.url();
            let call = request_count_for_handler.fetch_add(1, Ordering::SeqCst);

            let (body, remaining) = match call {
                0 => {
                    assert!(!url.contains("pagination_token="));
                    (PAGE_ONE_WITH_NEXT_TOKEN_JSON, "40")
                }
                1 => {
                    assert!(url.contains("pagination_token="));
                    assert!(url.contains("page2token"));
                    (PAGE_TWO_FINAL_JSON, "8")
                }
                other => panic!("unexpected extra request #{other}"),
            };

            let mut response = HttpResponse::from_string(body)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header());
            for header in rate_limit_headers(remaining) {
                response = response.with_header(header);
            }
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let engine = SyncEngine::new(&db, &client, USER_ID);

        let result = engine
            .run_auto_with_user(&sample_api_user(), false)
            .expect("incremental sync should succeed");

        assert_eq!(request_count.load(Ordering::SeqCst), 2);
        assert_eq!(result.mode, SyncMode::Incremental);
        assert!(result.stopped_early);
        assert_eq!(
            result.api_stats,
            SyncApiStats {
                rate_limit_remaining_min: Some(8),
                rate_limit_retries: 0,
            }
        );
    }

    #[test]
    fn incremental_sync_stops_early_when_two_consecutive_pages_are_all_known() {
        let (_dir, db) = open_test_db();
        seed_bookmark(&db, "seed-tweet");
        seed_bookmark(&db, "page1-tweet");
        seed_bookmark(&db, "page2-tweet");

        let request_count = Arc::new(AtomicUsize::new(0));
        let request_count_for_handler = Arc::clone(&request_count);

        let mock = mock_api_server(move |request| {
            let url = request.url();
            let call = request_count_for_handler.fetch_add(1, Ordering::SeqCst);

            let body = match call {
                0 => {
                    assert!(!url.contains("pagination_token="));
                    PAGE_ONE_WITH_NEXT_TOKEN_JSON
                }
                1 => {
                    assert!(url.contains("pagination_token="));
                    assert!(url.contains("page2token"));
                    PAGE_TWO_FINAL_JSON
                }
                other => panic!("unexpected extra request #{other}"),
            };

            let response = HttpResponse::from_string(body)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let engine = SyncEngine::new(&db, &client, USER_ID);

        let result = engine
            .run_auto_with_user(&sample_api_user(), false)
            .expect("incremental sync should succeed");

        assert_eq!(request_count.load(Ordering::SeqCst), 2);
        assert_eq!(result.mode, SyncMode::Incremental);
        assert_eq!(result.pages_fetched, 2);
        assert_eq!(result.tweets_upserted, 2);
        assert_eq!(result.tweets_new, 0);
        assert!(result.stopped_early);
        assert!(result.completed);

        assert_eq!(count_bookmarks(&db).expect("count bookmarks"), 3);
        assert!(
            get_bookmark(&db, "page1-tweet")
                .expect("get page1")
                .is_some()
        );
    }

    #[test]
    fn incremental_sync_does_not_stop_early_after_single_all_known_page_then_mixed() {
        let (_dir, db) = open_test_db();
        seed_bookmark(&db, "seed-tweet");
        seed_bookmark(&db, "page1-tweet");
        seed_bookmark(&db, "page2-known");

        let request_count = Arc::new(AtomicUsize::new(0));
        let request_count_for_handler = Arc::clone(&request_count);

        let mock = mock_api_server(move |request| {
            let url = request.url();
            let call = request_count_for_handler.fetch_add(1, Ordering::SeqCst);

            let body = match call {
                0 => {
                    assert!(!url.contains("pagination_token="));
                    PAGE_ONE_WITH_NEXT_TOKEN_JSON
                }
                1 => {
                    assert!(url.contains("pagination_token="));
                    assert!(url.contains("page2token"));
                    PAGE_TWO_MIXED_FINAL_JSON
                }
                other => panic!("unexpected extra request #{other}"),
            };

            let response = HttpResponse::from_string(body)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let engine = SyncEngine::new(&db, &client, USER_ID);

        let result = engine
            .run_auto_with_user(&sample_api_user(), false)
            .expect("incremental sync should succeed");

        assert_eq!(request_count.load(Ordering::SeqCst), 2);
        assert_eq!(result.mode, SyncMode::Incremental);
        assert_eq!(result.pages_fetched, 2);
        assert_eq!(result.tweets_upserted, 3);
        assert_eq!(result.tweets_new, 1);
        assert!(!result.stopped_early);
        assert!(result.completed);

        assert_eq!(count_bookmarks(&db).expect("count bookmarks"), 4);
        assert!(
            get_bookmark(&db, "page2-new")
                .expect("get page2 new tweet")
                .is_some()
        );
    }

    #[test]
    fn incremental_sync_continues_after_mixed_page_then_single_all_known_page() {
        let (_dir, db) = open_test_db();
        seed_bookmark(&db, "seed-tweet");
        seed_bookmark(&db, "page1-known");
        seed_bookmark(&db, "page2-tweet");

        let request_count = Arc::new(AtomicUsize::new(0));
        let request_count_for_handler = Arc::clone(&request_count);

        let mock = mock_api_server(move |request| {
            let url = request.url();
            let call = request_count_for_handler.fetch_add(1, Ordering::SeqCst);

            let body = match call {
                0 => {
                    assert!(!url.contains("pagination_token="));
                    PAGE_ONE_MIXED_WITH_NEXT_TOKEN_JSON
                }
                1 => {
                    assert!(url.contains("pagination_token="));
                    assert!(url.contains("page2token"));
                    PAGE_TWO_ALL_KNOWN_WITH_NEXT_TOKEN_JSON
                }
                2 => {
                    assert!(url.contains("pagination_token="));
                    assert!(url.contains("page3token"));
                    PAGE_THREE_FINAL_NEW_JSON
                }
                other => panic!("unexpected extra request #{other}"),
            };

            let response = HttpResponse::from_string(body)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let engine = SyncEngine::new(&db, &client, USER_ID);

        let result = engine
            .run_auto_with_user(&sample_api_user(), false)
            .expect("incremental sync should succeed");

        assert_eq!(request_count.load(Ordering::SeqCst), 3);
        assert_eq!(result.mode, SyncMode::Incremental);
        assert_eq!(result.pages_fetched, 3);
        assert_eq!(result.tweets_upserted, 4);
        assert_eq!(result.tweets_new, 2);
        assert!(!result.stopped_early);
        assert!(result.completed);

        assert_eq!(count_bookmarks(&db).expect("count bookmarks"), 5);
        assert!(
            get_bookmark(&db, "page3-new")
                .expect("get page3 new tweet")
                .is_some()
        );
    }

    #[test]
    fn incremental_sync_does_not_stop_early_when_final_page_is_only_all_known() {
        let (_dir, db) = open_test_db();
        seed_bookmark(&db, "seed-tweet");
        seed_bookmark(&db, "page2-tweet");

        let request_count = Arc::new(AtomicUsize::new(0));
        let request_count_for_handler = Arc::clone(&request_count);

        let mock = mock_api_server(move |request| {
            let url = request.url();
            let call = request_count_for_handler.fetch_add(1, Ordering::SeqCst);

            let body = match call {
                0 => {
                    assert!(!url.contains("pagination_token="));
                    PAGE_ONE_WITH_NEXT_TOKEN_JSON
                }
                1 => {
                    assert!(url.contains("pagination_token="));
                    assert!(url.contains("page2token"));
                    PAGE_TWO_FINAL_JSON
                }
                other => panic!("unexpected extra request #{other}"),
            };

            let response = HttpResponse::from_string(body)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let engine = SyncEngine::new(&db, &client, USER_ID);

        let result = engine
            .run_auto_with_user(&sample_api_user(), false)
            .expect("incremental sync should succeed");

        assert_eq!(request_count.load(Ordering::SeqCst), 2);
        assert_eq!(result.mode, SyncMode::Incremental);
        assert_eq!(result.pages_fetched, 2);
        assert_eq!(result.tweets_upserted, 2);
        assert_eq!(result.tweets_new, 1);
        assert!(!result.stopped_early);
        assert!(result.completed);

        assert_eq!(count_bookmarks(&db).expect("count bookmarks"), 3);
        assert!(
            get_bookmark(&db, "page1-tweet")
                .expect("get page1 new tweet")
                .is_some()
        );
    }

    #[test]
    fn full_resume_sync_continues_from_stored_pagination_token() {
        let (_dir, db) = open_test_db();
        set_sync_value(&db, KEY_LAST_SYNC_PAGINATION_TOKEN, "page2token")
            .expect("set resume token");

        let request_count = Arc::new(AtomicUsize::new(0));
        let request_count_for_handler = Arc::clone(&request_count);

        let mock = mock_api_server(move |request| {
            let url = request.url();
            let call = request_count_for_handler.fetch_add(1, Ordering::SeqCst);
            assert_eq!(call, 0);
            assert!(url.contains("pagination_token="));
            assert!(url.contains("page2token"));

            let response = HttpResponse::from_string(PAGE_TWO_FINAL_JSON)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let engine = SyncEngine::new(&db, &client, USER_ID);

        let result = engine
            .run_auto_with_user(&sample_api_user(), false)
            .expect("full resume sync should succeed");

        assert_eq!(request_count.load(Ordering::SeqCst), 1);
        assert_eq!(result.mode, SyncMode::FullResume);
        assert_eq!(result.pages_fetched, 1);
        assert_eq!(result.tweets_upserted, 1);
        assert_eq!(result.tweets_new, 1);
        assert!(!result.stopped_early);
        assert!(result.completed);

        assert_eq!(count_bookmarks(&db).expect("count bookmarks"), 1);
        assert!(
            get_bookmark(&db, "page2-tweet")
                .expect("get page2")
                .is_some()
        );

        let token = get_sync_value(&db, KEY_LAST_SYNC_PAGINATION_TOKEN).expect("get token");
        assert_eq!(token, None);
    }

    #[test]
    fn run_with_user_progress_invokes_callback_after_each_page() {
        let (_dir, db) = open_test_db();
        let (mock, _request_count) = two_page_full_sync_mock();
        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let engine = SyncEngine::new(&db, &client, USER_ID);

        let progress_calls = Arc::new(AtomicUsize::new(0));
        let progress_calls_for_callback = Arc::clone(&progress_calls);
        let mut progress = |pages_fetched: usize, tweets_new: usize| {
            let call = progress_calls_for_callback.fetch_add(1, Ordering::SeqCst);
            match call {
                0 => {
                    assert_eq!(pages_fetched, 1);
                    assert_eq!(tweets_new, 1);
                }
                1 => {
                    assert_eq!(pages_fetched, 2);
                    assert_eq!(tweets_new, 2);
                }
                other => panic!("unexpected progress callback #{other}"),
            }
        };

        let result = engine
            .run_with_user_progress(&sample_api_user(), SyncMode::Full, Some(&mut progress))
            .expect("full sync with progress");

        assert_eq!(progress_calls.load(Ordering::SeqCst), 2);
        assert_eq!(result.pages_fetched, 2);
    }

    #[test]
    fn run_auto_with_shared_db_matches_direct_engine_behavior() {
        let (_dir, db) = open_test_db();
        let db = Arc::new(Mutex::new(db));
        let (mock, request_count) = two_page_full_sync_mock();
        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());

        let progress_calls = Arc::new(AtomicUsize::new(0));
        let progress_calls_for_callback = Arc::clone(&progress_calls);
        let mut progress = |_pages_fetched: usize, _tweets_new: usize| {
            progress_calls_for_callback.fetch_add(1, Ordering::SeqCst);
        };

        let result = SyncEngine::run_auto_with_shared_db(
            &db,
            &client,
            &sample_api_user(),
            true,
            Some(&mut progress),
        )
        .expect("shared db full sync");

        assert_eq!(request_count.load(Ordering::SeqCst), 2);
        assert_eq!(progress_calls.load(Ordering::SeqCst), 2);
        assert_eq!(result.pages_fetched, 2);
        assert!(result.completed);

        let db = db.lock().expect("lock database");
        assert_eq!(count_bookmarks(&db).expect("count bookmarks"), 2);
    }
}
