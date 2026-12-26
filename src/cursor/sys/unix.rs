use std::{
    io::{self, Error, Write},
    time::Duration,
};

use crate::{
    event::{
        filter::CursorPositionFilter,
        internal::{self, InternalEvent},
    },
    terminal::{disable_raw_mode, enable_raw_mode, sys::is_raw_mode_enabled},
};

/// Returns the cursor position (column, row).
///
/// The top left cell is represented as `(0, 0)`.
///
/// The `ESC [ 6 n` query is written to stdout. Use [`position_to`] to write it elsewhere.
///
/// On unix systems, this function will block and possibly time out while
/// [`crossterm::event::read`](crate::event::read) or [`crossterm::event::poll`](crate::event::poll)
/// are being called.
///
/// Returns an error if the terminal input reaches end of file.
pub fn position() -> io::Result<(u16, u16)> {
    position_to(&mut io::stdout())
}

/// Returns the cursor position (column, row) after writing the position query to `out`.
///
/// The top left cell is represented as `(0, 0)`.
///
/// The `ESC [ 6 n` query is written to and flushed on `out`; the reply is read from the same
/// input source as [`position`], with the same raw mode handling and two second timeout. Use
/// this when the terminal that should answer is not the one stdout points to, such as when
/// stdout is redirected or captured.
///
/// On unix systems, this function will block and possibly time out while
/// [`crossterm::event::read`](crate::event::read) or [`crossterm::event::poll`](crate::event::poll)
/// are being called.
pub fn position_to(out: &mut dyn Write) -> io::Result<(u16, u16)> {
    if is_raw_mode_enabled() {
        read_position_raw(out)
    } else {
        read_position(out)
    }
}

fn read_position(out: &mut dyn Write) -> io::Result<(u16, u16)> {
    enable_raw_mode()?;
    let pos = read_position_raw(out);
    disable_raw_mode()?;
    pos
}

fn read_position_raw(out: &mut dyn Write) -> io::Result<(u16, u16)> {
    // Discard any buffered cursor-position replies from earlier `ESC[6n` requests so the
    // position returned below corresponds to the fresh request we are about to send.
    // Poll with a zero timeout to drain only already-available events without blocking.
    while internal::poll(Some(Duration::ZERO), &CursorPositionFilter)? {
        internal::read(&CursorPositionFilter)?;
    }

    // Use `ESC [ 6 n` to and retrieve the cursor position.
    out.write_all(b"\x1B[6n")?;
    out.flush()?;

    wait_for_position_response(
        |timeout| internal::poll(timeout, &CursorPositionFilter),
        || internal::read(&CursorPositionFilter),
    )
}

