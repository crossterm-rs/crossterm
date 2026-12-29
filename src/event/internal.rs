use std::time::Duration;

use parking_lot::{MappedMutexGuard, Mutex, MutexGuard};

#[cfg(unix)]
use crate::event::KeyboardEnhancementFlags;
use crate::event::{Event, filter::Filter, read::InternalEventReader, timeout::PollTimeout};

/// Static instance of `InternalEventReader`.
/// This needs to be static because there can be one event reader.
static EVENT_READER: Mutex<Option<InternalEventReader>> = parking_lot::const_mutex(None);

pub(crate) fn lock_event_reader() -> MappedMutexGuard<'static, InternalEventReader> {
    MutexGuard::map(EVENT_READER.lock(), |reader| {
        reader.get_or_insert_with(InternalEventReader::default)
    })
}

fn try_lock_event_reader_for(
    duration: Duration,
) -> Option<MappedMutexGuard<'static, InternalEventReader>> {
    // A timed attempt yields the thread to the OS several times before it gives up, even
    // with no time left. The `EventStream` worker holds the reader while it waits for input,
    // so a caller that asked not to wait would go through that on almost every poll.
    let reader = if duration.is_zero() {
        EVENT_READER.try_lock()
    } else {
        EVENT_READER.try_lock_for(duration)
    }?;
    Some(MutexGuard::map(reader, |reader| {
        reader.get_or_insert_with(InternalEventReader::default)
    }))
}

/// Polls to check if there are any `InternalEvent`s that can be read within the given duration.
///
/// `None` waits until an event is available, and so does a timeout too long for [`PollTimeout`].
pub(crate) fn poll<F>(timeout: Option<Duration>, filter: &F) -> std::io::Result<bool>
where
    F: Filter,
{
    let (mut reader, timeout) = if let Some(timeout) = timeout {
        let poll_timeout = PollTimeout::new(Some(timeout));
        let reader = match try_lock_event_reader_for(timeout) {
            Some(reader) => reader,
            None => return Ok(false),
        };
        (reader, poll_timeout.leftover())
    } else {
        (lock_event_reader(), None)
    };
    reader.poll(timeout, filter)
}

/// Reads a single `InternalEvent`.
pub(crate) fn read<F>(filter: &F) -> std::io::Result<InternalEvent>
where
    F: Filter,
{
    let mut reader = lock_event_reader();
    reader.read(filter)
}

/// Reads a single `InternalEvent`. Non-blocking.
pub(crate) fn try_read<F>(filter: &F) -> Option<InternalEvent>
where
    F: Filter,
{
    let mut reader = lock_event_reader();
    reader.try_read(filter)
}

/// An internal event.
///
/// Encapsulates publicly available `Event` with additional internal
/// events that shouldn't be publicly available to the crate users.
#[derive(Debug, PartialOrd, PartialEq, Hash, Clone, Eq)]
pub(crate) enum InternalEvent {
    /// An event.
    Event(Event),
    /// A cursor position (`col`, `row`).
    #[cfg(unix)]
    CursorPosition(u16, u16),
    /// The progressive keyboard enhancement flags enabled by the terminal.
    #[cfg(unix)]
    KeyboardEnhancementFlags(KeyboardEnhancementFlags),
    /// Attributes and architectural class of the terminal.
    #[cfg(unix)]
    PrimaryDeviceAttributes,
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, thread};

    use super::*;

    #[test]
    fn zero_timeout_gives_up_while_another_thread_holds_the_reader() {
        let (locked, is_locked) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let holder = thread::spawn(move || {
            let reader = EVENT_READER.lock();
            locked.send(()).unwrap();
            released.recv().unwrap();
            drop(reader);
        });

        is_locked.recv().unwrap();
        assert!(try_lock_event_reader_for(Duration::ZERO).is_none());

        release.send(()).unwrap();
        // Any other timeout still waits for the reader.
        assert!(try_lock_event_reader_for(Duration::from_secs(10)).is_some());
        holder.join().unwrap();
        assert!(try_lock_event_reader_for(Duration::ZERO).is_some());
    }
}
