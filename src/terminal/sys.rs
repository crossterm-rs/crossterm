//! This module provides platform related functions.

#[cfg(not(any(unix, windows)))]
#[cfg(feature = "events")]
pub use self::other::supports_keyboard_enhancement;
#[cfg(not(any(unix, windows)))]
pub(crate) use self::other::{
    disable_raw_mode, enable_raw_mode, is_raw_mode_enabled, size, window_size,
};
#[cfg(unix)]
#[cfg(feature = "events")]
pub use self::unix::supports_keyboard_enhancement;
#[cfg(unix)]
pub(crate) use self::unix::{
    disable_raw_mode, enable_raw_mode, is_raw_mode_enabled, size, window_size,
};
#[cfg(all(windows, feature = "events"))]
pub(crate) use self::windows::console_dimension;
#[cfg(windows)]
#[cfg(feature = "events")]
pub use self::windows::supports_keyboard_enhancement;
#[cfg(all(windows, test))]
pub(crate) use self::windows::temp_screen_buffer;
#[cfg(windows)]
pub(crate) use self::windows::{
    clear, disable_raw_mode, enable_raw_mode, is_raw_mode_enabled, scroll_down, scroll_up,
    set_size, set_window_title, size, window_size,
};

#[cfg(windows)]
mod windows;

#[cfg(not(any(unix, windows)))]
mod other;

#[cfg(unix)]
pub mod file_descriptor;
#[cfg(unix)]
pub(crate) mod unix;
