//! UNIX related logic for terminal manipulation.

#[cfg(feature = "events")]
use crate::event::KeyboardEnhancementFlags;
use crate::terminal::{
    WindowSize,
    sys::file_descriptor::{configured_tty, tty_fd},
};
use parking_lot::Mutex;
use rustix::{
    fd::AsFd,
    stdio::{stderr, stdin, stdout},
    termios::{Termios, Winsize, tcgetwinsize},
};

use std::{fs::File, io};

// Some(Termios) -> we're in the raw mode and this is the previous mode
// None -> we're not in the raw mode
static TERMINAL_MODE_PRIOR_RAW_MODE: Mutex<Option<Termios>> = parking_lot::const_mutex(None);

pub(crate) fn is_raw_mode_enabled() -> bool {
    TERMINAL_MODE_PRIOR_RAW_MODE.lock().is_some()
}

pub(crate) fn size() -> io::Result<(u16, u16)> {
    window_size().map(|size| (size.columns, size.rows))
}

pub(crate) fn window_size() -> io::Result<WindowSize> {
    if let Some(tty) = configured_tty() {
        if let Ok(size) = tcgetwinsize(tty) {
            return Ok(size.into());
        }
    } else if let Ok(file) = File::open("/dev/tty") {
        if let Ok(size) = tcgetwinsize(file.as_fd()) {
            return Ok(size.into());
        }
    }

    tcgetwinsize(stdout())
        .or_else(|_| tcgetwinsize(stderr()))
        .or_else(|_| tcgetwinsize(stdin()))
        .map(WindowSize::from)
        .map_err(io::Error::from)
}

impl From<Winsize> for WindowSize {
    fn from(size: Winsize) -> WindowSize {
        WindowSize {
            columns: size.ws_col,
            rows: size.ws_row,
            width: size.ws_xpixel,
            height: size.ws_ypixel,
        }
    }
}

pub(crate) fn enable_raw_mode() -> io::Result<()> {
    let mut original_mode = TERMINAL_MODE_PRIOR_RAW_MODE.lock();
    if original_mode.is_some() {
        return Ok(());
    }

    let tty = tty_fd()?;
    let mut ios = get_terminal_attr(&tty)?;
    let original_mode_ios = ios.clone();
    ios.make_raw();
    set_terminal_attr(&tty, &ios)?;
    // Keep it last - set the original mode only if we were able to switch to the raw mode
    *original_mode = Some(original_mode_ios);
    Ok(())
}

/// Reset the raw mode.
///
/// More precisely, reset the whole termios mode to what it was before the first call
/// to [enable_raw_mode]. If you don't mess with termios outside of crossterm, it's
/// effectively disabling the raw mode and doing nothing else.
pub(crate) fn disable_raw_mode() -> io::Result<()> {
    let mut original_mode = TERMINAL_MODE_PRIOR_RAW_MODE.lock();
    if let Some(original_mode_ios) = original_mode.as_ref() {
        let tty = tty_fd()?;
        set_terminal_attr(&tty, original_mode_ios)?;
        // Keep it last - remove the original mode only if we were able to switch back
        *original_mode = None;
    }
    Ok(())
}

fn get_terminal_attr(fd: impl AsFd) -> io::Result<Termios> {
    let result = rustix::termios::tcgetattr(fd)?;
    Ok(result)
}

fn set_terminal_attr(fd: impl AsFd, termios: &Termios) -> io::Result<()> {
    rustix::termios::tcsetattr(fd, rustix::termios::OptionalActions::Now, termios)?;
    Ok(())
}

/// Queries the terminal's support for progressive keyboard enhancement.
///
/// On unix systems, this function will block and possibly time out while
/// [`crossterm::event::read`](crate::event::read) or [`crossterm::event::poll`](crate::event::poll)
/// are being called.
#[cfg(feature = "events")]
pub fn supports_keyboard_enhancement() -> io::Result<bool> {
    query_keyboard_enhancement_flags().map(|flags| flags.is_some())
}

/// Queries the terminal's currently active keyboard enhancement flags.
///
/// On unix systems, this function will block and possibly time out while
/// [`crossterm::event::read`](crate::event::read) or [`crossterm::event::poll`](crate::event::poll)
/// are being called.
#[cfg(feature = "events")]
pub fn query_keyboard_enhancement_flags() -> io::Result<Option<KeyboardEnhancementFlags>> {
    if is_raw_mode_enabled() {
        query_keyboard_enhancement_flags_raw()
    } else {
        query_keyboard_enhancement_flags_nonraw()
    }
}

