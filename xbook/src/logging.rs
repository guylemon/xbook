//! Global logger initialization via `env_logger`.

use env_logger::Env;

/// Forbidden substrings that must not appear in log macro format strings (§2.5 / Phase C.4).
#[allow(dead_code)]
pub(crate) const FORBIDDEN_LOG_FORMAT_LITERALS: &[&str] = &[
    "access_token",
    "refresh_token",
    "authorize_url",
    "code_challenge",
    "code=",
];

/// Redacts sensitive material from a message before it is written to logs.
///
/// Strips `code=` query values and token-related field values so log output never
/// contains authorization codes or credential material.
#[must_use]
pub fn redact_log_message(message: &str) -> String {
    let mut result = redact_query_param_values(message, "code");
    for field in ["access_token", "refresh_token", "code_challenge"] {
        result = redact_json_string_field(&result, field);
        result = redact_query_param_values(&result, field);
    }
    result
}

fn redact_query_param_values(message: &str, param: &str) -> String {
    let needle = format!("{param}=");
    let replacement = format!("[redacted-{param}]");
    let mut result = String::new();
    let mut rest = message;

    while let Some(rel_idx) = rest.find(&needle) {
        result.push_str(&rest[..rel_idx]);
        result.push_str(&replacement);
        rest = &rest[rel_idx + needle.len()..];
        let value_end = rest
            .find(['&', ' ', '\n', '\r', '"', '\'', ')', '}', ']'])
            .unwrap_or(rest.len());
        rest = &rest[value_end..];
    }

    result.push_str(rest);
    result
}

fn redact_json_string_field(message: &str, field: &str) -> String {
    let field_pattern = format!(r#""{field}""#);
    let mut search_from = 0;
    let mut result = message.to_string();

    while let Some(rel_start) = result[search_from..].find(&field_pattern) {
        let field_start = search_from + rel_start;
        let mut cursor = field_start + field_pattern.len();

        while let Some(ch) = result[cursor..].chars().next() {
            if !ch.is_whitespace() {
                break;
            }
            cursor += ch.len_utf8();
        }

        if result[cursor..].starts_with(':') {
            cursor += 1;
            while let Some(ch) = result[cursor..].chars().next() {
                if !ch.is_whitespace() {
                    break;
                }
                cursor += ch.len_utf8();
            }

            if result[cursor..].starts_with('"') {
                let value_start = cursor + 1;
                if let Some(rel_end) = result[value_start..].find('"') {
                    let value_end = value_start + rel_end + 1;
                    result.replace_range(field_start..value_end, "[redacted]");
                    search_from = field_start + "[redacted]".len();
                    continue;
                }
            }
        }

        search_from = field_start + field_pattern.len();
    }

    result
}

/// Initializes the global logger. Safe to call once at process start.
///
/// - Honors `RUST_LOG` when set (standard `env_logger` syntax).
/// - When `RUST_LOG` is unset: default filter `xbook=info` for CLI subcommands,
///   `xbook=warn` when `launch_tui == true` (avoid noisy stderr during TUI).
pub fn init_logging(launch_tui: bool) {
    let default_filter = if launch_tui {
        "xbook=warn"
    } else {
        "xbook=info"
    };

    let _ =
        env_logger::Builder::from_env(Env::default().default_filter_or(default_filter)).try_init();
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::*;

    #[test]
    fn init_logging_does_not_panic_on_double_call() {
        init_logging(false);
        init_logging(false);
    }

    #[test]
    fn redact_log_message_strips_code_query_param() {
        let input = "invalid redirect url: http://127.0.0.1?code=secret123&state=xyz";
        let redacted = redact_log_message(input);

        assert!(!redacted.contains("secret123"));
        assert!(!redacted.contains("code="));
        assert!(redacted.contains("[redacted-code]"));
    }

    #[test]
    fn redact_log_message_strips_token_fields() {
        let input = r#"token request failed (400): {"access_token":"leak","refresh_token":"also"}"#;
        let redacted = redact_log_message(input);

        assert!(!redacted.contains("leak"));
        assert!(!redacted.contains("also"));
        assert!(!redacted.contains("access_token"));
        assert!(!redacted.contains("refresh_token"));
        assert_eq!(redacted.matches("[redacted]").count(), 2);
    }

    #[test]
    fn log_format_strings_do_not_contain_forbidden_literals() {
        let src_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut violations = Vec::new();

        for path in collect_rs_files(&src_dir) {
            let content = fs::read_to_string(&path).expect("read source file");
            for format_string in extract_log_format_strings(&content) {
                for forbidden in FORBIDDEN_LOG_FORMAT_LITERALS {
                    if format_string.contains(forbidden) {
                        violations.push(format!(
                            "{}: format {:?} contains forbidden literal {:?}",
                            path.display(),
                            format_string,
                            forbidden
                        ));
                    }
                }
            }
        }

        assert!(
            violations.is_empty(),
            "log format strings must not contain forbidden literals:\n{}",
            violations.join("\n")
        );
    }

    fn collect_rs_files(dir: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let entries = fs::read_dir(dir).expect("read src directory");
        for entry in entries {
            let entry = entry.expect("read directory entry");
            let path = entry.path();
            if path.is_dir() {
                files.extend(collect_rs_files(&path));
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                files.push(path);
            }
        }
        files
    }

    fn extract_log_format_strings(content: &str) -> Vec<String> {
        const MARKERS: &[&str] = &[
            "log::info!(",
            "log::warn!(",
            "log::debug!(",
            "log::error!(",
            "info!(",
            "warn!(",
            "debug!(",
            "error!(",
        ];

        let mut formats = Vec::new();
        let mut search_start = 0;

        while search_start < content.len() {
            let mut best_match: Option<(usize, &str)> = None;
            for marker in MARKERS {
                if let Some(rel) = content[search_start..].find(marker) {
                    let abs = search_start + rel;
                    if best_match.is_none_or(|(pos, _)| abs < pos) {
                        best_match = Some((abs, marker));
                    }
                }
            }

            let Some((pos, marker)) = best_match else {
                break;
            };

            let after_marker = pos + marker.len();
            let rest = content[after_marker..].trim_start();
            if let Some(quote_start) = rest.find('"') {
                let after_quote = &rest[quote_start + 1..];
                if let Some(quote_end) = rest[quote_start + 1..].find('"') {
                    formats.push(after_quote[..quote_end].to_string());
                    search_start = after_marker + quote_start + 1 + quote_end + 1;
                    continue;
                }
            }

            search_start = pos + 1;
        }

        formats
    }
}
