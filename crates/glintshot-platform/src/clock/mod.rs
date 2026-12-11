use std::time::{Instant, SystemTime, UNIX_EPOCH};

use glintshot_core::clock::{Clock, LocalDateTime};
use glintshot_core::errors::PlatformError;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
pub(crate) mod windows;

#[cfg(target_os = "macos")]
use macos as os;
#[cfg(target_os = "windows")]
use windows as os;

pub type LocalNow = fn() -> Result<LocalDateTime, PlatformError>;

pub struct SystemClock {
    origin: Instant,
    local: LocalNow,
}

impl SystemClock {
    pub fn new() -> Self {
        Self::with_local(os::local_now)
    }

    pub fn with_local(local: LocalNow) -> Self {
        Self {
            origin: Instant::now(),
            local,
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn monotonic_ms(&self) -> u64 {
        u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn unix_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            })
    }

    fn local_now(&self) -> Result<LocalDateTime, PlatformError> {
        (self.local)()
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn local_from_parts(parts: [isize; 6]) -> Result<LocalDateTime, PlatformError> {
    let [year, month, day, hour, minute, second] = parts;
    let field = |value: isize, max: u8, min: u8| {
        u8::try_from(value).ok().filter(|v| (min..=max).contains(v))
    };
    match (
        i32::try_from(year).ok(),
        field(month, 12, 1),
        field(day, 31, 1),
        field(hour, 23, 0),
        field(minute, 59, 0),
        field(second, 60, 0),
    ) {
        (Some(year), Some(month), Some(day), Some(hour), Some(minute), Some(second)) => {
            Ok(LocalDateTime {
                year,
                month,
                day,
                hour,
                minute,
                second,
            })
        }
        _ => Err(PlatformError::Unavailable {
            operation: "local_now",
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_from_parts_accepts_a_valid_date() {
        assert_eq!(local_from_parts([2026, 12, 11, 9, 30, 5]), fixed_local());
    }

    #[test]
    fn local_from_parts_rejects_out_of_range_fields() {
        let invalid = [
            [2026, 0, 11, 9, 30, 5],
            [2026, 13, 11, 9, 30, 5],
            [2026, 12, 0, 9, 30, 5],
            [2026, 12, 32, 9, 30, 5],
            [2026, 12, 11, 24, 30, 5],
            [2026, 12, 11, 9, 60, 5],
            [2026, 12, 11, 9, 30, 61],
            [isize::MAX, 12, 11, 9, 30, 5],
        ];
        for parts in invalid {
            assert_eq!(
                local_from_parts(parts),
                Err(PlatformError::Unavailable {
                    operation: "local_now"
                }),
                "{parts:?}"
            );
        }
    }

    fn fixed_local() -> Result<LocalDateTime, PlatformError> {
        Ok(LocalDateTime {
            year: 2026,
            month: 12,
            day: 11,
            hour: 9,
            minute: 30,
            second: 5,
        })
    }

    #[test]
    fn monotonic_ms_advances_from_construction() {
        let clock = SystemClock::with_local(fixed_local);
        std::thread::sleep(std::time::Duration::from_millis(15));
        let first = clock.monotonic_ms();
        assert!(first >= 15, "{first}");
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert!(clock.monotonic_ms() >= first + 5);
    }

    #[test]
    fn unix_ms_is_wall_clock() {
        let clock = SystemClock::with_local(fixed_local);
        let expected = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        assert!(clock.unix_ms().abs_diff(expected) < 1_000);
    }

    #[test]
    fn local_now_delegates_to_the_os_source() {
        let clock = SystemClock::with_local(fixed_local);
        assert_eq!(clock.local_now(), fixed_local());
    }
}
