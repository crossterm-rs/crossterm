use std::{collections::VecDeque, io, time::Duration};

use mio::{Events, Interest, Poll, Token, unix::SourceFd};
use signal_hook_mio::v1_0::Signals;

#[cfg(feature = "event-stream")]
use crate::event::sys::Waker;
use crate::event::{
    Event, internal::InternalEvent, source::EventSource, sys::unix::parse::parse_event,
    timeout::PollTimeout,
};
use crate::terminal::sys::file_descriptor::{FileDesc, tty_fd};

// Tokens to identify file descriptor
const TTY_TOKEN: Token = Token(0);
const SIGNAL_TOKEN: Token = Token(1);
#[cfg(feature = "event-stream")]
const WAKE_TOKEN: Token = Token(2);

// I (@zrzka) wasn't able to read more than 1_022 bytes when testing
// reading on macOS/Linux -> we don't need bigger buffer and 1k of bytes
// is enough.
const TTY_BUFFER_SIZE: usize = 1_024;

// One readiness event for each registered source.
const EVENTS_CAPACITY: usize = 3;

pub(crate) struct UnixInternalEventSource {
    poll: Poll,
    events: Events,
    parser: Parser,
    tty_buffer: [u8; TTY_BUFFER_SIZE],
    tty_fd: FileDesc<'static>,
    /// A read filled the buffer and left input in the tty, which no
    /// readiness event will announce (mio is edge-triggered): the next call
    /// reads on before polling.
    tty_pending: bool,
    signals: Signals,
    #[cfg(feature = "event-stream")]
    waker: Waker,
}

impl UnixInternalEventSource {
    pub fn new() -> io::Result<Self> {
        UnixInternalEventSource::from_file_descriptor(tty_fd()?)
    }

    pub(crate) fn from_file_descriptor(input_fd: FileDesc<'static>) -> io::Result<Self> {
        let poll = Poll::new()?;
        let registry = poll.registry();

        let tty_raw_fd = input_fd.raw_fd();
        let mut tty_ev = SourceFd(&tty_raw_fd);
        registry.register(&mut tty_ev, TTY_TOKEN, Interest::READABLE)?;

        let mut signals = Signals::new([signal_hook::consts::SIGWINCH])?;
        registry.register(&mut signals, SIGNAL_TOKEN, Interest::READABLE)?;

        #[cfg(feature = "event-stream")]
        let waker = Waker::new(registry, WAKE_TOKEN)?;

        Ok(UnixInternalEventSource {
            poll,
            events: Events::with_capacity(EVENTS_CAPACITY),
            parser: Parser::default(),
            tty_buffer: [0u8; TTY_BUFFER_SIZE],
            tty_fd: input_fd,
            tty_pending: false,
            signals,
            #[cfg(feature = "event-stream")]
            waker,
        })
    }
}

impl UnixInternalEventSource {
    /// Reads the tty into the parser until it completes an event, which is
    /// returned, or there is nothing more to read now. A read that fills
    /// the buffer and leaves input behind stops there, so a caller hands
    /// back what was parsed before reading on.
    fn read_tty(&mut self) -> io::Result<Option<InternalEvent>> {
        loop {
            match self.tty_fd.read(&mut self.tty_buffer) {
                Ok(read_count) => {
                    if read_count > 0 {
                        self.parser.advance(
                            &self.tty_buffer[..read_count],
                            read_count == TTY_BUFFER_SIZE,
                        );
                    }
                    self.tty_pending =
                        read_count == TTY_BUFFER_SIZE && self.tty_fd.bytes_to_read()? > 0;
                }
                Err(e) => {
                    // No more data to read at the moment. We will receive another
                    // event
                    if e.kind() == io::ErrorKind::WouldBlock {
                        self.tty_pending = false;
                        return Ok(None);
                    }
                    // once more data is available to read.
                    else if e.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                }
            };

            if let Some(event) = self.parser.next() {
                return Ok(Some(event));
            }
            if self.tty_pending {
                return Ok(None);
            }
        }
    }
}

