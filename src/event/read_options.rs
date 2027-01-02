#[cfg(doc)]
use super::{KeyEventKind, KeyboardEnhancementFlags, poll_with, read_with, try_read_with};

/// Asks for key releases, which crossterm leaves out by default.
///
/// Most programs act once for each key, so [`read`](super::read) reports presses and not releases.
/// A program that treats both the same acts twice, and one started from a Windows command line
/// first gets the release of the Enter that started it.
///
/// Before 0.30, releases were reported without asking. A program that skipped them with a check
/// such as `key.is_press()` no longer needs to, though repeat events from held keys are still
/// reported if you push [`KeyboardEnhancementFlags::REPORT_EVENT_TYPES`]. A program that used
/// releases now has to ask for them with these options. See
/// [#797](https://github.com/crossterm-rs/crossterm/issues/797) for why the default changed.
///
/// Releases matter when it counts how long a key is held: moving a game character while an arrow
/// key is down, or recording only while Space is held (push-to-talk). Pass these options to
/// [`read_with`], [`poll_with`], [`try_read_with`] or `EventStream::with_options` for that.
///
/// # Examples
///
/// Record while Space is held:
///
/// ```no_run
/// use std::io;
///
/// use crossterm::event::{
///     Event, KeyCode, KeyEventKind, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
///     PushKeyboardEnhancementFlags, ReadOptions, read_with,
/// };
/// use crossterm::execute;
/// use crossterm::terminal::{disable_raw_mode, enable_raw_mode, supports_keyboard_enhancement};
///
/// fn main() -> io::Result<()> {
///     enable_raw_mode()?;
///     // Unix terminals send releases only when asked. Windows always sends them.
///     let enhanced = supports_keyboard_enhancement()?;
///     if enhanced {
///         execute!(
///             io::stdout(),
///             PushKeyboardEnhancementFlags(
///                 KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES
///                     | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
///             )
///         )?;
///     }
///
///     let result = push_to_talk();
///
///     if enhanced {
///         execute!(io::stdout(), PopKeyboardEnhancementFlags)?;
///     }
///     disable_raw_mode()?;
///     result
/// }
///
/// fn push_to_talk() -> io::Result<()> {
///     let options = ReadOptions::with_key_releases();
///     loop {
///         let Event::Key(key) = read_with(options)? else {
///             continue;
///         };
///         match (key.code, key.kind) {
///             (KeyCode::Char(' '), KeyEventKind::Press) => println!("Recording\r"),
///             (KeyCode::Char(' '), KeyEventKind::Release) => println!("Stopped\r"),
///             (KeyCode::Esc, _) => return Ok(()),
///             _ => {}
///         }
///     }
/// }
/// ```
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReadOptions {
    pub(crate) key_releases: bool,
}

impl ReadOptions {
    /// Creates options that leave out key releases, as [`read`](super::read) does.
    ///
    /// Use [`with_key_releases`](Self::with_key_releases) instead for programs that need to know
    /// when a key is let go, such as games, music apps and push-to-talk.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            key_releases: false,
        }
    }

    /// Creates options that include key events of kind [`KeyEventKind::Release`].
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use crossterm::event::{ReadOptions, read_with};
    ///
    /// # fn main() -> std::io::Result<()> {
    /// let event = read_with(ReadOptions::with_key_releases())?;
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub const fn with_key_releases() -> Self {
        Self { key_releases: true }
    }
}
