//! # Event
//!
//! The `event` module provides the functionality to read keyboard, mouse and terminal resize
//! events.
//!
//! * The [`read`](fn.read.html) function returns an [`Event`] immediately
//! (if available) or blocks until an [`Event`] is available.
//!
//! * The [`poll`] function allows you to check if there is or isn't an
//!   [`Event`] available
//! within the given period of time. In other words - if subsequent call to the
//! [`read`](fn.read.html) function will block or not.
//!
//! It's **not allowed** to call these functions from different threads or combine them with the
//! [`EventStream`](struct.EventStream.html). You're allowed to either:
//!
//! * use the [`read`](fn.read.html) & [`poll`] functions on any, but same, thread
//! * or the [`EventStream`](struct.EventStream.html).
//!
//! **Make sure to enable [raw mode](../terminal/index.html#raw-mode) in order for keyboard events
//! to work properly**
//!
//! ## Key Releases
//!
//! Releases matter to programs that care how long a key is held, such as games and push-to-talk.
//! Most programs act once for each key, so [`read`](fn.read.html), [`poll`] and
//! [`EventStream::new`](struct.EventStream.html) leave them out. To get them, use
//! [`read_with`], [`poll_with`] or
//! `EventStream::with_options` with [`ReadOptions::with_key_releases`](struct.ReadOptions.html).
//!
//! ### Upgrading from 0.29
//!
//! Before 0.30, `read` returned releases, on Windows for every key, so programs had to skip
//! them. Missing that check was a common mistake that made every key act twice
//! ([#797](https://github.com/crossterm-rs/crossterm/issues/797)), so leaving releases out is now
//! the default. A check that was only there to skip them can go:
//!
//! ```no_run
//! use crossterm::event::{Event, read};
//!
//! # fn main() -> std::io::Result<()> {
//! // Before
//! if let Event::Key(key) = read()? {
//!     if key.is_press() {
//!         println!("{:?}", key.code);
//!     }
//! }
//!
//! // After
//! if let Event::Key(key) = read()? {
//!     println!("{:?}", key.code);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! Keeping the check does no harm, for example in code that also builds against 0.29. Keep it too
//! if you push `KeyboardEnhancementFlags::REPORT_EVENT_TYPES` and want to ignore held keys:
//! their repeat events are still returned, and `is_press` is `false` for them.
//!
//! A program that uses releases still compiles, but no longer gets them. Switch it to
//! `read_with`, `poll_with`, `try_read_with` or `EventStream::with_options`.
//!
//! ## Mouse and Focus Events
//!
//! Mouse and focus events are not enabled by default. You have to enable them with the
//! [`EnableMouseCapture`](struct.EnableMouseCapture.html) /
//! [`EnableFocusChange`](struct.EnableFocusChange.html) command. See [Command
//! API](../index.html#command-api) for more information.
//!
//! ## Examples
//!
//! Blocking read:
//!
//! ```no_run
//! #[cfg(feature = "bracketed-paste")]
//! use crossterm::event::{DisableBracketedPaste, EnableBracketedPaste};
//! use crossterm::{
//!     event::{
//!         DisableFocusChange, DisableMouseCapture, EnableFocusChange, EnableMouseCapture, Event,
//!         read,
//!     },
//!     execute,
//! };
//!
//! fn print_events() -> std::io::Result<()> {
//!     #[cfg(feature = "bracketed-paste")]
//!     execute!(std::io::stdout(), EnableBracketedPaste)?;
//!     execute!(std::io::stdout(), EnableFocusChange, EnableMouseCapture)?;
//!     loop {
//!         // `read()` blocks until an `Event` is available
//!         match read()? {
//!             Event::FocusGained => println!("FocusGained"),
//!             Event::FocusLost => println!("FocusLost"),
//!             Event::Key(event) => println!("{:?}", event),
//!             Event::Mouse(event) => println!("{:?}", event),
//!             #[cfg(feature = "bracketed-paste")]
//!             Event::Paste(data) => println!("{:?}", data),
//!             Event::Resize(width, height) => println!("New size {}x{}", width, height),
//!             _ => {}
//!         }
//!     }
//!     #[cfg(feature = "bracketed-paste")]
//!     execute!(std::io::stdout(), DisableBracketedPaste)?;
//!     execute!(std::io::stdout(), DisableFocusChange, DisableMouseCapture)?;
//!     Ok(())
//! }
//! ```
//!
//! Non-blocking read:
//!
//! ```no_run
//! use std::{io, time::Duration};
//!
//! #[cfg(feature = "bracketed-paste")]
//! use crossterm::event::{DisableBracketedPaste, EnableBracketedPaste};
//! use crossterm::{
//!     event::{
//!         DisableFocusChange, DisableMouseCapture, EnableFocusChange, EnableMouseCapture, Event,
//!         poll, read,
//!     },
//!     execute,
//! };
//!
//! fn print_events() -> io::Result<()> {
//!     #[cfg(feature = "bracketed-paste")]
//!     execute!(std::io::stdout(), EnableBracketedPaste)?;
//!     execute!(std::io::stdout(), EnableFocusChange, EnableMouseCapture)?;
//!     loop {
//!         // `poll()` waits for an `Event` for a given time period
//!         if poll(Duration::from_millis(500))? {
//!             // It's guaranteed that the `read()` won't block when the `poll()`
//!             // function returns `true`
//!             match read()? {
//!                 Event::FocusGained => println!("FocusGained"),
//!                 Event::FocusLost => println!("FocusLost"),
//!                 Event::Key(event) => println!("{:?}", event),
//!                 Event::Mouse(event) => println!("{:?}", event),
//!                 #[cfg(feature = "bracketed-paste")]
//!                 Event::Paste(data) => println!("Pasted {:?}", data),
//!                 Event::Resize(width, height) => println!("New size {}x{}", width, height),
//!                 _ => {}
//!             }
//!         } else {
//!             // Timeout expired and no `Event` is available
//!         }
//!     }
//!     #[cfg(feature = "bracketed-paste")]
//!     execute!(std::io::stdout(), DisableBracketedPaste)?;
//!     execute!(std::io::stdout(), DisableFocusChange, DisableMouseCapture)?;
//!     Ok(())
//! }
//! ```
//!
//! Check the [examples](https://github.com/crossterm-rs/crossterm/tree/master/examples) folder for more of
//! them (`event-*`).