#[cfg(feature = "events")]
fn query_keyboard_enhancement_flags_nonraw() -> io::Result<Option<KeyboardEnhancementFlags>> {
    enable_raw_mode()?;
    let flags = query_keyboard_enhancement_flags_raw();
    disable_raw_mode()?;
    flags
}

#[cfg(feature = "events")]
fn query_keyboard_enhancement_flags_raw() -> io::Result<Option<KeyboardEnhancementFlags>> {
    use crate::event::{
        filter::KeyboardEnhancementFlagsFilter,
        internal::{self, InternalEvent},
    };
    use std::io::Write;
    use std::time::Duration;

    // This is the recommended method for testing support for the keyboard enhancement protocol.
    // We send a query for the flags supported by the terminal and then the primary device
    // attributes query. If we receive the primary device attributes response but not the
    // keyboard enhancement flags, none of the flags are supported.
    //
    // See <https://sw.kovidgoyal.net/kitty/keyboard-protocol/#detection-of-support-for-this-protocol>

    // ESC [ ? u        Query progressive keyboard enhancement flags (kitty protocol).
    // ESC [ c          Query primary device attributes.
    const QUERY: &[u8] = b"\x1B[?u\x1B[c";

    let result = match configured_tty() {
        Some(tty) => write_all(tty, QUERY),
        None => File::options()
            .write(true)
            .open("/dev/tty")
            .and_then(|mut file| {
                file.write_all(QUERY)?;
                file.flush()
            }),
    };
    if result.is_err() {
        let mut stdout = io::stdout();
        stdout.write_all(QUERY)?;
        stdout.flush()?;
    }

    loop {
        match internal::poll(
            Some(Duration::from_millis(2000)),
            &KeyboardEnhancementFlagsFilter,
        ) {
            Ok(true) => {
                match internal::read(&KeyboardEnhancementFlagsFilter) {
                    Ok(InternalEvent::KeyboardEnhancementFlags(current_flags)) => {
                        // Flush DA1 if the terminal sent it. Do not block forever when it did not.
                        flush_primary_device_attributes(Duration::from_millis(2000));
                        return Ok(Some(current_flags));
                    }
                    _ => return Ok(None),
                }
            }
            Ok(false) => {
                return Err(io::Error::other(
                    "The keyboard enhancement status could not be read within a normal duration",
                ));
            }
            Err(_) => {}
        }
    }
}

