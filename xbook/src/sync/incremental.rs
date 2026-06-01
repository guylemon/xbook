//! Incremental sync helpers: mode resolution, page-known stats, and early-stop logic.
//!
//! v1 limitations (see `sync-TASK.md` §2.5): no unbookmark detection; account-switch
//! updates `KEY_AUTHENTICATED_USER_ID` but stale rows may remain; incremental stop
//! requires two consecutive all-known pages before stopping early.

use crate::api::bookmarks::ApiTweet;
use crate::error::Result;
use crate::persistence::{
    Database, KEY_LAST_SYNC_PAGINATION_TOKEN, bookmark_exists, count_bookmarks, get_sync_value,
};

use super::types::{PageKnownStats, SyncMode};

/// Minimum consecutive all-known bookmark pages before incremental sync stops.
pub const INCREMENTAL_STOP_CONSECUTIVE_PAGES: usize = 2;

/// Chooses sync mode from DB state and CLI intent.
///
/// - `force_full: true` → [`SyncMode::Full`] (ignores resume token).
/// - Else if `KEY_LAST_SYNC_PAGINATION_TOKEN` is non-empty → [`SyncMode::FullResume`].
/// - Else if `count_bookmarks(db) == 0` → [`SyncMode::Full`].
/// - Else → [`SyncMode::Incremental`].
///
/// # Errors
///
/// Returns [`crate::error::DatabaseError`] when sync state or bookmark queries fail.
pub fn resolve_sync_mode(db: &Database, force_full: bool) -> Result<SyncMode> {
    if force_full {
        return Ok(SyncMode::Full);
    }

    if let Some(token) = get_sync_value(db, KEY_LAST_SYNC_PAGINATION_TOKEN)?
        && !token.is_empty()
    {
        return Ok(SyncMode::FullResume);
    }

    if count_bookmarks(db)? == 0 {
        Ok(SyncMode::Full)
    } else {
        Ok(SyncMode::Incremental)
    }
}

/// Classifies tweets on one page against existing DB rows.
///
/// # Errors
///
/// Returns [`crate::error::DatabaseError`] when existence checks fail.
pub(crate) fn page_known_stats(db: &Database, tweets: &[ApiTweet]) -> Result<PageKnownStats> {
    let mut known = 0usize;
    for tweet in tweets {
        if bookmark_exists(db, &tweet.id)? {
            known += 1;
        }
    }
    let total = tweets.len();
    let new = total - known;
    Ok(PageKnownStats { total, known, new })
}

/// Updates running consecutive all-known count after processing one page.
///
/// Call once per fetched page, threading the returned value into the next call.
/// The engine holds this counter across the incremental loop; it is not derived
/// from a single page alone.
///
/// - When `stats.total > 0` and `stats.known == stats.total`: increment `consecutive`.
/// - Otherwise (mixed, all-new, or empty): reset `consecutive` to `0`.
///
/// Pair with [`should_stop_incremental`] and compare against
/// [`INCREMENTAL_STOP_CONSECUTIVE_PAGES`].
#[must_use]
pub fn update_consecutive_all_known(stats: &PageKnownStats, consecutive: usize) -> usize {
    if stats.total > 0 && stats.known == stats.total {
        consecutive + 1
    } else {
        0
    }
}

