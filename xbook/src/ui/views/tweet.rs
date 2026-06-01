//! Tweet detail view: wrapped full bookmark text with vertical scrolling (Phase 4).

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::{App, DetailUiState};
use crate::ui::theme::{status_style, title_style};

const DETAIL_HEADER_ROWS: u16 = 1;

fn detail_layout_areas(area: Rect) -> [Rect; 3] {
    Layout::vertical([
        Constraint::Length(DETAIL_HEADER_ROWS),
        Constraint::Min(0),
        Constraint::Min(1),
    ])
    .areas(area)
}

/// Returns the detail body row count for navigation, matching [`render`] layout splits.
#[must_use]
pub fn visible_rows_for_area(area: Rect) -> usize {
    let [_, body_area, _] = detail_layout_areas(area);
    usize::from(body_area.height.max(1))
}

/// Returns the detail body width for text wrapping, matching [`render`] layout splits.
#[must_use]
pub fn body_width_for_area(area: Rect) -> u16 {
    let [_, body_area, _] = detail_layout_areas(area);
    body_area.width.max(1)
}

/// Word-wraps `text` to `width` display columns, preserving intentional newlines.
///
/// Empty `text` yields a single blank display row. `width` is clamped to at least 1.
#[must_use]
pub fn wrap_text_lines(text: &str, width: u16) -> Vec<Line<'_>> {
    let width = usize::from(width.max(1));
    let mut lines = Vec::new();

    if text.is_empty() {
        lines.push(Line::from(""));
        debug_assert!(!lines.is_empty());
        return lines;
    }

    for paragraph in text.split('\n') {
        lines.extend(wrap_paragraph(paragraph, width).into_iter().map(Line::from));
    }

    if lines.is_empty() {
        lines.push(Line::from(""));
    }

    debug_assert!(!lines.is_empty());
    lines
}

/// Returns the number of wrapped display rows for `text` at `width`.
///
/// Uses the same wrapping rules as [`wrap_text_lines`]. Empty `text` counts as 1 row.
#[must_use]
pub fn wrapped_line_count(text: &str, width: u16) -> usize {
    wrap_text_lines(text, width).len()
}

/// Renders the tweet detail view: optional header, scrollable wrapped body, status line.
///
/// Does not perform I/O and does not panic on empty or small `area` values.
pub fn render(frame: &mut Frame<'_>, area: Rect, app: &App, detail: &DetailUiState) {
    let [header_area, body_area, status_area] = detail_layout_areas(area);

    let header_text = detail_header_text(detail, header_area.width);
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(header_text, title_style()))),
        header_area,
    );

    let wrapped = wrap_text_lines(&detail.bookmark.text, body_area.width.max(1));
    let visible_rows = usize::from(body_area.height.max(1));
    let start = detail.scroll_offset.min(wrapped.len());
    let end = (start + visible_rows).min(wrapped.len());
    let visible_lines = if start < end {
        wrapped[start..end].to_vec()
    } else {
        vec![Line::from("")]
    };
    frame.render_widget(Paragraph::new(visible_lines), body_area);

    let status = Paragraph::new(app.status_message.as_str()).style(status_style());
    frame.render_widget(status, status_area);
}

fn detail_header_text(detail: &DetailUiState, width: u16) -> String {
    if let Some(created_at) = detail.bookmark.created_at.as_deref() {
        return truncate_with_ellipsis(created_at, usize::from(width.max(1)));
    }

    if detail.bookmark.tweet_id.is_empty() {
        "Tweet".to_string()
    } else {
        truncate_with_ellipsis(&detail.bookmark.tweet_id, usize::from(width.max(1)))
    }
}

fn wrap_paragraph(text: &str, width: usize) -> Vec<String> {
    if text.is_empty() {
        return vec![String::new()];
    }

    let mut lines = Vec::new();
    let mut current_line = String::new();
    let mut current_len = 0usize;

    for word in text.split_whitespace() {
        let word_len = word.chars().count();

        if word_len > width {
            if !current_line.is_empty() {
                lines.push(current_line);
                current_line = String::new();
                current_len = 0;
            }
            push_word_chunks(word, width, &mut lines);
            continue;
        }

        let needed = if current_line.is_empty() {
            word_len
        } else {
            word_len + 1
        };

        if current_len + needed > width && !current_line.is_empty() {
            lines.push(current_line);
            current_line = word.to_string();
            current_len = word_len;
        } else if current_line.is_empty() {
            current_line = word.to_string();
            current_len = word_len;
        } else {
            current_line.push(' ');
            current_line.push_str(word);
            current_len += needed;
        }
    }

    if !current_line.is_empty() || lines.is_empty() {
        lines.push(current_line);
    }

    lines
}

fn push_word_chunks(word: &str, width: usize, lines: &mut Vec<String>) {
    let mut chars = word.chars();
    loop {
        let chunk: String = chars.by_ref().take(width).collect();
        if chunk.is_empty() {
            break;
        }
        lines.push(chunk);
    }
}

