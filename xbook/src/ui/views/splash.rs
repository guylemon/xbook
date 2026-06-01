//! Placeholder startup screen for Phase 3.1.

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::widgets::Paragraph;

use crate::app::App;
use crate::ui::theme::{status_style, title_style};

/// Renders the splash view in `area`.
///
/// Draws title, subtitle, and status text only. Does not perform I/O and does not panic
/// on empty or small `area` values.
#[allow(dead_code)]
pub fn render(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let [title_area, subtitle_area, status_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
    ])
    .areas(area);

    let title = Paragraph::new("XBook")
        .style(title_style())
        .alignment(Alignment::Center);
    frame.render_widget(title, title_area);

    let subtitle = Paragraph::new("Bookmarks for X").alignment(Alignment::Center);
    frame.render_widget(subtitle, subtitle_area);

    let status = Paragraph::new(app.status_message.as_str())
        .style(status_style())
        .alignment(Alignment::Center);
    frame.render_widget(status, status_area);
}
