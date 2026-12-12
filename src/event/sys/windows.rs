//! This is a WINDOWS specific implementation for input related action.

use std::convert::TryFrom;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};

use crossterm_winapi::{ConsoleMode, Handle};

pub(crate) mod parse;
pub(crate) mod poll;
#[cfg(feature = "event-stream")]
pub(crate) mod waker;

const ENABLE_MOUSE_MODE: u32 = 0x0010 | 0x0080 | 0x0008;

/// Tracks the console input mode captured before enabling Windows mouse capture.
///
/// Stores `UNINITIALIZED` (`u64::MAX`) when mouse capture is inactive, or the saved `u32` console
/// mode while active.
struct MouseCaptureModeState(AtomicU64);

impl MouseCaptureModeState {
    const UNINITIALIZED: u64 = u64::MAX;

    const fn new() -> Self {
        Self(AtomicU64::new(Self::UNINITIALIZED))
    }

    fn enable<GetMode, SetMode>(&self, get_mode: GetMode, set_mode: SetMode) -> io::Result<()>
    where
        GetMode: FnOnce() -> io::Result<u32>,
        SetMode: FnOnce(u32) -> io::Result<()>,
    {
        let current_mode = get_mode()?;
        set_mode(ENABLE_MOUSE_MODE)?;
        let _ = self.0.compare_exchange(
            Self::UNINITIALIZED,
            u64::from(current_mode),
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        Ok(())
    }

    fn disable<SetMode>(&self, set_mode: SetMode) -> io::Result<()>
    where
        SetMode: FnOnce(u32) -> io::Result<()>,
    {
        let saved = self.0.load(Ordering::Acquire);
        let Ok(original_mode) = u32::try_from(saved) else {
            return Ok(());
        };
        set_mode(original_mode)?;
        let _ = self.0.compare_exchange(
            saved,
            Self::UNINITIALIZED,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        Ok(())
    }
}

static ORIGINAL_CONSOLE_MODE: MouseCaptureModeState = MouseCaptureModeState::new();

pub(crate) fn enable_mouse_capture() -> std::io::Result<()> {
    let mode = ConsoleMode::from(Handle::current_in_handle()?);
    ORIGINAL_CONSOLE_MODE.enable(|| mode.mode(), |target| mode.set_mode(target))
}

pub(crate) fn disable_mouse_capture() -> std::io::Result<()> {
    ORIGINAL_CONSOLE_MODE.disable(|original_mode| {
        let mode = ConsoleMode::from(Handle::current_in_handle()?);
        mode.set_mode(original_mode)
    })
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::io;

    use super::{ENABLE_MOUSE_MODE, MouseCaptureModeState};

    #[test]
    fn disable_before_enable_is_idempotent_noop() {
        let state = MouseCaptureModeState::new();
        let called = Cell::new(false);

        state
            .disable(|_| {
                called.set(true);
                Ok(())
            })
            .expect("disable before enable should succeed");

        assert!(!called.get());
    }

    #[test]
    fn failed_enable_does_not_record_original_mode() {
        let state = MouseCaptureModeState::new();
        let err = state
            .enable(|| Ok(0x0123), |_| Err(io::Error::other("set_mode failed")))
            .expect_err("failed set_mode should propagate");
        assert_eq!(err.kind(), io::ErrorKind::Other);

        let restore_called = Cell::new(false);
        state
            .disable(|_| {
                restore_called.set(true);
                Ok(())
            })
            .expect("disable after failed enable should be a no-op");
        assert!(!restore_called.get());
    }

    #[test]
    fn nested_enable_preserves_first_original_mode_and_disable_is_idempotent() {
        let state = MouseCaptureModeState::new();
        let applied = RefCell::new(Vec::new());

        state
            .enable(
                || Ok(0x0042),
                |mode| {
                    applied.borrow_mut().push(mode);
                    Ok(())
                },
            )
            .expect("first enable should succeed");

        state
            .enable(
                || Ok(ENABLE_MOUSE_MODE),
                |mode| {
                    applied.borrow_mut().push(mode);
                    Ok(())
                },
            )
            .expect("second enable should succeed");

        state
            .disable(|mode| {
                applied.borrow_mut().push(mode);
                Ok(())
            })
            .expect("first disable should restore initial mode");

        state
            .disable(|mode| {
                applied.borrow_mut().push(mode);
                Ok(())
            })
            .expect("repeated disable should be a no-op");

        assert_eq!(
            *applied.borrow(),
            vec![ENABLE_MOUSE_MODE, ENABLE_MOUSE_MODE, 0x0042]
        );
    }

    #[test]
    fn reenable_after_disable_captures_updated_console_mode() {
        let state = MouseCaptureModeState::new();
        let restored = RefCell::new(Vec::new());

        state
            .enable(|| Ok(0x0011), |_| Ok(()))
            .expect("first enable should succeed");
        state
            .disable(|mode| {
                restored.borrow_mut().push(mode);
                Ok(())
            })
            .expect("first disable should succeed");

        state
            .enable(|| Ok(0x0099), |_| Ok(()))
            .expect("second enable should capture new console mode");
        state
            .disable(|mode| {
                restored.borrow_mut().push(mode);
                Ok(())
            })
            .expect("second disable should restore updated console mode");

        assert_eq!(*restored.borrow(), vec![0x0011, 0x0099]);
    }

    #[test]
    fn failed_disable_retains_saved_mode_for_retry() {
        let state = MouseCaptureModeState::new();
        state
            .enable(|| Ok(0x0077), |_| Ok(()))
            .expect("enable should succeed");

        let err = state
            .disable(|_| Err(io::Error::other("transient restore error")))
            .expect_err("failed disable should propagate");
        assert_eq!(err.kind(), io::ErrorKind::Other);

        let restored = Cell::new(None);
        state
            .disable(|mode| {
                restored.set(Some(mode));
                Ok(())
            })
            .expect("retry disable should succeed");
        assert_eq!(restored.get(), Some(0x0077));
    }
}
