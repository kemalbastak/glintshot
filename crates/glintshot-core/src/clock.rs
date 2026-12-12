use crate::errors::PlatformError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalDateTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

pub trait Clock: Send + Sync {
    fn monotonic_ms(&self) -> u64;
    fn unix_ms(&self) -> u64;
    fn local_now(&self) -> Result<LocalDateTime, PlatformError>;
}

pub const EPOCH: LocalDateTime = LocalDateTime {
    year: 1970,
    month: 1,
    day: 1,
    hour: 0,
    minute: 0,
    second: 0,
};

pub fn local_or_epoch(clock: &dyn Clock) -> LocalDateTime {
    clock.local_now().unwrap_or_else(|error| {
        tracing::warn!(code = "local_time_failed", error = %error);
        EPOCH
    })
}

#[cfg(any(test, feature = "mock"))]
pub use mock::MockClock;

#[cfg(any(test, feature = "mock"))]
mod mock {
    use std::sync::{Mutex, PoisonError};

    use super::{Clock, LocalDateTime};
    use crate::errors::PlatformError;

    #[derive(Debug)]
    pub struct MockClock {
        state: Mutex<(u64, u64, LocalDateTime)>,
    }

    impl MockClock {
        pub fn new(mono: u64, unix: u64, local: LocalDateTime) -> Self {
            Self {
                state: Mutex::new((mono, unix, local)),
            }
        }

        pub fn advance(&self, ms: u64) {
            let mut state = self.lock();
            state.0 = state.0.saturating_add(ms);
            state.1 = state.1.saturating_add(ms);
        }

        pub fn set_local(&self, t: LocalDateTime) {
            self.lock().2 = t;
        }

        fn lock(&self) -> std::sync::MutexGuard<'_, (u64, u64, LocalDateTime)> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn read(&self) -> (u64, u64, LocalDateTime) {
            *self.lock()
        }
    }

    impl Clock for MockClock {
        fn monotonic_ms(&self) -> u64 {
            self.read().0
        }

        fn unix_ms(&self) -> u64 {
            self.read().1
        }

        fn local_now(&self) -> Result<LocalDateTime, PlatformError> {
            Ok(self.read().2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON: LocalDateTime = LocalDateTime {
        year: 2026,
        month: 12,
        day: 10,
        hour: 12,
        minute: 0,
        second: 0,
    };

    #[test]
    fn mock_clock_advance_and_set_local() {
        let mock = MockClock::new(1_000, 1_800_000_000_000, NOON);
        let clock: &dyn Clock = &mock;

        mock.advance(6_000);
        assert_eq!(clock.monotonic_ms(), 7_000);
        assert_eq!(clock.unix_ms(), 1_800_000_006_000);
        assert_eq!(clock.local_now(), Ok(NOON));

        let later = LocalDateTime { second: 5, ..NOON };
        mock.set_local(later);
        assert_eq!(clock.local_now(), Ok(later));
    }
}
