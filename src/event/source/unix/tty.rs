use std::{collections::VecDeque, io, os::unix::net::UnixStream, time::Duration};

use rustix::fd::{AsFd, AsRawFd};

use signal_hook::low_level::pipe;

use crate::event::Event;
use crate::event::timeout::PollTimeout;
use filedescriptor::{POLLIN, poll, pollfd};

#[cfg(feature = "event-stream")]
use crate::event::sys::Waker;
use crate::event::{
    Event, KeyCode, KeyEvent, KeyModifiers,
    internal::InternalEvent,
    source::EventSource,
    sys::unix::parse::{OSC_PAYLOAD_MAX, osc_aborts_on, parse_event},
};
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
fn read_complete(fd: &FileDesc, buf: &mut [u8]) -> io::Result<usize> {
    loop {
        match fd.read(buf) {
            Ok(x) => return Ok(x),
            Err(e) => match e.kind() {
                io::ErrorKind::WouldBlock => return Ok(0),
                io::ErrorKind::Interrupted => continue,
                _ => return Err(e),
            },
        }
    }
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
            if fds[0].revents & POLLIN != 0 {
                loop {
                    let read_count = read_complete(&self.tty, &mut self.tty_buffer)?;
                    if read_count > 0 {
                        // Only a drained read (read_count == 0 below) decides a
                        // lone ESC is a keypress, so a sequence split across
                        // reads is not leaked as keys.
                        self.parser.advance(&self.tty_buffer[..read_count], true);
                    }

                    if let Some(event) = self.parser.next() {
                        return Ok(Some(event));
                    }

                    if read_count == 0 {
                        // Drained: a buffered lone ESC is a keypress now; an
                        // incomplete sequence keeps waiting for its rest.
                        self.parser.flush();
                        if let Some(event) = self.parser.next() {
                            return Ok(Some(event));
                        }
                        break;
                    }
                }
            }
            if fds[1].revents & POLLIN != 0 {
                let fd = FileDesc::Borrowed(self.winch_signal_receiver.as_fd());
                // drain the pipe
                while read_complete(&fd, &mut [0; 1024])? != 0 {}
                let new_size = crate::terminal::size()?;
                return Ok(Some(InternalEvent::Event(Event::Resize(
                    new_size.0, new_size.1,
                ))));
            }

            #[cfg(feature = "event-stream")]
            if fds[2].revents & POLLIN != 0 {
                let fd = FileDesc::Borrowed(self.wake_pipe.receiver.as_fd());
                // drain the pipe
                while read_complete(&fd, &mut [0; 1024])? != 0 {}

                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "Poll operation was woken up by `Waker::wake`",
                ));
            }
        }
        // The poll timed out or only a non-tty fd fired: the drain is over, so
        // a buffered lone ESC or bare ESC ] is a keypress now; an incomplete
        // sequence keeps waiting for its rest.
        self.parser.flush();
        if let Some(event) = self.parser.next() {
            return Ok(Some(event));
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
    /// Swallowing an oversized OSC payload up to its own terminator, so its
    /// bytes never leak into the application as keys.
    discarding: bool,
    /// The last swallowed byte was ESC: the next one may be ST's `\`.
    discard_esc: bool,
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
            discarding: false,
            discard_esc: false,
        }
    }
}

