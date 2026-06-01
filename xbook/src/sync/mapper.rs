//! Maps API response types (`ApiTweet`, `ApiAuthor`, `ApiUser`) to persistence records.

use chrono::Utc;

use crate::api::bookmarks::{ApiAuthor, ApiTweet, BookmarkPage};
use crate::api::users::ApiUser;
use crate::error::{Result, SyncError};
use crate::persistence::{
    BookmarkRecord, Database, UserRecord, bookmark_exists, upsert_bookmark, upsert_user,
};

/// Maps `ApiUser` (authenticated account) to `UserRecord` with `fetched_at` set to now (RFC3339).
pub fn api_user_to_record(user: &ApiUser) -> UserRecord {
    UserRecord {
        id: user.id.clone(),
        username: Some(user.username.clone()),
        name: Some(user.name.clone()),
        profile_image_url: user.profile_image_url.clone(),
        fetched_at: Some(Utc::now().to_rfc3339()),
    }
}

/// Maps expanded bookmark author to `UserRecord` with `fetched_at` set to now.
pub fn api_author_to_record(author: &ApiAuthor) -> UserRecord {
    UserRecord {
        id: author.id.clone(),
        username: author.username.clone(),
        name: author.name.clone(),
        profile_image_url: author.profile_image_url.clone(),
        fetched_at: Some(Utc::now().to_rfc3339()),
    }
}

/// Maps one bookmark tweet to `BookmarkRecord`, serializing the tweet as `raw_json`.
///
/// Optional nested JSON fields (`public_metrics`, `referenced_tweets`, `entities`) are
/// stored as JSON strings when present. Serialization failures map to
/// [`SyncError::Other`] with message prefix `"serialize tweet: "`.
///
/// # Errors
///
/// Returns [`SyncError::Other`] when `serde_json::to_string` fails for the tweet or
/// any nested JSON field.
pub fn api_tweet_to_bookmark(tweet: &ApiTweet) -> Result<BookmarkRecord> {
    Ok(BookmarkRecord {
        tweet_id: tweet.id.clone(),
        text: tweet.text.clone(),
        author_id: tweet.author_id.clone(),
        created_at: tweet.created_at.clone(),
        lang: tweet.lang.clone(),
        public_metrics: serialize_optional_json(tweet.public_metrics.as_ref(), "public_metrics")?,
        referenced_tweets: serialize_optional_json(
            tweet.referenced_tweets.as_ref(),
            "referenced_tweets",
        )?,
        entities: serialize_optional_json(tweet.entities.as_ref(), "entities")?,
        raw_json: Some(serialize_tweet_json(tweet)?),
    })
}

fn serialize_optional_json(
    value: Option<&serde_json::Value>,
    field: &str,
) -> Result<Option<String>> {
    match value {
        None => Ok(None),
        Some(json) => serde_json::to_string(json)
            .map(Some)
            .map_err(|err| SyncError::Other(format!("serialize tweet: {field}: {err}")).into()),
    }
}

fn serialize_tweet_json(tweet: &ApiTweet) -> Result<String> {
    serde_json::to_string(tweet)
        .map_err(|err| SyncError::Other(format!("serialize tweet: {err}")).into())
}

