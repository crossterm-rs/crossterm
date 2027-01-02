use std::{collections::VecDeque, io, os::unix::net::UnixStream, time::Duration};

use rustix::fd::{AsFd, AsRawFd};

use signal_hook::low_level::pipe;

use crate::event::Event;
use crate::event::timeout::PollTimeout;
use filedescriptor::{POLLERR, POLLHUP, POLLIN, poll, pollfd};

#[cfg(feature = "event-stream")]
use crate::event::sys::Waker;
use crate::event::{internal::InternalEvent, source::EventSource, sys::unix::parse::parse_event};
use crate::terminal::sys::file_descriptor::{FileDesc, tty_fd};

/// Holds a prototypical Waker and a receiver we can wait on when doing select().
#[cfg(feature = "event-stream")]
struct WakePipe {
    receiver: UnixStream,
    waker: Waker,
}

#[cfg(feature = "event-stream")]
impl WakePipe {
    fn new() -> io::Result<Self> {
        let (receiver, sender) = nonblocking_unix_pair()?;
        Ok(WakePipe {
            receiver,
            waker: Waker::new(sender),
        })
    }
}

// I (@zrzka) wasn't able to read more than 1_022 bytes when testing
// reading on macOS/Linux -> we don't need bigger buffer and 1k of bytes
// is enough.
const TTY_BUFFER_SIZE: usize = 1_024;

pub(crate) struct UnixInternalEventSource {
    parser: Parser,
    tty_buffer: [u8; TTY_BUFFER_SIZE],
    tty: FileDesc<'static>,
    winch_signal_receiver: UnixStream,
    #[cfg(feature = "event-stream")]
    wake_pipe: WakePipe,
}

fn nonblocking_unix_pair() -> io::Result<(UnixStream, UnixStream)> {
    let (receiver, sender) = UnixStream::pair()?;
    receiver.set_nonblocking(true)?;
    sender.set_nonblocking(true)?;
    Ok((receiver, sender))
}

impl UnixInternalEventSource {
    pub fn new() -> io::Result<Self> {
        UnixInternalEventSource::from_file_descriptor(tty_fd()?)
    }

    pub(crate) fn from_file_descriptor(input_fd: FileDesc<'static>) -> io::Result<Self> {
        Ok(UnixInternalEventSource {
            parser: Parser::default(),
            tty_buffer: [0u8; TTY_BUFFER_SIZE],
            tty: input_fd,
            winch_signal_receiver: {
                let (receiver, sender) = nonblocking_unix_pair()?;
                // Unregistering is unnecessary because EventSource is a singleton
                pipe::register(rustix::process::Signal::WINCH.as_raw(), sender)?;
                receiver
            },
            #[cfg(feature = "event-stream")]
            wake_pipe: WakePipe::new()?,
        })
    }
}

/// read_complete reads from a non-blocking file descriptor
/// until the buffer is full or it would block.
///
/// Similar to `std::io::Read::read_to_end`, except this function
/// only fills the given buffer and does not read beyond that.
///
/// Returns `None` when the read would block and `Some(0)` at end of file. The
/// two are distinct because a descriptor at EOF stays readable forever.
fn read_complete(fd: &FileDesc, buf: &mut [u8]) -> io::Result<Option<usize>> {
    loop {
        match fd.read(buf) {
            Ok(x) => return Ok(Some(x)),
            Err(e) => match e.kind() {
                io::ErrorKind::WouldBlock => return Ok(None),
                io::ErrorKind::Interrupted => continue,
                _ => return Err(e),
            },
        }
    }
}

#[cfg(target_os = "macos")]
fn macos_stdin_hung_up(fd: &FileDesc<'_>) -> io::Result<bool> {
    use mio::{Events, Interest, Poll, Token, unix::SourceFd};

    // Darwin select reports both VEOF and hangup as readable. Keep using select
    // for the owned /dev/tty fallback, which kqueue cannot monitor reliably.
    let FileDesc::Borrowed(stdin) = fd else {
        return Ok(false);
    };
    let mut poll = Poll::new()?;
    poll.registry().register(
        &mut SourceFd(&stdin.as_raw_fd()),
        Token(0),
        Interest::READABLE,
    )?;
    let mut events = Events::with_capacity(1);
    poll.poll(&mut events, Some(Duration::ZERO))?;
    Ok(events.iter().any(|event| event.is_read_closed()))
}