impl Parser {
    fn advance(&mut self, buffer: &[u8], more: bool) {
        for (idx, byte) in buffer.iter().enumerate() {
            let next = buffer.get(idx + 1);
            let mut more = next.is_some() || more;

            if self.discarding {
                self.discard_byte(*byte);
                continue;
            }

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
                    // Unless it is a pending OSC that a control byte proves will
                    // never terminate: user input, so stop waiting.
                    if osc_aborts_on(&self.buffer) {
                        self.abort_osc(self.buffer.len() - 1);
                    }
                }
                Err(_) => {
                    // Event can't be parsed (not enough parameters, parameter is not a number,
                    // ...). Clear the buffer and continue with another
                    // sequence.
                    if self.buffer.starts_with(b"\x1B]") && self.buffer.len() > OSC_PAYLOAD_MAX + 2
                    {
                        // An OSC payload past the cap: the rest of that sequence
                        // must not leak as keys, so swallow up to its terminator.
                        self.discarding = true;
                    }
                    self.buffer.clear();
                }
            }
        }
    }

    /// Swallow one byte of a discarded OSC payload, up to and including its
    /// BEL or ST terminator.
    fn discard_byte(&mut self, byte: u8) {
        match byte {
            b'\x07' => {
                self.discarding = false;
                self.discard_esc = false;
            }
            b'\x1B' => self.discard_esc = true,
            b'\\' if self.discard_esc => {
                self.discarding = false;
                self.discard_esc = false;
            }
            _ => self.discard_esc = false,
        }
    }

    /// Give up on a pending OSC that cannot terminate: the payload grew a
    /// control byte, so this was user input, not a terminal answer. Emit the
    /// control byte as its key and drop the swallowed bytes.
    fn abort_osc(&mut self, position: usize) {
        let control = self.buffer[position];
        if let Ok(Some(event)) = parse_event(std::slice::from_ref(&control), true) {
            self.internal_events.push_back(event);
        }
        self.buffer.clear();
    }

    /// Emit any buffered bytes as a complete event with `more=false`: a lone
    /// ESC becomes a keypress, an incomplete sequence keeps waiting for its
    /// rest. Called when a drain of the tty would block.
    fn flush(&mut self) {
        if self.buffer.is_empty() {
            return;
        }
        match parse_event(&self.buffer, false) {
            Ok(Some(ie)) => {
                self.internal_events.push_back(ie);
                self.buffer.clear();
            }
            Ok(None) => {
                // A bare ESC ] on a drained read is Alt+]: a terminal without
                // the kitty protocol sends the chord as ESC plus the key, and
                // the OSC parser would otherwise wait for a terminator that
                // never comes. Anything past the ESC ] may still be an
                // incomplete OSC, so only the bare pair resolves here.
                if self.buffer == *b"\x1B]" {
                    self.internal_events
                        .push_back(InternalEvent::Event(Event::Key(KeyEvent::new(
                            KeyCode::Char(']'),
                            KeyModifiers::ALT,
                        ))));
                    self.buffer.clear();
                }
            }
            Err(_) => self.buffer.clear(),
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
    use crate::event::{Event, KeyCode};

    fn collect(chunks: &[&[u8]]) -> Vec<InternalEvent> {
        let mut parser = Parser::default();
        let last = chunks.len() - 1;
        for (idx, chunk) in chunks.iter().enumerate() {
            parser.advance(chunk, idx != last);
        }
        parser.collect()
    }

    #[test]
    fn osc_event_then_key() {
        assert_eq!(
            collect(&[b"\x1B]10;rgb:ff/ff/ff\x07a"]),
            vec![
                InternalEvent::Event(Event::Osc("10;rgb:ff/ff/ff".to_owned())),
                InternalEvent::Event(Event::Key(KeyCode::Char('a').into())),
            ],
        );
    }

    #[test]
    fn osc_starts_only_on_a_digit() {
        // ESC ] with anything but a digit after it is the Alt+] chord, not
        // the start of an unterminated OSC payload; the byte after the chord
        // drops like any byte past an ESC chord.
        let mut parser = Parser::default();
        parser.advance(b"\x1B]a", true);
        assert_eq!(
            parser.next(),
            Some(InternalEvent::Event(Event::Key(KeyEvent::new(
                KeyCode::Char(']'),
                KeyModifiers::ALT,
            ))))
        );
        assert!(parser.next().is_none());
        // And the parser is not wedged: later keys still parse.
        parser.advance(b"b", false);
        assert_eq!(
            parser.next(),
            Some(InternalEvent::Event(Event::Key(KeyCode::Char('b').into())))
        );
    }

    #[test]
    fn osc_aborts_on_a_control_byte() {
        // A clipboard query no terminal answers, then the user presses
        // Ctrl+C: the control byte proves the sequence is user input, so the
        // OSC aborts and the interrupt goes through.
        let mut parser = Parser::default();
        parser.advance(b"\x1B]5522;?x", true);
        assert!(parser.next().is_none());
        parser.advance(b"\x03", false);
        assert_eq!(
            parser.next(),
            Some(InternalEvent::Event(Event::Key(KeyEvent::new(
                KeyCode::Char('c'),
                KeyModifiers::CONTROL,
            ))))
        );
        // And the parser is not wedged: later keys still parse.
        parser.advance(b"y", true);
        assert_eq!(
            parser.next(),
            Some(InternalEvent::Event(Event::Key(KeyCode::Char('y').into())))
        );
    }

    #[test]
    fn flush_resolves_a_bare_osc_start() {
        let mut parser = Parser::default();
        parser.advance(b"\x1B]", true);
        assert!(parser.next().is_none());
        parser.flush();
        assert_eq!(
            parser.next(),
            Some(InternalEvent::Event(Event::Key(KeyEvent::new(
                KeyCode::Char(']'),
                KeyModifiers::ALT,
            ))))
        );
        assert!(parser.next().is_none());
        // And the parser is not wedged: later keys still parse.
        parser.advance(b"x", false);
        assert_eq!(
            parser.next(),
            Some(InternalEvent::Event(Event::Key(KeyCode::Char('x').into())))
        );
    }

    #[test]
    fn osc_st_split_across_reads() {
        assert_eq!(
            collect(&[b"\x1B]0;tit", b"le\x1B", b"\\x"]),
            vec![
                InternalEvent::Event(Event::Osc("0;title".to_owned())),
                InternalEvent::Event(Event::Key(KeyCode::Char('x').into())),
            ],
        );
    }

    #[test]
    fn osc_payload_spanning_reads() {
        let mut sequence = b"\x1B]5522;".to_vec();
        sequence.extend(std::iter::repeat_n(b'a', 4096));
        sequence.push(b'\x07');
        assert_eq!(
            collect(&[&sequence[..2048], &sequence[2048..]]),
            vec![InternalEvent::Event(Event::Osc(format!(
                "5522;{}",
                "a".repeat(4096)
            )))],
        );
    }

    #[test]
    fn split_sequence_start_waits_for_the_drain() {
        // A leading ESC at a read boundary is not a keypress while the drain
        // may still deliver the rest of the sequence.
        let mut parser = Parser::default();
        parser.advance(b"\x1B", true);
        assert!(parser.next().is_none());
        parser.advance(b"]5522;type=read:status=DONE\x1B\\", true);
        assert_eq!(
            parser.next(),
            Some(InternalEvent::Event(Event::Osc(
                "5522;type=read:status=DONE".to_owned()
            )))
        );
        assert!(parser.next().is_none());
    }

    #[test]
    fn flush_resolves_a_lone_esc() {
        let mut parser = Parser::default();
        parser.advance(b"\x1B", true);
        assert!(parser.next().is_none());
        parser.flush();
        assert_eq!(
            parser.next(),
            Some(InternalEvent::Event(Event::Key(KeyCode::Esc.into())))
        );
    }

    #[test]
    fn flush_keeps_an_incomplete_sequence() {
        let mut parser = Parser::default();
        parser.advance(b"\x1B]5522;type=read", true);
        parser.flush();
        assert!(parser.next().is_none());
        parser.advance(b":status=DONE\x1B\\", true);
        assert_eq!(
            parser.next(),
            Some(InternalEvent::Event(Event::Osc(
                "5522;type=read:status=DONE".to_owned()
            )))
        );
    }

    #[test]
    fn oversized_osc_is_discarded_without_leaking() {
        let mut parser = Parser::default();
        let mut sequence = b"\x1B]".to_vec();
        sequence.extend(std::iter::repeat_n(b'5', OSC_PAYLOAD_MAX + 16));
        sequence.push(b'\x07');
        sequence.push(b'x');
        parser.advance(&sequence, true);
        // The overflowed payload is swallowed up to its terminator; only the
        // key after it is delivered, none of the payload leaks as keys.
        assert_eq!(
            parser.collect::<Vec<_>>(),
            vec![InternalEvent::Event(Event::Key(KeyCode::Char('x').into()))]
        );
    }
}
