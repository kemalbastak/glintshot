use std::sync::atomic::{AtomicBool, Ordering};

use glintshot_core::errors::PlatformError;
use glintshot_platform::main_thread::MainJob;

struct MenuSlot(&'static AtomicBool);

impl MenuSlot {
    fn claim(open: &'static AtomicBool) -> Option<Self> {
        (!open.swap(true, Ordering::AcqRel)).then(|| Self(open))
    }
}

impl Drop for MenuSlot {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

pub fn schedule_menu(
    open: &'static AtomicBool,
    schedule: impl FnOnce(MainJob) -> Result<(), PlatformError>,
    track: impl FnOnce() + Send + 'static,
) -> Result<(), PlatformError> {
    let Some(slot) = MenuSlot::claim(open) else {
        return Ok(());
    };
    schedule(Box::new(move || {
        let _slot = slot;
        track();
    }))
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::Arc;
    use std::sync::atomic::AtomicU32;

    use super::*;

    #[test]
    fn a_second_menu_is_dropped_until_the_first_one_is_closed() {
        static OPEN: AtomicBool = AtomicBool::new(false);
        let shown = Arc::new(AtomicU32::new(0));
        let ask = |queue: &mut Vec<MainJob>| {
            let shown = Arc::clone(&shown);
            schedule_menu(
                &OPEN,
                |job| {
                    queue.push(job);
                    Ok(())
                },
                move || {
                    shown.fetch_add(1, Ordering::SeqCst);
                    let mut nested = Vec::new();
                    schedule_menu(
                        &OPEN,
                        |job| {
                            nested.push(job);
                            Ok(())
                        },
                        || {},
                    )
                    .unwrap();
                    assert_eq!(nested.len(), 0, "while the menu is open");
                },
            )
        };
        let mut queue = Vec::new();
        for _ in 0..2 {
            ask(&mut queue).unwrap();
            ask(&mut queue).unwrap();
            assert_eq!(queue.len(), 1, "before the menu opens");
            queue.remove(0)();
        }
        assert_eq!(shown.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_menu_that_fails_or_never_opens_does_not_block_the_next_one() {
        static OPEN: AtomicBool = AtomicBool::new(false);
        let unavailable = PlatformError::Unavailable { operation: "test" };
        let refused = schedule_menu(&OPEN, |_| Err(unavailable), || {});
        assert_eq!(refused, Err(unavailable));

        let ask = |track: fn()| {
            let mut queued = None;
            schedule_menu(
                &OPEN,
                |job| {
                    queued = Some(job);
                    Ok(())
                },
                track,
            )
            .unwrap();
            queued
        };
        let broken = ask(|| panic!("menu failed")).unwrap();
        assert!(catch_unwind(AssertUnwindSafe(broken)).is_err());
        drop(ask(|| {}).unwrap());
        assert!(ask(|| {}).is_some());
    }
}