/// Write all of `buf` to a borrowed descriptor, retrying when a signal interrupts the write.
#[cfg(feature = "events")]
fn write_all(fd: rustix::fd::BorrowedFd<'_>, mut buf: &[u8]) -> io::Result<()> {
    while !buf.is_empty() {
        match rustix::io::write(fd, buf) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(written) => buf = &buf[written..],
            Err(rustix::io::Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// Drain a Primary Device Attributes reply if it is already queued or arrives soon.
///
/// `internal::read` waits indefinitely, so a terminal that answers `CSI ? u` but never
/// answers `CSI c` would hang here. Bound the wait to the same timeout as the flags probe.
#[cfg(feature = "events")]
fn flush_primary_device_attributes(timeout: std::time::Duration) {
    use crate::event::{filter::PrimaryDeviceAttributesFilter, internal};

    if let Ok(true) = internal::poll(Some(timeout), &PrimaryDeviceAttributesFilter) {
        let _ = internal::read(&PrimaryDeviceAttributesFilter);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{
        ffi::OsStr,
        fs::File,
        os::unix::{ffi::OsStrExt, process::CommandExt},
        path::Path,
        process::{Command, Stdio},
    };

    use rustix::{
        process::setsid,
        pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt},
        termios::{Winsize, tcsetwinsize},
    };

    // Test size lookup through /dev/tty, stdout, stderr, and stdin using private PTYs, without
    // requiring an interactive terminal. Each parent configures a subprocess that runs an ignored
    // assertion test. The standard-descriptor cases share the same child test; controlling-terminal
    // setup and the error case have their own children. Subprocesses isolate descriptor and session
    // changes from the other tests.
    //
    // The parent collects child failures through the test harness's stdout, except when stdout is
    // the terminal under test: that case uses --nocapture and collects stderr. Each child prints a
    // completion marker after its assertions. The parent checks it because an incorrect --exact
    // test name can run zero tests and still exit successfully.

    /// Verify /dev/tty lookup by giving the child a private controlling terminal while redirecting
    /// all standard descriptors.
    #[test]
    fn size_uses_controlling_terminal() {
        let (pty, _terminal) = terminal_with_size();
        let test_name = "terminal::sys::unix::tests::check_controlling_terminal_size";
        let mut child = child_test(test_name);
        // Pass the endpoint path to the child so it can acquire a controlling terminal after exec.
        // Every standard descriptor is redirected, requiring /dev/tty.
        let name = ptsname(&pty, Vec::new()).unwrap();
        let terminal_path = OsStr::from_bytes(name.to_bytes());
        child
            .arg("--show-output")
            .env("CROSSTERM_TEST_TERMINAL_PATH", terminal_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        detach_controlling_terminal(&mut child);

        let output = child.output().unwrap();
        drop(pty);

        let diagnostics = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(0), "{diagnostics}");
        let child_ran = diagnostics.contains("terminal size checked");
        assert!(child_ran, "missing completion marker:\n{diagnostics}");
    }

    /// Acquire the parent-provided terminal and check cell and pixel dimensions through both public
    /// APIs. Runs only in the isolated child.
    #[test]
    #[ignore = "launched by size_uses_controlling_terminal with isolated descriptors"]
    fn check_controlling_terminal_size() {
        assert_no_controlling_terminal();

        // Explicitly acquire this endpoint as the child's controlling terminal rather than relying
        // on platform-specific open behavior. Close the setup handle so the API must reopen the
        // terminal through /dev/tty.
        let terminal_path = std::env::var_os("CROSSTERM_TEST_TERMINAL_PATH").unwrap();
        let terminal = File::options()
            .read(true)
            .write(true)
            .open(terminal_path)
            .unwrap();
        rustix::process::ioctl_tiocsctty(&terminal).unwrap();
        drop(terminal);

        assert!(
            File::open("/dev/tty").is_ok(),
            "check the controlling terminal setup"
        );
        assert_eq!(crate::terminal::size().unwrap(), (81, 23));
        let window = crate::terminal::window_size().unwrap();
        assert_eq!((window.columns, window.rows), (81, 23));
        let pixel_size = (window.width, window.height);
        assert_eq!(pixel_size, (810, 460), "preserve pixel dimensions");

        println!("terminal size checked");
    }

    /// Verify stdout lookup with a PTY on stdout and no controlling terminal. Capture child
    /// diagnostics on stderr so stdout remains the terminal under test.
    #[test]
    fn size_uses_stdout_terminal() {
        let (pty, terminal) = terminal_with_size();
        let test_name = "terminal::sys::unix::tests::check_terminal_size";
        let mut child = child_test(test_name);
        child
            .arg("--nocapture")
            .stdin(Stdio::null())
            .stdout(Stdio::from(terminal))
            .stderr(Stdio::piped());
        // stdout must be the only usable terminal, so detach /dev/tty.
        detach_controlling_terminal(&mut child);

        let output = child.output().unwrap();
        drop(pty);

        let diagnostics = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(0), "{diagnostics}");
        let child_ran = diagnostics.contains("terminal size checked");
        assert!(child_ran, "missing completion marker:\n{diagnostics}");
    }

    /// Verify stderr fallback with stdout piped, stdin disconnected, and /dev/tty unavailable. The
    /// shared child checks the private PTY dimensions.
    #[test]
    fn size_uses_stderr_when_stdout_is_redirected() {
        let (pty, terminal) = terminal_with_size();
        let test_name = "terminal::sys::unix::tests::check_terminal_size";
        let mut child = child_test(test_name);
        child
            .arg("--show-output")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(terminal));
        // Detach /dev/tty so the query must use the configured standard descriptor. Inheriting an
        // already-open endpoint does not acquire a controlling terminal.
        detach_controlling_terminal(&mut child);

        let output = child.output().unwrap();
        drop(pty);

        let diagnostics = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(0), "{diagnostics}");
        let child_ran = diagnostics.contains("terminal size checked");
        assert!(child_ran, "missing completion marker:\n{diagnostics}");
    }

    /// Verify stdin fallback with stdout and stderr redirected and /dev/tty unavailable. The shared
    /// child checks the private PTY dimensions.
    #[test]
    fn size_uses_stdin_when_stdout_and_stderr_are_redirected() {
        let (pty, terminal) = terminal_with_size();
        let test_name = "terminal::sys::unix::tests::check_terminal_size";
        let mut child = child_test(test_name);
        child
            .arg("--show-output")
            .stdin(Stdio::from(terminal))
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // Detach /dev/tty so the query must use the configured standard descriptor. Inheriting an
        // already-open endpoint does not acquire a controlling terminal.
        detach_controlling_terminal(&mut child);

        let output = child.output().unwrap();
        drop(pty);

        let diagnostics = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(0), "{diagnostics}");
        let child_ran = diagnostics.contains("terminal size checked");
        assert!(child_ran, "missing completion marker:\n{diagnostics}");
    }

    /// Check both public APIs against the configured cell and pixel dimensions. The stdout, stderr,
    /// and stdin parents each supply a single usable terminal.
    #[test]
    #[ignore = "launched by the stdout, stderr, and stdin tests with isolated descriptors"]
    fn check_terminal_size() {
        assert_no_controlling_terminal();

        assert_eq!(crate::terminal::size().unwrap(), (81, 23));
        let window = crate::terminal::window_size().unwrap();
        assert_eq!((window.columns, window.rows), (81, 23));
        let pixel_size = (window.width, window.height);
        assert_eq!(pixel_size, (810, 460), "preserve pixel dimensions");

        // The stdout scenario captures stderr with --nocapture; the other scenarios capture the
        // harness output on stdout. Emit the marker on both streams.
        println!("terminal size checked");
        eprintln!("terminal size checked");
    }

    /// Verify failure when the child has no controlling terminal and all standard descriptors are
    /// connected to pipes or /dev/null.
    #[test]
    fn size_returns_error_without_a_terminal() {
        let test_name = "terminal::sys::unix::tests::check_no_terminal_size";
        let mut child = child_test(test_name);
        child
            .arg("--show-output")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // Detach /dev/tty so no terminal remains available to the child.
        detach_controlling_terminal(&mut child);

        let output = child.output().unwrap();

        let diagnostics = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(0), "{diagnostics}");
        let child_ran = diagnostics.contains("terminal size checked");
        assert!(child_ran, "missing completion marker:\n{diagnostics}");
    }

    /// Check that both public APIs fail and size returns the final descriptor error. Runs only in
    /// the child with no usable terminal.
    #[test]
    #[ignore = "launched by size_returns_error_without_a_terminal with isolated descriptors"]
    fn check_no_terminal_size() {
        assert_no_controlling_terminal();

        // The errno for /dev/null varies by OS; compare with the final query directly.
        let expected = rustix::termios::tcgetwinsize(rustix::stdio::stdin()).unwrap_err();
        let error = crate::terminal::size().unwrap_err();
        assert_eq!(error.raw_os_error(), Some(expected.raw_os_error()));
        assert!(crate::terminal::window_size().is_err());

        println!("terminal size checked");
    }

    /// Verify that the keyboard enhancement query returns when the terminal answers `CSI ? u` but
    /// never answers `CSI c`. The child has no /dev/tty, so it writes the query to stdout.
    #[test]
    #[cfg(feature = "events")]
    fn keyboard_enhancement_query_returns_without_da1() {
        use std::io::{Read, Write};

        let (pty, terminal) = terminal_with_size();
        let test_name = "terminal::sys::unix::tests::check_keyboard_enhancement_query_without_da1";
        let mut child = child_test(test_name);
        child
            .arg("--nocapture")
            .stdin(Stdio::from(terminal))
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        detach_controlling_terminal(&mut child);
        let mut child = child.spawn().unwrap();

        let mut stdout = child.stdout.take().unwrap();
        let mut output = Vec::new();
        while !output.ends_with(b"\x1B[?u\x1B[c") {
            let mut byte = [0];
            stdout.read_exact(&mut byte).unwrap();
            output.push(byte[0]);
        }
        File::from(pty.try_clone().unwrap())
            .write_all(b"\x1B[?0u")
            .unwrap();
        stdout.read_to_end(&mut output).unwrap();
        let status = child.wait().unwrap();
        drop(pty);

        let diagnostics = String::from_utf8_lossy(&output);
        assert_eq!(status.code(), Some(0), "{diagnostics}");
        let child_ran = diagnostics.contains("keyboard enhancement query checked");
        assert!(child_ran, "missing completion marker:\n{diagnostics}");
    }

    /// Run the query on a thread, so that a query that never returns fails the test instead of
    /// hanging it. Runs only in the isolated child.
    #[test]
    #[cfg(feature = "events")]
    #[ignore = "launched by keyboard_enhancement_query_returns_without_da1 with a private terminal"]
    fn check_keyboard_enhancement_query_without_da1() {
        assert_no_controlling_terminal();

        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || sender.send(crate::terminal::supports_keyboard_enhancement()));
        let supported = receiver
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the query must not wait for DA1 forever");
        assert!(supported.unwrap());

        println!("keyboard enhancement query checked");
    }

    /// Verify that a terminal passed to `set_tty` replaces `/dev/tty`. The child has no controlling
    /// terminal and no standard descriptor is a terminal, so only the passed descriptor can answer.
    #[test]
    fn set_tty_replaces_dev_tty() {
        run_set_tty_child(false);
    }

    /// Verify that crossterm keeps working in Capsicum capability mode, where opening a path such
    /// as `/dev/tty` fails, when the terminal was passed to `set_tty` beforehand.
    #[test]
    #[cfg(target_os = "freebsd")]
    fn set_tty_works_in_capability_mode() {
        run_set_tty_child(true);
    }

    // Launch the set_tty child with the private terminal inherited at its descriptor number.
    fn run_set_tty_child(cap_enter: bool) {
        use rustix::{
            fd::AsRawFd,
            io::{FdFlags, fcntl_setfd},
        };

        let (pty, terminal) = terminal_with_size();
        // Let the child inherit the endpoint, so it does not open a terminal device itself.
        fcntl_setfd(&terminal, FdFlags::empty()).unwrap();
        let test_name = "terminal::sys::unix::tests::check_set_tty";
        let mut child = child_test(test_name);
        child
            .arg("--show-output")
            .env("CROSSTERM_TEST_TTY_FD", terminal.as_raw_fd().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if cap_enter {
            child.env("CROSSTERM_TEST_CAP_ENTER", "1");
        }
        detach_controlling_terminal(&mut child);

        let child = child.spawn().unwrap();
        // Close the parent's endpoint, so reads from the PTY end when the child exits.
        drop(terminal);
        #[cfg(feature = "events")]
        {
            use std::io::{Read, Write};

            // Answer the keyboard enhancement query, which the child sends through the passed
            // terminal.
            let mut master = File::from(pty.try_clone().unwrap());
            let mut sent = Vec::new();
            while !sent.ends_with(b"\x1B[?u\x1B[c") {
                let mut byte = [0];
                if master.read_exact(&mut byte).is_err() {
                    break;
                }
                sent.push(byte[0]);
            }
            master.write_all(b"\x1B[?0u\x1B[?62c").unwrap();
        }
        let output = child.wait_with_output().unwrap();
        drop(pty);

        let diagnostics = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(0), "{diagnostics}");
        let child_ran = diagnostics.contains("set_tty checked");
        assert!(child_ran, "missing completion marker:\n{diagnostics}");
    }

    /// Pass the inherited terminal to `set_tty`, optionally enter capability mode, and check size,
    /// raw mode and resize events. Runs only in the isolated child.
    #[test]
    #[ignore = "launched by the set_tty tests with an inherited private terminal"]
    fn check_set_tty() {
        use rustix::fd::{FromRawFd, OwnedFd};

        assert_no_controlling_terminal();

        let error = crate::terminal::set_tty(File::open("/dev/null").unwrap()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);

        let fd = std::env::var("CROSSTERM_TEST_TTY_FD").unwrap();
        // SAFETY: The parent passed this descriptor to the child for its exclusive use.
        let tty = unsafe { OwnedFd::from_raw_fd(fd.parse().unwrap()) };
        crate::terminal::set_tty(tty).unwrap();

        if std::env::var_os("CROSSTERM_TEST_CAP_ENTER").is_some() {
            enter_capability_mode();
        }

        assert_eq!(crate::terminal::size().unwrap(), (81, 23));
        let window = crate::terminal::window_size().unwrap();
        assert_eq!((window.columns, window.rows), (81, 23));
        let pixel_size = (window.width, window.height);
        assert_eq!(pixel_size, (810, 460), "preserve pixel dimensions");

        crate::terminal::enable_raw_mode().unwrap();
        crate::terminal::disable_raw_mode().unwrap();

        #[cfg(feature = "events")]
        {
            use crate::event::{Event, poll, read};
            use rustix::process::{Signal, getpid, kill_process};
            use std::time::Duration;

            // The event reader reads from the passed terminal and answers resizes through it.
            assert!(!poll(Duration::ZERO).unwrap());
            kill_process(getpid(), Signal::WINCH).unwrap();
            assert!(poll(Duration::from_secs(10)).unwrap());
            assert_eq!(read().unwrap(), Event::Resize(81, 23));

            // The query is written to the passed terminal, which the parent answers.
            assert!(crate::terminal::supports_keyboard_enhancement().unwrap());
        }

        // A second terminal is refused. Duplicate the first, since opening one is not allowed.
        let duplicate = crate::terminal::sys::file_descriptor::configured_tty()
            .unwrap()
            .try_clone_to_owned()
            .unwrap();
        let error = crate::terminal::set_tty(duplicate).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);

        println!("set_tty checked");
    }

    // Enter Capsicum capability mode and check that opening a path is refused from now on.
    #[cfg(target_os = "freebsd")]
    fn enter_capability_mode() {
        unsafe extern "C" {
            fn cap_enter() -> std::ffi::c_int;
        }
        // SAFETY: cap_enter takes no arguments and only restricts this process.
        assert_eq!(unsafe { cap_enter() }, 0, "cap_enter failed");
        assert!(
            File::open("/dev/null").is_err(),
            "capability mode refuses opens"
        );
    }

    #[cfg(not(target_os = "freebsd"))]
    fn enter_capability_mode() {
        unreachable!("capability mode is only tested on FreeBSD");
    }

    // Launch only the named assertion test in this same binary. It is ignored during normal runs
    // because its parent must configure the child descriptors and session.
    pub(crate) fn child_test(test_name: &str) -> Command {
        let executable = std::env::current_exe().unwrap();
        let mut child = Command::new(executable);
        child.args(["--ignored", "--exact", test_name]);
        child
    }

    // Verify that setsid detached the child from any controlling terminal. Otherwise /dev/tty could
    // satisfy the size query and hide a broken standard-descriptor fallback. A failure here
    // indicates subprocess setup failure, before testing size lookup.
    pub(crate) fn assert_no_controlling_terminal() {
        let tty = File::open("/dev/tty");
        assert!(tty.is_err(), "setsid must detach the controlling terminal");
    }

    // Configure a pre-exec hook that starts the child in a new session without a controlling
    // terminal. The parent session stays unchanged. The /dev/tty test explicitly acquires its
    // private terminal in the child after exec.
    pub(crate) fn detach_controlling_terminal(child: &mut Command) {
        // SAFETY: The pre_exec hook only calls async-signal-safe setsid.
        unsafe {
            child.pre_exec(|| setsid().map(|_| ()).map_err(std::io::Error::from));
        }
    }

    // Create a private terminal with known cell and pixel dimensions. The parent must keep the PTY
    // open until the child exits. Opening the endpoint here lets descriptor tests inherit it
    // without opening a terminal device in the child's new session.
    pub(crate) fn terminal_with_size() -> (rustix::fd::OwnedFd, File) {
        let pty = openpt(OpenptFlags::RDWR).unwrap();
        grantpt(&pty).unwrap();
        unlockpt(&pty).unwrap();
        let name = ptsname(&pty, Vec::new()).unwrap();
        let path = Path::new(OsStr::from_bytes(name.to_bytes()));
        let terminal = File::options().read(true).write(true).open(path).unwrap();
        let size = Winsize {
            ws_col: 81,
            ws_row: 23,
            ws_xpixel: 810,
            ws_ypixel: 460,
        };
        tcsetwinsize(&terminal, size).unwrap();
        (pty, terminal)
    }
}
