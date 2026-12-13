use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::main_thread::MainJob;

#[derive(Default)]
pub struct TimerJobs {
    waiting: Vec<(usize, MainJob)>,
}

impl TimerJobs {
    pub const fn new() -> Self {
        Self {
            waiting: Vec::new(),
        }
    }

    pub fn add(&mut self, timer: usize, job: MainJob) {
        self.waiting.push((timer, job));
    }

    pub fn take(&mut self, timer: usize) -> Option<MainJob> {
        let index = self.waiting.iter().position(|(id, _)| *id == timer)?;
        Some(self.waiting.remove(index).1)
    }
}

pub fn run_contained(job: MainJob) {
    if catch_unwind(AssertUnwindSafe(job)).is_err() {
        tracing::error!(code = "main_loop_job_failed");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[test]
    fn a_timer_runs_its_own_job_once() {
        let ran = Arc::new(Mutex::new(Vec::new()));
        let mut jobs = TimerJobs::new();
        for timer in [7, 9] {
            let ran = Arc::clone(&ran);
            jobs.add(timer, Box::new(move || ran.lock().unwrap().push(timer)));
        }
        assert!(jobs.take(8).is_none());
        for timer in [7, 9] {
            run_contained(jobs.take(timer).unwrap());
            assert!(jobs.take(timer).is_none());
        }
        assert_eq!(*ran.lock().unwrap(), [7, 9]);
    }

    #[test]
    fn a_job_that_panics_does_not_unwind_into_the_message_loop() {
        let contained = catch_unwind(AssertUnwindSafe(|| {
            run_contained(Box::new(|| panic!("job failed")));
        }));
        assert!(contained.is_ok());
    }
}
