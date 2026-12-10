use std::fmt;

use bitflags::bitflags;

#[cfg(windows)]
use super::sys;
#[cfg(doc)]
use super::{KeyEvent, KeyEventKind};
use crate::{Command, csi};

bitflags! {
    /// Represents special flags that tell compatible terminals to add extra information to keyboard events.
    ///
    /// See <https://sw.kovidgoyal.net/kitty/keyboard-protocol/#progressive-enhancement> for more information.
    ///
    /// Alternate keys and Unicode codepoints are not yet supported by crossterm.
    #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(transparent))]
    #[derive(Debug, PartialOrd, PartialEq, Eq, Clone, Copy, Hash)]
    pub struct KeyboardEnhancementFlags: u8 {
        /// Represent Escape and modified keys using CSI-u sequences, so they can be unambiguously
        /// read.
        const DISAMBIGUATE_ESCAPE_CODES = 0b0000_0001;
        /// Add extra events with [`KeyEvent.kind`] set to [`KeyEventKind::Repeat`] or
        /// [`KeyEventKind::Release`] when keys are autorepeated or released.
        const REPORT_EVENT_TYPES = 0b0000_0010;
        /// Send [alternate keycodes](https://sw.kovidgoyal.net/kitty/keyboard-protocol/#key-codes)
        /// in addition to the base keycode. The alternate keycode overrides the base keycode in
        /// resulting `KeyEvent`s.
        const REPORT_ALTERNATE_KEYS = 0b0000_0100;
        /// Represent all keyboard events as CSI-u sequences. This is required to get repeat/release
        /// events for plain-text keys.
        const REPORT_ALL_KEYS_AS_ESCAPE_CODES = 0b0000_1000;
        // Send the Unicode codepoint as well as the keycode.
        //
        // *Note*: this is not yet supported by crossterm.
        // const REPORT_ASSOCIATED_TEXT = 0b0001_0000;
    }
}

/// A command that enables mouse event capturing.
///
/// Mouse events can be captured with [read](./fn.read.html)/[poll](./fn.poll.html).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnableMouseCapture;

impl Command for EnableMouseCapture {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        // SGR replaces pixel reports, if they were on.
        super::pixel_mouse::set_enabled(false);
        f.write_str(concat!(
            // Normal tracking: Send mouse X & Y on button press and release
            csi!("?1000h"),
            // Button-event tracking: Report button motion events (dragging)
            csi!("?1002h"),
            // Any-event tracking: Report all motion events
            csi!("?1003h"),
            // RXVT mouse mode: Allows mouse coordinates of >223
            csi!("?1015h"),
            // SGR mouse mode: Allows mouse coordinates of >223, preferred over RXVT mode
            csi!("?1006h"),
        ))
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        sys::windows::enable_mouse_capture()
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        false
    }
}

/// A command that disables mouse event capturing.
///
/// Mouse events can be captured with [read](./fn.read.html)/[poll](./fn.poll.html).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisableMouseCapture;

impl Command for DisableMouseCapture {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        super::pixel_mouse::set_enabled(false);
        f.write_str(concat!(
            // Pixel reports, if EnablePixelMouse was written and DisablePixelMouse wasn't.
            csi!("?1016l"),
            // The inverse commands of EnableMouseCapture, in reverse order.
            csi!("?1006l"),
            csi!("?1015l"),
            csi!("?1003l"),
            csi!("?1002l"),
            csi!("?1000l"),
        ))
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        sys::windows::disable_mouse_capture()
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        false
    }
}

