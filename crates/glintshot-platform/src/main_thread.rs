use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use glintshot_core::errors::PlatformError;
use glintshot_core::spans::{record_main_thread, record_main_thread_poll};

pub const MAIN_THREAD_TIMEOUT_MS: u64 = 2_000;

pub trait MainThreadRunner: Send + Sync {
    fn is_main_thread(&self) -> bool;
    fn run_sync(&self, job: Box<dyn FnOnce() + Send>) -> Result<(), PlatformError>;
    fn post(&self, job: Box<dyn FnOnce() + Send>) -> Result<(), PlatformError>;
}

pub type MainJob = Box<dyn FnOnce() + Send>;
pub type LoopJob = Box<dyn FnOnce()>;
pub type PostToMain = Arc<dyn Fn(MainJob) -> Result<(), PlatformError> + Send + Sync>;
pub type IsMainThread = Arc<dyn Fn() -> bool + Send + Sync>;

pub struct QueuedRunner {
    post: PostToMain,
    is_main: IsMainThread,
    timeout: Duration,
}

impl QueuedRunner {
    pub fn new(post: PostToMain, is_main: IsMainThread) -> Self {
        Self::with_timeout(post, is_main, Duration::from_millis(MAIN_THREAD_TIMEOUT_MS))
    }

    pub fn with_timeout(post: PostToMain, is_main: IsMainThread, timeout: Duration) -> Self {
        Self {
            post,
            is_main,
            timeout,
        }
    }
}

impl MainThreadRunner for QueuedRunner {
    fn is_main_thread(&self) -> bool {
        (self.is_main)()
    }

    fn run_sync(&self, job: MainJob) -> Result<(), PlatformError> {
        if self.is_main_thread() {
            job();
            return Ok(());
        }
        let started = Instant::now();
        let shared = Arc::new(JobShared {
            state: AtomicU8::new(QUEUED),
            finished: Mutex::new(false),
            signal: Condvar::new(),
        });
        let worker = Arc::clone(&shared);
        (self.post)(Box::new(move || {
            if worker
                .state
                .compare_exchange(QUEUED, RUNNING, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                tracing::warn!("main_thread_job_skipped");
                return;
            }
            let completion = Completion {
                shared: worker,
                state: FAILED,
            };
            job();
            completion.succeed();
        }))?;

        if !shared.wait_for(Some(self.timeout))
            && shared
                .state
                .compare_exchange(QUEUED, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            return Err(PlatformError::Unavailable {
                operation: "main_thread",
            });
        }
        shared.wait_for(None);
        let elapsed = started.elapsed();
        if elapsed > self.timeout {
            tracing::warn!(ms = elapsed_ms(elapsed), "main_thread_slow");
        }
        match shared.state.load(Ordering::Acquire) {
            DONE => Ok(()),
            _ => Err(PlatformError::Unavailable {
                operation: "main_thread",
            }),
        }
    }

    fn post(&self, job: MainJob) -> Result<(), PlatformError> {
        if self.is_main_thread() {
            job();
            return Ok(());
        }
        (self.post)(job)
    }
}

const QUEUED: u8 = 0;
const RUNNING: u8 = 1;
const DONE: u8 = 2;
const CANCELLED: u8 = 3;
const FAILED: u8 = 4;

struct JobShared {
    state: AtomicU8,
    finished: Mutex<bool>,
    signal: Condvar,
}

impl JobShared {
    fn wait_for(&self, timeout: Option<Duration>) -> bool {
        let guard = self.finished.lock().unwrap_or_else(PoisonError::into_inner);
        match timeout {
            Some(limit) => {
                let (guard, _) = self
                    .signal
                    .wait_timeout_while(guard, limit, |finished| !*finished)
                    .unwrap_or_else(PoisonError::into_inner);
                *guard
            }
            None => *self
                .signal
                .wait_while(guard, |finished| !*finished)
                .unwrap_or_else(PoisonError::into_inner),
        }
    }
}

struct Completion {
    shared: Arc<JobShared>,
    state: u8,
}

impl Completion {
    fn succeed(mut self) {
        self.state = DONE;
    }
}

impl Drop for Completion {
    fn drop(&mut self) {
        self.shared.state.store(self.state, Ordering::Release);
        *self
            .shared
            .finished
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = true;
        self.shared.signal.notify_all();
    }
}

fn elapsed_ms(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

pub fn on_main<R: Send + 'static>(
    runner: &dyn MainThreadRunner,
    op: &'static str,
    f: impl FnOnce() -> R + Send + 'static,
) -> Result<R, PlatformError> {
    run_recorded(runner, op, record_main_thread, f)
}

pub fn poll_on_main<R: Send + 'static>(
    runner: &dyn MainThreadRunner,
    op: &'static str,
    f: impl FnOnce() -> R + Send + 'static,
) -> Result<R, PlatformError> {
    run_recorded(runner, op, record_main_thread_poll, f)
}

