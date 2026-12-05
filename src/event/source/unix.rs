#[cfg(feature = "use-dev-tty")]
pub(crate) mod tty;

#[cfg(not(feature = "use-dev-tty"))]
pub(crate) mod mio;

#[cfg(feature = "use-dev-tty")]
pub(crate) use self::tty::UnixInternalEventSource;

#[cfg(not(feature = "use-dev-tty"))]
pub(crate) use self::mio::UnixInternalEventSource;

use std::time::{Duration, Instant};

/// How long to poll: until the caller's timeout or the held sequence's escape deadline, whichever
/// comes first. `None` waits indefinitely.
fn wait_for(leftover: Option<Duration>, escape_deadline: Option<Instant>) -> Option<Duration> {
    let escape = escape_deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
    match (leftover, escape) {
        (Some(leftover), Some(escape)) => Some(leftover.min(escape)),
        (leftover, escape) => leftover.or(escape),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{
        io::Write,
        os::unix::net::UnixStream,
        thread,
        time::{Duration, Instant},
    };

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
                source.try_read(Some(Duration::ZERO), None).unwrap(),
                key(KeyCode::Char(c), KeyModifiers::NONE)
            );
        }
        assert_eq!(source.try_read(Some(Duration::ZERO), None).unwrap(), None);
    }

    const ESCAPE_TIMEOUT: Option<Duration> = Some(Duration::from_millis(50));

    #[test]
    fn a_stalled_sequence_expires_while_the_caller_waits() {
        let (mut source, mut terminal) = source();
        terminal.write_all(b"\x1B[").unwrap();
        let start = Instant::now();
        assert_eq!(
            source
                .try_read(Some(Duration::from_secs(5)), ESCAPE_TIMEOUT)
                .unwrap(),
            key(KeyCode::Char('['), KeyModifiers::ALT)
        );
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn input_waiting_to_be_read_completes_a_sequence_past_its_deadline() {
        let (mut source, mut terminal) = source();
        terminal.write_all(b"\x1B[").unwrap();
        assert_eq!(
            source
                .try_read(Some(Duration::ZERO), ESCAPE_TIMEOUT)
                .unwrap(),
            None
        );
        terminal.write_all(b"A").unwrap();
        // The caller was busy: the deadline passed while `A` waited to be read.
        thread::sleep(2 * ESCAPE_TIMEOUT.unwrap());
        assert_eq!(
            source
                .try_read(Some(Duration::ZERO), ESCAPE_TIMEOUT)
                .unwrap(),
            key(KeyCode::Up, KeyModifiers::NONE)
        );
    }
}