/// A command that adds the pointer's position inside its cell to mouse events (mode 1016).
///
/// [`column`] and [`row`] stay cells, and [`MouseEvent::pixel_offset`] gets the pixel offset
/// inside the cell. Write it after [`EnableMouseCapture`], which resets it.
///
/// crossterm converts the terminal's pixel reports to cells with the pixel size from
/// [`window_size`]. Enable it only when the terminal supports the mode (it reports 1016 to
/// DECRQM, as xterm and kitty do) and `window_size` reports a pixel size. Otherwise crossterm
/// misreads the reports: cells as pixels, or pixels as huge columns.
///
/// crossterm reads pixels from the moment this command is written, so write it to the terminal
/// you read events from. Pair it with [`DisablePixelMouse`]. Does nothing on Windows.
///
/// ```no_run
/// use std::io::stdout;
/// use crossterm::event::{
///     DisableMouseCapture, DisablePixelMouse, EnableMouseCapture, EnablePixelMouse, Event,
/// };
/// use crossterm::{event, execute};
///
/// execute!(stdout(), EnableMouseCapture, EnablePixelMouse)?;
/// if let Event::Mouse(mouse) = event::read()? {
///     if let Some((x, y)) = mouse.pixel_offset {
///         println!("cell {},{} at pixel {x},{y}", mouse.column, mouse.row);
///     }
/// }
/// execute!(stdout(), DisablePixelMouse, DisableMouseCapture)?;
/// # std::io::Result::Ok(())
/// ```
///
/// [`column`]: super::MouseEvent::column
/// [`row`]: super::MouseEvent::row
/// [`MouseEvent::pixel_offset`]: super::MouseEvent::pixel_offset
/// [`window_size`]: crate::terminal::window_size
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnablePixelMouse;

impl Command for EnablePixelMouse {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        super::pixel_mouse::set_enabled(true);
        f.write_str(csi!("?1016h"))
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        Ok(())
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        false
    }
}

/// A command that undoes [`EnablePixelMouse`]. Mouse events keep coming, without pixel offsets.
///
/// [`DisableMouseCapture`] undoes it too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisablePixelMouse;

impl Command for DisablePixelMouse {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        super::pixel_mouse::set_enabled(false);
        // Resetting 1016 falls back to the X10 encoding, not to SGR; select SGR again as
        // EnableMouseCapture does.
        f.write_str(concat!(csi!("?1016l"), csi!("?1006h")))
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        Ok(())
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        false
    }
}

/// A command that enables focus event emission.
///
/// It should be paired with [`DisableFocusChange`] at the end of execution.
///
/// Focus events can be captured with [read](./fn.read.html)/[poll](./fn.poll.html).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnableFocusChange;

impl Command for EnableFocusChange {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        f.write_str(csi!("?1004h"))
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        // Focus events are always enabled on Windows
        Ok(())
    }
}

/// A command that disables focus event emission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisableFocusChange;

impl Command for DisableFocusChange {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        f.write_str(csi!("?1004l"))
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        // Focus events can't be disabled on Windows
        Ok(())
    }
}

/// A command that enables [bracketed paste mode](https://en.wikipedia.org/wiki/Bracketed-paste).
///
/// It should be paired with [`DisableBracketedPaste`] at the end of execution.
///
/// This is not supported in older Windows terminals without
/// [virtual terminal sequences](https://docs.microsoft.com/en-us/windows/console/console-virtual-terminal-sequences).
#[cfg(feature = "bracketed-paste")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnableBracketedPaste;

#[cfg(feature = "bracketed-paste")]
impl Command for EnableBracketedPaste {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        f.write_str(csi!("?2004h"))
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Bracketed paste not implemented in the legacy Windows API.",
        ))
    }
}

/// A command that disables bracketed paste mode.
#[cfg(feature = "bracketed-paste")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisableBracketedPaste;

