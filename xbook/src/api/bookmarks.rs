//! Bookmark page types, deserialization, and fetch for `GET /2/users/{id}/bookmarks`.

use crate::api::client::XApiClient;
use crate::api::rate_limit::RateLimitInfo;
use crate::config::{
    BOOKMARK_EXPANSIONS, BOOKMARK_MAX_RESULTS, BOOKMARK_TWEET_FIELDS, BOOKMARK_USER_FIELDS,
};
use crate::error::{ApiError, Result};

/// One tweet from a bookmarks page (subset of X API Tweet object).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct ApiTweet {
    pub id: String,
    pub text: String,
    pub author_id: String,
    pub created_at: Option<String>,
    pub lang: Option<String>,
    pub public_metrics: Option<serde_json::Value>,
    pub referenced_tweets: Option<serde_json::Value>,
    pub entities: Option<serde_json::Value>,
}

/// Expanded author from `includes.users`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct ApiAuthor {
    pub id: String,
    pub username: Option<String>,
    pub name: Option<String>,
    pub profile_image_url: Option<String>,
}

/// One page of bookmark results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookmarkPage {
    pub tweets: Vec<ApiTweet>,
    pub authors: Vec<ApiAuthor>,
    pub next_token: Option<String>,
    pub result_count: Option<u32>,
    /// Rate-limit headers from the HTTP response that produced this page.
    pub rate_limit: RateLimitInfo,
}

/// Request parameters for a single bookmarks page fetch.
#[derive(Debug, Clone)]
pub struct BookmarkRequest {
    pub max_results: u8,
    pub pagination_token: Option<String>,
    pub tweet_fields: &'static str,
    pub expansions: &'static str,
    pub user_fields: &'static str,
}

impl Default for BookmarkRequest {
    fn default() -> Self {
        Self {
            max_results: BOOKMARK_MAX_RESULTS,
            pagination_token: None,
            tweet_fields: BOOKMARK_TWEET_FIELDS,
            expansions: BOOKMARK_EXPANSIONS,
            user_fields: BOOKMARK_USER_FIELDS,
        }
    }
}

#[derive(serde::Deserialize)]
struct BookmarksResponse {
    data: Vec<ApiTweet>,
    includes: Option<BookmarksIncludes>,
    meta: Option<BookmarksMeta>,
}

#[derive(serde::Deserialize)]
struct BookmarksIncludes {
    users: Option<Vec<ApiAuthor>>,
}

#[derive(serde::Deserialize)]
struct BookmarksMeta {
    next_token: Option<String>,
    result_count: Option<u32>,
}

/// Fetches one page of bookmarks for `user_id`.
///
/// `GET /2/users/{user_id}/bookmarks` with field/expansion parameters from `request`.
/// Uses [`BookmarkRequest::default`] field constants from [`crate::config`] unless
/// overridden.
///
/// `max_results` values outside `1..=100` are clamped to `100`.
///
/// # Errors
///
/// Returns [`ApiError::Other`] when `user_id` is empty after trimming.
/// Propagates [`ApiError::Transport`], [`ApiError::Unauthorized`],
/// [`ApiError::RateLimited`], and [`ApiError::HttpStatus`] from [`XApiClient::get`].
/// Returns [`ApiError::Json`] when the response body cannot be deserialized.
pub fn get_bookmarks_page(
    client: &XApiClient,
    user_id: &str,
    request: &BookmarkRequest,
) -> Result<BookmarkPage> {
    if user_id.trim().is_empty() {
        return Err(ApiError::Other("missing user id".to_string()).into());
    }

    let path = format!("/2/users/{user_id}/bookmarks");
    let max_results = clamp_max_results(request.max_results);
    let max_results_str = max_results.to_string();

    let mut query = vec![
        ("max_results", max_results_str.as_str()),
        ("tweet.fields", request.tweet_fields),
        ("expansions", request.expansions),
        ("user.fields", request.user_fields),
    ];
    if let Some(token) = request.pagination_token.as_deref() {
        query.push(("pagination_token", token));
    }

    let response = client.get(&path, &query)?;
    let rate_limit = response.rate_limit.clone();
    let page = parse_bookmark_page_json(&response.body, &path)?;
    Ok(BookmarkPage { rate_limit, ..page })
}