/// Upserts all authors then all tweets from one `BookmarkPage`.
///
/// Returns `(upserted_count, new_count)` where `upserted_count` is the number of
/// tweets processed and `new_count` is how many had no existing bookmark row before
/// upsert. Authors are upserted first to satisfy foreign-key constraints.
///
/// # Errors
///
/// Propagates [`crate::error::DatabaseError`] from upsert or existence checks.
/// Returns [`SyncError::Other`] when tweet mapping serialization fails.
pub fn persist_bookmark_page(db: &Database, page: &BookmarkPage) -> Result<(usize, usize)> {
    for author in &page.authors {
        upsert_user(db, &api_author_to_record(author))?;
    }

    let mut upserted_count = 0;
    let mut new_count = 0;

    for tweet in &page.tweets {
        let is_new = !bookmark_exists(db, &tweet.id)?;
        let record = api_tweet_to_bookmark(tweet)?;
        upsert_bookmark(db, &record)?;
        upserted_count += 1;
        if is_new {
            new_count += 1;
        }
    }

    Ok((upserted_count, new_count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::bookmarks::parse_bookmark_page_json;
    use crate::persistence::{get_bookmark, get_user, open_test_db};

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

    fn sample_api_user() -> ApiUser {
        ApiUser {
            id: "1234567890123456789".to_string(),
            username: "example_user".to_string(),
            name: "Example User".to_string(),
            profile_image_url: Some(
                "https://pbs.twimg.com/profile_images/example_normal.jpg".to_string(),
            ),
        }
    }

    fn sample_api_tweet() -> ApiTweet {
        ApiTweet {
            id: "1000000000000000001".to_string(),
            text: "First bookmarked tweet".to_string(),
            author_id: "1234567890123456789".to_string(),
            created_at: Some("2024-01-15T12:00:00.000Z".to_string()),
            lang: Some("en".to_string()),
            public_metrics: Some(serde_json::json!({
                "retweet_count": 1,
                "reply_count": 0,
                "like_count": 5
            })),
            referenced_tweets: None,
            entities: None,
        }
    }

    #[test]
    fn api_user_to_record_maps_fields_and_sets_fetched_at() {
        let user = sample_api_user();
        let record = api_user_to_record(&user);

        assert_eq!(record.id, user.id);
        assert_eq!(record.username.as_deref(), Some(user.username.as_str()));
        assert_eq!(record.name.as_deref(), Some(user.name.as_str()));
        assert_eq!(record.profile_image_url, user.profile_image_url);
        let fetched_at = record
            .fetched_at
            .as_deref()
            .expect("fetched_at should be set");
        chrono::DateTime::parse_from_rfc3339(fetched_at).expect("fetched_at should be RFC3339");
    }

    #[test]
    fn api_author_to_record_maps_optional_fields_and_sets_fetched_at() {
        let author = ApiAuthor {
            id: "1234567890123456789".to_string(),
            username: Some("example_user".to_string()),
            name: Some("Example User".to_string()),
            profile_image_url: Some(
                "https://pbs.twimg.com/profile_images/example_normal.jpg".to_string(),
            ),
        };
        let record = api_author_to_record(&author);

        assert_eq!(record.id, author.id);
        assert_eq!(record.username, author.username);
        assert_eq!(record.name, author.name);
        assert_eq!(record.profile_image_url, author.profile_image_url);
        let fetched_at = record
            .fetched_at
            .as_deref()
            .expect("fetched_at should be set");
        chrono::DateTime::parse_from_rfc3339(fetched_at).expect("fetched_at should be RFC3339");
    }

    #[test]
    fn api_tweet_to_bookmark_maps_fields() {
        let tweet = sample_api_tweet();
        let record = api_tweet_to_bookmark(&tweet).expect("map tweet");

        assert_eq!(record.tweet_id, tweet.id);
        assert_eq!(record.text, tweet.text);
        assert_eq!(record.author_id, tweet.author_id);
        assert_eq!(record.created_at, tweet.created_at);
        assert_eq!(record.lang, tweet.lang);
        let metrics: serde_json::Value =
            serde_json::from_str(record.public_metrics.as_ref().expect("public_metrics"))
                .expect("public_metrics should be valid json");
        assert_eq!(metrics, tweet.public_metrics.expect("public_metrics"));
        assert_eq!(record.referenced_tweets, None);
        assert_eq!(record.entities, None);
        assert!(record.raw_json.is_some());
    }

    #[test]
    fn api_tweet_to_bookmark_raw_json_round_trip() {
        let tweet = sample_api_tweet();
        let record = api_tweet_to_bookmark(&tweet).expect("map tweet");

        let raw_json = record.raw_json.expect("raw_json should be present");
        let round_trip: ApiTweet =
            serde_json::from_str(&raw_json).expect("raw_json should deserialize to ApiTweet");
        assert_eq!(round_trip, tweet);
    }

    #[test]
    fn persist_bookmark_page_upserts_authors_and_all_new_tweets() {
        let (_dir, db) = open_test_db();
        let page = parse_bookmark_page_json(SAMPLE_BOOKMARK_PAGE_JSON, "/2/users/1/bookmarks")
            .expect("parse bookmark page");

        let (upserted, new) = persist_bookmark_page(&db, &page).expect("persist page");

        assert_eq!(upserted, 2);
        assert_eq!(new, 2);

        let author = get_user(&db, "1234567890123456789")
            .expect("get author")
            .expect("author should exist");
        assert_eq!(author.username.as_deref(), Some("example_user"));
        assert_eq!(author.name.as_deref(), Some("Example User"));

        let first = get_bookmark(&db, "1000000000000000001")
            .expect("get first tweet")
            .expect("first tweet should exist");
        assert_eq!(first.text, "First bookmarked tweet");
        assert!(first.raw_json.is_some());
    }

    #[test]
    fn persist_bookmark_page_counts_only_previously_missing_as_new() {
        let (_dir, db) = open_test_db();
        let page = parse_bookmark_page_json(SAMPLE_BOOKMARK_PAGE_JSON, "/2/users/1/bookmarks")
            .expect("parse bookmark page");

        let (upserted_first, new_first) = persist_bookmark_page(&db, &page).expect("first persist");
        assert_eq!(upserted_first, 2);
        assert_eq!(new_first, 2);

        let (upserted_second, new_second) =
            persist_bookmark_page(&db, &page).expect("second persist");
        assert_eq!(upserted_second, 2);
        assert_eq!(new_second, 0);
    }

    #[test]
    fn persist_bookmark_page_empty_page_returns_zero_counts() {
        let (_dir, db) = open_test_db();
        let page = BookmarkPage {
            tweets: Vec::new(),
            authors: Vec::new(),
            next_token: None,
            result_count: Some(0),
            rate_limit: crate::api::rate_limit::RateLimitInfo {
                limit: None,
                remaining: None,
                reset_at: None,
            },
        };

        let (upserted, new) = persist_bookmark_page(&db, &page).expect("persist empty page");
        assert_eq!(upserted, 0);
        assert_eq!(new, 0);
    }

    #[test]
    fn api_tweet_to_bookmark_maps_none_optionals_to_none() {
        let tweet = ApiTweet {
            id: "1".to_string(),
            text: "minimal".to_string(),
            author_id: "99".to_string(),
            created_at: None,
            lang: None,
            public_metrics: None,
            referenced_tweets: None,
            entities: None,
        };
        let record = api_tweet_to_bookmark(&tweet).expect("map minimal tweet");

        assert_eq!(record.created_at, None);
        assert_eq!(record.lang, None);
        assert_eq!(record.public_metrics, None);
        assert_eq!(record.referenced_tweets, None);
        assert_eq!(record.entities, None);
        assert!(record.raw_json.is_some());
    }

    #[test]
    fn api_tweet_to_bookmark_serializes_referenced_tweets_and_entities() {
        let referenced = serde_json::json!([{"type": "replied_to", "id": "123"}]);
        let entities = serde_json::json!({
            "urls": [{"start": 0, "end": 10, "url": "https://example.com"}]
        });
        let tweet = ApiTweet {
            id: "tweet-with-nested-json".to_string(),
            text: "Check https://example.com".to_string(),
            author_id: "99".to_string(),
            created_at: None,
            lang: None,
            public_metrics: None,
            referenced_tweets: Some(referenced.clone()),
            entities: Some(entities.clone()),
        };
        let record = api_tweet_to_bookmark(&tweet).expect("map tweet with nested json");

        let referenced_parsed: serde_json::Value = serde_json::from_str(
            record
                .referenced_tweets
                .as_ref()
                .expect("referenced_tweets"),
        )
        .expect("referenced_tweets should be valid json");
        assert_eq!(referenced_parsed, referenced);

        let entities_parsed: serde_json::Value =
            serde_json::from_str(record.entities.as_ref().expect("entities"))
                .expect("entities should be valid json");
        assert_eq!(entities_parsed, entities);
        assert!(record.raw_json.is_some());
    }
}
