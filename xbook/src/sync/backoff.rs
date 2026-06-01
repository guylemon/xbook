//! Rate-limit backoff wrapper around bookmark page fetches.

use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::api::bookmarks::{BookmarkPage, BookmarkRequest, get_bookmarks_page};
use crate::api::client::XApiClient;
use crate::error::{ApiError, Error, Result};

use super::types::SyncApiStats;

/// v1 default retry budget for [`crate::sync::engine::SyncEngine`] (Phase H).
pub const DEFAULT_MAX_RETRIES: u32 = 5;

const INITIAL_BACKOFF_SECS: u64 = 2;
const MAX_BACKOFF_SECS: u64 = 120;

/// Fetches one bookmarks page, retrying on [`ApiError::RateLimited`] up to `max_retries`.
///
/// Sleep duration:
/// 1. `retry_after_secs` from the error when present.
/// 2. Else `reset_at` from error minus now when computable.
/// 3. Else exponential backoff starting at [`INITIAL_BACKOFF_SECS`] seconds, cap
///    [`MAX_BACKOFF_SECS`] seconds.
///
/// Does not retry other error variants. Does not retry on 401 (propagate for re-auth).
///
/// When `api_stats` is `Some`, each 429 backoff sleep calls
/// [`SyncApiStats::record_rate_limit_retry`] before sleeping. Successful page responses
/// are not observed here; the caller should call [`SyncApiStats::observe_rate_limit`] with
/// the returned page's `rate_limit` field.
pub fn get_bookmarks_page_with_backoff(
    client: &XApiClient,
    user_id: &str,
    request: &BookmarkRequest,
    max_retries: u32,
    mut api_stats: Option<&mut SyncApiStats>,
) -> Result<BookmarkPage> {
    let mut attempt = 0_u32;

    loop {
        match get_bookmarks_page(client, user_id, request) {
            Ok(page) => return Ok(page),
            Err(err) => match &err {
                Error::Api(ApiError::RateLimited { endpoint, .. }) => {
                    if attempt >= max_retries {
                        return Err(err);
                    }
                    let sleep_duration = rate_limit_sleep_duration(&err, attempt);
                    log::warn!(
                        "rate limited (429), retry attempt {} sleeping {:?} for endpoint {endpoint}",
                        attempt + 1,
                        sleep_duration
                    );
                    if let Some(stats) = api_stats.as_deref_mut() {
                        stats.record_rate_limit_retry();
                    }
                    sleep_for_rate_limit(sleep_duration);
                    attempt += 1;
                }
                _ => return Err(err),
            },
        }
    }
}

fn rate_limit_sleep_duration(err: &Error, attempt: u32) -> Duration {
    if let Error::Api(ApiError::RateLimited {
        retry_after_secs,
        reset_at,
        ..
    }) = err
    {
        if let Some(secs) = retry_after_secs {
            return Duration::from_secs(*secs);
        }
        if let Some(reset_at) = reset_at {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            if *reset_at > now {
                return Duration::from_secs(reset_at - now);
            }
        }
    }

    let shift = attempt.min(6);
    let secs = INITIAL_BACKOFF_SECS
        .saturating_mul(1_u64 << shift)
        .min(MAX_BACKOFF_SECS);
    Duration::from_secs(secs)
}

fn sleep_for_rate_limit(duration: Duration) {
    #[cfg(test)]
    if let Some(sleep_fn) = test_sleep_override() {
        sleep_fn(duration);
        return;
    }

    thread::sleep(duration);
}

#[cfg(test)]
fn test_sleep_override() -> Option<fn(Duration)> {
    TEST_SLEEP_OVERRIDE.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) fn set_test_sleep_override(sleep_fn: Option<fn(Duration)>) {
    TEST_SLEEP_OVERRIDE.with(|cell| cell.set(sleep_fn));
}

