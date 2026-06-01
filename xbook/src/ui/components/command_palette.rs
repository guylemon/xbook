//! Static command-palette help strip (v1 minimal).

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::Paragraph;

use crate::app::{App, AppView};
use crate::ui::theme::help_style;

/// Returns the static help string for `view` (§2.8).
#[must_use]
pub(crate) fn help_text_for_view(view: AppView, auth_busy: bool) -> &'static str {
    match view {
        AppView::Auth if auth_busy => "Please wait…",
        AppView::Auth => "Enter: submit URL  Backspace: edit  r: new URL  q: quit",
        AppView::List => "j/k: move  Enter: open  s: sort  q: quit",
        AppView::Detail => "j/k: scroll  Esc: back  q: quit",
    }
}

/// Returns the static help string for the current view (§2.8).
#[must_use]
pub(crate) fn help_text_for_app(app: &App) -> &'static str {
    help_text_for_view(app.view, app.auth_state().is_some_and(|auth| auth.busy))
}

/// Renders the bottom help strip with view-specific key bindings.
///
/// Does not perform I/O and does not panic on empty or small `area` values.
pub fn render(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let help = Paragraph::new(help_text_for_app(app)).style(help_style());
    frame.render_widget(help, area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_text_matches_spec_for_all_views() {
        assert_eq!(help_text_for_view(AppView::Auth, true), "Please wait…");
        assert_eq!(
            help_text_for_view(AppView::Auth, false),
            "Enter: submit URL  Backspace: edit  r: new URL  q: quit"
        );
        assert_eq!(
            help_text_for_view(AppView::List, false),
            "j/k: move  Enter: open  s: sort  q: quit"
        );
        assert_eq!(
            help_text_for_view(AppView::Detail, false),
            "j/k: scroll  Esc: back  q: quit"
        );
    }
}
