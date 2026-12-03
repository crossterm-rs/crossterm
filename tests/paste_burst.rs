//! A paste bigger than one read must not leave the reader deaf.
//!
//! The reader used to return after the first 1 KiB chunk of a paste and wait
//! for a readiness event that never came (mio's poll is edge-triggered), so the
//! rest of the paste — and every key pressed after it — stayed unread in the
//! terminal (crossterm-rs/crossterm#1142).
#![cfg(unix)]

use crossterm::event::{Event, KeyCode, poll, read};
use std::io::Write;
use std::time::{Duration, Instant};

/// 8 000 characters is eight times the reader's buffer, so the first read
/// cannot cover it.
const PASTE: usize = 8_000;

#[test]
fn a_large_paste_does_not_deafen_the_reader() {
    let master =
        rustix::pty::openpt(rustix::pty::OpenptFlags::RDWR | rustix::pty::OpenptFlags::NOCTTY)
            .expect("openpt");
    rustix::pty::grantpt(&master).expect("grantpt");
    rustix::pty::unlockpt(&master).expect("unlockpt");
    let name = rustix::pty::ptsname(&master, Vec::new()).expect("ptsname");
    let slave = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(name.to_string_lossy().as_ref())
        .expect("open the pty slave");

    // A line discipline in canonical mode holds 8 000 newline-free bytes until
    // a newline arrives; a terminal in raw mode hands them over at once.
    let mut termios = rustix::termios::tcgetattr(&slave).expect("tcgetattr");
    termios.make_raw();
    rustix::termios::tcsetattr(&slave, rustix::termios::OptionalActions::Now, &termios)
        .expect("tcsetattr");

    // The event reader reads stdin, so put the pty there.  This test file is
    // its own binary and holds a single test, so fd 0 is nobody else's.
    rustix::stdio::dup2_stdin(&slave).expect("dup2");
    drop(slave);

    let mut master = std::fs::File::from(master);
    let writer = std::thread::spawn(move || {
        master.write_all(&[b'x'; PASTE]).expect("the paste");
        master.flush().ok();
        // A paste and a key are separate writes: the key must not need another
        // one to be noticed.
        std::thread::sleep(Duration::from_millis(300));
        master.write_all(b"\x1b[5~").expect("page up");
        master.flush().ok();
        // Keep the pty open: closing it would end the reader's input.
        std::thread::sleep(Duration::from_secs(30));
    });

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut chars = 0usize;
    let mut page_up = false;
    while Instant::now() < deadline && !page_up {
        if poll(Duration::from_millis(200)).expect("poll") {
            if let Event::Key(key) = read().expect("read") {
                match key.code {
                    KeyCode::Char(_) => chars += 1,
                    KeyCode::PageUp => page_up = true,
                    _ => {}
                }
            }
        }
    }

    assert!(
        page_up,
        "the page up after the paste never arrived: the reader stopped after \
         {chars} of {PASTE} characters"
    );
    assert_eq!(chars, PASTE, "every pasted character arrives exactly once");
    drop(writer);
}
