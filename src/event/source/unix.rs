#[cfg(feature = "use-dev-tty")]
pub(crate) mod tty;

#[cfg(not(feature = "use-dev-tty"))]
pub(crate) mod mio;

#[cfg(feature = "use-dev-tty")]
pub(crate) use self::tty::UnixInternalEventSource;

#[cfg(not(feature = "use-dev-tty"))]
pub(crate) use self::mio::UnixInternalEventSource;

#[cfg(test)]
pub(crate) mod tests {
    use std::{io::Write, os::unix::net::UnixStream, time::Duration};

    use super::UnixInternalEventSource;
    use crate::event::{
        Event, KeyCode, KeyEvent, KeyModifiers, internal::InternalEvent, source::EventSource,
    };
    use crate::terminal::sys::file_descriptor::FileDesc;

    /// An event source reading from a socket instead of the terminal, and the socket's other
    /// end, to write input to.
    pub(crate) fn source() -> (UnixInternalEventSource, UnixStream) {
        let (input, terminal) = UnixStream::pair().unwrap();
        input.set_nonblocking(true).unwrap();
        let source = UnixInternalEventSource::from_file_descriptor(FileDesc::Owned(input.into()));
        (source.unwrap(), terminal)
    }

    pub(crate) fn key(code: KeyCode, modifiers: KeyModifiers) -> Option<InternalEvent> {
        Some(InternalEvent::Event(Event::Key(KeyEvent::new(
            code, modifiers,
        ))))
    }

    #[test]
    fn a_zero_timeout_reads_pending_input() {
        let (mut source, mut terminal) = source();
        terminal.write_all(b"ab").unwrap();
        for c in ['a', 'b'] {
            assert_eq!(
                source.try_read(Some(Duration::ZERO)).unwrap(),
                key(KeyCode::Char(c), KeyModifiers::NONE)
            );
        }
        assert_eq!(source.try_read(Some(Duration::ZERO)).unwrap(), None);
    }
}