#[cfg(feature = "bracketed-paste")]
impl Command for DisableBracketedPaste {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        f.write_str(csi!("?2004l"))
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A command that enables the [kitty keyboard protocol](https://sw.kovidgoyal.net/kitty/keyboard-protocol/), which adds extra information to keyboard events and removes ambiguity for modifier keys.
///
/// It should be paired with [`PopKeyboardEnhancementFlags`] at the end of execution.
///
/// Example usage:
/// ```no_run
/// use crossterm::event::{
///     KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
/// };
/// use crossterm::execute;
/// use std::io::{Write, stdout};
///
/// let mut stdout = stdout();
///
/// execute!(
///     stdout,
///     PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
/// );
///
/// // ...
///
/// execute!(stdout, PopKeyboardEnhancementFlags);
/// ```
///
/// Note that, currently, only the following support this protocol:
/// * [kitty terminal](https://sw.kovidgoyal.net/kitty/)
/// * [foot terminal](https://codeberg.org/dnkl/foot/issues/319)
/// * [WezTerm terminal](https://wezfurlong.org/wezterm/config/lua/config/enable_kitty_keyboard.html)
/// * [alacritty terminal](https://github.com/alacritty/alacritty/issues/6378)
/// * [notcurses library](https://github.com/dankamongmen/notcurses/issues/2131)
/// * [neovim text editor](https://github.com/neovim/neovim/pull/18181)
/// * [kakoune text editor](https://github.com/mawww/kakoune/issues/4103)
/// * [dte text editor](https://gitlab.com/craigbarnes/dte/-/issues/138)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PushKeyboardEnhancementFlags(pub KeyboardEnhancementFlags);

impl Command for PushKeyboardEnhancementFlags {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        write!(f, "{}{}u", csi!(">"), self.0.bits())
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        use std::io;

        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Keyboard progressive enhancement not implemented for the legacy Windows API.",
        ))
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        false
    }
}

/// A command that disables extra kinds of keyboard events.
///
/// Specifically, it pops one level of keyboard enhancement flags.
///
/// See [`PushKeyboardEnhancementFlags`] and <https://sw.kovidgoyal.net/kitty/keyboard-protocol/> for more information.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PopKeyboardEnhancementFlags;

impl Command for PopKeyboardEnhancementFlags {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        f.write_str(csi!("<1u"))
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        use std::io;

        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Keyboard progressive enhancement not implemented for the legacy Windows API.",
        ))
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        false
    }
}

/// A command that makes the terminal report its size in the input stream (mode 2048).
///
/// The terminal sends its size when the mode is enabled and after every resize, and crossterm
/// reads it as [`Event::Resize`]. Unlike `SIGWINCH`, the report arrives in order with the keys
/// around it and needs no signal to reach the process. Terminals without the mode ignore it.
/// Supported by e.g. kitty, foot and Ghostty
/// ([specification](https://gist.github.com/rockorager/e695fb2924d36b2bcf1fff4a3704bd83)).
///
/// Pair it with [`DisableInBandResize`]. Does nothing on Windows, where resizes already arrive in
/// order with other input.
///
/// ```no_run
/// use std::io::stdout;
/// use crossterm::event::{DisableInBandResize, EnableInBandResize};
/// use crossterm::execute;
///
/// execute!(stdout(), EnableInBandResize)?;
/// // `Event::Resize` now arrives in order with other events.
/// execute!(stdout(), DisableInBandResize)?;
/// # std::io::Result::Ok(())
/// ```
///
/// [`Event::Resize`]: super::Event::Resize
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnableInBandResize;

impl Command for EnableInBandResize {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        f.write_str(csi!("?2048h"))
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        Ok(())
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        false
    }
}

/// A command that stops the reports [`EnableInBandResize`] turns on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisableInBandResize;

impl Command for DisableInBandResize {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        f.write_str(csi!("?2048l"))
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        Ok(())
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_commands_track_pixel_reports() {
        fn write(command: impl Command) -> bool {
            command.write_ansi(&mut String::new()).unwrap();
            super::super::pixel_mouse::state::get()
        }
        assert!(write(EnablePixelMouse));
        assert!(!write(DisablePixelMouse));
        // Capture selects SGR whichever way it goes, replacing pixels.
        assert!(write(EnablePixelMouse) && !write(EnableMouseCapture));
        assert!(write(EnablePixelMouse) && !write(DisableMouseCapture));
    }
}