impl EventSource for UnixInternalEventSource {
    fn try_read(&mut self, timeout: Option<Duration>) -> io::Result<Option<InternalEvent>> {
        if let Some(event) = self.parser.next() {
            return Ok(Some(event));
        }

        let timeout = PollTimeout::new(timeout);

        loop {
            if self.tty_pending {
                if let Some(event) = self.read_tty()? {
                    return Ok(Some(event));
                }
                if timeout.elapsed() {
                    return Ok(None);
                }
                continue;
            }

            if let Err(e) = self.poll.poll(&mut self.events, timeout.leftover()) {
                // Mio will throw an interrupted error in case of cursor position retrieval. We need
                // to retry until it succeeds. Previous versions of Mio (< 0.7)
                // would automatically retry the poll call if it was interrupted (if EINTR was
                // returned). https://docs.rs/mio/0.7.0/mio/struct.Poll.html#notes
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                } else {
                    return Err(e);
                }
            };

            if self.events.is_empty() {
                // No readiness events = timeout
                return Ok(None);
            }

            // Taken out first, as reading the tty borrows all of `self`.
            let mut tokens = [None; EVENTS_CAPACITY];
            for (slot, event) in tokens.iter_mut().zip(self.events.iter()) {
                *slot = Some(event.token());
            }
            for token in tokens.into_iter().flatten() {
                match token {
                    TTY_TOKEN => {
                        if let Some(event) = self.read_tty()? {
                            return Ok(Some(event));
                        }
                    }
                    SIGNAL_TOKEN => {
                        if self.signals.pending().next() == Some(signal_hook::consts::SIGWINCH) {
                            let new_size = crate::terminal::size()?;
                            return Ok(Some(InternalEvent::Event(Event::Resize(
                                new_size.0, new_size.1,
                            ))));
                        }
                    }
                    #[cfg(feature = "event-stream")]
                    WAKE_TOKEN => {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::Interrupted,
                            "Poll operation was woken up by `Waker::wake`",
                        ));
                    }
                    _ => unreachable!("Synchronize Evented handle registration & token handling"),
                }
            }

            // Processing above can take some time, check if timeout expired
            if timeout.elapsed() {
                return Ok(None);
            }
        }
    }

    #[cfg(feature = "event-stream")]
    fn waker(&self) -> Waker {
        self.waker.clone()
    }
}

//
// Following `Parser` structure exists for two reasons:
//
//  * mimic anes Parser interface
//  * move the advancing, parsing, ... stuff out of the `try_read` method
//
#[derive(Debug)]
struct Parser {
    buffer: Vec<u8>,
    internal_events: VecDeque<InternalEvent>,
}

impl Default for Parser {
    fn default() -> Self {
        Parser {
            // This buffer is used for -> 1 <- ANSI escape sequence. Are we
            // aware of any ANSI escape sequence that is bigger? Can we make
            // it smaller?
            //
            // Probably not worth spending more time on this as "there's a plan"
            // to use the anes crate parser.
            buffer: Vec::with_capacity(256),
            // TTY_BUFFER_SIZE is 1_024 bytes. How many ANSI escape sequences can
            // fit? What is an average sequence length? Let's guess here
            // and say that the average ANSI escape sequence length is 8 bytes. Thus
            // the buffer size should be 1024/8=128 to avoid additional allocations
            // when processing large amounts of data.
            //
            // There's no need to make it bigger, because when you look at the `try_read`
            // method implementation, all events are consumed before the next TTY_BUFFER
            // is processed -> events pushed.
            internal_events: VecDeque::with_capacity(128),
        }
    }
}

impl Parser {
    fn advance(&mut self, buffer: &[u8], more: bool) {
        for (idx, byte) in buffer.iter().enumerate() {
            let next = buffer.get(idx + 1);
            let mut more = next.is_some() || more;

            self.buffer.push(*byte);

            // After ESC ESC, only `[` or `O` can continue the same key, such as Alt+Up. Any other
            // byte is the next key.
            if self.buffer == b"\x1B\x1B" {
                more = next.map_or(more, |next| matches!(next, b'[' | b'O'));
            }

            match parse_event(&self.buffer, more) {
                Ok(Some(ie)) => {
                    self.internal_events.push_back(ie);
                    self.buffer.clear();
                }
                Ok(None) => {
                    // Event can't be parsed, because we don't have enough bytes for
                    // the current sequence. Keep the buffer and process next bytes.
                }
                Err(_) => {
                    // Event can't be parsed (not enough parameters, parameter is not a number,
                    // ...). Clear the buffer and continue with another
                    // sequence.
                    self.buffer.clear();
                }
            }
        }
    }
}

