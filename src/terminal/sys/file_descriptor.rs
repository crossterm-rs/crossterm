use std::{io, sync::OnceLock};

use rustix::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd, RawFd};

/// The terminal descriptor the application passed to [`set_tty`], if any.
static TTY: OnceLock<OwnedFd> = OnceLock::new();

/// A file descriptor wrapper.
///
/// It allows to retrieve raw file descriptor, write to the file descriptor and
/// mainly it closes the file descriptor once dropped.
pub enum FileDesc<'a> {
    Owned(OwnedFd),
    Borrowed(BorrowedFd<'a>),
}

impl FileDesc<'_> {
    #[cfg(feature = "events")]
    pub fn read(&self, buffer: &mut [u8]) -> io::Result<usize> {
        let fd = match self {
            FileDesc::Owned(fd) => fd.as_fd(),
            FileDesc::Borrowed(fd) => fd.as_fd(),
        };
        let result = rustix::io::read(fd, buffer)?;
        Ok(result)
    }

    pub fn raw_fd(&self) -> RawFd {
        match self {
            FileDesc::Owned(fd) => fd.as_raw_fd(),
            FileDesc::Borrowed(fd) => fd.as_raw_fd(),
        }
    }
}

impl AsRawFd for FileDesc<'_> {
    fn as_raw_fd(&self) -> RawFd {
        self.raw_fd()
    }
}

impl AsFd for FileDesc<'_> {
    fn as_fd(&self) -> BorrowedFd<'_> {
        match self {
            FileDesc::Owned(fd) => fd.as_fd(),
            FileDesc::Borrowed(fd) => fd.as_fd(),
        }
    }
}

/// Sets the terminal descriptor that crossterm uses wherever it would otherwise open `/dev/tty`.
///
/// Without this, crossterm opens `/dev/tty` at runtime: [`window_size`] and [`size`] open it on
/// every call, including when a resize event is read, raw mode and the event reader open it when
/// standard input is not a terminal, and the keyboard enhancement query opens it to send the
/// query. Sandboxes that refuse to open paths once they are entered, such as Capsicum capability mode on FreeBSD,
/// `pledge`/`unveil` on OpenBSD and Landlock or seccomp on Linux, make those opens fail. Open the
/// terminal before entering the sandbox and pass it here, and crossterm uses that descriptor
/// instead of opening `/dev/tty` again.
///
/// Everything else stays the same. Standard input is still used for input and raw mode when it is
/// a terminal, and [`window_size`] still falls back to standard output, standard error and
/// standard input when the descriptor cannot report a size. Crossterm keeps the descriptor open
/// until the process exits.
///
/// The descriptor can be set only once. This function returns an error of kind
/// [`InvalidInput`](io::ErrorKind::InvalidInput) when `fd` is not a terminal, and of kind
/// [`AlreadyExists`](io::ErrorKind::AlreadyExists) when a descriptor was already set. Call it
/// before the first event is read, because the event reader picks its input descriptor when it
/// starts.
///
/// This function is only available on Unix.
///
/// # Examples
///
/// ```no_run
/// use std::{fs::File, io};
///
/// fn main() -> io::Result<()> {
///     let tty = File::options().read(true).write(true).open("/dev/tty")?;
///     crossterm::terminal::set_tty(tty)?;
///
///     // Enter the sandbox here. Crossterm no longer needs to open /dev/tty.
///
///     let (columns, rows) = crossterm::terminal::size()?;
///     println!("{columns}x{rows}");
///     Ok(())
/// }
/// ```
///
/// [`window_size`]: crate::terminal::window_size
/// [`size`]: crate::terminal::size
pub fn set_tty(fd: impl Into<OwnedFd>) -> io::Result<()> {
    let fd = fd.into();
    if !rustix::termios::isatty(&fd) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the descriptor passed to set_tty is not a terminal",
        ));
    }
    TTY.set(fd).map_err(|_| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "a terminal descriptor was already set with set_tty",
        )
    })
}

/// Returns the terminal descriptor passed to [`set_tty`], if any.
pub(crate) fn configured_tty() -> Option<BorrowedFd<'static>> {
    TTY.get().map(|fd| fd.as_fd())
}

/// Creates a file descriptor pointing to the standard input, the descriptor passed to
/// [`set_tty`] or `/dev/tty`, in that order.
pub fn tty_fd() -> io::Result<FileDesc<'static>> {
    use std::fs::File;

    let stdin = rustix::stdio::stdin();
    let fd = if rustix::termios::isatty(stdin) {
        FileDesc::Borrowed(stdin)
    } else if let Some(tty) = configured_tty() {
        FileDesc::Borrowed(tty)
    } else {
        let dev_tty = File::options().read(true).write(true).open("/dev/tty")?;
        FileDesc::Owned(dev_tty.into())
    };
    Ok(fd)
}
