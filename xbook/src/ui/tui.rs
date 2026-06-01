//! Terminal lifecycle and main event loop.

use std::io::{Stdout, stdout};
use std::time::Duration;

use crossterm::ExecutableCommand;
use crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event};
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::widgets::Paragraph;

use crate::app::{App, AppView};
use crate::error::{Result, UiError};
use crate::ui::components::command_palette;
use crate::ui::layout::split_vertical;
use crate::ui::theme::title_style;
use crate::ui::views::{auth, list as list_view, tweet as tweet_view};

/// Poll interval for the event loop (milliseconds). Short enough for responsive UI;
/// future sync events are drained in `app.on_tick()` without blocking draw.
pub const EVENT_POLL_TIMEOUT_MS: u64 = 250;

const SETUP_RAW_MODE: u8 = 1;
const SETUP_ALTERNATE_SCREEN: u8 = 2;
const SETUP_CURSOR_HIDDEN: u8 = 4;
const SETUP_BRACKETED_PASTE: u8 = 8;

/// Tracks crossterm setup steps and rolls back on drop unless [`Self::commit`] was called.
struct TerminalSetup {
    enabled: u8,
    committed: bool,
}

impl TerminalSetup {
    fn new() -> Self {
        Self {
            enabled: 0,
            committed: false,
        }
    }

    fn enable_raw_mode(&mut self) -> Result<()> {
        enable_raw_mode().map_err(|err| UiError::Terminal(err.to_string()))?;
        self.enabled |= SETUP_RAW_MODE;
        Ok(())
    }

    fn enter_alternate_screen(&mut self) -> Result<()> {
        stdout()
            .execute(EnterAlternateScreen)
            .map_err(|err| UiError::Terminal(err.to_string()))?;
        self.enabled |= SETUP_ALTERNATE_SCREEN;
        Ok(())
    }

    fn hide_cursor(&mut self) -> Result<()> {
        stdout()
            .execute(crossterm::cursor::Hide)
            .map_err(|err| UiError::Terminal(err.to_string()))?;
        self.enabled |= SETUP_CURSOR_HIDDEN;
        Ok(())
    }

    fn enable_bracketed_paste(&mut self) -> Result<()> {
        stdout()
            .execute(EnableBracketedPaste)
            .map_err(|err| UiError::Terminal(err.to_string()))?;
        self.enabled |= SETUP_BRACKETED_PASTE;
        Ok(())
    }

    fn commit(&mut self) {
        self.committed = true;
    }

    #[cfg(test)]
    fn with_enabled(enabled: u8) -> Self {
        Self {
            enabled,
            committed: false,
        }
    }

    #[cfg(test)]
    fn enabled_flags(&self) -> u8 {
        self.enabled
    }

    #[cfg(test)]
    fn is_committed(&self) -> bool {
        self.committed
    }
}

impl Drop for TerminalSetup {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        if self.enabled & SETUP_BRACKETED_PASTE != 0 {
            let _ = stdout().execute(DisableBracketedPaste);
        }
        if self.enabled & SETUP_CURSOR_HIDDEN != 0 {
            let _ = stdout().execute(crossterm::cursor::Show);
        }
        if self.enabled & SETUP_ALTERNATE_SCREEN != 0 {
            let _ = stdout().execute(LeaveAlternateScreen);
        }
        if self.enabled & SETUP_RAW_MODE != 0 {
            let _ = disable_raw_mode();
        }
    }
}

/// Owns ratatui terminal and restores crossterm state on drop.
pub struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
}

impl TerminalGuard {
    /// Enables raw mode, enters alternate screen, and creates the ratatui terminal.
    ///
    /// # Errors
    ///
    /// Returns [`UiError::Terminal`] when raw mode, alternate screen, or terminal
    /// initialization fails. Partial setup is rolled back before returning.
    pub fn new() -> Result<Self> {
        let mut setup = TerminalSetup::new();
        setup.enable_raw_mode()?;
        setup.enter_alternate_screen()?;
        setup.hide_cursor()?;
        setup.enable_bracketed_paste()?;

        let backend = CrosstermBackend::new(stdout());
        let terminal = Terminal::new(backend).map_err(|err| UiError::Terminal(err.to_string()))?;

        setup.commit();
        Ok(Self { terminal })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = stdout().execute(DisableBracketedPaste);
        let _ = disable_raw_mode();
        let _ = stdout().execute(LeaveAlternateScreen);
        let _ = stdout().execute(crossterm::cursor::Show);
    }
}

