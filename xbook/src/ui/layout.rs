//! Two-region layout: main content and command-palette strip.

use ratatui::layout::{Constraint, Layout, Rect};

/// Height reserved for the command-palette / help strip (lines).
pub const PALETTE_HEIGHT: u16 = 3;

/// Splits the frame into main content (top) and palette region (bottom).
pub struct Viewport {
    pub main: Rect,
    pub palette: Rect,
}

/// Splits `area` vertically into main and palette regions.
#[must_use]
pub fn split_vertical(area: Rect) -> Viewport {
    let [main, palette] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(PALETTE_HEIGHT)]).areas(area);

    Viewport { main, palette }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_vertical_geometry() {
        let area = Rect::new(0, 0, 80, 24);
        let viewport = split_vertical(area);

        assert_eq!(viewport.main.height + viewport.palette.height, area.height);
        assert_eq!(viewport.palette.height, PALETTE_HEIGHT);
        assert_eq!(viewport.main.width, area.width);
        assert_eq!(viewport.palette.width, area.width);
    }

    #[test]
    fn split_vertical_palette_below_main() {
        let area = Rect::new(0, 0, 80, 24);
        let viewport = split_vertical(area);

        assert!(viewport.main.y < viewport.palette.y);
        assert_eq!(viewport.main.y + viewport.main.height, viewport.palette.y);
        assert_eq!(
            viewport.palette.y + viewport.palette.height,
            area.y + area.height
        );
    }

    #[test]
    fn split_vertical_small_heights_do_not_panic() {
        for height in 0..=4 {
            let area = Rect::new(0, 0, 80, height);
            let viewport = split_vertical(area);
            assert_eq!(viewport.main.height + viewport.palette.height, height);
        }
    }
}