/// Returns `true` when incremental sync should stop before the next page fetch.
///
/// Expects the running count produced by [`update_consecutive_all_known`], not raw
/// [`PageKnownStats`]. Stops when `consecutive_all_known_pages` is at least
/// [`INCREMENTAL_STOP_CONSECUTIVE_PAGES`].
#[must_use]
pub fn should_stop_incremental(consecutive_all_known_pages: usize) -> bool {
    let stop = consecutive_all_known_pages >= INCREMENTAL_STOP_CONSECUTIVE_PAGES;
    if stop {
        log::debug!(
            "incremental sync early stop: consecutive all-known pages = {consecutive_all_known_pages}"
        );
    }
    stop
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{
        BookmarkRecord, UserRecord, open_test_db, set_sync_value, upsert_bookmark, upsert_user,
    };

    fn sample_author() -> UserRecord {
        UserRecord {
            id: "author1".to_string(),
            username: Some("author".to_string()),
            name: Some("Author One".to_string()),
            profile_image_url: None,
            fetched_at: None,
        }
    }

    fn sample_bookmark(tweet_id: &str) -> BookmarkRecord {
        BookmarkRecord {
            tweet_id: tweet_id.to_string(),
            text: format!("Tweet text for {tweet_id}"),
            author_id: "author1".to_string(),
            created_at: Some("2024-01-01T10:00:00Z".to_string()),
            lang: Some("en".to_string()),
            public_metrics: None,
            referenced_tweets: None,
            entities: None,
            raw_json: Some(r#"{"id":"tweet"}"#.to_string()),
        }
    }

    fn sample_tweet(id: &str) -> ApiTweet {
        ApiTweet {
            id: id.to_string(),
            text: format!("Tweet text for {id}"),
            author_id: "author1".to_string(),
            created_at: Some("2024-01-01T10:00:00Z".to_string()),
            lang: Some("en".to_string()),
            public_metrics: None,
            referenced_tweets: None,
            entities: None,
        }
    }

    fn seed_bookmark(db: &Database, tweet_id: &str) {
        upsert_user(db, &sample_author()).expect("upsert author");
        upsert_bookmark(db, &sample_bookmark(tweet_id)).expect("upsert bookmark");
    }

    #[test]
    fn resolve_sync_mode_empty_db_returns_full() {
        let (_dir, db) = open_test_db();

        let mode = resolve_sync_mode(&db, false).expect("resolve mode");
        assert_eq!(mode, SyncMode::Full);
    }

    #[test]
    fn resolve_sync_mode_non_empty_db_returns_incremental() {
        let (_dir, db) = open_test_db();
        seed_bookmark(&db, "tweet1");

        let mode = resolve_sync_mode(&db, false).expect("resolve mode");
        assert_eq!(mode, SyncMode::Incremental);
    }

    #[test]
    fn resolve_sync_mode_pagination_token_returns_full_resume() {
        let (_dir, db) = open_test_db();
        seed_bookmark(&db, "tweet1");
        set_sync_value(&db, KEY_LAST_SYNC_PAGINATION_TOKEN, "resume-token")
            .expect("set pagination token");

        let mode = resolve_sync_mode(&db, false).expect("resolve mode");
        assert_eq!(mode, SyncMode::FullResume);
    }

    #[test]
    fn resolve_sync_mode_force_full_overrides_token_and_incremental() {
        let (_dir, db) = open_test_db();
        seed_bookmark(&db, "tweet1");
        set_sync_value(&db, KEY_LAST_SYNC_PAGINATION_TOKEN, "resume-token")
            .expect("set pagination token");

        let mode = resolve_sync_mode(&db, true).expect("resolve mode");
        assert_eq!(mode, SyncMode::Full);
    }

    #[test]
    fn page_known_stats_all_known() {
        let (_dir, db) = open_test_db();
        seed_bookmark(&db, "tweet1");
        seed_bookmark(&db, "tweet2");

        let tweets = vec![sample_tweet("tweet1"), sample_tweet("tweet2")];
        let stats = page_known_stats(&db, &tweets).expect("page known stats");

        assert_eq!(
            stats,
            PageKnownStats {
                total: 2,
                known: 2,
                new: 0,
            }
        );
    }

    #[test]
    fn page_known_stats_mixed_known_and_new() {
        let (_dir, db) = open_test_db();
        seed_bookmark(&db, "tweet1");

        let tweets = vec![sample_tweet("tweet1"), sample_tweet("tweet2")];
        let stats = page_known_stats(&db, &tweets).expect("page known stats");

        assert_eq!(
            stats,
            PageKnownStats {
                total: 2,
                known: 1,
                new: 1,
            }
        );
    }

    #[test]
    fn page_known_stats_empty_page_returns_default() {
        let (_dir, db) = open_test_db();

        let stats = page_known_stats(&db, &[]).expect("page known stats");
        assert_eq!(stats, PageKnownStats::default());
    }

    #[test]
    fn page_known_stats_all_new() {
        let (_dir, db) = open_test_db();

        let tweets = vec![sample_tweet("tweet1"), sample_tweet("tweet2")];
        let stats = page_known_stats(&db, &tweets).expect("page known stats");

        assert_eq!(
            stats,
            PageKnownStats {
                total: 2,
                known: 0,
                new: 2,
            }
        );
    }

    #[test]
    fn update_consecutive_all_known_increments_on_all_known_page() {
        let stats = PageKnownStats {
            total: 2,
            known: 2,
            new: 0,
        };

        assert_eq!(update_consecutive_all_known(&stats, 0), 1);
        assert_eq!(update_consecutive_all_known(&stats, 1), 2);
    }

    #[test]
    fn update_consecutive_all_known_resets_on_mixed_page() {
        let all_known = PageKnownStats {
            total: 2,
            known: 2,
            new: 0,
        };
        let mixed = PageKnownStats {
            total: 2,
            known: 1,
            new: 1,
        };

        assert_eq!(update_consecutive_all_known(&all_known, 0), 1);
        assert_eq!(update_consecutive_all_known(&mixed, 1), 0);
    }

    #[test]
    fn update_consecutive_all_known_resets_on_empty_page() {
        let stats = PageKnownStats::default();

        assert_eq!(update_consecutive_all_known(&stats, 1), 0);
    }

    #[test]
    fn update_consecutive_all_known_resets_on_all_new_page() {
        let stats = PageKnownStats {
            total: 2,
            known: 0,
            new: 2,
        };

        assert_eq!(update_consecutive_all_known(&stats, 1), 0);
    }

    #[test]
    fn should_stop_incremental_requires_two_consecutive_pages() {
        assert!(!should_stop_incremental(0));
        assert!(!should_stop_incremental(1));
        assert!(should_stop_incremental(2));
        assert!(should_stop_incremental(3));
    }
}
