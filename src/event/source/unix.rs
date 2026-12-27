#[cfg(feature = "use-dev-tty")]
pub(crate) mod tty;

#[cfg(not(feature = "use-dev-tty"))]
pub(crate) mod mio;

#[cfg(feature = "use-dev-tty")]
pub(crate) use self::tty::UnixInternalEventSource;

#[cfg(not(feature = "use-dev-tty"))]
pub(crate) use self::mio::UnixInternalEventSource;

#[cfg(test)]
mod tests {
    use std::{
        io::{self, Write},
        os::unix::net::UnixStream,
        time::Duration,
    };

    use super::*;
    use crate::{
        event::{
            Event, KeyCode, KeyEvent, KeyModifiers, internal::InternalEvent, source::EventSource,
        },
        terminal::sys::file_descriptor::FileDesc,
    };

    /// The input is ready before the read, so this only blocks if the source ignores it.
    #[test]
    fn try_read_accepts_the_longest_timeout() -> io::Result<()> {
        let (input, mut terminal) = UnixStream::pair()?;
        let mut source =
            UnixInternalEventSource::from_file_descriptor(FileDesc::Owned(input.into()))?;

        terminal.write_all(b"x")?;
        let event = source.try_read(Some(Duration::MAX))?;

        let expected = Event::Key(KeyCode::Char('x').into());
        assert_eq!(event, Some(InternalEvent::Event(expected)));
        Ok(())
    }

    /// Long enough for input that's already waiting. A missing event fails the test, not hangs it.
    const TIMEOUT: Option<Duration> = Some(Duration::from_secs(1));

    const ESC: KeyEvent = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
    const ALT_ESC: KeyEvent = KeyEvent::new(KeyCode::Esc, KeyModifiers::ALT);
    const ALT_UP: KeyEvent = KeyEvent::new(KeyCode::Up, KeyModifiers::ALT);
    const X: KeyEvent = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE);

    #[test]
    fn three_escapes_in_one_read_are_two_keys() -> io::Result<()> {
        let (input, mut terminal) = UnixStream::pair()?;
        let mut source =
            UnixInternalEventSource::from_file_descriptor(FileDesc::Owned(input.into()))?;

        terminal.write_all(b"\x1B\x1B\x1B")?;
        let first = source.try_read(TIMEOUT)?;
        let second = source.try_read(TIMEOUT)?;

        assert_eq!(first, Some(InternalEvent::Event(ALT_ESC.into())));
        assert_eq!(second, Some(InternalEvent::Event(ESC.into())));
        Ok(())
    }

    #[test]
    fn key_after_alt_esc_is_kept() -> io::Result<()> {
        let (input, mut terminal) = UnixStream::pair()?;
        let mut source =
            UnixInternalEventSource::from_file_descriptor(FileDesc::Owned(input.into()))?;

        terminal.write_all(b"\x1B\x1Bx")?;
        let first = source.try_read(TIMEOUT)?;
        let second = source.try_read(TIMEOUT)?;

        assert_eq!(first, Some(InternalEvent::Event(ALT_ESC.into())));
        assert_eq!(second, Some(InternalEvent::Event(X.into())));
        Ok(())
    }

    #[test]
    fn alt_up_with_escape_prefix_is_one_key() -> io::Result<()> {
        let (input, mut terminal) = UnixStream::pair()?;
        let mut source =
            UnixInternalEventSource::from_file_descriptor(FileDesc::Owned(input.into()))?;

        terminal.write_all(b"\x1B\x1B[A")?;
        let event = source.try_read(TIMEOUT)?;

        assert_eq!(event, Some(InternalEvent::Event(ALT_UP.into())));
        Ok(())
    }
}
