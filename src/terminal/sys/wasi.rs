//! WASI terminal functions.
//!
//! WASI has no termios, no `ioctl(TIOCGWINSZ)` and no `SIGWINCH`. The program's stdin and stdout
//! are connected to whatever terminal the WASI host provides (for example xterm.js in a browser,
//! or the terminal a command-line runtime runs in), so that host owns the terminal:
//!
//! - Raw mode is the host's job. A host that runs a TUI should pass key presses to stdin
//!   unbuffered and unechoed. [`enable_raw_mode`] and [`disable_raw_mode`] only record the
//!   requested state so that [`is_raw_mode_enabled`] reports it.
//! - The size is taken from the latest `CSI 8 ; rows ; cols t` report the host wrote to stdin
//!   (xterm's text area size report, which also produces [`Event::Resize`]). Before the first
//!   report it falls back to the `COLUMNS` and `LINES` environment variables, then to 80x24.
//!
//! [`Event::Resize`]: crate::event::Event::Resize

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::terminal::WindowSize;

static RAW_MODE_ENABLED: AtomicBool = AtomicBool::new(false);

/// The last size reported by the host, packed as `columns << 16 | rows`. Zero until a report
/// arrives.
static HOST_SIZE: AtomicU32 = AtomicU32::new(0);

const DEFAULT_SIZE: (u16, u16) = (80, 24);

/// Records a size reported by the host. Called by the WASI event source when it reads a
/// `CSI 8 ; rows ; cols t` report.
#[cfg(feature = "events")]
pub(crate) fn set_size_from_host(columns: u16, rows: u16) {
    HOST_SIZE.store(
        (u32::from(columns) << 16) | u32::from(rows),
        Ordering::Relaxed,
    );
}

pub(crate) fn is_raw_mode_enabled() -> bool {
    RAW_MODE_ENABLED.load(Ordering::Relaxed)
}

pub(crate) fn enable_raw_mode() -> io::Result<()> {
    RAW_MODE_ENABLED.store(true, Ordering::Relaxed);
    Ok(())
}

pub(crate) fn disable_raw_mode() -> io::Result<()> {
    RAW_MODE_ENABLED.store(false, Ordering::Relaxed);
    Ok(())
}

pub(crate) fn size() -> io::Result<(u16, u16)> {
    let packed = HOST_SIZE.load(Ordering::Relaxed);
    if packed != 0 {
        return Ok(((packed >> 16) as u16, (packed & 0xffff) as u16));
    }

    Ok((
        env_u16("COLUMNS").unwrap_or(DEFAULT_SIZE.0),
        env_u16("LINES").unwrap_or(DEFAULT_SIZE.1),
    ))
}

pub(crate) fn window_size() -> io::Result<WindowSize> {
    let (columns, rows) = size()?;
    Ok(WindowSize {
        rows,
        columns,
        width: 0,
        height: 0,
    })
}

fn env_u16(name: &str) -> Option<u16> {
    std::env::var(name).ok()?.trim().parse().ok()
}

/// Queries the terminal's support for progressive keyboard enhancement.
///
/// This always returns `Ok(false)` on WASI.
#[cfg(feature = "events")]
pub fn supports_keyboard_enhancement() -> io::Result<bool> {
    Ok(false)
}
