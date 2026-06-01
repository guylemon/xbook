//! Authenticated user profile via `GET /2/users/me`.

use crate::api::client::XApiClient;
use crate::error::{ApiError, Result};

/// Authenticated user profile from `GET /2/users/me`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiUser {
    pub id: String,
    pub username: String,
    pub name: String,
    pub profile_image_url: Option<String>,
}

#[derive(serde::Deserialize)]
struct UsersMeResponse {
    data: UserData,
}

#[derive(serde::Deserialize)]
struct UserData {
    id: String,
    username: String,
    name: String,
    profile_image_url: Option<String>,
}

/// Fetches the authenticated user via `GET /2/users/me`.
///
/// Includes `user.fields=profile_image_url` in the request.
///
/// # Errors
///
/// Propagates [`ApiError::Transport`], [`ApiError::Unauthorized`],
/// [`ApiError::RateLimited`], and [`ApiError::HttpStatus`] from [`XApiClient::get`].
/// Returns [`ApiError::Json`] when the response body is missing required fields or
/// contains empty required strings after trimming.
pub fn get_me(client: &XApiClient) -> Result<ApiUser> {
    const ENDPOINT: &str = "/2/users/me";
    let response = client.get(ENDPOINT, &[("user.fields", "profile_image_url")])?;
    parse_users_me_response(&response.body, ENDPOINT)
}

fn parse_users_me_response(body: &str, endpoint: &str) -> Result<ApiUser> {
    let parsed: UsersMeResponse = serde_json::from_str(body).map_err(|err| ApiError::Json {
        endpoint: endpoint.to_string(),
        message: err.to_string(),
    })?;

    Ok(ApiUser {
        id: require_non_empty_field(&parsed.data.id, "id", endpoint)?,
        username: require_non_empty_field(&parsed.data.username, "username", endpoint)?,
        name: require_non_empty_field(&parsed.data.name, "name", endpoint)?,
        profile_image_url: normalize_optional_string(parsed.data.profile_image_url),
    })
}

fn require_non_empty_field(value: &str, field: &str, endpoint: &str) -> Result<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        Err(ApiError::Json {
            endpoint: endpoint.to_string(),
            message: format!("missing {field}"),
        }
        .into())
    } else {
        Ok(trimmed.to_string())
    }
}

