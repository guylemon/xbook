//! Shared HTTP error-body sanitization and truncation for auth endpoints.

/// Maximum length of error response bodies included in `AuthError` messages.
pub(crate) const HTTP_ERROR_BODY_MAX_LEN: usize = 512;

/// Removes token material from error response bodies before they become error messages.
pub(crate) fn sanitize_error_body(body: &str) -> String {
    if let Ok(mut value) = serde_json::from_str::<serde_json::Value>(body) {
        redact_tokens_in_value(&mut value);
        if let Ok(serialized) = serde_json::to_string(&value) {
            return serialized;
        }
    }

    redact_token_fields_in_text(body)
}

fn redact_tokens_in_value(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(obj) => {
            for key in ["access_token", "refresh_token"] {
                if let Some(entry) = obj.get_mut(key)
                    && entry.is_string()
                {
                    *entry = serde_json::Value::String("[redacted]".to_string());
                }
            }
            for nested in obj.values_mut() {
                redact_tokens_in_value(nested);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                redact_tokens_in_value(item);
            }
        }
        _ => {}
    }
}

/// Returns `body` unchanged when within [`HTTP_ERROR_BODY_MAX_LEN`]; otherwise truncates with `"..."`.
pub(crate) fn truncate_for_error(body: &str) -> String {
    if body.len() <= HTTP_ERROR_BODY_MAX_LEN {
        body.to_string()
    } else {
        let end = body.floor_char_boundary(HTTP_ERROR_BODY_MAX_LEN);
        format!("{}...", &body[..end])
    }
}

/// Builds a safe error message from an HTTP status and response body.
pub(crate) fn api_error_message(status: u16, body: &str) -> String {
    let trimmed = body.trim();
    if !trimmed.is_empty() {
        return truncate_for_error(&sanitize_error_body(trimmed));
    }
    ureq::http::StatusCode::from_u16(status)
        .ok()
        .and_then(|code| code.canonical_reason().map(str::to_string))
        .unwrap_or_else(|| format!("HTTP {status}"))
}

fn redact_token_fields_in_text(body: &str) -> String {
    let mut result = body.to_string();
    for field in ["access_token", "refresh_token"] {
        result = redact_json_string_field(&result, field);
    }
    result
}

fn redact_json_string_field(body: &str, field: &str) -> String {
    let field_pattern = format!(r#""{field}""#);
    let mut search_from = 0;
    let mut result = body.to_string();

    while let Some(rel_start) = result[search_from..].find(&field_pattern) {
        let mut cursor = search_from + rel_start + field_pattern.len();
        while let Some(ch) = result[cursor..].chars().next() {
            if !ch.is_whitespace() {
                break;
            }
            cursor += ch.len_utf8();
        }
        if cursor >= result.len() || result.as_bytes()[cursor] != b':' {
            search_from = search_from + rel_start + 1;
            continue;
        }
        cursor += 1;
        while let Some(ch) = result[cursor..].chars().next() {
            if !ch.is_whitespace() {
                break;
            }
            cursor += ch.len_utf8();
        }
        if cursor >= result.len() || result.as_bytes()[cursor] != b'"' {
            search_from = search_from + rel_start + 1;
            continue;
        }
        let value_start = cursor + 1;
        let Some(rel_end) = result[value_start..].find('"') else {
            break;
        };
        let value_end = value_start + rel_end;
        result.replace_range(value_start..value_end, "[redacted]");
        search_from = value_start + "[redacted]".len();
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_error_body_redacts_json_token_fields() {
        let sanitized = sanitize_error_body(
            r#"{"error":"invalid_grant","access_token":"secret-a","refresh_token":"secret-r"}"#,
        );
        assert!(!sanitized.contains("secret-a"));
        assert!(!sanitized.contains("secret-r"));
        assert!(sanitized.contains(r#""access_token":"[redacted]""#));
        assert!(sanitized.contains(r#""refresh_token":"[redacted]""#));
    }

    #[test]
    fn test_sanitize_error_body_redacts_nested_json_token_fields() {
        let sanitized = sanitize_error_body(r#"{"error":{"access_token":"secret"}}"#);
        assert!(!sanitized.contains("secret"));
        assert!(sanitized.contains(r#""access_token":"[redacted]""#));
    }

    #[test]
    fn test_sanitize_error_body_redacts_spaced_malformed_json_text_fallback() {
        let sanitized = sanitize_error_body(
            r#"not json { "access_token" : "secret-a" , "refresh_token" : "secret-r" }"#,
        );
        assert!(!sanitized.contains("secret-a"));
        assert!(!sanitized.contains("secret-r"));
        assert!(sanitized.contains("[redacted]"));
    }

    #[test]
    fn test_sanitize_error_body_redacts_tokens_in_json_arrays() {
        let sanitized =
            sanitize_error_body(r#"[{"access_token":"secret-a"},{"refresh_token":"secret-r"}]"#);
        assert!(!sanitized.contains("secret-a"));
        assert!(!sanitized.contains("secret-r"));
        assert!(sanitized.contains(r#""access_token":"[redacted]""#));
        assert!(sanitized.contains(r#""refresh_token":"[redacted]""#));
    }

    #[test]
    fn test_truncate_for_error_multibyte_utf8_boundary() {
        let unit = "é";
        let repeat_count = HTTP_ERROR_BODY_MAX_LEN / unit.len() + 2;
        let body: String = unit.repeat(repeat_count);
        assert!(body.len() > HTTP_ERROR_BODY_MAX_LEN);

        let truncated = truncate_for_error(&body);
        assert!(truncated.ends_with("..."));
        assert!(truncated.len() <= HTTP_ERROR_BODY_MAX_LEN + 3);
    }
}
