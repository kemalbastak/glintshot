use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(target_os = "macos")]
mod macos;
pub mod steps;
pub mod win_layered;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::MacShutter;
#[cfg(target_os = "windows")]
pub use windows::LayeredShutter;

pub const STEP_MS: u64 = 16;
pub const FLASH_THREAD: &str = "glintshot-flash";

const BUSY: u64 = 1;

#[derive(Debug, Default)]
pub struct FlashNumber(AtomicU64);

impl FlashNumber {
    pub fn raise(&self) -> u64 {
        let mut state = self.0.load(Ordering::Acquire);
        loop {
            match self.replace(state, raised(state)) {
                Ok(_) => return raised(state) >> 1,
                Err(newer) => state = newer,
            }
        }
    }

    pub fn raise_if_busy(&self) -> Option<u64> {
        let mut state = self.0.load(Ordering::Acquire);
        while state & BUSY == BUSY {
            match self.replace(state, raised(state)) {
                Ok(_) => return Some(raised(state) >> 1),
                Err(newer) => state = newer,
            }
        }
        None
    }

    pub fn is_current(&self, number: u64) -> bool {
        self.0.load(Ordering::Acquire) >> 1 == number
    }

    pub fn settle(&self, number: u64) -> bool {
        let idle = number << 1;
        self.replace(idle | BUSY, idle).is_ok()
    }

    fn replace(&self, from: u64, to: u64) -> Result<u64, u64> {
        self.0
            .compare_exchange(from, to, Ordering::AcqRel, Ordering::Acquire)
    }
}

fn raised(state: u64) -> u64 {
    (((state >> 1) + 1) << 1) | BUSY
}

pub fn motion_reduced<E>(read: Result<bool, E>) -> bool {
    read.unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_motion_setting_that_cannot_be_read_counts_as_reduced() {
        assert!(motion_reduced(Err(())));
        assert!(motion_reduced::<()>(Ok(true)));
        assert!(!motion_reduced::<()>(Ok(false)));
    }

    #[test]
    fn only_the_newest_number_is_current_and_only_it_ends_the_flash() {
        let number = FlashNumber::default();
        assert_eq!(number.raise_if_busy(), None);
        let first = number.raise();
        assert!(number.is_current(first));
        let second = number.raise_if_busy().unwrap();
        assert!(second > first);
        assert!(!number.is_current(first) && number.is_current(second));
        assert!(!number.settle(first));
        let third = number.raise_if_busy().unwrap();
        assert!(number.settle(third));
        assert_eq!(number.raise_if_busy(), None);
    }
}
