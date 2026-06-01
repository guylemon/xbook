//! Bookmark list view (read-only, Phase 3.3).

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, Paragraph};

use crate::app::{App, ListUiState};
use crate::ui::theme::{status_style, title_style};

/// Returns the list body row count for navigation, matching [`render`] layout splits.
#[must_use]
pub fn visible_rows_for_area(area: Rect) -> usize {
    let [_, body_area, _] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Min(1),
    ])
    .areas(area);
    usize::from(body_area.height.max(1))
}

/// Renders the bookmark list: header, scrollable rows, empty state, status line.
///
/// Does not perform I/O and does not panic on empty or small `area` values.
pub fn render(frame: &mut Frame<'_>, area: Rect, app: &App, list: &ListUiState) {
    let [header_area, body_area, status_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Min(1),
    ])
    .areas(area);

    let count = list.items.len();
    let header = if let Some(user) = app.user() {
        Line::from(vec![
            Span::styled(format!("Bookmarks ({count})"), title_style()),
            Span::raw("  "),
            Span::styled(
                format!("{} (@{})", user.name, user.username),
                status_style(),
            ),
        ])
    } else {
        Line::from(Span::styled(format!("Bookmarks ({count})"), title_style()))
    };
    frame.render_widget(Paragraph::new(header), header_area);

    if list.items.is_empty() {
        let empty = Paragraph::new("No bookmarks stored yet.\nSync bookmarks with: xbook sync");
        frame.render_widget(empty, body_area);
    } else {
        let visible_count = body_area.height as usize;
        let end = (list.scroll_offset + visible_count).min(list.items.len());
        let items: Vec<ListItem<'_>> = list.items[list.scroll_offset..end]
            .iter()
            .map(|bookmark| {
                let line = format_bookmark_line(bookmark, body_area.width);
                ListItem::new(line)
            })
            .collect();

        let relative_selected = list.selected.saturating_sub(list.scroll_offset);
        let mut state = ratatui::widgets::ListState::default();
        state.select(Some(relative_selected));

        let list_widget = List::new(items)
            .highlight_symbol("▶ ")
            .highlight_style(Style::default().add_modifier(Modifier::BOLD));
        frame.render_stateful_widget(list_widget, body_area, &mut state);
    }

    let status = Paragraph::new(app.status_message.as_str()).style(status_style());
    frame.render_widget(status, status_area);
}

fn format_bookmark_line(
    bookmark: &crate::persistence::BookmarkRecord,
    width: u16,
) -> Line<'static> {
    let text = bookmark
        .text
        .lines()
        .next()
        .unwrap_or("")
        .replace(['\n', '\r'], " ");

    let created_suffix = bookmark
        .created_at
        .as_ref()
        .map(|ts| format!("  {ts}"))
        .unwrap_or_default();
    let suffix_width = created_suffix.chars().count();
    let prefix_width = 2usize;
    let reserved_width = u16::try_from(prefix_width + suffix_width).unwrap_or(u16::MAX);
    let max_text_width = width.saturating_sub(reserved_width).max(1) as usize;
    let display_text = truncate_with_ellipsis(&text, max_text_width);

    let mut spans = vec![Span::raw(display_text)];
    if !created_suffix.is_empty() {
        spans.push(Span::styled(
            created_suffix,
            Style::default().add_modifier(Modifier::DIM),
        ));
    }
    Line::from(spans)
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
    use ratatui::layout::{Constraint, Layout};

    use crate::api::users::ApiUser;
    use crate::app::{App, AppBootstrap, AuthenticatedUserSummary, ListUiState};
    use crate::auth::test_support::{sample_config, temp_store};
    use crate::persistence::BookmarkRecord;

    use super::{render, visible_rows_for_area};

    fn buffer_text(terminal: &Terminal<TestBackend>) -> String {
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect()
    }

    fn sample_list_state(items: Vec<BookmarkRecord>) -> ListUiState {
        ListUiState {
            items,
            selected: 0,
            scroll_offset: 0,
        }
    }

    fn test_app_with_list(list: &ListUiState) -> App {
        let (_temp, store) = temp_store();
        let service = crate::auth::AuthService::new(sample_config(), store);
        let (_dir, db) = crate::persistence::open_test_db();
        for bookmark in &list.items {
            crate::persistence::upsert_user(
                &db,
                &crate::persistence::UserRecord {
                    id: bookmark.author_id.clone(),
                    username: Some("author".to_string()),
                    name: Some("Author".to_string()),
                    profile_image_url: None,
                    fetched_at: None,
                },
            )
            .expect("upsert author");
            crate::persistence::upsert_bookmark(&db, bookmark).expect("upsert bookmark");
        }
        let db = std::sync::Arc::new(std::sync::Mutex::new(db));
        App::new(
            service,
            db,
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
            raw_json: None,
        }
    }

    #[test]
    fn list_view_render_smoke_populated_does_not_panic_on_80x24() {
        let list = sample_list_state(vec![sample_bookmark("tweet1"), sample_bookmark("tweet2")]);
        let app = test_app_with_list(&list);

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).expect("terminal");
        terminal
            .draw(|frame| render(frame, frame.area(), &app, app.list_state().expect("list")))
            .expect("draw");

        let text = buffer_text(&terminal);
        assert!(text.contains("Bookmarks (2)"));
        assert!(text.contains("Example User"));
        assert!(text.contains("Tweet text for tweet1"));
        assert!(text.contains('▶'));
    }

    #[test]
    fn list_view_render_smoke_empty_does_not_panic_on_80x24() {
        let list = sample_list_state(vec![]);
        let app = test_app_with_list(&list);

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).expect("terminal");
        terminal
            .draw(|frame| render(frame, frame.area(), &app, app.list_state().expect("list")))
            .expect("draw");

        let text = buffer_text(&terminal);
        assert!(text.contains("Bookmarks (0)"));
        assert!(text.contains("No bookmarks stored yet."));
        assert!(text.contains("xbook sync"));
    }

    #[test]
    fn visible_rows_for_area_matches_render_layout() {
        let area = ratatui::layout::Rect::new(0, 0, 80, 24);
        let [_, body_area, _] = Layout::vertical([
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
    fn truncate_with_ellipsis_short_text_unchanged() {
        assert_eq!(super::truncate_with_ellipsis("hello", 10), "hello");
    }

    #[test]
    fn truncate_with_ellipsis_long_text_ends_with_ellipsis() {
        let result = super::truncate_with_ellipsis("hello world", 8);
        assert_eq!(result, "hello w…");
        assert!(result.chars().count() <= 8);
    }
}