/// Collects bookmark pages until `next_token` is absent or `max_pages` is reached.
///
/// Uses [`BookmarkRequest::default`] for each page. Passes `meta.next_token` from each
/// response as `pagination_token` on the next request.
///
/// `max_pages: None` means no cap (intended for sync; use with care in CLI).
///
/// Does not sleep on HTTP 429; propagates [`ApiError::RateLimited`].
///
/// # Errors
///
/// Returns [`ApiError::Other`] when `user_id` is empty after trimming.
/// Propagates errors from [`get_bookmarks_page`] on any page fetch (including
/// [`ApiError::RateLimited`] without retry).
pub fn collect_bookmark_pages(
    client: &XApiClient,
    user_id: &str,
    max_pages: Option<usize>,
) -> Result<Vec<BookmarkPage>> {
    let mut pages = Vec::new();
    let mut request = BookmarkRequest::default();

    loop {
        let page = get_bookmarks_page(client, user_id, &request)?;
        let next_token = page.next_token.clone();
        pages.push(page);

        if max_pages.is_some_and(|cap| pages.len() >= cap) {
            break;
        }

        match next_token {
            Some(token) if !token.trim().is_empty() => {
                request.pagination_token = Some(token);
            }
            _ => break,
        }
    }

    Ok(pages)
}

/// Clamps `max_results` to the X API allowed range `1..=100`; out-of-range values become `100`.
fn clamp_max_results(max_results: u8) -> u8 {
    if (1..=100).contains(&max_results) {
        max_results
    } else {
        100
    }
}

pub(crate) fn parse_bookmark_page_json(body: &str, endpoint: &str) -> Result<BookmarkPage> {
    let response: BookmarksResponse = serde_json::from_str(body).map_err(|err| ApiError::Json {
        endpoint: endpoint.to_string(),
        message: err.to_string(),
    })?;
    Ok(bookmark_page_from_response(response))
}

