use std::{
    io,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
    task::{Context, Poll},
    thread,
    time::Duration,
};

use futures_core::stream::Stream;

use crate::event::{
    Event, ReadOptions,
    filter::EventFilter,
    internal::{self, InternalEvent},
    sys::Waker,
};

/// A stream of `Result<Event>`.
///
/// **This type is not available by default. You have to use the `event-stream` feature flag
/// to make it available.**
///
/// It implements the [Stream](futures_core::stream::Stream)
/// trait and allows you to receive [`Event`]s with [`smol`](https://crates.io/crates/smol)
/// or [`tokio`](https://crates.io/crates/tokio) crates.
///
/// Check the [examples](https://github.com/crossterm-rs/crossterm/tree/master/examples) folder to see how to use
/// it (`event-stream-*`).
///
/// # Threads
///
/// Each `EventStream` starts its own operating system thread when it is created, and the thread
/// stops after the stream is dropped. The thread blocks while it waits for input and then wakes the
/// task that is polling the stream. Your async runtime doesn't manage it, so it isn't counted in the
/// runtime's worker or blocking threads.
#[derive(Debug)]
pub struct EventStream {
    filter: EventFilter,
    poll_internal_waker: Waker,
    stream_wake_task_executed: Arc<AtomicBool>,
    stream_wake_task_should_shutdown: Arc<AtomicBool>,
    task_sender: SyncSender<Task>,
}

impl Default for EventStream {
    fn default() -> Self {
        let (task_sender, receiver) = mpsc::sync_channel::<Task>(1);

        thread::spawn(move || {
            while let Ok(task) = receiver.recv() {
                loop {
                    if let Ok(true) = internal::poll(None, &task.filter) {
                        break;
                    }

                    if task.stream_wake_task_should_shutdown.load(Ordering::SeqCst) {
                        break;
                    }
                }
                task.stream_wake_task_executed
                    .store(false, Ordering::SeqCst);
                task.stream_waker.wake();
            }
        });

        EventStream {
            filter: EventFilter::default(),
            poll_internal_waker: internal::lock_event_reader().waker(),
            stream_wake_task_executed: Arc::new(AtomicBool::new(false)),
            stream_wake_task_should_shutdown: Arc::new(AtomicBool::new(false)),
            task_sender,
        }
    }
}

impl EventStream {
    /// Constructs a new instance of `EventStream` that ignores key releases.
    ///
    /// This suits programs that act once for each key, such as editors and menus. If yours needs
    /// to know when a key is let go, as games, music apps and push-to-talk do, use
    /// [`EventStream::with_options`] with [`ReadOptions::with_key_releases`].
    ///
    /// Before 0.30 the stream included releases. A check of `KeyEvent::kind` that was only there
    /// to skip them can go.
    ///
    /// # Examples
    ///
    /// Print events until Esc is pressed:
    ///
    /// ```no_run
    /// use std::io;
    ///
    /// use crossterm::event::{Event, EventStream, KeyCode};
    /// use futures::StreamExt;
    ///
    /// async fn print_events() -> io::Result<()> {
    ///     let mut events = EventStream::new();
    ///     while let Some(event) = events.next().await {
    ///         let event = event?;
    ///         println!("{event:?}");
    ///         if event == Event::Key(KeyCode::Esc.into()) {
    ///             break;
    ///         }
    ///     }
    ///     Ok(())
    /// }
    /// ```
    pub fn new() -> EventStream {
        EventStream::default()
    }

    /// Constructs a new instance of `EventStream` that includes key releases if `options` ask for
    /// them.
    ///
    /// Use this instead of [`EventStream::new`], which ignores releases, in an async program that
    /// needs to know when a key is let go: a game that moves a character or charges a jump while a
    /// key is down, a music app that plays a note for as long as its key is held, or push-to-talk
    /// that stops recording on release.
    ///
    /// Events that the options leave out are discarded. On Unix, the terminal sends releases only
    /// after you push `KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES` and
    /// `KeyboardEnhancementFlags::REPORT_EVENT_TYPES` with `PushKeyboardEnhancementFlags`, and only
    /// if it supports the kitty keyboard protocol. Windows always sends them.
    ///
    /// # Examples
    ///
    /// Print key presses and releases, along with all other events:
    ///
    /// ```no_run
    /// use std::io;
    ///
    /// use crossterm::event::{EventStream, ReadOptions};
    /// use futures::StreamExt;
    ///
    /// async fn print_events() -> io::Result<()> {
    ///     let options = ReadOptions::with_key_releases();
    ///     let mut events = EventStream::with_options(options);
    ///     while let Some(event) = events.next().await {
    ///         println!("{:?}", event?);
    ///     }
    ///     Ok(())
    /// }
    /// ```
    pub fn with_options(options: ReadOptions) -> EventStream {
        let mut stream = EventStream::default();
        stream.filter = EventFilter(options);
        stream
    }
}

struct Task {
    filter: EventFilter,
    stream_waker: std::task::Waker,
    stream_wake_task_executed: Arc<AtomicBool>,
    stream_wake_task_should_shutdown: Arc<AtomicBool>,
}

// Note to future me
//
// We need two wakers in order to implement EventStream correctly.
//
// 1. futures::Stream waker
//
// Stream::poll_next can return Poll::Pending which means that there's no
// event available. We are going to spawn a thread with the
// poll_internal(None, &filter) call. This call blocks until an
// event is available and then we have to wake up the executor with notification
// that the task can be resumed.
//
// 2. poll_internal waker
//
// There's no event available, Poll::Pending was returned, stream waker thread
// is up and sitting in the poll_internal. User wants to drop the EventStream.
// We have to wake up the poll_internal (force it to return Ok(false)) and quit
// the thread before we drop.
impl Stream for EventStream {
    type Item = io::Result<Event>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        match internal::poll(Some(Duration::from_secs(0)), &self.filter) {
            Ok(true) => match internal::read(&self.filter) {
                Ok(InternalEvent::Event(event)) => Poll::Ready(Some(Ok(event))),
                Err(e) => Poll::Ready(Some(Err(e))),
                #[cfg(unix)]
                _ => unreachable!(),
            },
            Ok(false) => {
                if !self
                    .stream_wake_task_executed
                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    // https://github.com/rust-lang/rust/issues/80486#issuecomment-752244166
                    .unwrap_or_else(|x| x)
                {
                    let stream_waker = cx.waker().clone();
                    let stream_wake_task_executed = self.stream_wake_task_executed.clone();
                    let stream_wake_task_should_shutdown =
                        self.stream_wake_task_should_shutdown.clone();

                    stream_wake_task_should_shutdown.store(false, Ordering::SeqCst);

                    let _ = self.task_sender.send(Task {
                        filter: self.filter,
                        stream_waker,
                        stream_wake_task_executed,
                        stream_wake_task_should_shutdown,
                    });
                }
                Poll::Pending
            }
            Err(e) => Poll::Ready(Some(Err(e))),
        }
    }
}

impl Drop for EventStream {
    fn drop(&mut self) {
        self.stream_wake_task_should_shutdown
            .store(true, Ordering::SeqCst);
        let _ = self.poll_internal_waker.wake();
    }
}
