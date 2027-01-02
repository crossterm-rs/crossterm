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
use parking_lot::Mutex;

use crate::event::{
    Event,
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
    poll_internal_waker: Waker,
    stream_state: Arc<Mutex<StreamState>>,
    stream_wake_task_executed: Arc<AtomicBool>,
    stream_wake_task_should_shutdown: Arc<AtomicBool>,
    task_sender: SyncSender<Task>,
}

#[derive(Debug)]
enum StreamState {
    Active,
    Error(io::Error),
    Terminated,
}

impl StreamState {
    fn take_result(&mut self) -> Option<Poll<Option<io::Result<Event>>>> {
        match self {
            Self::Active => None,
            Self::Terminated => Some(Poll::Ready(None)),
            Self::Error(_) => {
                let Self::Error(error) = std::mem::replace(self, Self::Active) else {
                    unreachable!();
                };
                Some(self.report_error(error))
            }
        }
    }

    fn report_error(&mut self, error: io::Error) -> Poll<Option<io::Result<Event>>> {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            *self = Self::Terminated;
        }
        Poll::Ready(Some(Err(error)))
    }
}

impl Default for EventStream {
    fn default() -> Self {
        let (task_sender, receiver) = mpsc::sync_channel::<Task>(1);

        thread::spawn(move || {
            while let Ok(task) = receiver.recv() {
                loop {
                    match internal::poll(None, &EventFilter) {
                        Ok(true) => break,
                        Ok(false) => {}
                        Err(error) => {
                            let mut state = task.stream_state.lock();
                            if matches!(*state, StreamState::Active)
                                && !task.stream_wake_task_should_shutdown.load(Ordering::SeqCst)
                            {
                                *state = StreamState::Error(error);
                            }
                            break;
                        }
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
            poll_internal_waker: internal::lock_event_reader().waker(),
            stream_state: Arc::new(Mutex::new(StreamState::Active)),
            stream_wake_task_executed: Arc::new(AtomicBool::new(false)),
            stream_wake_task_should_shutdown: Arc::new(AtomicBool::new(false)),
            task_sender,
        }
    }
}

impl EventStream {
    /// Constructs a new instance of `EventStream`.
    pub fn new() -> EventStream {
        EventStream::default()
    }
}

struct Task {
    stream_waker: std::task::Waker,
    stream_state: Arc<Mutex<StreamState>>,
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
// poll_internal(None, &EventFilter) call. This call blocks until an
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
        if let Some(result) = self.stream_state.lock().take_result() {
            return result;
        }

        match internal::poll(Some(Duration::from_secs(0)), &EventFilter) {
            Ok(true) => match internal::read(&EventFilter) {
                Ok(InternalEvent::Event(event)) => Poll::Ready(Some(Ok(event))),
                Err(error) => self.stream_state.lock().report_error(error),
                #[cfg(unix)]
                _ => unreachable!(),
            },
            Ok(false) => {
                let mut state = self.stream_state.lock();
                if let Some(result) = state.take_result() {
                    return result;
                }
                if !self
                    .stream_wake_task_executed
                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    // https://github.com/rust-lang/rust/issues/80486#issuecomment-752244166
                    .unwrap_or_else(|x| x)
                {
                    let stream_waker = cx.waker().clone();
                    let stream_state = self.stream_state.clone();
                    let stream_wake_task_executed = self.stream_wake_task_executed.clone();
                    let stream_wake_task_should_shutdown =
                        self.stream_wake_task_should_shutdown.clone();

                    stream_wake_task_should_shutdown.store(false, Ordering::SeqCst);

                    let _ = self.task_sender.send(Task {
                        stream_waker,
                        stream_state,
                        stream_wake_task_executed,
                        stream_wake_task_should_shutdown,
                    });
                }
                Poll::Pending
            }
            Err(error) => self.stream_state.lock().report_error(error),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worker_error_only_ends_the_stream_at_eof() {
        let mut state = StreamState::Error(io::Error::other("temporary poll error"));
        let Some(Poll::Ready(Some(Err(error)))) = state.take_result() else {
            panic!("the worker error must reach the consumer");
        };
        assert_eq!(error.to_string(), "temporary poll error");
        assert!(state.take_result().is_none(), "must continue polling");

        state = StreamState::Error(io::ErrorKind::UnexpectedEof.into());
        let Some(Poll::Ready(Some(Err(error)))) = state.take_result() else {
            panic!("EOF must reach the consumer before termination");
        };
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        assert!(matches!(state.take_result(), Some(Poll::Ready(None))));
    }
}
