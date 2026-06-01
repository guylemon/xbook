//! Shared ratatui styles for the TUI.

use ratatui::style::{Modifier, Style};

/// Bold style for titles and headings.
#[must_use]
pub fn title_style() -> Style {
    Style::default().add_modifier(Modifier::BOLD)
}

/// Dim style for status lines.
#[must_use]
pub fn status_style() -> Style {
    Style::default().add_modifier(Modifier::DIM)
}

/// Dim style for help / key-binding text.
#[must_use]
pub fn help_style() -> Style {
    Style::default().add_modifier(Modifier::DIM)
}
