//! DEC private modes, named by the commands that set them.

#[cfg(feature = "events")]
use crate::event;
#[cfg(all(unix, feature = "events"))]
use crate::event::internal::InternalEvent;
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

/// A mode's state, as the terminal reports it to [`QueryDecMode`].
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DecModeStatus {
    /// The terminal doesn't know the mode; setting it does nothing.
    NotRecognized,
    /// The mode is on.
    Set,
    /// The mode is off, and can be turned on.
    Reset,
    /// The mode is always on; resetting it does nothing.
    PermanentlySet,
    /// The mode is always off; setting it does nothing.
    PermanentlyReset,
}

impl DecModeStatus {
    /// Whether the mode can be on: [`Set`](Self::Set), [`Reset`](Self::Reset) or
    /// [`PermanentlySet`](Self::PermanentlySet). Ask this before enabling a feature.
    pub fn is_supported(self) -> bool {
        matches!(self, Self::Set | Self::Reset | Self::PermanentlySet)
    }

    /// Whether the mode is on now.
    pub fn is_set(self) -> bool {
        matches!(self, Self::Set | Self::PermanentlySet)
    }
}

/// Asks the terminal for a DEC private mode's state (DECRQM, `CSI ? mode $ p`).
///
/// Use it to check that the terminal supports a mode before relying on it, instead of guessing
/// from `TERM`. The response is `None` when the terminal doesn't implement DECRQM; that costs no
/// timeout, since the batch ends at the DA1 reply every terminal sends.
///
/// ```no_run
/// use crossterm::event::EnableInBandResize;
/// use crossterm::query::QueryBatch;
/// use crossterm::terminal::QueryDecMode;
///
/// let mut batch = QueryBatch::new();
/// let resize = batch.add(QueryDecMode::of(EnableInBandResize));
/// let results = batch.execute()?;
/// if results.get(&resize)?.is_some_and(|status| status.is_supported()) {
///     crossterm::execute!(std::io::stdout(), EnableInBandResize)?;
/// }
/// # std::io::Result::Ok(())
/// ```
#[cfg(all(unix, feature = "events"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QueryDecMode(u16);

#[cfg(all(unix, feature = "events"))]
impl QueryDecMode {
    /// Asks about the mode `command` sets.
    pub fn of<C: DecModeCommand>(_command: C) -> Self {
        QueryDecMode(C::MODE)
    }

    /// Asks about a mode by number. Meant for modes crossterm has no command of their own for:
    /// one of the five [`EnableMouseCapture`] sets (1006 for the SGR encoding crossterm reads,
    /// 1003 for motion reports), or a mode crossterm doesn't toggle at all. Use [`of`](Self::of)
    /// for the rest, so a mode has one name.
    ///
    /// [`EnableMouseCapture`]: crate::event::EnableMouseCapture
    pub const fn number(mode: u16) -> Self {
        QueryDecMode(mode)
    }
}

#[cfg(all(unix, feature = "events"))]
#[allow(private_interfaces)]
impl crate::query::TerminalQuery for QueryDecMode {
    type Response = Option<DecModeStatus>;

    fn query_bytes(&self) -> Vec<u8> {
        format!("\x1B[?{}$p", self.0).into_bytes()
    }

    fn matches(&self, event: &InternalEvent) -> bool {
        matches!(event, InternalEvent::DecModeReport(mode, _) if *mode == self.0)
    }

    fn extract(&self, event: Option<InternalEvent>) -> std::io::Result<Option<DecModeStatus>> {
        Ok(match event {
            Some(InternalEvent::DecModeReport(_, status)) => Some(status),
            _ => None,
        })
    }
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

    #[cfg(all(unix, feature = "events"))]
    #[test]
    fn query_asks_for_the_mode_and_takes_only_its_report() {
        use crate::query::TerminalQuery;

        let query = QueryDecMode::of(terminal::BeginSynchronizedUpdate);
        assert_eq!(query, QueryDecMode::number(2026));
        assert_eq!(query.query_bytes(), b"\x1B[?2026$p");

        let report = |mode| InternalEvent::DecModeReport(mode, DecModeStatus::Reset);
        assert!(query.matches(&report(2026)));
        assert!(!query.matches(&report(2027)));
        assert_eq!(
            query.extract(Some(report(2026))).unwrap(),
            Some(DecModeStatus::Reset)
        );
        assert_eq!(query.extract(None).unwrap(), None);
    }
}
