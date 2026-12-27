#[cfg(feature = "use-dev-tty")]
pub(crate) mod tty;

#[cfg(not(feature = "use-dev-tty"))]
pub(crate) mod mio;

#[cfg(feature = "use-dev-tty")]
pub(crate) use self::tty::UnixInternalEventSource;

#[cfg(not(feature = "use-dev-tty"))]
pub(crate) use self::mio::UnixInternalEventSource;

#[cfg(target_os = "linux")]
mod hangup {
    use std::io;

    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use rustix::fs::{FileType, fstat, major, minor};
    use rustix::io::Errno;

    use crate::terminal::sys::file_descriptor::FileDesc;

    #[derive(PartialEq, Eq)]
    enum PtyEnd {
        Master,
        Slave,
    }

    fn pty_end(fd: &FileDesc<'_>) -> Option<PtyEnd> {
        let stat = fstat(fd).ok()?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::CharacterDevice {
            return None;
        }
        // Linux assigns fixed device numbers to legacy PTYs, ptmx, pts and /dev/tty.
        match (major(stat.st_rdev), minor(stat.st_rdev)) {
            (2 | 128..=135, _) | (5, 2) => Some(PtyEnd::Master),
            (3 | 136..=143, _) | (5, 0) => Some(PtyEnd::Slave),
            _ => None,
        }
    }

    pub(super) fn input_error(fd: &FileDesc<'_>, error: io::Error, hung_up: bool) -> io::Error {
        if error.raw_os_error() != Some(Errno::IO.raw_os_error())
            || pty_end(fd) != Some(PtyEnd::Slave)
        {
            return error;
        }
        // The peer can close after a readable event but before the read returns EIO.
        let hung_up = hung_up || {
            let mut fds = [PollFd::new(fd, PollFlags::empty())];
            poll(&mut fds, Some(&Timespec::default())).is_ok()
                && fds[0].revents().contains(PollFlags::HUP)
        };
        if hung_up {
            io::ErrorKind::UnexpectedEof.into()
        } else {
            error
        }
    }

    #[cfg(feature = "use-dev-tty")]
    pub(super) fn closed_input(fd: &FileDesc<'_>) -> io::Error {
        if pty_end(fd) == Some(PtyEnd::Master) {
            // The slave can be opened again without replacing the master.
            Errno::IO.into()
        } else {
            io::ErrorKind::UnexpectedEof.into()
        }
    }

    #[cfg(test)]
    #[test]
    fn only_a_hung_up_slave_turns_eio_into_eof() -> io::Result<()> {
        let pty = rustix_openpty::openpty(None, None)?;
        let slave = FileDesc::Owned(pty.user);
        let eio = || io::Error::from(Errno::IO);
        assert_eq!(
            input_error(&slave, eio(), false).raw_os_error(),
            eio().raw_os_error()
        );
        drop(pty.controller);
        for reported_hangup in [false, true] {
            assert_eq!(
                input_error(&slave, eio(), reported_hangup).kind(),
                io::ErrorKind::UnexpectedEof
            );
        }
        let denied = io::Error::from(Errno::ACCESS);
        assert_eq!(
            input_error(&slave, denied, true).kind(),
            io::ErrorKind::PermissionDenied
        );
        let pty = rustix_openpty::openpty(None, None)?;
        let master = FileDesc::Owned(pty.controller);
        drop(pty.user);
        assert_eq!(
            input_error(&master, eio(), true).raw_os_error(),
            eio().raw_os_error()
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{self, Write},
        os::unix::net::UnixStream,
        time::Duration,
    };

    use super::*;
    use crate::{
        event::{
            Event, KeyCode, KeyEvent, KeyModifiers, internal::InternalEvent, source::EventSource,
        },
        terminal::sys::file_descriptor::FileDesc,
    };

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_pty_master_remains_readable_after_slave_reopens() -> io::Result<()> {
        use rustix::pty::{OpenptFlags, ioctl_tiocgptpeer};

        let pty = rustix_openpty::openpty(None, None)?;
        let reopened_from = pty.controller.try_clone()?;
        let mut source =
            UnixInternalEventSource::from_file_descriptor(FileDesc::Owned(pty.controller))?;
        drop(pty.user);
        let deadline = Some(Duration::from_secs(1));
        assert_eq!(
            source.try_read(deadline).unwrap_err().raw_os_error(),
            Some(rustix::io::Errno::IO.raw_os_error())
        );
        let slave = ioctl_tiocgptpeer(&reopened_from, OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
        std::fs::File::from(slave).write_all(b"x")?;
        assert_eq!(
            source.try_read(deadline)?,
            Some(InternalEvent::Event(Event::Key(KeyCode::Char('x').into())))
        );
        Ok(())
    }

    /// The input is ready before the read, so this only blocks if the source ignores it.
    #[test]
    fn try_read_accepts_the_longest_timeout() -> io::Result<()> {
        let (input, mut terminal) = UnixStream::pair()?;
        let mut source =
            UnixInternalEventSource::from_file_descriptor(FileDesc::Owned(input.into()))?;

        terminal.write_all(b"x")?;
        let event = source.try_read(Some(Duration::MAX))?;

        let expected = Event::Key(KeyCode::Char('x').into());
        assert_eq!(event, Some(InternalEvent::Event(expected)));
        Ok(())
    }

    /// Long enough for input that's already waiting. A missing event fails the test, not hangs it.
    const TIMEOUT: Option<Duration> = Some(Duration::from_secs(1));

    const ESC: KeyEvent = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
    const ALT_ESC: KeyEvent = KeyEvent::new(KeyCode::Esc, KeyModifiers::ALT);
    const ALT_UP: KeyEvent = KeyEvent::new(KeyCode::Up, KeyModifiers::ALT);
    const X: KeyEvent = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE);

    #[test]
    fn three_escapes_in_one_read_are_two_keys() -> io::Result<()> {
        let (input, mut terminal) = UnixStream::pair()?;
        let mut source =
            UnixInternalEventSource::from_file_descriptor(FileDesc::Owned(input.into()))?;

        terminal.write_all(b"\x1B\x1B\x1B")?;
        let first = source.try_read(TIMEOUT)?;
        let second = source.try_read(TIMEOUT)?;

        assert_eq!(first, Some(InternalEvent::Event(ALT_ESC.into())));
        assert_eq!(second, Some(InternalEvent::Event(ESC.into())));
        Ok(())
    }

    #[test]
    fn key_after_alt_esc_is_kept() -> io::Result<()> {
        let (input, mut terminal) = UnixStream::pair()?;
        let mut source =
            UnixInternalEventSource::from_file_descriptor(FileDesc::Owned(input.into()))?;

        terminal.write_all(b"\x1B\x1Bx")?;
        let first = source.try_read(TIMEOUT)?;
        let second = source.try_read(TIMEOUT)?;

        assert_eq!(first, Some(InternalEvent::Event(ALT_ESC.into())));
        assert_eq!(second, Some(InternalEvent::Event(X.into())));
        Ok(())
    }

    #[test]
    fn alt_up_with_escape_prefix_is_one_key() -> io::Result<()> {
        let (input, mut terminal) = UnixStream::pair()?;
        let mut source =
            UnixInternalEventSource::from_file_descriptor(FileDesc::Owned(input.into()))?;

        terminal.write_all(b"\x1B\x1B[A")?;
        let event = source.try_read(TIMEOUT)?;

        assert_eq!(event, Some(InternalEvent::Event(ALT_UP.into())));
        Ok(())
    }
}
