//! OAuth authorization URL display and redirect paste prompt.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::widgets::{Paragraph, Wrap};

use crate::app::{App, AuthUiState};
use crate::ui::theme::{status_style, title_style};

/// Renders the auth view: title, numbered steps, wrapped authorize URL, input line, status.
///
/// Does not perform I/O and does not panic on empty or small `area` values.
pub fn render(frame: &mut Frame<'_>, area: Rect, app: &App, auth: &AuthUiState) {
    let [title_area, steps_area, url_area, input_area, status_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(4),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Min(1),
    ])
    .areas(area);

    let title = Paragraph::new("Authenticate with X").style(title_style());
    frame.render_widget(title, title_area);

    let steps = Paragraph::new(
        "1) Open the URL below in your browser\n\
         2) Authorize XBook\n\
         3) Paste the redirect URL below\n\
         4) Press Enter",
    );
    frame.render_widget(steps, steps_area);

    let url = Paragraph::new(auth.session.authorize_url.as_str()).wrap(Wrap { trim: false });
    frame.render_widget(url, url_area);

    let cursor = if auth.busy {
        String::new()
    } else {
        "▌".to_string()
    };
    let input_line = format!("Redirect URL: {}{}", auth.input, cursor);
    let input = Paragraph::new(input_line).style(if auth.busy {
        status_style().add_modifier(Modifier::DIM)
    } else {
        status_style()
    });
    frame.render_widget(input, input_area);

    let status_text = if auth.busy && !app.status_message.is_empty() {
        app.status_message.as_str()
    } else if auth.busy {
        "Exchanging authorization code…"
    } else if app.status_message.is_empty() {
        ""
    } else {
        app.status_message.as_str()
    };
    let status = Paragraph::new(status_text).style(status_style());
    frame.render_widget(status, status_area);
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use crate::app::{App, AppBootstrap};
    use crate::auth::test_support::{sample_config, temp_store};

    use super::render;

    #[test]
    fn auth_view_render_smoke_does_not_panic_on_80x24() {
        let (_temp, store) = temp_store();
        let service = crate::auth::AuthService::new(sample_config(), store);
        let session = service.start_auth().expect("start_auth");
        let (_dir, db) = crate::persistence::open_test_db();
        let db = std::sync::Arc::new(std::sync::Mutex::new(db));
        let app = App::new(service, db, AppBootstrap::NeedsAuth(session)).expect("app");
        let auth = app.auth_state().expect("auth state");

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).expect("terminal");
        terminal
            .draw(|frame| render(frame, frame.area(), &app, auth))
            .expect("draw");
    }
}