/// Implements `is_*` predicates for unit and tuple enum variants.
///
/// Entries use the same left-to-right shape as `match` arms:
/// `Variant` or `Variant(..)`, followed by `=>` and the method name. The
/// method name is explicit because `macro_rules!` cannot construct an
/// identifier such as `is_focus_gained` from `FocusGained`.
///
/// Attributes on an entry are applied to the generated method. This keeps
/// feature-gated helpers, such as `Event::is_paste`, aligned with their
/// variants.
///
/// Variants whose payload needs to be compared belong in a handwritten
/// method instead; see the `KeyCode` helpers in `key_code.rs`. Generated methods are
/// `const`, inline, and `must_use`.
macro_rules! impl_is_variant {
    (
        $type:ident {
            $(
                $(#[$meta:meta])*
                $variant:ident $(($field:tt))? => $method:ident
            ),* $(,)?
        }
    ) => {
        impl $type {
            $(
                $(#[$meta])*
                #[doc = concat!(
                    "Returns `true` if this value is the `",
                    stringify!($type),
                    "::",
                    stringify!($variant),
                    "` variant. Returns `false` otherwise."
                )]
                #[inline]
                #[must_use]
                pub const fn $method(&self) -> bool {
                    matches!(self, Self::$variant $(($field))?)
                }
            )*
        }
    };
}

pub(crate) mod filter;
pub(crate) mod internal;
pub(crate) mod read;
pub(crate) mod source;
#[cfg(feature = "event-stream")]
pub(crate) mod stream;
pub(crate) mod sys;
pub(crate) mod timeout;

mod commands;
mod key_code;
mod key_event;
mod modifiers;
mod mouse;
mod read_options;

#[cfg(feature = "event-stream")]
pub use stream::EventStream;

