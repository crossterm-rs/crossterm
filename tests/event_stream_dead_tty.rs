#![cfg(all(unix, feature = "event-stream"))]

use std::time::Duration;
use std::{
    fs::File,
    io::{self, Write},
    task::Poll,
};

use crossterm::event::{Event, EventStream, KeyCode, KeyEvent, KeyModifiers};
use futures::{StreamExt, poll};
use rustix::stdio::dup2_stdin;
use rustix::termios::{LocalModes, OptionalActions, SpecialCodeIndex, tcgetattr, tcsetattr};
use rustix_openpty::openpty;

#[tokio::test(flavor = "current_thread")]
async fn event_stream_reports_dead_stdin_and_terminates() -> io::Result<()> {
    let pty = openpty(/*termios*/ None, /*winsize*/ None)?;
    let mut termios = tcgetattr(&pty.user)?;
    termios.local_modes.insert(LocalModes::ICANON);
    termios.special_codes[SpecialCodeIndex::VEOF] = 4;
    tcsetattr(&pty.user, OptionalActions::Now, &termios)?;
    dup2_stdin(&pty.user)?;
    drop(pty.user);

    let mut stream = EventStream::new();
    let mut controller = File::from(pty.controller);
    controller.write_all(b"\x04q\n")?;
    for code in [KeyCode::Char('q'), KeyCode::Enter] {
        let event = tokio::time::timeout(Duration::from_secs(2), stream.next())
            .await
            .expect("canonical input never reached the stream")
            .expect("Ctrl-D must not end a live stream")?;
        assert_eq!(event, Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
    }
    let mut next = stream.next();
    assert!(matches!(poll!(&mut next), Poll::Pending));
    drop(controller);

    let result = tokio::time::timeout(Duration::from_secs(2), next)
        .await
        .expect("EventStream did not report the closed stdin");
    let error = result
        .expect("EventStream terminated without reporting the closed stdin")
        .expect_err("EventStream unexpectedly yielded an event");
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);

    let result = tokio::time::timeout(Duration::from_millis(100), stream.next())
        .await
        .expect("EventStream did not terminate after reporting the error");
    assert!(result.is_none());

    Ok(())
}
