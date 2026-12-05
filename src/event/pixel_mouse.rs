//! Turning pixel mouse reports (mode 1016) back into cells.
//!
//! A pixel report has the same bytes as a cell report, so the parser can't tell them apart. The
//! commands that select the mouse encoding record which one they selected here, and the SGR
//! mouse parser asks before reading a position.

/// Records whether mouse reports are now in pixels.
///
/// Called by the commands that select the encoding: [`EnablePixelMouse`] turns it on;
/// [`DisablePixelMouse`], [`EnableMouseCapture`] and [`DisableMouseCapture`] turn it off,
/// because terminals keep a single mouse encoding and each of those replaces 1016.
///
/// [`EnablePixelMouse`]: super::EnablePixelMouse
/// [`DisablePixelMouse`]: super::DisablePixelMouse
/// [`EnableMouseCapture`]: super::EnableMouseCapture
/// [`DisableMouseCapture`]: super::DisableMouseCapture
pub(crate) fn set_enabled(enabled: bool) {
    state::set_enabled(enabled);
}

/// Locates a pixel position `(x, y)` from a mouse report, as `(column, row, x_in_cell,
/// y_in_cell)`.
///
/// `None` when reports are in cells, or when the window doesn't report its size in pixels, in
/// which case the report is read as cells: terminals that implement mode 1016 all report a pixel
/// size, so without one the terminal most likely ignored the mode.
#[cfg(unix)]
pub(crate) fn locate(x: u16, y: u16) -> Option<(u16, u16, u16, u16)> {
    if !state::enabled() {
        return None;
    }
    locate_in(x, y, state::window()?)
}

/// [`locate`] in a window of `(columns, rows, width_px, height_px)`.
///
/// The cell size is `width / columns` and `height / rows`, which assumes the window's pixel size
/// covers the cells only, as `ws_xpixel`/`ws_ypixel` do in xterm and kitty. Positions past the
/// last cell (pixel sizes that aren't a multiple of the cells) clamp to the last cell.
#[cfg(unix)]
fn locate_in(
    x: u16,
    y: u16,
    (columns, rows, width, height): (u16, u16, u16, u16),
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

    static ENABLED: AtomicBool = AtomicBool::new(false);

    pub(super) fn set_enabled(enabled: bool) {
        ENABLED.store(enabled, Ordering::Relaxed);
    }

    #[cfg(unix)]
    pub(super) fn enabled() -> bool {
        ENABLED.load(Ordering::Relaxed)
    }

    /// The window size, read for every pixel report so it is never stale after a resize.
    #[cfg(unix)]
    pub(super) fn window() -> Option<(u16, u16, u16, u16)> {
        let size = crate::terminal::window_size().ok()?;
        Some((size.columns, size.rows, size.width, size.height))
    }
}

/// Per thread under test, so tests that write commands can't change what parser tests running
/// beside them see, and the window size is whatever the test sets.
#[cfg(test)]
pub(crate) mod state {
    use std::cell::Cell;

    thread_local! {
        static ENABLED: Cell<bool> = const { Cell::new(false) };
        #[cfg(unix)]
        static WINDOW: Cell<Option<(u16, u16, u16, u16)>> = const { Cell::new(None) };
    }

    pub(super) fn set_enabled(enabled: bool) {
        ENABLED.set(enabled);
    }

    pub(crate) fn enabled() -> bool {
        ENABLED.get()
    }

    #[cfg(unix)]
    pub(super) fn window() -> Option<(u16, u16, u16, u16)> {
        WINDOW.get()
    }

    /// Sets the window `(columns, rows, width_px, height_px)` the parser sees on this thread.
    #[cfg(unix)]
    pub(crate) fn set_window(window: Option<(u16, u16, u16, u16)>) {
        WINDOW.set(window);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn locate_in_window() {
        // 80x24 cells of 10x20 pixels.
        let window = (80, 24, 800, 480);
        for ((x, y), expected) in [
            ((0, 0), Some((0, 0, 0, 0))),
            ((9, 19), Some((0, 0, 9, 19))),
            ((10, 20), Some((1, 1, 0, 0))),
            ((25, 45), Some((2, 2, 5, 5))),
            ((799, 479), Some((79, 23, 9, 19))),
            // Past the grid: padding, or a report from before a shrink.
            ((800, 480), Some((79, 23, 9, 19))),
            ((u16::MAX, u16::MAX), Some((79, 23, 9, 19))),
        ] {
            assert_eq!(locate_in(x, y, window), expected, "({x}, {y})");
        }
    }

    #[test]
    fn locate_in_unusual_windows() {
        for (window, expected) in [
            // Padding: 805 / 80 is still 10 pixels per cell.
            ((80, 24, 805, 485), Some((79, 23, 9, 19))),
            // No pixel size reported, or no cells.
            ((80, 24, 0, 0), None),
            ((80, 24, 800, 0), None),
            ((0, 0, 800, 480), None),
            // Fewer pixels than cells.
            ((80, 24, 40, 480), None),
            // One cell covering the whole window.
            ((1, 1, u16::MAX, u16::MAX), Some((0, 0, 804, 484))),
        ] {
            assert_eq!(locate_in(804, 484, window), expected, "{window:?}");
        }
    }
}