pub fn post_on_main(
    runner: &dyn MainThreadRunner,
    op: &'static str,
    f: impl FnOnce() + Send + 'static,
) -> Result<(), PlatformError> {
    runner.post(Box::new(move || {
        let started = Instant::now();
        f();
        record_main_thread(op, elapsed_ms(started.elapsed()));
    }))
}

fn run_recorded<R: Send + 'static>(
    runner: &dyn MainThreadRunner,
    op: &'static str,
    record: fn(&'static str, u64),
    f: impl FnOnce() -> R + Send + 'static,
) -> Result<R, PlatformError> {
    let slot = Arc::new(Mutex::new(None));
    let writer = Arc::clone(&slot);
    runner.run_sync(Box::new(move || {
        let started = Instant::now();
        let value = f();
        record(op, elapsed_ms(started.elapsed()));
        *writer.lock().unwrap_or_else(PoisonError::into_inner) = Some(value);
    }))?;
    slot.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .ok_or(PlatformError::Unavailable { operation: op })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::trace_capture::capture_trace;

    fn inline_runner() -> QueuedRunner {
        QueuedRunner::new(
            Arc::new(|job: MainJob| {
                job();
                Ok(())
            }),
            Arc::new(|| true),
        )
    }

    fn parked_runner(queue: Arc<Mutex<Vec<MainJob>>>, timeout_ms: u64) -> QueuedRunner {
        QueuedRunner::with_timeout(
            Arc::new(move |job: MainJob| {
                queue.lock().unwrap().push(job);
                Ok(())
            }),
            Arc::new(|| false),
            Duration::from_millis(timeout_ms),
        )
    }

    #[test]
    fn on_main_records_main_thread_ms() {
        let runner = inline_runner();
        let (result, trace) = capture_trace(|| on_main(&runner, "clipboard_write", || 7_u8));
        assert_eq!(result, Ok(7));
        assert!(
            trace.contains("main_thread{op=\"clipboard_write\" main_thread_ms="),
            "{trace}"
        );
    }

    #[test]
    fn queued_job_cancelled_after_timeout_never_runs() {
        let queue = Arc::new(Mutex::new(Vec::new()));
        let runner = parked_runner(Arc::clone(&queue), 20);
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);

        let result = runner.run_sync(Box::new(move || flag.store(true, Ordering::SeqCst)));

        assert_eq!(
            result,
            Err(PlatformError::Unavailable {
                operation: "main_thread"
            })
        );
        let jobs: Vec<MainJob> = queue.lock().unwrap().drain(..).collect();
        assert_eq!(jobs.len(), 1);
        for job in jobs {
            job();
        }
        assert!(!ran.load(Ordering::SeqCst));
    }

    #[test]
    fn running_job_is_awaited_past_timeout() {
        let runner = QueuedRunner::with_timeout(
            Arc::new(|job: MainJob| {
                std::thread::spawn(job);
                Ok(())
            }),
            Arc::new(|| false),
            Duration::from_millis(10),
        );
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);

        let result = runner.run_sync(Box::new(move || {
            std::thread::sleep(Duration::from_millis(60));
            flag.store(true, Ordering::SeqCst);
        }));

        assert_eq!(result, Ok(()));
        assert!(ran.load(Ordering::SeqCst));
    }

    #[test]
    fn job_runs_inline_on_main_without_posting() {
        let posted = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&posted);
        let runner = QueuedRunner::new(
            Arc::new(move |_job: MainJob| {
                seen.store(true, Ordering::SeqCst);
                Ok(())
            }),
            Arc::new(|| true),
        );
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);

        assert_eq!(
            runner.run_sync(Box::new(move || flag.store(true, Ordering::SeqCst))),
            Ok(())
        );
        assert!(ran.load(Ordering::SeqCst));
        assert!(!posted.load(Ordering::SeqCst));
    }

    #[test]
    fn post_failure_is_returned() {
        let runner = QueuedRunner::new(
            Arc::new(|_job: MainJob| {
                Err(PlatformError::Unavailable {
                    operation: "post_to_main",
                })
            }),
            Arc::new(|| false),
        );
        assert_eq!(
            runner.run_sync(Box::new(|| {})),
            Err(PlatformError::Unavailable {
                operation: "post_to_main"
            })
        );
    }

    #[test]
    fn panicking_job_releases_the_waiter() {
        let runner = QueuedRunner::with_timeout(
            Arc::new(|job: MainJob| {
                std::thread::spawn(job);
                Ok(())
            }),
            Arc::new(|| false),
            Duration::from_millis(500),
        );
        let result = runner.run_sync(Box::new(|| panic!("job failed")));
        assert_eq!(
            result,
            Err(PlatformError::Unavailable {
                operation: "main_thread"
            })
        );
    }

    #[test]
    fn on_main_returns_the_value_from_a_posted_job() {
        let runner = QueuedRunner::new(
            Arc::new(|job: MainJob| {
                std::thread::spawn(job);
                Ok(())
            }),
            Arc::new(|| false),
        );
        assert_eq!(on_main(&runner, "frontmost_app", || 41_u32 + 1), Ok(42));
    }
}
