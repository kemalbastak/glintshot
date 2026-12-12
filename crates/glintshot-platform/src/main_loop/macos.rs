use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, PoisonError};

use block2::RcBlock;
use glintshot_core::errors::PlatformError;
use objc2_core_foundation::{CFRunLoop, CFType, kCFRunLoopCommonModes};

use crate::main_thread::MainJob;

pub fn perform_on_main_loop(job: MainJob) -> Result<(), PlatformError> {
    let main = CFRunLoop::main().ok_or(PlatformError::Unavailable {
        operation: "main_run_loop",
    })?;
    perform_on(&main, job);
    Ok(())
}

fn perform_on(run_loop: &CFRunLoop, job: MainJob) {
    let job = Mutex::new(Some(job));
    let block = RcBlock::new(move || {
        let job = job.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(job) = job
            && catch_unwind(AssertUnwindSafe(job)).is_err()
        {
            tracing::error!(code = "main_loop_job_failed");
        }
    });
    let modes = unsafe { kCFRunLoopCommonModes }.map(|modes| -> &CFType { modes });
    unsafe { run_loop.perform_block(modes, Some(&block)) };
    run_loop.wake_up();
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc::channel;
    use std::thread;
    use std::time::Duration;

    use objc2_core_foundation::{
        CFAbsoluteTimeGetCurrent, CFRetained, CFRunLoopTimer, CFString, kCFRunLoopDefaultMode,
    };

    use super::*;

    const LIMIT_S: f64 = 10.0;

    struct Shared(CFRetained<CFRunLoop>);

    unsafe impl Send for Shared {}

    impl Shared {
        fn perform(&self, job: MainJob) {
            perform_on(&self.0, job);
        }
    }

    type Steps = Arc<Mutex<Vec<&'static str>>>;

    fn step(steps: &Steps, name: &'static str) {
        steps.lock().unwrap().push(name);
    }

    fn stop() {
        CFRunLoop::current().unwrap().stop();
    }

    fn loop_that_stays_open() -> CFRetained<CFRunLoop> {
        let here = CFRunLoop::current().unwrap();
        let idle = RcBlock::new(|_: *mut CFRunLoopTimer| {});
        let fire = CFAbsoluteTimeGetCurrent() + 100.0 * LIMIT_S;
        let timer = unsafe { CFRunLoopTimer::with_handler(None, fire, 0.0, 0, 0, Some(&idle)) };
        here.add_timer(timer.as_deref(), unsafe { kCFRunLoopCommonModes });
        here
    }

    fn run_default() {
        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, LIMIT_S, false);
    }

    #[test]
    fn a_job_that_tracks_in_its_own_mode_lets_jobs_of_other_threads_run() {
        let here = loop_that_stays_open();
        here.add_common_mode(Some(&CFString::from_static_str("tracking")));
        let steps = Steps::default();
        let (opened, is_open) = channel();

        let seen = Arc::clone(&steps);
        perform_on(
            &here,
            Box::new(move || {
                step(&seen, "menu opens");
                opened.send(()).unwrap();
                let tracking = CFString::from_static_str("tracking");
                CFRunLoop::run_in_mode(Some(&tracking), LIMIT_S, false);
                step(&seen, "menu closes");
                stop();
            }),
        );

        let seen = Arc::clone(&steps);
        let shared = Shared(here);
        let other = thread::spawn(move || {
            is_open
                .recv_timeout(Duration::from_secs_f64(LIMIT_S))
                .unwrap();
            shared.perform(Box::new(move || {
                step(&seen, "other job");
                stop();
            }));
        });
        run_default();
        other.join().unwrap();
        assert_eq!(
            *steps.lock().unwrap(),
            ["menu opens", "other job", "menu closes"]
        );
    }

    #[test]
    fn a_job_that_panics_does_not_unwind_into_the_loop() {
        let here = loop_that_stays_open();
        let steps = Steps::default();
        perform_on(&here, Box::new(|| panic!("job failed")));
        let seen = Arc::clone(&steps);
        perform_on(
            &here,
            Box::new(move || {
                step(&seen, "next job");
                stop();
            }),
        );
        run_default();
        assert_eq!(*steps.lock().unwrap(), ["next job"]);
    }
}
