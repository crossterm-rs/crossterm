use std::time::{Duration, Instant};

/// Keeps track of the elapsed time since the moment the polling started.
#[derive(Debug, Clone)]
pub struct PollTimeout {
    timeout: Option<Duration>,
    start: Instant,
}

/// Longest timeout handed to the OS. Longer ones (over three years) are treated as "no timeout".
///
/// macOS rejects long timeouts with `EINVAL`: `select` (used by `use-dev-tty`) above 100 million
/// seconds, and `kevent` (used by mio) above `i32::MAX` seconds.
const MAX_TIMEOUT: Duration = Duration::from_secs(100_000_000);

impl PollTimeout {
    /// Constructs a new `PollTimeout` with the given optional `Duration`.
    ///
    /// A timeout longer than [`MAX_TIMEOUT`] is stored as `None`, so it never elapses.
    pub fn new(timeout: Option<Duration>) -> PollTimeout {
        PollTimeout {
            timeout: timeout.filter(|timeout| *timeout <= MAX_TIMEOUT),
            start: Instant::now(),
        }
    }

    /// Returns whether the timeout has elapsed.
    ///
    /// It always returns `false` if the initial timeout was `None` or longer than [`MAX_TIMEOUT`].
    pub fn elapsed(&self) -> bool {
        self.timeout
            .map(|timeout| self.start.elapsed() >= timeout)
            .unwrap_or(false)
    }

    /// Returns the timeout leftover (initial timeout duration - elapsed duration).
    ///
    /// It always returns `None` if the initial timeout was `None` or longer than [`MAX_TIMEOUT`].
    pub fn leftover(&self) -> Option<Duration> {
        self.timeout.map(|timeout| {
            let elapsed = self.start.elapsed();

            if elapsed >= timeout {
                Duration::from_secs(0)
            } else {
                timeout - elapsed
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{MAX_TIMEOUT, PollTimeout};

    #[test]
    pub fn test_timeout_without_duration_does_not_have_leftover() {
        let timeout = PollTimeout::new(None);
        assert_eq!(timeout.leftover(), None)
    }

    #[test]
    pub fn test_huge_timeout_is_not_passed_to_the_os() {
        let timeout = PollTimeout::new(Some(Duration::MAX));
        assert_eq!(timeout.leftover(), None);
        assert!(!timeout.elapsed());

        let timeout = PollTimeout::new(Some(MAX_TIMEOUT));
        assert!(timeout.leftover().is_some());
    }

    #[test]
    pub fn test_timeout_without_duration_never_elapses() {
        let timeout = PollTimeout::new(None);
        assert!(!timeout.elapsed());
    }

    #[test]
    pub fn test_timeout_elapses() {
        const TIMEOUT_MILLIS: u64 = 100;

        let timeout = PollTimeout {
            timeout: Some(Duration::from_millis(TIMEOUT_MILLIS)),
            start: Instant::now() - Duration::from_millis(2 * TIMEOUT_MILLIS),
        };

        assert!(timeout.elapsed());
    }

    #[test]
    pub fn test_elapsed_timeout_has_zero_leftover() {
        const TIMEOUT_MILLIS: u64 = 100;

        let timeout = PollTimeout {
            timeout: Some(Duration::from_millis(TIMEOUT_MILLIS)),
            start: Instant::now() - Duration::from_millis(2 * TIMEOUT_MILLIS),
        };

        assert!(timeout.elapsed());
        assert_eq!(timeout.leftover(), Some(Duration::from_millis(0)));
    }

    #[test]
    pub fn test_not_elapsed_timeout_has_positive_leftover() {
        let timeout = PollTimeout::new(Some(Duration::from_secs(60)));

        assert!(!timeout.elapsed());
        assert!(timeout.leftover().unwrap() > Duration::from_secs(0));
    }
}