fn normalize_optional_string(value: Option<String>) -> Option<String> {
    value.and_then(|raw| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

#[cfg(test)]
mod tests {
    use tiny_http::{Response as HttpResponse, StatusCode as HttpStatusCode};

    use super::*;
    use crate::api::client::XApiClient;
    use crate::api::test_support::{
        json_content_type_header, mock_api_server, sample_access_token,
    };
    use crate::error::Error;

    const ENDPOINT: &str = "/2/users/me";
    const FIXTURE_USERS_ME_JSON: &str =
        r#"{"data":{"id":"1234567890123456789","username":"example_user","name":"Example User"}}"#;

    fn assert_json_error(err: Error, endpoint: &str, message_match: &str) {
        match err {
            Error::Api(ApiError::Json {
                endpoint: ep,
                message,
            }) => {
                assert_eq!(ep, endpoint);
                assert!(
                    message == message_match || message.contains(message_match),
                    "expected message containing or equal to '{message_match}', got '{message}'"
                );
            }
            other => panic!("expected Json, got {other:?}"),
        }
    }

    #[test]
    fn parse_users_me_response_malformed_json() {
        let err = parse_users_me_response("not json", ENDPOINT).expect_err("malformed json");
        assert_json_error(err, ENDPOINT, "expected");
    }

    #[test]
    fn parse_users_me_response_missing_data() {
        let err = parse_users_me_response("{}", ENDPOINT).expect_err("missing data");
        assert_json_error(err, ENDPOINT, "missing field `data`");
    }

    #[test]
    fn parse_users_me_response_null_data() {
        let err = parse_users_me_response(r#"{"data":null}"#, ENDPOINT).expect_err("null data");
        assert_json_error(err, ENDPOINT, "null");
    }

    #[test]
    fn parse_users_me_response_empty_required_field() {
        let err = parse_users_me_response(
            r#"{"data":{"id":"","username":"example_user","name":"Example User"}}"#,
            ENDPOINT,
        )
        .expect_err("empty id");

        assert_json_error(err, ENDPOINT, "missing id");
    }

    #[test]
    fn parse_users_me_response_profile_image_url_present() {
        let user = parse_users_me_response(
            r#"{"data":{"id":"1","username":"u","name":"n","profile_image_url":"https://example.com/p.jpg"}}"#,
            ENDPOINT,
        )
        .expect("profile image url present");

        assert_eq!(
            user.profile_image_url.as_deref(),
            Some("https://example.com/p.jpg")
        );
    }

    #[test]
    fn parse_users_me_response_profile_image_url_absent() {
        let user =
            parse_users_me_response(r#"{"data":{"id":"1","username":"u","name":"n"}}"#, ENDPOINT)
                .expect("profile image url absent");

        assert_eq!(user.profile_image_url, None);
    }

    #[test]
    fn parse_users_me_response_profile_image_url_null() {
        let user = parse_users_me_response(
            r#"{"data":{"id":"1","username":"u","name":"n","profile_image_url":null}}"#,
            ENDPOINT,
        )
        .expect("profile image url null");

        assert_eq!(user.profile_image_url, None);
    }

    #[test]
    fn parse_users_me_response_profile_image_url_whitespace_only() {
        let user = parse_users_me_response(
            r#"{"data":{"id":"1","username":"u","name":"n","profile_image_url":"   "}}"#,
            ENDPOINT,
        )
        .expect("profile image url whitespace");

        assert_eq!(user.profile_image_url, None);
    }

    #[test]
    fn parse_users_me_response_profile_image_url_trimmed() {
        let user = parse_users_me_response(
            r#"{"data":{"id":"1","username":"u","name":"n","profile_image_url":"  https://example.com/p.jpg  "}}"#,
            ENDPOINT,
        )
        .expect("profile image url trimmed");

        assert_eq!(
            user.profile_image_url.as_deref(),
            Some("https://example.com/p.jpg")
        );
    }

    #[test]
    fn get_me_parses_fixture_shaped_response() {
        let mock = mock_api_server(|request| {
            assert!(request.url().contains("/2/users/me"));
            assert!(request.url().contains("user.fields=profile_image_url"));
            assert_eq!(
                crate::api::test_support::request_header_value(&request, "Authorization")
                    .as_deref(),
                Some("Bearer test-access-token")
            );

            let response = HttpResponse::from_string(FIXTURE_USERS_ME_JSON)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());
        let user = get_me(&client).expect("get_me should succeed");

        assert_eq!(
            user,
            ApiUser {
                id: "1234567890123456789".to_string(),
                username: "example_user".to_string(),
                name: "Example User".to_string(),
                profile_image_url: None,
            }
        );
    }

    #[test]
    fn get_me_401_returns_unauthorized_and_needs_reauth() {
        const BEARER_TOKEN: &str = "super-secret-bearer-sent-in-authorization-header";

        let mock = mock_api_server(|request| {
            let response = HttpResponse::from_string(r#"{"title":"Unauthorized"}"#)
                .with_status_code(HttpStatusCode(401))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        let client = XApiClient::with_base_url(BEARER_TOKEN, mock.base_url());
        let err = get_me(&client).expect_err("401 should fail");

        match &err {
            Error::Api(ApiError::Unauthorized { endpoint }) => {
                assert_eq!(endpoint, "/2/users/me");
            }
            other => panic!("expected Unauthorized, got {other:?}"),
        }
        assert!(err.needs_reauth());

        let display = err.to_string();
        assert!(!display.contains(BEARER_TOKEN));
    }
}