impl EventSource for UnixInternalEventSource {
    fn try_read(&mut self, timeout: Option<Duration>) -> io::Result<Option<InternalEvent>> {
        let timeout = PollTimeout::new(timeout);

        fn make_pollfd<F: AsRawFd>(fd: &F) -> pollfd {
            pollfd {
                fd: fd.as_raw_fd(),
                events: POLLIN,
                revents: 0,
            }
        }

        #[cfg(not(feature = "event-stream"))]
        let mut fds = [
            make_pollfd(&self.tty),
            make_pollfd(&self.winch_signal_receiver),
        ];

        #[cfg(feature = "event-stream")]
        let mut fds = [
            make_pollfd(&self.tty),
            make_pollfd(&self.winch_signal_receiver),
            make_pollfd(&self.wake_pipe.receiver),
        ];

        while timeout.leftover().is_none_or(|t| !t.is_zero()) {
            // check if there are buffered events from the last read
            if let Some(event) = self.parser.next() {
                return Ok(Some(event));
            }
            match poll(&mut fds, timeout.leftover()) {
                Err(filedescriptor::Error::Poll(e)) | Err(filedescriptor::Error::Io(e)) => {
                    match e.kind() {
                        // retry on EINTR
                        io::ErrorKind::Interrupted => continue,
                        _ => return Err(e),
                    }
                }
                Err(e) => {
                    return Err(std::io::Error::other(format!(
                        "got unexpected error while polling: {e:?}"
                    )));
                }
                Ok(_) => (),
            };
            let closed = fds[0].revents & (POLLERR | POLLHUP) != 0;
            if fds[0].revents & POLLIN != 0 {
                loop {
                    let read = read_complete(&self.tty, &mut self.tty_buffer);
                    #[cfg(target_os = "linux")]
                    let read = read.map_err(|error| {
                        super::hangup::input_error(&self.tty, error, fds[0].revents & POLLHUP != 0)
                    });
                    match read? {
                        Some(0) => {
                            let eof = closed || !rustix::termios::isatty(&self.tty);
                            #[cfg(target_os = "macos")]
                            let eof = eof || macos_stdin_hung_up(&self.tty)?;
                            if eof {
                                #[cfg(target_os = "linux")]
                                return Err(super::hangup::closed_input(&self.tty));
                                #[cfg(not(target_os = "linux"))]
                                return Err(io::ErrorKind::UnexpectedEof.into());
                            }
                            break;
                        }
                        Some(read_count) => {
                            self.parser.advance(
                                &self.tty_buffer[..read_count],
                                read_count == TTY_BUFFER_SIZE,
                            );
                            if let Some(event) = self.parser.next() {
                                return Ok(Some(event));
                            }
                            if !closed {
                                break;
                            }
                        }
                        None => break,
                    }
                }
            }
            if closed {
                #[cfg(target_os = "linux")]
                return Err(super::hangup::closed_input(&self.tty));
                #[cfg(not(target_os = "linux"))]
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            if fds[1].revents & POLLIN != 0 {
                let fd = FileDesc::Borrowed(self.winch_signal_receiver.as_fd());
                // drain the pipe
                while read_complete(&fd, &mut [0; 1024])?.is_some_and(|n| n != 0) {}
                let new_size = crate::terminal::size()?;
                return Ok(Some(InternalEvent::Event(Event::Resize(
                    new_size.0, new_size.1,
                ))));
            }

            #[cfg(feature = "event-stream")]
            if fds[2].revents & POLLIN != 0 {
                let fd = FileDesc::Borrowed(self.wake_pipe.receiver.as_fd());
                // drain the pipe
                while read_complete(&fd, &mut [0; 1024])?.is_some_and(|n| n != 0) {}

                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "Poll operation was woken up by `Waker::wake`",
                ));
            }
        }
        Ok(None)
    }

    #[cfg(feature = "event-stream")]
    fn waker(&self) -> Waker {
        self.wake_pipe.waker.clone()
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
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn try_read_returns_error_when_tty_is_at_eof() {
        let (sender, receiver) = UnixStream::pair().unwrap();
        drop(sender); // the fd is now permanently readable, with `read` returning 0

        let fd = FileDesc::Owned(receiver.into());

        let mut source = UnixInternalEventSource::from_file_descriptor(fd).unwrap();

        let timeout = Duration::from_millis(500);
        let start = Instant::now();
        let result = source.try_read(Some(timeout));

        let error = result.expect_err("EOF must surface as an error, not as a poll timeout");
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        assert!(
            start.elapsed() < timeout,
            "EOF must be detected without spinning until the timeout"
        );
    }

    #[test]
    fn partial_input_returns_to_poll_without_blocking() {
        use std::io::Write;

        let (mut sender, receiver) = UnixStream::pair().unwrap();
        receiver
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        sender.write_all(b"\x1b[").unwrap();
        let fd = FileDesc::Owned(receiver.into());
        let mut source = UnixInternalEventSource::from_file_descriptor(fd).unwrap();

        let start = Instant::now();
        let result = source.try_read(Some(Duration::from_millis(20))).unwrap();
        assert_eq!(result, None);
        assert!(
            start.elapsed() < Duration::from_millis(500),
            "partial input must return to poll instead of blocking in a second read"
        );
    }

    #[cfg(feature = "bracketed-paste")]
    #[test]
    fn closed_tty_drains_queued_paste_before_eof() {
        use std::io::Write;

        let (mut sender, receiver) = UnixStream::pair().unwrap();
        let mut input = Vec::from(&b"\x1b[200~"[..]);
        input.extend_from_slice(&[b'a'; 1_500]);
        input.extend_from_slice(b"\x1b[201~");
        sender.write_all(&input).unwrap();
        drop(sender);

        let fd = FileDesc::Owned(receiver.into());
        let mut source = UnixInternalEventSource::from_file_descriptor(fd).unwrap();
        let event = source
            .try_read(Some(Duration::from_millis(500)))
            .unwrap()
            .expect("queued paste must be returned before EOF");
        assert_eq!(event, InternalEvent::Event(Event::Paste("a".repeat(1_500))));
    }
}
