//! Parsing of `x-rate-limit-*` and `Retry-After` response headers for backoff
//! decisions.

/// Parsed `x-rate-limit-*` headers from an X API response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimitInfo {
    pub limit: Option<u32>,
    pub remaining: Option<u32>,
    pub reset_at: Option<u64>,
}

/// Parses rate-limit headers from a `ureq` response.
///
/// Accepts `&ureq::http::Response<T>` rather than `&ureq::Response` because ureq 3.x
/// does not publicly export a top-level `Response` alias; `.call()` returns
/// `http::Response<Body>`.
///
/// Header names (case-insensitive): `x-rate-limit-limit`, `x-rate-limit-remaining`,
/// `x-rate-limit-reset`. Values are trimmed before parsing. Missing or malformed
/// values become `None` (no error).
pub fn parse_rate_limit_headers<T>(response: &ureq::http::Response<T>) -> RateLimitInfo {
    RateLimitInfo {
        limit: parse_header_u32(response, "x-rate-limit-limit"),
        remaining: parse_header_u32(response, "x-rate-limit-remaining"),
        reset_at: parse_header_u64(response, "x-rate-limit-reset"),
    }
}

/// Parses `Retry-After` as seconds when present (integer seconds only for v1).
///
/// Accepts `&ureq::http::Response<T>` (see [`parse_rate_limit_headers`]). Values are
/// trimmed before parsing.
pub fn parse_retry_after<T>(response: &ureq::http::Response<T>) -> Option<u64> {
    parse_header_u64(response, "retry-after")
}

fn parse_header_u32<T>(response: &ureq::http::Response<T>, name: &str) -> Option<u32> {
    response
        .headers()
        .get(name)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn parse_header_u64<T>(response: &ureq::http::Response<T>, name: &str) -> Option<u64> {
    response
        .headers()
        .get(name)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::{RateLimitInfo, parse_rate_limit_headers, parse_retry_after};
    use ureq::Body;
    use ureq::http::Response;

    fn mock_response(headers: &[(&str, &str)]) -> ureq::http::Response<Body> {
        let body = Body::builder().data(Vec::<u8>::new());
        let mut builder = Response::builder().status(200);
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        builder.body(body).expect("valid mock response")
    }

    #[test]
    fn parse_rate_limit_headers_full() {
        let response = mock_response(&[
            ("x-rate-limit-limit", "300"),
            ("x-rate-limit-remaining", "42"),
            ("x-rate-limit-reset", "1710000000"),
        ]);

        assert_eq!(
            parse_rate_limit_headers(&response),
            RateLimitInfo {
                limit: Some(300),
                remaining: Some(42),
                reset_at: Some(1_710_000_000),
            }
        );
    }

    #[test]
    fn parse_rate_limit_headers_case_insensitive() {
        let response = mock_response(&[
            ("X-Rate-Limit-Limit", "75"),
            ("X-RATE-LIMIT-REMAINING", "10"),
            ("x-rate-limit-reset", "1710000123"),
        ]);

        assert_eq!(
            parse_rate_limit_headers(&response),
            RateLimitInfo {
                limit: Some(75),
                remaining: Some(10),
                reset_at: Some(1_710_000_123),
            }
        );
    }

    #[test]
    fn parse_rate_limit_headers_missing() {
        let response = mock_response(&[]);

        assert_eq!(
            parse_rate_limit_headers(&response),
            RateLimitInfo {
                limit: None,
                remaining: None,
                reset_at: None,
            }
        );
    }

    #[test]
    fn parse_rate_limit_headers_partial() {
        let response = mock_response(&[("x-rate-limit-remaining", "5")]);

        assert_eq!(
            parse_rate_limit_headers(&response),
            RateLimitInfo {
                limit: None,
                remaining: Some(5),
                reset_at: None,
            }
        );
    }

    #[test]
    fn parse_rate_limit_headers_whitespace_padded() {
        let response = mock_response(&[
            ("x-rate-limit-limit", "  300  "),
            ("x-rate-limit-remaining", " 42 "),
            ("x-rate-limit-reset", " 1710000000 "),
        ]);

        assert_eq!(
            parse_rate_limit_headers(&response),
            RateLimitInfo {
                limit: Some(300),
                remaining: Some(42),
                reset_at: Some(1_710_000_000),
            }
        );
    }

    #[test]
    fn parse_rate_limit_headers_mixed_valid_and_malformed() {
        let response = mock_response(&[
            ("x-rate-limit-limit", "300"),
            ("x-rate-limit-remaining", "not-a-number"),
            ("x-rate-limit-reset", "1710000000"),
        ]);

        assert_eq!(
            parse_rate_limit_headers(&response),
            RateLimitInfo {
                limit: Some(300),
                remaining: None,
                reset_at: Some(1_710_000_000),
            }
        );
    }

    #[test]
    fn parse_rate_limit_headers_edge_cases() {
        let response = mock_response(&[
            ("x-rate-limit-limit", ""),
            ("x-rate-limit-remaining", "   "),
            ("x-rate-limit-reset", "   "),
        ]);

        assert_eq!(
            parse_rate_limit_headers(&response),
            RateLimitInfo {
                limit: None,
                remaining: None,
                reset_at: None,
            }
        );

        let response = mock_response(&[
            ("x-rate-limit-limit", "4294967296"),
            ("x-rate-limit-remaining", "4294967296"),
        ]);

        assert_eq!(
            parse_rate_limit_headers(&response),
            RateLimitInfo {
                limit: None,
                remaining: None,
                reset_at: None,
            }
        );
    }

    #[test]
    fn parse_rate_limit_headers_malformed_values() {
        let response = mock_response(&[
            ("x-rate-limit-limit", "not-a-number"),
            ("x-rate-limit-remaining", "-1"),
            ("x-rate-limit-reset", "12.5"),
        ]);

        assert_eq!(
            parse_rate_limit_headers(&response),
            RateLimitInfo {
                limit: None,
                remaining: None,
                reset_at: None,
            }
        );
    }

    #[test]
    fn parse_retry_after_present() {
        let response = mock_response(&[("Retry-After", "120")]);
        assert_eq!(parse_retry_after(&response), Some(120));
    }

    #[test]
    fn parse_retry_after_zero() {
        let response = mock_response(&[("Retry-After", "0")]);
        assert_eq!(parse_retry_after(&response), Some(0));
    }

    #[test]
    fn parse_retry_after_whitespace_padded() {
        let response = mock_response(&[("Retry-After", "  120  ")]);
        assert_eq!(parse_retry_after(&response), Some(120));
    }

    #[test]
    fn parse_retry_after_case_insensitive() {
        let response = mock_response(&[("retry-after", "60")]);
        assert_eq!(parse_retry_after(&response), Some(60));
    }

    #[test]
    fn parse_retry_after_missing() {
        let response = mock_response(&[]);
        assert_eq!(parse_retry_after(&response), None);
    }

    #[test]
    fn parse_retry_after_malformed() {
        let response = mock_response(&[("Retry-After", "Wed, 21 Oct 2015 07:28:00 GMT")]);
        assert_eq!(parse_retry_after(&response), None);

        let response = mock_response(&[("Retry-After", "30.5")]);
        assert_eq!(parse_retry_after(&response), None);
    }
}
