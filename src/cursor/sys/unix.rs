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
    while let Ok(true) = internal::poll(Some(Duration::ZERO), &CursorPositionFilter) {
        let _ = internal::read(&CursorPositionFilter);
    }

    // Use `ESC [ 6 n` to and retrieve the cursor position.
    out.write_all(b"\x1B[6n")?;
    out.flush()?;

    loop {
        match internal::poll(Some(Duration::from_millis(2000)), &CursorPositionFilter) {
            Ok(true) => {
                if let Ok(InternalEvent::CursorPosition(x, y)) =
                    internal::read(&CursorPositionFilter)
                {
                    return Ok((x, y));
                }
            }
            Ok(false) => {
                return Err(Error::other(
                    "The cursor position could not be read within a normal duration",
                ));
            }
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        ffi::OsStr,
        fs::File,
        io::{self, BufWriter, Read, Write},
        os::unix::{ffi::OsStrExt, process::CommandExt},
        path::{Path, PathBuf},
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    use rustix::{
        process::setsid,
        pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt},
    };

    const QUERY: &[u8] = b"\x1B[6n";
    const QUERY_PATH_ENV: &str = "CROSSTERM_TEST_CURSOR_QUERY_PATH";
    const RAW_QUERY_PATH_ENV: &str = "CROSSTERM_TEST_CURSOR_RAW_QUERY_PATH";
    // CSI row ; column R reports a 1-based row and column, so these are 0-based (40, 21) and
    // (8, 4).
    const REPLY: &[u8] = b"\x1B[22;41R";
    const REPLY_POSITION: (u16, u16) = (40, 21);
    const RAW_REPLY: &[u8] = b"\x1B[5;9R";
    const RAW_REPLY_POSITION: (u16, u16) = (8, 4);

    /// Verify the query is written and flushed to the caller's writer and the reply is read from
    /// the terminal. The child has no /dev/tty and its stdout is piped, so the only terminal is the
    /// private PTY on stdin.
    #[test]
    fn position_to_writes_to_chosen_writer_and_reads_reply() {
        let (pty, terminal) = private_terminal();
        let query_path = unique_query_path("writer");
        let raw_query_path = unique_query_path("raw");
        let _ = std::fs::remove_file(&query_path);
        let _ = std::fs::remove_file(&raw_query_path);
        let mut command =
            child_test("cursor::sys::unix::tests::check_position_to_with_chosen_writer");
        command
            .env(QUERY_PATH_ENV, &query_path)
            .env(RAW_QUERY_PATH_ENV, &raw_query_path)
            .arg("--nocapture")
            .stdin(Stdio::from(terminal))
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        detach_controlling_terminal(&mut command);
        let child = command.spawn().unwrap();
        let mut master = File::from(pty);

        wait_for_query(&query_path);
        master.write_all(REPLY).unwrap();
        master.flush().unwrap();
        wait_for_query(&raw_query_path);
        master.write_all(RAW_REPLY).unwrap();
        master.flush().unwrap();

        let output = child.wait_with_output().unwrap();
        drop(master);
        let _ = std::fs::remove_file(&query_path);
        let _ = std::fs::remove_file(&raw_query_path);

        let diagnostics = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(0), "{diagnostics}");
        assert!(
            diagnostics.contains("position_to checked"),
            "missing completion marker:\n{diagnostics}"
        );
        assert!(
            !diagnostics
                .as_bytes()
                .windows(QUERY.len())
                .any(|window| window == QUERY),
            "the query must not be written to stdout:\n{diagnostics}"
        );
    }

    /// Verify that `position()` still writes its query to stdout, as before.
    #[test]
    fn position_writes_query_to_stdout() {
        let (pty, terminal) = private_terminal();
        let mut command = child_test("cursor::sys::unix::tests::check_position_writes_to_stdout");
        command
            .arg("--nocapture")
            .stdin(Stdio::from(terminal))
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        detach_controlling_terminal(&mut command);
        let mut child = command.spawn().unwrap();
        let mut master = File::from(pty);
        let mut stdout = child.stdout.take().unwrap();

        let mut output = Vec::new();
        while !output.ends_with(QUERY) {
            let mut byte = [0];
            stdout.read_exact(&mut byte).unwrap();
            output.push(byte[0]);
        }
        master.write_all(REPLY).unwrap();
        master.flush().unwrap();
        stdout.read_to_end(&mut output).unwrap();
        let status = child.wait().unwrap();
        drop(master);

        let diagnostics = String::from_utf8_lossy(&output);
        assert_eq!(status.code(), Some(0), "{diagnostics}");
        assert!(
            diagnostics.contains("position checked"),
            "missing completion marker:\n{diagnostics}"
        );
    }

    /// Runs only in the isolated child. `position_to` writes and flushes the query to a buffered
    /// custom writer, reads the reply from stdin, and leaves raw mode as it found it. The second
    /// call runs inside raw mode and the third checks writer-error handling.
    #[test]
    #[ignore = "launched by position_to_writes_to_chosen_writer_and_reads_reply"]
    fn check_position_to_with_chosen_writer() {
        assert_no_controlling_terminal();

        struct QueryWriter {
            inner: BufWriter<File>,
            flushes: usize,
        }

        impl Write for QueryWriter {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.inner.write(buf)
            }

            fn flush(&mut self) -> io::Result<()> {
                self.flushes += 1;
                self.inner.flush()
            }
        }

        let query_path = std::env::var_os(QUERY_PATH_ENV).unwrap();
        let raw_query_path = std::env::var_os(RAW_QUERY_PATH_ENV).unwrap();

        // Raw mode is enabled by `position_to` and disabled again afterwards.
        let mut writer = QueryWriter {
            inner: BufWriter::new(File::create(query_path).unwrap()),
            flushes: 0,
        };
        assert!(!crate::terminal::is_raw_mode_enabled().unwrap());
        assert_eq!(
            crate::cursor::position_to(&mut writer).unwrap(),
            REPLY_POSITION
        );
        assert_eq!(writer.flushes, 1, "the query must be flushed");
        assert!(!crate::terminal::is_raw_mode_enabled().unwrap());
        drop(writer);

        // Raw mode is left enabled when it was already enabled, as with `position()`.
        crate::terminal::enable_raw_mode().unwrap();
        let mut writer = QueryWriter {
            inner: BufWriter::new(File::create(raw_query_path).unwrap()),
            flushes: 0,
        };
        assert_eq!(
            crate::cursor::position_to(&mut writer).unwrap(),
            RAW_REPLY_POSITION
        );
        assert_eq!(writer.flushes, 1, "the query must be flushed");
        assert!(crate::terminal::is_raw_mode_enabled().unwrap());
        drop(writer);
        crate::terminal::disable_raw_mode().unwrap();

        // A writer error is returned without waiting for a reply and raw mode is restored.
        struct FailingWriter;

        impl Write for FailingWriter {
            fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
                Err(io::Error::from(io::ErrorKind::BrokenPipe))
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let error = crate::cursor::position_to(&mut FailingWriter).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
        assert!(!crate::terminal::is_raw_mode_enabled().unwrap());

        println!("position_to checked");
    }

    /// Runs only in the isolated child. `position()` must send its query to stdout.
    #[test]
    #[ignore = "launched by position_writes_query_to_stdout"]
    fn check_position_writes_to_stdout() {
        assert_no_controlling_terminal();

        assert!(!crate::terminal::is_raw_mode_enabled().unwrap());
        assert_eq!(crate::cursor::position().unwrap(), REPLY_POSITION);
        assert!(!crate::terminal::is_raw_mode_enabled().unwrap());

        println!("position checked");
    }

    // Launch only the named assertion test in this same binary. It is ignored during normal runs
    // because its parent must configure the child descriptors and session.
    fn child_test(test_name: &str) -> Command {
        let executable = std::env::current_exe().unwrap();
        let mut child = Command::new(executable);
        child.args(["--ignored", "--exact", test_name]);
        child
    }

    // Verify that setsid detached the child from any controlling terminal. Otherwise /dev/tty could
    // serve the event reader instead of the private PTY on stdin.
    fn assert_no_controlling_terminal() {
        let tty = File::open("/dev/tty");
        assert!(tty.is_err(), "setsid must detach the controlling terminal");
    }

    // Configure a pre-exec hook that starts the child in a new session without a controlling
    // terminal.
    fn detach_controlling_terminal(child: &mut Command) {
        // SAFETY: The pre_exec hook only calls async-signal-safe setsid.
        unsafe {
            child.pre_exec(|| setsid().map(|_| ()).map_err(std::io::Error::from));
        }
    }

    // Create a private terminal. The parent keeps the PTY master open until the child exits.
    fn private_terminal() -> (rustix::fd::OwnedFd, File) {
        let pty = openpt(OpenptFlags::RDWR).unwrap();
        grantpt(&pty).unwrap();
        unlockpt(&pty).unwrap();
        let name = ptsname(&pty, Vec::new()).unwrap();
        let path = Path::new(OsStr::from_bytes(name.to_bytes()));
        let terminal = File::options().read(true).write(true).open(path).unwrap();
        (pty, terminal)
    }

    fn unique_query_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "crossterm-position-to-{}-{name}.query",
            std::process::id()
        ))
    }

    // Wait until the child has flushed the query into the capture file. A buffered writer only
    // makes the bytes visible after `position_to` flushes it.
    fn wait_for_query(path: &Path) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if std::fs::read(path).is_ok_and(|contents| contents == QUERY) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "the cursor position query was not written and flushed to the chosen writer"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