impl Iterator for Parser {
    type Item = InternalEvent;

    fn next(&mut self) -> Option<Self::Item> {
        self.internal_events.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use std::{io::Write, os::unix::net::UnixStream, time::Duration};

    use super::*;

    /// A source reading what is written to the returned stream.
    fn source() -> (UnixInternalEventSource, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let source =
            UnixInternalEventSource::from_file_descriptor(FileDesc::Owned(ours.into())).unwrap();
        (source, theirs)
    }

    /// Every event of a burst longer than one read arrives, with no more
    /// input to announce the rest.
    #[test]
    fn a_burst_longer_than_one_read_all_arrives() {
        let (mut source, mut input) = source();
        let burst = TTY_BUFFER_SIZE * 2 + TTY_BUFFER_SIZE / 2;
        input.write_all(&vec![b'a'; burst]).unwrap();
        let mut events = 0;
        while let Some(event) = source.try_read(Some(Duration::from_millis(100))).unwrap() {
            assert!(matches!(event, InternalEvent::Event(Event::Key(_))));
            events += 1;
        }
        assert_eq!(events, burst);
    }

    /// The first event comes back after one read, not after the whole
    /// burst is parsed, so sustained input neither delays events nor grows
    /// the queue without bound.
    #[test]
    fn a_burst_is_handed_back_one_read_at_a_time() {
        let (mut source, mut input) = source();
        input.write_all(&vec![b'a'; TTY_BUFFER_SIZE * 4]).unwrap();
        let first = source.try_read(Some(Duration::from_millis(100))).unwrap();
        assert!(first.is_some());
        assert!(source.parser.internal_events.len() < TTY_BUFFER_SIZE);
        assert!(source.tty_pending);
    }

    /// A burst of exactly the buffer's size leaves nothing to read, and the
    /// next call does not block on the tty.
    #[test]
    fn a_burst_of_exactly_one_buffer_does_not_block() {
        let (mut source, mut input) = source();
        input.write_all(&[b'a'; TTY_BUFFER_SIZE]).unwrap();
        let mut events = 0;
        while source
            .try_read(Some(Duration::from_millis(100)))
            .unwrap()
            .is_some()
        {
            events += 1;
        }
        assert_eq!(events, TTY_BUFFER_SIZE);
        assert!(!source.tty_pending);
    }

    /// A timeout still expires while input keeps arriving that completes
    /// no event: here a bracketed paste that has not ended.
    #[cfg(feature = "bracketed-paste")]
    #[test]
    fn the_timeout_expires_under_sustained_input() {
        use std::{thread, time::Instant};

        const TIMEOUT: Duration = Duration::from_millis(50);
        // Long enough past the timeout that a read keeping on with the
        // input, rather than checking the time, is told apart.
        const INPUT_FOR: Duration = Duration::from_secs(2);

        let (mut source, mut input) = source();
        input.write_all(b"\x1b[200~").unwrap();
        let writer = thread::spawn(move || {
            let start = Instant::now();
            let mut read_on = true;
            while read_on && start.elapsed() < INPUT_FOR {
                read_on = input.write_all(&[b'a'; TTY_BUFFER_SIZE * 4]).is_ok();
            }
            // A source still reading is given the paste's end, so that one
            // ignoring the timeout returns late rather than blocking on a
            // read for the rest of it.
            if read_on {
                input.write_all(b"\x1b[201~").unwrap();
            }
            // Handed back open: at end of file a read returns nothing
            // forever, and the source would spin on it.
            input
        });

        let start = Instant::now();
        let event = source.try_read(Some(TIMEOUT)).unwrap();
        let took = start.elapsed();
        drop(source);
        drop(writer.join().unwrap());

        assert!(event.is_none());
        assert!(took < INPUT_FOR / 2, "try_read took {took:?}");
    }
}