fn bookmark_page_from_response(response: BookmarksResponse) -> BookmarkPage {
    BookmarkPage {
        tweets: response.data,
        authors: response
            .includes
            .and_then(|includes| includes.users)
            .unwrap_or_default(),
        next_token: response
            .meta
            .as_ref()
            .and_then(|meta| meta.next_token.clone()),
        result_count: response.meta.as_ref().and_then(|meta| meta.result_count),
        rate_limit: RateLimitInfo {
            limit: None,
            remaining: None,
            reset_at: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tiny_http::{Header, Response as HttpResponse, StatusCode as HttpStatusCode};

    use super::*;
    use crate::api::client::XApiClient;
    use crate::api::rate_limit::RateLimitInfo;
    use crate::api::test_support::{
        json_content_type_header, mock_api_server, sample_access_token,
    };
    use crate::error::Error;

    const SAMPLE_BOOKMARK_PAGE_JSON: &str = r#"{
  "data": [
    {
      "id": "1000000000000000001",
      "text": "First bookmarked tweet",
      "author_id": "1234567890123456789",
      "created_at": "2024-01-15T12:00:00.000Z",
      "lang": "en",
      "public_metrics": {"retweet_count": 1, "reply_count": 0, "like_count": 5}
    },
    {
      "id": "1000000000000000002",
      "text": "Second bookmarked tweet",
      "author_id": "1234567890123456789",
      "created_at": "2024-01-16T08:30:00.000Z"
    }
  ],
  "includes": {
    "users": [
      {
        "id": "1234567890123456789",
        "username": "example_user",
        "name": "Example User",
        "profile_image_url": "https://pbs.twimg.com/profile_images/example_normal.jpg"
      }
    ]
  },
  "meta": {
    "result_count": 2,
    "next_token": "b26v5c2RlbWl0JTIxZGlzY3JpbWlubmF0aW9uJTIx"
  }
}"#;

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

    const SINGLE_TWEET_PAGE_JSON: &str = r#"{
  "data": [
    {
      "id": "1000000000000000001",
      "text": "One bookmark",
      "author_id": "1234567890123456789"
    }
  ],
  "meta": {
    "result_count": 1,
    "next_token": "page2token"
  }
}"#;

    #[test]
    fn clamp_max_results_clamps_out_of_range() {
        assert_eq!(clamp_max_results(0), 100);
        assert_eq!(clamp_max_results(1), 1);
        assert_eq!(clamp_max_results(100), 100);
        assert_eq!(clamp_max_results(101), 100);
        assert_eq!(clamp_max_results(255), 100);
    }

    #[test]
    fn get_bookmarks_page_rejects_empty_user_id() {
        let client = XApiClient::with_base_url(sample_access_token(), "http://127.0.0.1:1");
        let err = get_bookmarks_page(&client, "  ", &BookmarkRequest::default())
            .expect_err("empty user id");

        match err {
            Error::Api(ApiError::Other(message)) => assert_eq!(message, "missing user id"),
            other => panic!("expected Other, got {other:?}"),
        }
    }

    #[test]
    fn deserialize_sample_bookmark_page() {
        let page = parse_bookmark_page_json(SAMPLE_BOOKMARK_PAGE_JSON, "/2/users/1/bookmarks")
            .expect("deserialize bookmarks json");

        assert_eq!(page.tweets.len(), 2);
        assert_eq!(page.tweets[0].id, "1000000000000000001");
        assert_eq!(page.tweets[0].text, "First bookmarked tweet");
        assert_eq!(page.tweets[0].author_id, "1234567890123456789");
        assert_eq!(
            page.tweets[0].created_at.as_deref(),
            Some("2024-01-15T12:00:00.000Z")
        );
        assert_eq!(page.tweets[0].lang.as_deref(), Some("en"));
        assert!(page.tweets[0].public_metrics.is_some());
        assert_eq!(page.tweets[1].id, "1000000000000000002");
        assert_eq!(page.tweets[1].lang, None);

        assert_eq!(page.authors.len(), 1);
        assert_eq!(page.authors[0].id, "1234567890123456789");
        assert_eq!(page.authors[0].username.as_deref(), Some("example_user"));
        assert_eq!(page.authors[0].name.as_deref(), Some("Example User"));
        assert_eq!(
            page.authors[0].profile_image_url.as_deref(),
            Some("https://pbs.twimg.com/profile_images/example_normal.jpg")
        );

        assert_eq!(page.result_count, Some(2));
        assert_eq!(
            page.next_token.as_deref(),
            Some("b26v5c2RlbWl0JTIxZGlzY3JpbWlubmF0aW9uJTIx")
        );
    }

    #[test]
    fn deserialize_bookmark_page_without_includes_or_meta() {
        const JSON: &str = r#"{
  "data": [
    {
      "id": "1",
      "text": "solo tweet",
      "author_id": "99"
    }
  ]
}"#;

        let page = parse_bookmark_page_json(JSON, "/2/users/1/bookmarks").expect("deserialize");

        assert_eq!(page.tweets.len(), 1);
        assert!(page.authors.is_empty());
        assert_eq!(page.next_token, None);
        assert_eq!(page.result_count, None);
    }

    #[test]
    fn get_bookmarks_page_populates_rate_limit_from_response_headers() {
        let mock = mock_api_server(|request| {
            let response = HttpResponse::from_string(SINGLE_TWEET_PAGE_JSON)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header())
                .with_header(
                    Header::from_bytes(&b"x-rate-limit-limit"[..], &b"300"[..])
                        .expect("rate limit header"),
                )
                .with_header(
                    Header::from_bytes(&b"x-rate-limit-remaining"[..], &b"42"[..])
                        .expect("remaining header"),
                )
                .with_header(
                    Header::from_bytes(&b"x-rate-limit-reset"[..], &b"1710000000"[..])
                        .expect("reset header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let page = get_bookmarks_page(&client, "1234567890123456789", &BookmarkRequest::default())
            .expect("bookmarks page should succeed");

        assert_eq!(
            page.rate_limit,
            RateLimitInfo {
                limit: Some(300),
                remaining: Some(42),
                reset_at: Some(1_710_000_000),
            }
        );
    }

    #[test]
    fn get_bookmarks_page_success_returns_one_tweet_with_next_token() {
        let mock = mock_api_server(|request| {
            let url = request.url();
            assert!(url.contains("/2/users/1234567890123456789/bookmarks"));
            assert!(url.contains("max_results=100"));
            assert!(url.contains("tweet.fields="));
            assert!(url.contains("text"));
            assert!(url.contains("created_at"));
            assert!(url.contains("public_metrics"));
            assert!(url.contains(&format!("expansions={BOOKMARK_EXPANSIONS}")));
            assert!(url.contains("user.fields="));
            assert!(url.contains("username"));
            assert!(url.contains("profile_image_url"));

            let response = HttpResponse::from_string(SINGLE_TWEET_PAGE_JSON)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let page = get_bookmarks_page(&client, "1234567890123456789", &BookmarkRequest::default())
            .expect("bookmarks page should succeed");

        assert_eq!(page.tweets.len(), 1);
        assert_eq!(page.tweets[0].id, "1000000000000000001");
        assert_eq!(page.tweets[0].text, "One bookmark");
        assert_eq!(page.result_count, Some(1));
        assert_eq!(page.next_token.as_deref(), Some("page2token"));
    }

    #[test]
    fn get_bookmarks_page_401_returns_unauthorized_and_needs_reauth() {
        const BEARER_TOKEN: &str = "super-secret-bearer-sent-in-authorization-header";

        let mock = mock_api_server(|request| {
            let response = HttpResponse::from_string(r#"{"title":"Unauthorized"}"#)
                .with_status_code(HttpStatusCode(401))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(BEARER_TOKEN, mock.base_url());
        let err = get_bookmarks_page(&client, "1234567890123456789", &BookmarkRequest::default())
            .expect_err("401 should fail");

        match &err {
            Error::Api(ApiError::Unauthorized { endpoint }) => {
                assert_eq!(endpoint, "/2/users/1234567890123456789/bookmarks");
            }
            other => panic!("expected Unauthorized, got {other:?}"),
        }
        assert!(err.needs_reauth());
        assert!(!err.to_string().contains(BEARER_TOKEN));
    }

    #[test]
    fn get_bookmarks_page_429_returns_rate_limited() {
        let mock = mock_api_server(|request| {
            let response = HttpResponse::from_string(r#"{"title":"Too Many Requests"}"#)
                .with_status_code(HttpStatusCode(429))
                .with_header(json_content_type_header())
                .with_header(
                    Header::from_bytes(&b"x-rate-limit-limit"[..], &b"100"[..])
                        .expect("rate limit header"),
                )
                .with_header(
                    Header::from_bytes(&b"x-rate-limit-remaining"[..], &b"0"[..])
                        .expect("remaining header"),
                )
                .with_header(
                    Header::from_bytes(&b"Retry-After"[..], &b"30"[..])
                        .expect("retry-after header"),
                );
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let err = get_bookmarks_page(&client, "1234567890123456789", &BookmarkRequest::default())
            .expect_err("429 should fail");

        match &err {
            Error::Api(ApiError::RateLimited {
                endpoint,
                retry_after_secs,
                limit,
                remaining,
                ..
            }) => {
                assert_eq!(endpoint, "/2/users/1234567890123456789/bookmarks");
                assert_eq!(*retry_after_secs, Some(30));
                assert_eq!(*limit, Some(100));
                assert_eq!(*remaining, Some(0));
            }
            other => panic!("expected RateLimited, got {other:?}"),
        }
        assert!(!err.needs_reauth());
    }

    #[test]
    fn collect_bookmark_pages_fetches_two_pages_then_stops() {
        const USER_ID: &str = "1234567890123456789";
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
        let pages = collect_bookmark_pages(&client, USER_ID, None).expect("collect should succeed");

        assert_eq!(pages.len(), 2);
        assert_eq!(request_count.load(Ordering::SeqCst), 2);

        let tweet_count: usize = pages.iter().map(|page| page.tweets.len()).sum();
        assert_eq!(tweet_count, 2);
        assert_eq!(pages[0].tweets[0].id, "page1-tweet");
        assert_eq!(pages[1].tweets[0].id, "page2-tweet");
        assert_eq!(pages[0].next_token.as_deref(), Some("page2token"));
        assert_eq!(pages[1].next_token, None);
    }

    #[test]
    fn collect_bookmark_pages_max_pages_caps_at_first_page() {
        const USER_ID: &str = "1234567890123456789";
        let request_count = Arc::new(AtomicUsize::new(0));
        let request_count_for_handler = Arc::clone(&request_count);

        let mock = mock_api_server(move |request| {
            let _ = request;
            request_count_for_handler.fetch_add(1, Ordering::SeqCst);

            let response = HttpResponse::from_string(PAGE_ONE_WITH_NEXT_TOKEN_JSON)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let pages =
            collect_bookmark_pages(&client, USER_ID, Some(1)).expect("collect should succeed");

        assert_eq!(pages.len(), 1);
        assert_eq!(request_count.load(Ordering::SeqCst), 1);
        assert_eq!(pages[0].tweets.len(), 1);
        assert_eq!(pages[0].next_token.as_deref(), Some("page2token"));
    }
}
