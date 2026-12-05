//! DEC private modes, named by the commands that set them.

#[cfg(feature = "events")]
use crate::event;
use crate::{Command, cursor, terminal};

/// A command that turns on one DEC private mode (`CSI ? mode h`).
///
/// Lets code name a mode by the command that sets it instead of by number. Implemented by:
///
/// | command | mode |
/// | --- | --- |
/// | [`EnableLineWrap`] | 7 |
/// | [`EnableBlinking`] | 12 |
/// | [`Show`] | 25 |
/// | [`EnableFocusChange`] | 1004 |
/// | [`EnableAlternateScrollMode`] | 1007 |
/// | [`EnablePixelMouse`] | 1016 |
/// | [`EnterAlternateScreen`] | 1049 |
/// | [`EnableBracketedPaste`] | 2004 |
/// | [`BeginSynchronizedUpdate`] | 2026 |
/// | [`EnableGraphemeClustering`] | 2027 |
/// | [`EnableInBandResize`] | 2048 |
///
/// Not by [`EnableMouseCapture`], which sets five modes (1000, 1002, 1003, 1015 and 1006) and so
/// has no single one to name.
///
/// [`EnableLineWrap`]: terminal::EnableLineWrap
/// [`EnableBlinking`]: cursor::EnableBlinking
/// [`Show`]: cursor::Show
/// [`EnableFocusChange`]: crate::event::EnableFocusChange
/// [`EnableAlternateScrollMode`]: terminal::EnableAlternateScrollMode
/// [`EnablePixelMouse`]: crate::event::EnablePixelMouse
/// [`EnterAlternateScreen`]: terminal::EnterAlternateScreen
/// [`EnableBracketedPaste`]: crate::event::EnableBracketedPaste
/// [`BeginSynchronizedUpdate`]: terminal::BeginSynchronizedUpdate
/// [`EnableGraphemeClustering`]: terminal::EnableGraphemeClustering
/// [`EnableInBandResize`]: crate::event::EnableInBandResize
/// [`EnableMouseCapture`]: crate::event::EnableMouseCapture
pub trait DecModeCommand: Command {
    /// The mode's number.
    const MODE: u16;
}

macro_rules! dec_mode_commands {
    ($($(#[$attr:meta])* $command:ty => $mode:literal,)*) => {
        $($(#[$attr])* impl DecModeCommand for $command {
            const MODE: u16 = $mode;
        })*
    };
}

dec_mode_commands! {
    terminal::EnableLineWrap => 7,
    cursor::EnableBlinking => 12,
    cursor::Show => 25,
    #[cfg(feature = "events")]
    event::EnableFocusChange => 1004,
    terminal::EnableAlternateScrollMode => 1007,
    #[cfg(feature = "events")]
    event::EnablePixelMouse => 1016,
    terminal::EnterAlternateScreen => 1049,
    #[cfg(feature = "bracketed-paste")]
    event::EnableBracketedPaste => 2004,
    terminal::BeginSynchronizedUpdate => 2026,
    terminal::EnableGraphemeClustering => 2027,
    #[cfg(feature = "events")]
    event::EnableInBandResize => 2048,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_set_their_mode() {
        fn written<C: DecModeCommand>(command: C) -> (String, u16) {
            let mut ansi = String::new();
            command.write_ansi(&mut ansi).unwrap();
            (ansi, C::MODE)
        }
        for (ansi, mode) in [
            written(terminal::EnableLineWrap),
            written(cursor::EnableBlinking),
            written(cursor::Show),
            written(terminal::EnableAlternateScrollMode),
            written(terminal::EnterAlternateScreen),
            written(terminal::BeginSynchronizedUpdate),
            written(terminal::EnableGraphemeClustering),
            #[cfg(feature = "events")]
            written(event::EnableFocusChange),
            #[cfg(feature = "events")]
            written(event::EnablePixelMouse),
            #[cfg(feature = "events")]
            written(event::EnableInBandResize),
            #[cfg(feature = "bracketed-paste")]
            written(event::EnableBracketedPaste),
        ] {
            assert_eq!(ansi, format!("\x1B[?{mode}h"));
        }
    }
}