/// Waits for the terminal's reply to a cursor position request.
///
/// Errors from `poll` are not retried: a dead tty makes `poll` fail immediately
/// instead of waiting for its timeout, so retrying busy-loops forever.
fn wait_for_position_response<P, R>(mut poll: P, mut read: R) -> io::Result<(u16, u16)>
where
    P: FnMut(Option<Duration>) -> io::Result<bool>,
    R: FnMut() -> io::Result<InternalEvent>,
{
    loop {
        match poll(Some(Duration::from_millis(2000))) {
            Ok(true) => {
                if let Ok(InternalEvent::CursorPosition(x, y)) = read() {
                    return Ok((x, y));
                }
            }
            Ok(false) => {
                return Err(Error::other(
                    "The cursor position could not be read within a normal duration",
                ));
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod response_tests {
    use super::*;

    #[test]
    fn position_response_is_returned() {
        let result =
            wait_for_position_response(|_| Ok(true), || Ok(InternalEvent::CursorPosition(3, 4)));
        assert_eq!(result.unwrap(), (3, 4));
    }

    #[test]
    fn poll_timeout_is_an_error() {
        let result = wait_for_position_response(
            |_| Ok(false),
            || panic!("read must not be called when poll reports no event"),
        );
        assert!(result.is_err());
    }

    #[test]
    fn poll_error_is_propagated_not_retried() {
        let mut polls = 0;
        let result = wait_for_position_response(
            |_| {
                polls += 1;
                if polls == 1 {
                    Err(Error::other("Input/output error (EIO)"))
                } else {
                    Ok(true)
                }
            },
            || Ok(InternalEvent::CursorPosition(1, 1)),
        );
        assert!(result.is_err());
        assert_eq!(polls, 1, "poll must not be retried after an error");
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs::File,
        io::{BufWriter, Read},
        process::Stdio,
    };

    use super::*;
    use crate::terminal::sys::unix::tests::{
        assert_no_controlling_terminal, child_test, detach_controlling_terminal, terminal_with_size,
    };

    // Each parent runs an ignored test in a child process with a private PTY on stdin and no
    // /dev/tty, so the reply can only come from that PTY. The parent plays the terminal: it waits
    // for the query on a pipe, then writes the reply to the PTY. Each child prints a completion
    // marker, because an incorrect --exact test name can run zero tests and still exit successfully.

    const QUERY: &[u8] = b"\x1B[6n";
    // CSI row ; column R is 1-based, so this is position (40, 21).
    const REPLY: &[u8] = b"\x1B[22;41R";

    /// Verify that `position()` writes its query to stdout.
    #[test]
    fn position_writes_query_to_stdout() {
        let (pty, terminal) = terminal_with_size();
        let mut command = child_test("cursor::sys::unix::tests::check_position_writes_to_stdout");
        command
            .arg("--nocapture")
            .stdin(Stdio::from(terminal))
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        detach_controlling_terminal(&mut command);
        let mut child = command.spawn().unwrap();

        let mut stdout = child.stdout.take().unwrap();
        let mut output = Vec::new();
        while !output.ends_with(QUERY) {
            let mut byte = [0];
            stdout.read_exact(&mut byte).unwrap();
            output.push(byte[0]);
        }
        let mut master = File::from(pty);
        master.write_all(REPLY).unwrap();
        stdout.read_to_end(&mut output).unwrap();
        let status = child.wait().unwrap();
        drop(master);

        let diagnostics = String::from_utf8_lossy(&output);
        assert_eq!(status.code(), Some(0), "{diagnostics}");
        let child_ran = diagnostics.contains("position checked");
        assert!(child_ran, "missing completion marker:\n{diagnostics}");
    }

    /// Runs only in the isolated child.
    #[test]
    #[ignore = "launched by position_writes_query_to_stdout"]
    fn check_position_writes_to_stdout() {
        assert_no_controlling_terminal();

        assert!(!is_raw_mode_enabled());
        assert_eq!(position().unwrap(), (40, 21));
        assert!(!is_raw_mode_enabled());

        println!("position checked");
    }

    /// Verify that `position_to` writes the query to the chosen writer, here stderr, and not to
    /// stdout. The child buffers stderr, so the query only arrives if `position_to` flushes it.
    #[test]
    fn position_to_writes_query_to_chosen_writer() {
        let (pty, terminal) = terminal_with_size();
        let test_name = "cursor::sys::unix::tests::check_position_to_writes_to_chosen_writer";
        let mut command = child_test(test_name);
        command
            .arg("--nocapture")
            .stdin(Stdio::from(terminal))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        detach_controlling_terminal(&mut command);
        let mut child = command.spawn().unwrap();

        let mut stderr = child.stderr.take().unwrap();
        let mut errors = Vec::new();
        while !errors.ends_with(QUERY) {
            let mut byte = [0];
            stderr.read_exact(&mut byte).unwrap();
            errors.push(byte[0]);
        }
        let mut master = File::from(pty);
        master.write_all(REPLY).unwrap();
        stderr.read_to_end(&mut errors).unwrap();
        let output = child.wait_with_output().unwrap();
        drop(master);

        let errors = String::from_utf8_lossy(&errors);
        assert_eq!(output.status.code(), Some(0), "{errors}");
        let diagnostics = String::from_utf8_lossy(&output.stdout);
        let child_ran = diagnostics.contains("position_to checked");
        assert!(child_ran, "missing completion marker:\n{diagnostics}");
        let query_on_stdout = diagnostics.contains("\x1B[6n");
        assert!(!query_on_stdout, "unexpected query:\n{diagnostics:?}");
    }

    /// Raw mode is off before the call, and must be off again afterwards. Runs only in the isolated
    /// child.
    #[test]
    #[ignore = "launched by position_to_writes_query_to_chosen_writer"]
    fn check_position_to_writes_to_chosen_writer() {
        assert_no_controlling_terminal();
        let mut writer = BufWriter::new(io::stderr());

        let position = position_to(&mut writer).unwrap();

        assert_eq!(position, (40, 21));
        assert!(!is_raw_mode_enabled());
        println!("position_to checked");
    }

    /// Verify that `position_to` leaves raw mode on if it was already on.
    #[test]
    fn position_to_keeps_raw_mode_enabled() {
        let (pty, terminal) = terminal_with_size();
        let test_name = "cursor::sys::unix::tests::check_position_to_keeps_raw_mode_enabled";
        let mut command = child_test(test_name);
        command
            .arg("--nocapture")
            .stdin(Stdio::from(terminal))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        detach_controlling_terminal(&mut command);
        let mut child = command.spawn().unwrap();

        let mut stderr = child.stderr.take().unwrap();
        let mut errors = Vec::new();
        while !errors.ends_with(QUERY) {
            let mut byte = [0];
            stderr.read_exact(&mut byte).unwrap();
            errors.push(byte[0]);
        }
        let mut master = File::from(pty);
        master.write_all(REPLY).unwrap();
        stderr.read_to_end(&mut errors).unwrap();
        let output = child.wait_with_output().unwrap();
        drop(master);

        let errors = String::from_utf8_lossy(&errors);
        assert_eq!(output.status.code(), Some(0), "{errors}");
        let diagnostics = String::from_utf8_lossy(&output.stdout);
        let child_ran = diagnostics.contains("raw mode checked");
        assert!(child_ran, "missing completion marker:\n{diagnostics}");
    }

    /// Runs only in the isolated child.
    #[test]
    #[ignore = "launched by position_to_keeps_raw_mode_enabled"]
    fn check_position_to_keeps_raw_mode_enabled() {
        assert_no_controlling_terminal();
        enable_raw_mode().unwrap();

        let position = position_to(&mut io::stderr()).unwrap();

        assert_eq!(position, (40, 21));
        assert!(is_raw_mode_enabled());
        println!("raw mode checked");
    }

    /// Verify that `position_to` returns a writer error and restores raw mode. The query is never
    /// sent, so the parent has nothing to answer.
    #[test]
    fn position_to_returns_writer_error() {
        let (pty, terminal) = terminal_with_size();
        let test_name = "cursor::sys::unix::tests::check_position_to_returns_writer_error";
        let mut command = child_test(test_name);
        command
            .arg("--show-output")
            .stdin(Stdio::from(terminal))
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        detach_controlling_terminal(&mut command);

        let output = command.output().unwrap();
        drop(pty);

        let diagnostics = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(0), "{diagnostics}");
        let child_ran = diagnostics.contains("writer error checked");
        assert!(child_ran, "missing completion marker:\n{diagnostics}");
    }

    /// Runs only in the isolated child.
    #[test]
    #[ignore = "launched by position_to_returns_writer_error"]
    fn check_position_to_returns_writer_error() {
        assert_no_controlling_terminal();
        // An empty buffer has no room for the query.
        let mut writer: &mut [u8] = &mut [];

        let error = position_to(&mut writer).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::WriteZero);
        assert!(!is_raw_mode_enabled());
        println!("writer error checked");
    }
}
