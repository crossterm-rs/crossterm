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
    Some(MutexGuard::map(
        EVENT_READER.try_lock_for(duration)?,
        |reader| reader.get_or_insert_with(InternalEventReader::default),
    ))
}

#[cfg(unix)]
static QUERY_LOCK: Mutex<Queries> = parking_lot::const_mutex(Queries { owed_sentinels: 0 });

/// What the query lock knows about replies still on their way.
#[cfg(unix)]
pub(crate) struct Queries {
    /// DA1 replies owed to queries that stopped waiting for them. Terminals answer in order, so
    /// every reply before the last of these belongs to one of those queries.
    pub(crate) owed_sentinels: usize,
}

/// Serializes terminal queries (a write followed by waiting for the reply).
///
/// Replies carry no request id, and several queries share DA1 as their
/// sentinel, so two queries in flight at once can take each other's replies.
/// Every query holds this lock from before it writes until it has its reply.
#[cfg(unix)]
pub(crate) fn lock_queries() -> MutexGuard<'static, Queries> {
    QUERY_LOCK.lock()
}

/// Discards every queued terminal reply. User events are kept.
///
/// Must be called with [`lock_queries`] held: then no query is waiting, so any
/// queued reply is stale (it arrived after its query timed out, or nothing
/// asked for it) and would otherwise sit in the queue forever.
#[cfg(unix)]
pub(crate) fn drain_stale_replies(queries: &mut Queries) -> std::io::Result<()> {
    // Another thread blocked in `event::read` holds the reader; its queue is left as is.
    if let Some(mut reader) = try_lock_event_reader_for(Duration::ZERO) {
        for reply in reader.drain(&crate::event::filter::ReplyFilter)? {
            if let InternalEvent::PrimaryDeviceAttributes(_) = reply {
                queries.owed_sentinels = queries.owed_sentinels.saturating_sub(1);
            }
        }
    }
    Ok(())
}

/// Polls to check if there are any `InternalEvent`s that can be read within the given duration.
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
    ///
    /// The vec contains the `;`-separated parameters from `ESC [ ? … c`.
    #[cfg(unix)]
    PrimaryDeviceAttributes(Vec<u16>),
    /// DCS `ESC P > | <name> ESC \` response to an XTVERSION query (`ESC [ > q`).
    #[cfg(unix)]
    XtVersionResponse(String),
    /// DCS `ESC P 1 + r <name>=<value> ESC \` (or `ESC P 0 + r <name> ESC \`)
    /// response to an XTGETTCAP query. Name and value are hex-decoded; the value
    /// is `None` when the terminal doesn't know the capability.
    #[cfg(unix)]
    TermcapResponse { name: String, value: Option<String> },
}
