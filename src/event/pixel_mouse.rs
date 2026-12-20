//! Pixel mouse reports (mode 1016), converted back to cells.
//!
//! A pixel report has the same bytes as a cell report, so the commands that select the mouse
//! encoding record here whether it is pixels, and the SGR mouse parser asks before reading a
//! position.

/// A window as `(columns, rows, width_px, height_px)`.
#[cfg(unix)]
pub(crate) type Window = (u16, u16, u16, u16);

/// Records whether mouse reports are in pixels.
///
/// [`EnablePixelMouse`](super::EnablePixelMouse) turns it on. `DisablePixelMouse`,
/// `EnableMouseCapture` and `DisableMouseCapture` turn it off, since terminals keep one mouse
/// encoding and each of those replaces 1016.
pub(crate) fn set_enabled(enabled: bool) {
    state::set(enabled);
}

/// The window to place pixel reports in, or `None` while reports are in cells.
#[cfg(unix)]
pub(crate) fn window() -> Option<Window> {
    if !state::get() {
        return None;
    }
    let size = crate::terminal::window_size().ok()?;
    Some((size.columns, size.rows, size.width, size.height))
}

/// Places pixel `(x, y)` in `window` as `(column, row, x_in_cell, y_in_cell)`.
///
/// The cell size is `width / columns` by `height / rows`, which assumes the pixel size covers
/// the cells only, as xterm and kitty report it. Positions past the last cell clamp to it.
/// `None` when the window has no pixel size: terminals that implement 1016 report one, so the
/// report is most likely in cells.
#[cfg(unix)]
pub(crate) fn locate(
    x: u16,
    y: u16,
    (columns, rows, width, height): Window,
) -> Option<(u16, u16, u16, u16)> {
    let cell_width = width.checked_div(columns).filter(|&w| w > 0)?;
    let cell_height = height.checked_div(rows).filter(|&h| h > 0)?;
    let column = (x / cell_width).min(columns - 1);
    let row = (y / cell_height).min(rows - 1);
    Some((
        column,
        row,
        (x - column * cell_width).min(cell_width - 1),
        (y - row * cell_height).min(cell_height - 1),
    ))
}

#[cfg(not(test))]
mod state {
    use std::sync::atomic::{AtomicBool, Ordering};

    static PIXELS: AtomicBool = AtomicBool::new(false);

    pub(super) fn set(pixels: bool) {
        PIXELS.store(pixels, Ordering::Relaxed);
    }

    #[cfg(unix)]
    pub(super) fn get() -> bool {
        PIXELS.load(Ordering::Relaxed)
    }
}

/// Per thread under test, so a test that writes mouse commands can't change what tests running
/// beside it parse.
#[cfg(test)]
pub(crate) mod state {
    use std::cell::Cell;

    thread_local! {
        static PIXELS: Cell<bool> = const { Cell::new(false) };
    }

    pub(super) fn set(pixels: bool) {
        PIXELS.set(pixels);
    }

    pub(crate) fn get() -> bool {
        PIXELS.get()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn locate_in_window() {
        // 80x24 cells of 10x20 pixels.
        const WINDOW: Window = (80, 24, 800, 480);
        for (window, (x, y), expected) in [
            (WINDOW, (0, 0), Some((0, 0, 0, 0))),
            (WINDOW, (9, 19), Some((0, 0, 9, 19))),
            (WINDOW, (10, 20), Some((1, 1, 0, 0))),
            (WINDOW, (25, 45), Some((2, 2, 5, 5))),
            (WINDOW, (799, 479), Some((79, 23, 9, 19))),
            // Past the last cell: padding, or a report from before a shrink.
            (WINDOW, (800, 480), Some((79, 23, 9, 19))),
            (WINDOW, (u16::MAX, u16::MAX), Some((79, 23, 9, 19))),
            // A pixel size that isn't a multiple of the cells.
            ((80, 24, 805, 485), (804, 484), Some((79, 23, 9, 19))),
            (
                (1, 1, u16::MAX, u16::MAX),
                (804, 484),
                Some((0, 0, 804, 484)),
            ),
            // No pixel size, no cells, or fewer pixels than cells.
            ((80, 24, 0, 0), (25, 45), None),
            ((80, 24, 800, 0), (25, 45), None),
            ((0, 0, 800, 480), (25, 45), None),
            ((80, 24, 40, 480), (25, 45), None),
        ] {
            assert_eq!(locate(x, y, window), expected, "{window:?} ({x}, {y})");
        }
    }
}