#[cfg(test)]
thread_local! {
    static TEST_SLEEP_OVERRIDE: std::cell::Cell<Option<fn(Duration)>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tiny_http::{Header, Response as HttpResponse, StatusCode as HttpStatusCode};

    use super::*;
    use crate::api::test_support::{
        json_content_type_header, mock_api_server, sample_access_token,
    };

    const SUCCESS_PAGE_JSON: &str = r#"{
  "data": [
    {
      "id": "1000000000000000001",
      "text": "One bookmark",
      "author_id": "1234567890123456789"
    }
  ],
  "meta": {
    "result_count": 1
  }
}"#;

    fn rate_limited_response() -> HttpResponse<std::io::Cursor<Vec<u8>>> {
        HttpResponse::from_string(r#"{"title":"Too Many Requests"}"#)
            .with_status_code(HttpStatusCode(429))
            .with_header(json_content_type_header())
            .with_header(
                Header::from_bytes(&b"Retry-After"[..], &b"1"[..]).expect("retry-after header"),
            )
    }

    #[test]
    fn get_bookmarks_page_with_backoff_retries_once_then_succeeds() {
        const USER_ID: &str = "1234567890123456789";

        set_test_sleep_override(Some(|_| {}));
        let request_count = Arc::new(AtomicUsize::new(0));
        let request_count_for_handler = Arc::clone(&request_count);

        let mock = mock_api_server(move |request| {
            let call = request_count_for_handler.fetch_add(1, Ordering::SeqCst);
            let response = match call {
                0 => rate_limited_response(),
                1 => HttpResponse::from_string(SUCCESS_PAGE_JSON)
                    .with_status_code(HttpStatusCode(200))
                    .with_header(json_content_type_header()),
                other => panic!("unexpected extra request #{other}"),
            };
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let mut api_stats = SyncApiStats::default();
        let page = get_bookmarks_page_with_backoff(
            &client,
            USER_ID,
            &BookmarkRequest::default(),
            DEFAULT_MAX_RETRIES,
            Some(&mut api_stats),
        )
        .expect("retry should succeed after single rate limit");

        assert_eq!(request_count.load(Ordering::SeqCst), 2);
        assert_eq!(page.tweets.len(), 1);
        assert_eq!(page.tweets[0].id, "1000000000000000001");
        assert_eq!(api_stats.rate_limit_retries, 1);

        set_test_sleep_override(None);
    }

    #[test]
    fn get_bookmarks_page_with_backoff_retries_twice_then_succeeds() {
        const USER_ID: &str = "1234567890123456789";

        set_test_sleep_override(Some(|_| {}));
        let request_count = Arc::new(AtomicUsize::new(0));
        let request_count_for_handler = Arc::clone(&request_count);

        let mock = mock_api_server(move |request| {
            let call = request_count_for_handler.fetch_add(1, Ordering::SeqCst);
            let response = match call {
                0 | 1 => rate_limited_response(),
                2 => HttpResponse::from_string(SUCCESS_PAGE_JSON)
                    .with_status_code(HttpStatusCode(200))
                    .with_header(json_content_type_header()),
                other => panic!("unexpected extra request #{other}"),
            };
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let mut api_stats = SyncApiStats::default();
        let page = get_bookmarks_page_with_backoff(
            &client,
            USER_ID,
            &BookmarkRequest::default(),
            DEFAULT_MAX_RETRIES,
            Some(&mut api_stats),
        )
        .expect("retry should succeed after two rate limits");

        assert_eq!(request_count.load(Ordering::SeqCst), 3);
        assert_eq!(page.tweets.len(), 1);
        assert_eq!(api_stats.rate_limit_retries, 2);

        set_test_sleep_override(None);
    }

    #[test]
    fn get_bookmarks_page_with_backoff_max_retries_exceeded_returns_rate_limited() {
        const USER_ID: &str = "1234567890123456789";

        set_test_sleep_override(Some(|_| {}));
        let request_count = Arc::new(AtomicUsize::new(0));
        let request_count_for_handler = Arc::clone(&request_count);

        let mock = mock_api_server(move |request| {
            request_count_for_handler.fetch_add(1, Ordering::SeqCst);
            let response = rate_limited_response();
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let mut api_stats = SyncApiStats::default();
        let err = get_bookmarks_page_with_backoff(
            &client,
            USER_ID,
            &BookmarkRequest::default(),
            2,
            Some(&mut api_stats),
        )
        .expect_err("rate limit retries should be exhausted");

        match &err {
            Error::Api(ApiError::RateLimited { endpoint, .. }) => {
                assert_eq!(endpoint, "/2/users/1234567890123456789/bookmarks");
            }
            other => panic!("expected RateLimited, got {other:?}"),
        }
        assert_eq!(request_count.load(Ordering::SeqCst), 3);
        assert_eq!(api_stats.rate_limit_retries, 2);

        set_test_sleep_override(None);
    }

    #[test]
    fn get_bookmarks_page_with_backoff_does_not_retry_unauthorized() {
        const USER_ID: &str = "1234567890123456789";
        let request_count = Arc::new(AtomicUsize::new(0));
        let request_count_for_handler = Arc::clone(&request_count);

        let mock = mock_api_server(move |request| {
            request_count_for_handler.fetch_add(1, Ordering::SeqCst);
            let response = HttpResponse::from_string(r#"{"title":"Unauthorized"}"#)
                .with_status_code(HttpStatusCode(401))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let err = get_bookmarks_page_with_backoff(
            &client,
            USER_ID,
            &BookmarkRequest::default(),
            DEFAULT_MAX_RETRIES,
            None,
        )
        .expect_err("401 should fail without retry");

        match &err {
            Error::Api(ApiError::Unauthorized { .. }) => {}
            other => panic!("expected Unauthorized, got {other:?}"),
        }
        assert_eq!(request_count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn rate_limit_sleep_duration_prefers_retry_after() {
        let err = Error::from(ApiError::RateLimited {
            endpoint: "/test".to_string(),
            retry_after_secs: Some(45),
            limit: None,
            remaining: None,
            reset_at: Some(9_999_999_999),
        });

        assert_eq!(rate_limit_sleep_duration(&err, 0), Duration::from_secs(45));
    }

    #[test]
    fn rate_limit_sleep_duration_uses_reset_at_when_retry_after_missing() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time")
            .as_secs();
        let err = Error::from(ApiError::RateLimited {
            endpoint: "/test".to_string(),
            retry_after_secs: None,
            limit: None,
            remaining: None,
            reset_at: Some(now + 30),
        });

        assert_eq!(rate_limit_sleep_duration(&err, 0), Duration::from_secs(30));
    }

    #[test]
    fn rate_limit_sleep_duration_exponential_backoff_caps_at_120_seconds() {
        let err = Error::from(ApiError::RateLimited {
            endpoint: "/test".to_string(),
            retry_after_secs: None,
            limit: None,
            remaining: None,
            reset_at: None,
        });

        assert_eq!(rate_limit_sleep_duration(&err, 0), Duration::from_secs(2));
        assert_eq!(rate_limit_sleep_duration(&err, 1), Duration::from_secs(4));
        assert_eq!(rate_limit_sleep_duration(&err, 10), Duration::from_mins(2));
    }
}