/// Runs the main TUI loop until `app.should_quit` or terminal error.
///
/// # Errors
///
/// Returns [`UiError::Terminal`] for crossterm init/poll/read failures and
/// [`UiError::Render`] when frame draw or flush fails.
pub fn run_app(app: &mut App) -> Result<()> {
    let mut guard = TerminalGuard::new()?;
    let timeout = Duration::from_millis(EVENT_POLL_TIMEOUT_MS);

    while !app.should_quit {
        guard
            .terminal
            .draw(|frame| draw_ui(frame, &mut *app))
            .map_err(|err| UiError::Render(err.to_string()))?;

        if event::poll(timeout).map_err(|err| UiError::Terminal(err.to_string()))? {
            // Non-key events (including resize) are ignored; ratatui redraws on the next loop.
            match event::read().map_err(|err| UiError::Terminal(err.to_string()))? {
                Event::Key(key) if app.handle_key(key) => break,
                Event::Paste(text) => app.handle_paste(text.as_str()),
                _ => {}
            }
        }

        app.on_tick();
    }

    Ok(())
}

fn draw_ui(frame: &mut ratatui::Frame<'_>, app: &mut App) {
    let viewport = split_vertical(frame.area());
    match app.view {
        AppView::Auth => {
            if let Some(auth) = app.auth_state() {
                auth::render(frame, viewport.main, app, auth);
            } else {
                debug_assert!(
                    app.auth_state().is_some(),
                    "AppView::Auth without auth state"
                );
                let fallback = Paragraph::new("Authentication unavailable").style(title_style());
                frame.render_widget(fallback, viewport.main);
            }
        }
        AppView::List => {
            app.set_last_visible_rows(list_view::visible_rows_for_area(viewport.main));
            if let Some(list) = app.list_state() {
                list_view::render(frame, viewport.main, app, list);
            } else {
                debug_assert!(
                    app.list_state().is_some(),
                    "AppView::List without list state"
                );
                let fallback = Paragraph::new("Bookmark list unavailable").style(title_style());
                frame.render_widget(fallback, viewport.main);
            }
        }
        AppView::Detail => {
            app.set_last_detail_visible_rows(tweet_view::visible_rows_for_area(viewport.main));
            app.set_last_detail_body_width(tweet_view::body_width_for_area(viewport.main));
            if let Some(detail) = app.detail_state() {
                tweet_view::render(frame, viewport.main, app, detail);
            } else {
                debug_assert!(
                    app.detail_state().is_some(),
                    "AppView::Detail without detail state"
                );
                let fallback = Paragraph::new("Tweet detail unavailable").style(title_style());
                frame.render_widget(fallback, viewport.main);
            }
        }
    }
    command_palette::render(frame, viewport.palette, app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_setup_drop_without_commit_is_safe_without_tty() {
        let setup = TerminalSetup::new();
        assert_eq!(setup.enabled_flags(), 0);
        assert!(!setup.is_committed());
        drop(setup);
    }

    #[test]
    fn terminal_setup_partial_rollback_exercises_all_enabled_flags() {
        let setup = TerminalSetup::with_enabled(
            SETUP_RAW_MODE | SETUP_ALTERNATE_SCREEN | SETUP_CURSOR_HIDDEN,
        );
        assert_eq!(
            setup.enabled_flags(),
            SETUP_RAW_MODE | SETUP_ALTERNATE_SCREEN | SETUP_CURSOR_HIDDEN
        );
        assert!(!setup.is_committed());
        // Drop runs rollback for each enabled flag; crossterm calls may no-op without a TTY.
        drop(setup);
    }

    #[test]
    #[ignore = "requires interactive TTY: cargo test terminal_guard_smoke -- --ignored --nocapture"]
    fn terminal_guard_smoke_restores_terminal() {
        let guard = TerminalGuard::new().expect("TTY required");
        drop(guard);
    }
}