fn truncate_with_ellipsis(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    if max_chars <= 1 {
        return "…".to_string();
    }
    let take = max_chars - 1;
    let truncated: String = text.chars().take(take).collect();
    format!("{truncated}…")
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::layout::Constraint;

    use crate::api::users::ApiUser;
    use crate::app::{App, AppBootstrap, AuthenticatedUserSummary, DetailUiState};
    use crate::auth::test_support::{sample_config, temp_store};
    use crate::persistence::BookmarkRecord;

    use super::{
        detail_header_text, render, truncate_with_ellipsis, visible_rows_for_area, wrap_text_lines,
        wrapped_line_count,
    };

    fn buffer_text(terminal: &Terminal<TestBackend>) -> String {
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect()
    }

    fn line_text(line: &ratatui::text::Line<'_>) -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect::<Vec<_>>()
            .join("")
    }

    fn sample_bookmark(tweet_id: &str, text: &str, created_at: Option<&str>) -> BookmarkRecord {
        BookmarkRecord {
            tweet_id: tweet_id.to_string(),
            text: text.to_string(),
            author_id: "author1".to_string(),
            created_at: created_at.map(str::to_string),
            lang: Some("en".to_string()),
            public_metrics: None,
            referenced_tweets: None,
            entities: None,
            raw_json: None,
        }
    }

    fn sample_detail(text: &str) -> DetailUiState {
        sample_detail_with_options(text, "tweet1", Some("2024-01-01T10:00:00Z"), 0)
    }

    fn sample_detail_with_options(
        text: &str,
        tweet_id: &str,
        created_at: Option<&str>,
        scroll_offset: usize,
    ) -> DetailUiState {
        DetailUiState {
            bookmark: sample_bookmark(tweet_id, text, created_at),
            scroll_offset,
        }
    }

    fn visible_wrapped_lines(
        text: &str,
        width: u16,
        scroll_offset: usize,
        visible_rows: usize,
    ) -> Vec<String> {
        let wrapped = wrap_text_lines(text, width);
        let start = scroll_offset.min(wrapped.len());
        let end = (start + visible_rows).min(wrapped.len());
        if start < end {
            wrapped[start..end].iter().map(line_text).collect()
        } else {
            vec![String::new()]
        }
    }

    fn test_app() -> App {
        let (_temp, store) = temp_store();
        let service = crate::auth::AuthService::new(sample_config(), store);
        let (_dir, db) = crate::persistence::open_test_db();
        App::new(
            service,
            std::sync::Arc::new(std::sync::Mutex::new(db)),
            AppBootstrap::Authenticated {
                summary: AuthenticatedUserSummary {
                    name: "Example User".to_string(),
                    username: "example_user".to_string(),
                },
                api_user: ApiUser {
                    id: "1234567890123456789".to_string(),
                    username: "example_user".to_string(),
                    name: "Example User".to_string(),
                    profile_image_url: None,
                },
            },
        )
        .expect("app")
    }

    #[test]
    fn wrap_text_lines_empty_text_yields_one_blank_row() {
        let lines = wrap_text_lines("", 20);
        assert_eq!(lines.len(), 1);
        assert_eq!(line_text(&lines[0]), "");
        assert_eq!(wrapped_line_count("", 20), 1);
    }

    #[test]
    fn wrap_text_lines_short_text_single_line() {
        let lines = wrap_text_lines("hello world", 40);
        assert_eq!(lines.len(), 1);
        assert_eq!(line_text(&lines[0]), "hello world");
        assert_eq!(wrapped_line_count("hello world", 40), 1);
    }

    #[test]
    fn wrap_text_lines_long_text_wraps_to_multiple_lines() {
        let text = "one two three four five six";
        let lines = wrap_text_lines(text, 10);
        assert!(lines.len() > 1);
        let joined = lines.iter().map(line_text).collect::<Vec<_>>().join("\n");
        assert!(joined.contains("one two"));
        assert_eq!(wrapped_line_count(text, 10), lines.len());
    }

    #[test]
    fn wrap_text_lines_multiline_preserves_intentional_newlines() {
        let text = "first line\nsecond line";
        let lines = wrap_text_lines(text, 40);
        assert_eq!(lines.len(), 2);
        assert_eq!(line_text(&lines[0]), "first line");
        assert_eq!(line_text(&lines[1]), "second line");
        assert_eq!(wrapped_line_count(text, 40), 2);
    }

    #[test]
    fn wrap_text_lines_multiline_wraps_each_segment() {
        let text = "abcdefghij klmnop\nshort";
        let lines = wrap_text_lines(text, 10);
        assert!(lines.len() >= 3);
        assert_eq!(line_text(lines.last().expect("last line")), "short");
        assert_eq!(wrapped_line_count(text, 10), lines.len());
    }

    #[test]
    fn wrap_text_lines_overlong_word_splits_at_character_boundaries() {
        let text = "abcdefghij";
        let lines = wrap_text_lines(text, 3);
        let rendered: Vec<String> = lines.iter().map(line_text).collect();
        assert_eq!(rendered, vec!["abc", "def", "ghi", "j"]);
        assert_eq!(wrapped_line_count(text, 3), 4);
    }

    #[test]
    fn wrap_text_lines_width_zero_clamps_to_one_column() {
        let lines = wrap_text_lines("h", 0);
        assert_eq!(lines.len(), 1);
        assert_eq!(line_text(&lines[0]), "h");
        assert_eq!(wrap_text_lines("hello", 0), wrap_text_lines("hello", 1));
        assert_eq!(
            wrapped_line_count("hello", 0),
            wrapped_line_count("hello", 1)
        );
    }

    #[test]
    fn scroll_offset_slices_visible_body_lines() {
        let text = "alpha\nbeta\ngamma\ndelta\nepsilon";
        let visible = visible_wrapped_lines(text, 40, 2, 2);
        assert_eq!(visible, vec!["gamma", "delta"]);
    }

    #[test]
    fn detail_header_text_uses_created_at_when_present() {
        let detail =
            sample_detail_with_options("body", "tweet-99", Some("2024-06-01T12:00:00Z"), 0);
        assert_eq!(detail_header_text(&detail, 40), "2024-06-01T12:00:00Z");
    }

    #[test]
    fn detail_header_text_falls_back_to_tweet_for_empty_id() {
        let detail = sample_detail_with_options("body", "", None, 0);
        assert_eq!(detail_header_text(&detail, 40), "Tweet");
    }

    #[test]
    fn detail_header_text_truncates_long_tweet_id() {
        let detail = sample_detail_with_options("body", "12345678901234567890", None, 0);
        assert_eq!(detail_header_text(&detail, 8), "1234567…");
    }

    #[test]
    fn truncate_with_ellipsis_short_text_unchanged() {
        assert_eq!(truncate_with_ellipsis("hello", 10), "hello");
    }

    #[test]
    fn truncate_with_ellipsis_long_text_ends_with_ellipsis() {
        let result = truncate_with_ellipsis("hello world", 8);
        assert_eq!(result, "hello w…");
        assert!(result.chars().count() <= 8);
    }

    #[test]
    fn truncate_with_ellipsis_max_chars_one_returns_ellipsis_only() {
        assert_eq!(truncate_with_ellipsis("hello", 1), "…");
        assert_eq!(truncate_with_ellipsis("hello", 0), "…");
    }

    #[test]
    fn visible_rows_for_area_matches_render_layout() {
        let area = ratatui::layout::Rect::new(0, 0, 80, 24);
        let [_, body_area, _] = ratatui::layout::Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Min(1),
        ])
        .areas(area);
        assert_eq!(
            visible_rows_for_area(area),
            usize::from(body_area.height.max(1))
        );
    }

    #[test]
    fn tweet_view_render_smoke_does_not_panic_on_80x24() {
        let detail = sample_detail("Full tweet body text for smoke test.");
        let mut app = test_app();
        app.status_message = "Ready for detail view".to_string();

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).expect("terminal");
        terminal
            .draw(|frame| render(frame, frame.area(), &app, &detail))
            .expect("draw");

        let text = buffer_text(&terminal);
        assert!(text.contains("2024-01-01T10:00:00Z"));
        assert!(text.contains("Full tweet body text for smoke test."));
        assert!(text.contains("Ready for detail view"));
    }

    #[test]
    fn tweet_view_render_smoke_long_text_does_not_panic_on_80x24() {
        let long_text = "word ".repeat(200);
        let detail =
            sample_detail_with_options(&long_text, "tweet1", Some("2024-01-01T10:00:00Z"), 0);
        let mut app = test_app();
        app.status_message = "Scrolling long tweet".to_string();

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).expect("terminal");
        terminal
            .draw(|frame| render(frame, frame.area(), &app, &detail))
            .expect("draw");

        let text = buffer_text(&terminal);
        assert!(text.contains("2024-01-01T10:00:00Z"));
        assert!(text.contains("word word word"));
        assert!(text.contains("Scrolling long tweet"));
    }

    #[test]
    fn tweet_view_render_smoke_small_viewport_does_not_panic() {
        let detail = sample_detail("Compact viewport body.");
        let app = test_app();

        let backend = TestBackend::new(40, 3);
        let mut terminal = Terminal::new(backend).expect("terminal");
        terminal
            .draw(|frame| render(frame, frame.area(), &app, &detail))
            .expect("draw");

        let text = buffer_text(&terminal);
        assert!(text.contains("2024-01-01T10:00:00Z"));
        assert!(text.contains("Compact viewport body."));
    }

    #[test]
    fn tweet_view_render_respects_scroll_offset_in_buffer() {
        let text = "line0\nline1\nline2\nline3\nline4";
        let detail = sample_detail_with_options(text, "tweet1", Some("2024-01-01T10:00:00Z"), 2);
        let app = test_app();

        let backend = TestBackend::new(40, 5);
        let mut terminal = Terminal::new(backend).expect("terminal");
        terminal
            .draw(|frame| render(frame, frame.area(), &app, &detail))
            .expect("draw");

        let rendered = buffer_text(&terminal);
        assert!(rendered.contains("line2"));
        assert!(!rendered.contains("line0"));
        assert!(!rendered.contains("line1"));
    }
}
