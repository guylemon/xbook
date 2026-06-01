//! Terminal UI layer: layout, views, and the crossterm/ratatui event loop.

mod components;
mod layout;
mod theme;
mod tui;
pub(crate) mod views;

pub use layout::{PALETTE_HEIGHT, Viewport, split_vertical};
pub use tui::run_app;
