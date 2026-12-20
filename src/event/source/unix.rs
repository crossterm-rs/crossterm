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
        event::{Event, KeyCode, internal::InternalEvent, source::EventSource},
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
}