#[cfg(feature = "bracketed-paste")]
pub use commands::{DisableBracketedPaste, EnableBracketedPaste};
pub use commands::{
    DisableFocusChange, DisableMouseCapture, EnableFocusChange, EnableMouseCapture,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
pub use key_code::{KeyCode, MediaKeyCode, ModifierKeyCode};
pub use key_event::{KeyEvent, KeyEventKind, KeyEventState};
pub use modifiers::KeyModifiers;
pub use mouse::{MouseButton, MouseEvent, MouseEventKind};
pub use read_options::ReadOptions;

use crate::event::{filter::EventFilter, internal::InternalEvent};
use std::time::Duration;

use std::hash::Hash;

/// Checks if there is an [`Event`] available.
///
/// Returns `Ok(true)` if an [`Event`] is available otherwise it returns
/// `Ok(false)`.
///
/// `Ok(true)` guarantees that subsequent call to the [`read`](fn.read.html) function
/// won't block.
///
/// Key releases don't count, unlike before 0.30. If your program uses releases, call
/// [`poll_with`] with [`ReadOptions::with_key_releases`].
///
/// # Arguments
///
/// * `timeout` - maximum waiting time for event availability. See [Long
///   timeouts](#long-timeouts) for durations over three years, such as [`Duration::MAX`].
///
/// # Long timeouts
///
/// A timeout longer than 100 million seconds (about three years) never expires: `poll` waits until
/// an event is available. This is because macOS rejects longer timeouts with an "Invalid argument"
/// error instead of waiting. The exact limit depends on the system call, so crossterm uses the
/// lowest one, and applies it on every platform so that `poll` behaves the same everywhere.
///
/// This makes [`Duration::MAX`] a way to say "no timeout", which is useful when the timeout is
/// computed and there is sometimes nothing else to wait for. If you never need a timeout, call
/// [`read()`] without calling `poll` first.
///
/// # Examples
///
/// Return immediately:
///
/// ```no_run
/// use crossterm::event::poll;
/// use std::{io, time::Duration};
///
/// fn is_event_available() -> io::Result<bool> {
///     // Zero duration says that the `poll` function must return immediately
///     // with an `Event` availability information
///     poll(Duration::from_secs(0))
/// }
/// ```
///
/// Wait up to 100ms:
///
/// ```no_run
/// use std::{io, time::Duration};
///
/// use crossterm::event::poll;
///
/// fn is_event_available() -> io::Result<bool> {
///     // Wait for an `Event` availability for 100ms. It returns immediately
///     // if an `Event` is/becomes available.
///     poll(Duration::from_millis(100))
/// }
/// ```
///
/// Wait until a deadline, or until an event is available if there is no deadline:
///
/// ```no_run
/// use std::{
///     io,
///     time::{Duration, Instant},
/// };
///
/// use crossterm::event::poll;
///
/// fn wait_for_event(deadline: Option<Instant>) -> io::Result<bool> {
///     let timeout = match deadline {
///         Some(deadline) => deadline.saturating_duration_since(Instant::now()),
///         None => Duration::MAX,
///     };
///     poll(timeout)
/// }
/// ```
pub fn poll(timeout: Duration) -> std::io::Result<bool> {
    poll_with(timeout, ReadOptions::new())
}

/// Waits up to `timeout` for an event, including key releases if `options` ask for them.
///
/// Use this instead of [`poll`], which ignores releases, in a program that does other work while
/// keys are held, such as a game that moves a character for as long as an arrow key is down.
///
/// Returns `Ok(true)` as soon as an event is available, and `Ok(false)` if none arrives in time.
/// `Ok(true)` guarantees that a following [`read_with`] with the same options won't block. Events
/// that the options leave out are discarded and don't end the wait.
///
/// A zero `timeout` returns at once. A timeout longer than 100 million seconds (about three
/// years), such as [`Duration::MAX`], never expires.
///
/// On Unix, the terminal sends releases only after you push
/// [`KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES`] and
/// [`KeyboardEnhancementFlags::REPORT_EVENT_TYPES`] with [`PushKeyboardEnhancementFlags`], and only
/// if it supports the kitty keyboard protocol. Windows always sends them.
///
/// # Examples
///
/// Move right for as long as the right arrow key is held:
///
/// ```no_run
/// use std::{io, thread, time::Duration};
///
/// use crossterm::event::{KeyCode, ReadOptions, poll_with, read_with};
///
/// fn run_game() -> io::Result<()> {
///     let options = ReadOptions::with_key_releases();
///     let mut moving = false;
///     let mut x = 0;
///     loop {
///         while poll_with(Duration::ZERO, options)? {
///             if let Some(key) = read_with(options)?.as_key_event() {
///                 if key.code == KeyCode::Right {
///                     moving = !key.is_release();
///                 }
///             }
///         }
///         if moving {
///             x += 1;
///         }
///         println!("x = {x}\r");
///         thread::sleep(Duration::from_millis(16));
///     }
/// }
/// ```
pub fn poll_with(timeout: Duration, options: ReadOptions) -> std::io::Result<bool> {
    internal::poll(Some(timeout), &EventFilter(options))
}

/// Reads a single [`Event`].
///
/// This function blocks until an [`Event`] is available. Combine it with the
/// [`poll`] function to get non-blocking reads.
///
/// Reading one event leaves any other events already buffered by Crossterm available for
/// subsequent calls. Crossterm does not impose a fixed event-count limit on its internal
/// queue. The terminal and operating system may have their own input-buffer limits.
///
/// Key releases are not returned, so there is no need to check [`KeyEvent::kind`] to skip them,
/// as there was before 0.30. If your program uses releases, call [`read_with`] with
/// [`ReadOptions::with_key_releases`].
///
/// # Examples
///
/// Blocking read:
///
/// ```no_run
/// use crossterm::event::read;
/// use std::io;
///
/// fn print_events() -> io::Result<bool> {
///     loop {
///         // Blocks until an `Event` is available
///         println!("{:?}", read()?);
///     }
/// }
/// ```
///
/// Non-blocking read:
///
/// ```no_run
/// use std::io;
/// use std::time::Duration;
///
/// use crossterm::event::{poll, read};
///
/// fn print_events() -> io::Result<bool> {
///     loop {
///         if poll(Duration::from_millis(100))? {
///             // It's guaranteed that `read` won't block, because `poll` returned
///             // `Ok(true)`.
///             println!("{:?}", read()?);
///         } else {
///             // Timeout expired, no `Event` is available
///         }
///     }
/// }
/// ```
pub fn read() -> std::io::Result<Event> {
    read_with(ReadOptions::new())
}

/// Blocks until an event is available, including key releases if `options` ask for them.
///
/// Use this instead of [`read`], which ignores releases, when your program needs to know when a key
/// is let go: a game that charges a jump while a key is down, a music app that plays a note for
/// as long as its key is held, or push-to-talk that stops recording on release.
///
/// Events that the options leave out are discarded.
///
/// On Unix, the terminal sends releases only after you push
/// [`KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES`] and
/// [`KeyboardEnhancementFlags::REPORT_EVENT_TYPES`] with [`PushKeyboardEnhancementFlags`], and only
/// if it supports the kitty keyboard protocol. Windows always sends them.
///
/// # Examples
///
/// Time how long a key is held:
///
/// ```no_run
/// use std::{
///     io,
///     time::{Duration, Instant},
/// };
///
/// use crossterm::event::{ReadOptions, read_with};
///
/// fn time_held_key() -> io::Result<Duration> {
///     let options = ReadOptions::with_key_releases();
///     while !read_with(options)?.is_key_press() {}
///     let pressed = Instant::now();
///     while !read_with(options)?.is_key_release() {}
///     Ok(pressed.elapsed())
/// }
/// ```
pub fn read_with(options: ReadOptions) -> std::io::Result<Event> {
    match internal::read(&EventFilter(options))? {
        InternalEvent::Event(event) => Ok(event),
        #[cfg(unix)]
        _ => unreachable!(),
    }
}

/// Attempts to read a single [`Event`] without blocking the thread.
///
/// If no event is found, `None` is returned.
///
/// Key releases are not returned, unlike before 0.30. If your program uses releases, call
/// [`try_read_with`] with [`ReadOptions::with_key_releases`].
///
/// # Examples
///
/// ```no_run
/// use crossterm::event::{poll, try_read};
/// use std::{io, time::Duration};
///
/// fn print_all_events() -> io::Result<bool> {
///     loop {
///         if poll(Duration::from_millis(100))? {
///             // Fetch *all* available events at once
///             while let Some(event) = try_read() {
///                 // ...
///             }
///         }
///     }
/// }
/// ```
pub fn try_read() -> Option<Event> {
    try_read_with(ReadOptions::new())
}

/// Returns the next received event, including key releases if `options` ask for them, without
/// blocking.
///
/// Use this instead of [`try_read`], which ignores releases, to keep track of which keys are held
/// down, as games do.
///
/// This only looks at events that crossterm has already received, so call [`poll_with`] to receive
/// new ones. Returns `None` if there is no event. Received events that the options leave out are
/// discarded.
///
/// On Unix, the terminal sends releases only after you push
/// [`KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES`] and
/// [`KeyboardEnhancementFlags::REPORT_EVENT_TYPES`] with [`PushKeyboardEnhancementFlags`], and only
/// if it supports the kitty keyboard protocol. Windows always sends them.
///
/// # Examples
///
/// Update the set of keys that are held down:
///
/// ```no_run
/// use std::{collections::HashSet, io, time::Duration};
///
/// use crossterm::event::{KeyCode, ReadOptions, poll_with, try_read_with};
///
/// fn update_held_keys(held: &mut HashSet<KeyCode>) -> io::Result<()> {
///     let options = ReadOptions::with_key_releases();
///     if poll_with(Duration::ZERO, options)? {
///         while let Some(event) = try_read_with(options) {
///             if let Some(key) = event.as_key_event() {
///                 if key.is_release() {
///                     held.remove(&key.code);
///                 } else {
///                     held.insert(key.code);
///                 }
///             }
///         }
///     }
///     Ok(())
/// }
/// ```
pub fn try_read_with(options: ReadOptions) -> Option<Event> {
    match internal::try_read(&EventFilter(options)) {
        Some(InternalEvent::Event(event)) => Some(event),
        None => None,
        #[cfg(unix)]
        _ => unreachable!(),
    }
}

/// Represents an event.
///
/// New variants may be added in minor releases as crossterm learns to report more of what
/// terminals send, so a `match` on `Event` needs a wildcard arm.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, PartialOrd, Ord, PartialEq, Eq, Clone, Hash)]
#[non_exhaustive]
pub enum Event {
    /// The terminal gained focus
    FocusGained,
    /// The terminal lost focus
    FocusLost,
    /// A single key event with additional pressed modifiers.
    Key(KeyEvent),
    /// A single mouse event with additional pressed modifiers.
    Mouse(MouseEvent),
    /// A string that was pasted into the terminal. Only emitted if bracketed paste has been
    /// enabled.
    #[cfg(feature = "bracketed-paste")]
    Paste(String),
    /// A resize event with new dimensions after resize (columns, rows).
    /// **Note** that resize events can occur in batches.
    Resize(u16, u16),
}

impl_is_variant! {
    Event {
        FocusGained => is_focus_gained,
        FocusLost => is_focus_lost,
        Key(..) => is_key,
        Mouse(..) => is_mouse,
        #[cfg(feature = "bracketed-paste")]
        Paste(..) => is_paste,
        Resize(..) => is_resize,
    }
}

impl Event {
    /// Returns `true` if the event is a key press event.
    ///
    /// This is useful for waiting for any key press event, regardless of the key that was pressed.
    ///
    /// Returns `false` for key release and repeat events (as well as for non-key events).
    ///
    /// # Examples
    ///
    /// The following code runs a loop that processes events until a key press event is encountered:
    ///
    /// ```no_run
    /// use crossterm::event;
    ///
    /// while !event::read()?.is_key_press() {
    ///     // ...
    /// }
    /// # Ok::<(), std::io::Error>(())
    /// ```
    #[inline]
    pub fn is_key_press(&self) -> bool {
        matches!(
            self,
            Event::Key(KeyEvent {
                kind: KeyEventKind::Press,
                ..
            })
        )
    }

    /// Returns `true` if the event is a key release event.
    #[inline]
    pub fn is_key_release(&self) -> bool {
        matches!(
            self,
            Event::Key(KeyEvent {
                kind: KeyEventKind::Release,
                ..
            })
        )
    }

    /// Returns `true` if the event is a key repeat event.
    #[inline]
    pub fn is_key_repeat(&self) -> bool {
        matches!(
            self,
            Event::Key(KeyEvent {
                kind: KeyEventKind::Repeat,
                ..
            })
        )
    }

    /// Returns the key event if the event is a key event, otherwise `None`.
    ///
    /// This is a convenience method that makes apps that only care about key events easier to
    /// write.
    ///
    /// # Examples
    ///
    /// The following code runs a loop that only processes key events:
    ///
    /// ```no_run
    /// use crossterm::event;
    ///
    /// while let Some(key_event) = event::read()?.as_key_event() {
    ///     // ...
    /// }
    /// # std::io::Result::Ok(())
    /// ```
    #[inline]
    pub fn as_key_event(&self) -> Option<KeyEvent> {
        match self {
            Event::Key(event) => Some(*event),
            _ => None,
        }
    }

    /// Returns an Option containing the KeyEvent if the event is a key press event.
    ///
    /// This is a convenience method that makes apps that only care about key press events, and not
    /// key release or repeat events (or non-key events), easier to write.
    ///
    /// Returns `None` for key release and repeat events (as well as for non-key events).
    ///
    /// # Examples
    ///
    /// The following code runs a loop that only processes key press events:
    ///
    /// ```no_run
    /// use crossterm::event;
    ///
    /// while let Ok(event) = event::read() {
    ///     if let Some(key) = event.as_key_press_event() {
    ///         // ...
    ///     }
    /// }
    #[inline]
    pub fn as_key_press_event(&self) -> Option<KeyEvent> {
        match self {
            Event::Key(event) if self.is_key_press() => Some(*event),
            _ => None,
        }
    }

    /// Returns an Option containing the `KeyEvent` if the event is a key release event.
    #[inline]
    pub fn as_key_release_event(&self) -> Option<KeyEvent> {
        match self {
            Event::Key(event) if self.is_key_release() => Some(*event),
            _ => None,
        }
    }

    /// Returns an Option containing the `KeyEvent` if the event is a key repeat event.
    #[inline]
    pub fn as_key_repeat_event(&self) -> Option<KeyEvent> {
        match self {
            Event::Key(event) if self.is_key_repeat() => Some(*event),
            _ => None,
        }
    }

    /// Returns the mouse event if the event is a mouse event, otherwise `None`.
    ///
    /// This is a convenience method that makes code which only cares about mouse events easier to
    /// write.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use crossterm::event;
    ///
    /// while let Some(mouse_event) = event::read()?.as_mouse_event() {
    ///     // ...
    /// }
    /// # std::io::Result::Ok(())
    /// ```
    #[inline]
    pub fn as_mouse_event(&self) -> Option<MouseEvent> {
        match self {
            Event::Mouse(event) => Some(*event),
            _ => None,
        }
    }

    /// Returns the pasted string if the event is a paste event, otherwise `None`.
    ///
    /// This is a convenience method that makes code which only cares about paste events easier to
    /// write.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use crossterm::event;
    ///
    /// while let Some(paste) = event::read()?.as_paste_event() {
    ///     // ...
    /// }
    /// # std::io::Result::Ok(())
    /// ```
    #[cfg(feature = "bracketed-paste")]
    #[inline]
    pub fn as_paste_event(&self) -> Option<&str> {
        match self {
            Event::Paste(paste) => Some(paste),
            _ => None,
        }
    }

    /// Returns the size as a tuple if the event is a resize event, otherwise `None`.
    ///
    /// This is a convenience method that makes code which only cares about resize events easier to
    /// write.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use crossterm::event;
    ///
    /// while let Some((columns, rows)) = event::read()?.as_resize_event() {
    ///     // ...
    /// }
    /// # std::io::Result::Ok(())
    /// ```
    #[inline]
    pub fn as_resize_event(&self) -> Option<(u16, u16)> {
        match self {
            Event::Resize(columns, rows) => Some((*columns, *rows)),
            _ => None,
        }
    }
}

impl From<KeyEvent> for Event {
    /// Wraps a key event in [`Event::Key`].
    ///
    /// # Examples
    ///
    /// ```
    /// use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    ///
    /// let key = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    /// let event: Event = key.into();
    /// assert_eq!(event, Event::Key(key));
    /// ```
    fn from(event: KeyEvent) -> Self {
        Event::Key(event)
    }
}

impl From<MouseEvent> for Event {
    /// Wraps a mouse event in [`Event::Mouse`].
    ///
    /// # Examples
    ///
    /// ```
    /// use crossterm::event::{Event, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    ///
    /// let mouse = MouseEvent::new(MouseEventKind::Down(MouseButton::Left), 3, 7, KeyModifiers::NONE);
    /// let event: Event = mouse.into();
    /// assert_eq!(event, Event::Mouse(mouse));
    /// ```
    fn from(event: MouseEvent) -> Self {
        Event::Mouse(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ESC_PRESSED: KeyEvent =
        KeyEvent::new_with_kind(KeyCode::Esc, KeyModifiers::empty(), KeyEventKind::Press);
    const ESC_RELEASED: KeyEvent =
        KeyEvent::new_with_kind(KeyCode::Esc, KeyModifiers::empty(), KeyEventKind::Release);
    const ESC_REPEAT: KeyEvent =
        KeyEvent::new_with_kind(KeyCode::Esc, KeyModifiers::empty(), KeyEventKind::Repeat);
    const MOUSE_CLICK: MouseEvent = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 1,
        row: 1,
        modifiers: KeyModifiers::empty(),
    };

    #[test]
    fn event_is() {
        let event = Event::FocusGained;
        assert!(event.is_focus_gained());
        assert!(event.is_focus_gained());
        assert!(!event.is_key());

        let event = Event::FocusLost;
        assert!(event.is_focus_lost());
        assert!(!event.is_focus_gained());
        assert!(!event.is_key());

        let event = Event::Resize(1, 1);
        assert!(event.is_resize());
        assert!(!event.is_key());

        let event = Event::Key(ESC_PRESSED);
        assert!(event.is_key());
        assert!(event.is_key_press());
        assert!(!event.is_key_release());
        assert!(!event.is_key_repeat());
        assert!(!event.is_focus_gained());

        let event = Event::Key(ESC_RELEASED);
        assert!(event.is_key());
        assert!(!event.is_key_press());
        assert!(event.is_key_release());
        assert!(!event.is_key_repeat());
        assert!(!event.is_focus_gained());

        let event = Event::Key(ESC_REPEAT);
        assert!(event.is_key());
        assert!(!event.is_key_press());
        assert!(!event.is_key_release());
        assert!(event.is_key_repeat());
        assert!(!event.is_focus_gained());

        let event = Event::Mouse(MOUSE_CLICK);
        assert!(event.is_mouse());
        assert!(!event.is_key());

        #[cfg(feature = "bracketed-paste")]
        {
            let event = Event::Paste("".to_string());
            assert!(event.is_paste());
            assert!(!event.is_key());
        }
    }

    #[test]
    fn event_as() {
        let event = Event::FocusGained;
        assert_eq!(event.as_key_event(), None);

        let event = Event::Key(ESC_PRESSED);
        assert_eq!(event.as_key_event(), Some(ESC_PRESSED));
        assert_eq!(event.as_key_press_event(), Some(ESC_PRESSED));
        assert_eq!(event.as_key_release_event(), None);
        assert_eq!(event.as_key_repeat_event(), None);
        assert_eq!(event.as_resize_event(), None);

        let event = Event::Key(ESC_RELEASED);
        assert_eq!(event.as_key_event(), Some(ESC_RELEASED));
        assert_eq!(event.as_key_release_event(), Some(ESC_RELEASED));
        assert_eq!(event.as_key_press_event(), None);
        assert_eq!(event.as_key_repeat_event(), None);
        assert_eq!(event.as_resize_event(), None);

        let event = Event::Key(ESC_REPEAT);
        assert_eq!(event.as_key_event(), Some(ESC_REPEAT));
        assert_eq!(event.as_key_repeat_event(), Some(ESC_REPEAT));
        assert_eq!(event.as_key_press_event(), None);
        assert_eq!(event.as_key_release_event(), None);
        assert_eq!(event.as_resize_event(), None);

        let event = Event::Resize(1, 1);
        assert_eq!(event.as_resize_event(), Some((1, 1)));
        assert_eq!(event.as_key_event(), None);

        let event = Event::Mouse(MOUSE_CLICK);
        assert_eq!(event.as_mouse_event(), Some(MOUSE_CLICK));
        assert_eq!(event.as_key_event(), None);

        #[cfg(feature = "bracketed-paste")]
        {
            let event = Event::Paste("".to_string());
            assert_eq!(event.as_paste_event(), Some(""));
            assert_eq!(event.as_key_event(), None);
        }
    }
}
