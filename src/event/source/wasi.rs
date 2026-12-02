//! WASI event source.
//!
//! Terminal input arrives as bytes on stdin and goes through the same ANSI parser as on Unix.
//! Waiting for input uses `poll(2)`, which wasi-libc implements with `poll_oneoff` (an `fd_read`
//! subscription on stdin plus a clock subscription for the timeout), so the host must support
//! readiness polling of stdin. A host reports terminal resizes by writing
//! `CSI 8 ; rows ; cols t` to stdin, because WASI has no `SIGWINCH`.

use std::{
    collections::VecDeque,
    io::{self, Read},
    time::Duration,
};

use crate::event::{
    Event, internal::InternalEvent, source::EventSource, sys::unix::parse::parse_event,
    timeout::PollTimeout,
};
use crate::terminal::sys::set_size_from_host;

#[cfg(feature = "event-stream")]
compile_error!("the `event-stream` feature is not supported on WASI targets");

const STDIN_BUFFER_SIZE: usize = 1_024;

pub(crate) struct WasiEventSource {
    stdin_buffer: [u8; STDIN_BUFFER_SIZE],
    buffer: Vec<u8>,
    events: VecDeque<InternalEvent>,
}

impl WasiEventSource {
    pub fn new() -> io::Result<Self> {
        Ok(WasiEventSource {
            stdin_buffer: [0u8; STDIN_BUFFER_SIZE],
            buffer: Vec::with_capacity(256),
            events: VecDeque::with_capacity(128),
        })
    }

    fn advance(&mut self, read_count: usize) {
        for idx in 0..read_count {
            let more = idx + 1 < read_count;
            self.buffer.push(self.stdin_buffer[idx]);

            match parse_event(&self.buffer, more) {
                Ok(Some(event)) => {
                    if let InternalEvent::Event(Event::Resize(columns, rows)) = event {
                        set_size_from_host(columns, rows);
                    }
                    self.events.push_back(event);
                    self.buffer.clear();
                }
                // Wait for the rest of the sequence.
                Ok(None) => {}
                // Not a sequence we can parse: drop it and continue with the next bytes.
                Err(_) => self.buffer.clear(),
            }
        }
    }
}

impl EventSource for WasiEventSource {
    fn try_read(&mut self, timeout: Option<Duration>) -> io::Result<Option<InternalEvent>> {
        let timeout = PollTimeout::new(timeout);

        loop {
            if let Some(event) = self.events.pop_front() {
                return Ok(Some(event));
            }

            if !stdin_ready(timeout.leftover())? {
                if timeout.elapsed() {
                    return Ok(None);
                }
                continue;
            }

            let read_count = io::stdin().lock().read(&mut self.stdin_buffer)?;
            if read_count == 0 {
                // End of input: no more events will arrive.
                return Ok(None);
            }
            self.advance(read_count);
        }
    }
}

/// Waits until stdin is readable or the timeout expires. `None` waits indefinitely.
fn stdin_ready(timeout: Option<Duration>) -> io::Result<bool> {
    let mut fds = [libc::pollfd {
        fd: libc::STDIN_FILENO,
        events: libc::POLLIN,
        revents: 0,
    }];
    let timeout_ms = timeout.map_or(-1, |timeout| {
        // Round up so a short leftover timeout does not become a busy loop.
        let ms = timeout.as_micros().div_ceil(1_000);
        ms.min(i32::MAX as u128) as i32
    });

    // SAFETY: `fds` is a valid array of one `pollfd` for the duration of the call.
    let ready = unsafe { libc::poll(fds.as_mut_ptr(), 1, timeout_ms) };
    if ready < 0 {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            return Ok(false);
        }
        return Err(error);
    }

    Ok(ready > 0 && fds[0].revents & (libc::POLLIN | libc::POLLHUP) != 0)
}
