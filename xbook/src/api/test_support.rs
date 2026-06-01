//! Shared test helpers for the `api` module.

use std::thread;

use tiny_http::{Header, Server};

/// Returns a fixed access token for API mock tests.
pub fn sample_access_token() -> &'static str {
    "test-access-token"
}

/// Background `tiny_http` server bound to `127.0.0.1:0`.
///
/// Keeps the server thread alive until dropped.
pub struct MockApiServer {
    base_url: String,
    _handle: thread::JoinHandle<()>,
}

/// Starts a mock API server and returns a handle whose [`MockApiServer::base_url`]
/// is suitable for [`crate::api::client::XApiClient::with_base_url`].
pub fn mock_api_server<F>(handler: F) -> MockApiServer
where
    F: Fn(tiny_http::Request) + Send + 'static,
{
    let server = Server::http("127.0.0.1:0").expect("bind mock api server");
    let base_url = format!("http://{}", server.server_addr());

    let handle = thread::spawn(move || {
        for request in server.incoming_requests() {
            handler(request);
        }
    });

    MockApiServer {
        base_url,
        _handle: handle,
    }
}

impl MockApiServer {
    pub fn base_url(&self) -> &str {
        &self.base_url
    }
}

pub fn request_header_value(request: &tiny_http::Request, name: &str) -> Option<String> {
    request
        .headers()
        .iter()
        .find(|header| header.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|header| header.value.as_str().to_string())
}

pub fn json_content_type_header() -> Header {
    Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).expect("content-type header")
}
