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

pub(crate) struct UnixInternalEventSource {
    poll: Poll,
    events: Events,
    // Tokens from the last poll that no read has handled yet. Returning one event ends
    // a read, and mio reports each readiness edge once, so the rest wait here.
    pending: VecDeque<Token>,
    parser: Parser,
    tty_buffer: [u8; TTY_BUFFER_SIZE],
    tty_fd: FileDesc<'static>,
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
            events: Events::with_capacity(3),
            pending: VecDeque::with_capacity(3),
            parser: Parser::default(),
            tty_buffer: [0u8; TTY_BUFFER_SIZE],
            tty_fd: input_fd,
            signals,
            #[cfg(feature = "event-stream")]
            waker,
        })
    }
}

impl EventSource for UnixInternalEventSource {
    fn try_read(&mut self, timeout: Option<Duration>) -> io::Result<Option<InternalEvent>> {
        if let Some(event) = self.parser.next() {
            return Ok(Some(event));
        }

        let timeout = PollTimeout::new(timeout);

        loop {
            if self.pending.is_empty() {
                if let Err(e) = self.poll.poll(&mut self.events, timeout.leftover()) {
                    // Mio will throw an interrupted error in case of cursor position retrieval.
                    // We need to retry until it succeeds. Previous versions of Mio (< 0.7)
                    // would automatically retry the poll call if it was interrupted (if EINTR
                    // was returned). https://docs.rs/mio/0.7.0/mio/struct.Poll.html#notes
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

                self.pending.extend(self.events.iter().map(|x| x.token()));
            }

            while let Some(token) = self.pending.pop_front() {
                match token {
                    TTY_TOKEN => {
                        loop {
                            match self.tty_fd.read(&mut self.tty_buffer) {
                                Ok(read_count) => {
                                    if read_count > 0 {
                                        self.parser.advance(
                                            &self.tty_buffer[..read_count],
                                            read_count == TTY_BUFFER_SIZE,
                                        );
                                    }
                                }
                                Err(e) => {
                                    // No more data to read at the moment. We will receive another
                                    // event
                                    if e.kind() == io::ErrorKind::WouldBlock {
                                        break;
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

#[cfg(all(test, feature = "event-stream"))]
mod readiness_tests {
    use std::{
        io::{self, Write},
        os::{fd::OwnedFd, unix::net::UnixStream},
        time::Duration,
    };

    use super::UnixInternalEventSource;
    use crate::{
        event::{Event, KeyCode, internal::InternalEvent, source::EventSource},
        terminal::sys::file_descriptor::FileDesc,
    };

    /// One poll can report input and a wake together. Returning the first must not drop
    /// the second: mio reports each edge once, so polling again would not see it.
    #[test]
    fn a_read_keeps_the_rest_of_the_readiness_batch() {
        let (mut terminal, input) = UnixStream::pair().unwrap();
        // A read past the input must report WouldBlock, never block the test.
        input.set_nonblocking(true).unwrap();
        let input = FileDesc::Owned(OwnedFd::from(input));
        let mut source = UnixInternalEventSource::from_file_descriptor(input).unwrap();
        terminal.write_all(b"a").unwrap();
        source.waker().wake().unwrap();

        let (mut key, mut woken) = (false, false);
        for _ in 0..2 {
            match source.try_read(Some(Duration::ZERO)) {
                Ok(Some(InternalEvent::Event(Event::Key(event))))
                    if event.code == KeyCode::Char('a') =>
                {
                    key = true
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => woken = true,
                other => panic!("expected the key and the wake, got {other:?}"),
            }
        }
        assert!(key && woken);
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
