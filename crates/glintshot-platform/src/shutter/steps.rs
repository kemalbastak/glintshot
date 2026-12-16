use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use glintshot_core::clock::Clock;
use glintshot_core::errors::PlatformError;
use glintshot_core::geometry::LogicalRect;
use glintshot_core::shutter::flash_alpha;

use super::{FLASH_THREAD, FlashNumber, STEP_MS};
use crate::main_thread::{MainThreadRunner, on_main, poll_on_main, post_on_main};

pub const CLOSE_TRIES: u32 = 5;

const NO_WINDOW: u64 = 0;

pub type Sleep = Arc<dyn Fn(u64) + Send + Sync>;

pub trait FlashWindow: Send + Sync {
    fn open(&self, area: LogicalRect, alpha: f64) -> bool;
    fn set_alpha(&self, alpha: f64);
    fn close(&self);
}

pub struct FlashDeps {
    pub runner: Arc<dyn MainThreadRunner>,
    pub window: Arc<dyn FlashWindow>,
    pub clock: Arc<dyn Clock>,
    pub sleep: Sleep,
}

pub struct SteppedFlash {
    shared: Arc<Shared>,
}

struct Shared {
    deps: FlashDeps,
    number: FlashNumber,
    shown: AtomicU64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Flash {
    number: u64,
    started_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Progress {
    Running,
    Over,
}

impl SteppedFlash {
    pub fn new(deps: FlashDeps) -> Self {
        Self {
            shared: Arc::new(Shared {
                deps,
                number: FlashNumber::default(),
                shown: AtomicU64::new(NO_WINDOW),
            }),
        }
    }

    pub fn flash(&self, area: LogicalRect) {
        let flash = self.shared.begin();
        if let Err(error) = self.shared.post_open(flash, area) {
            tracing::warn!(code = "flash_open_failed", error = %error);
            return;
        }
        let shared = Arc::clone(&self.shared);
        let spawned = thread::Builder::new()
            .name(FLASH_THREAD.to_owned())
            .spawn(move || shared.run(flash));
        if let Err(error) = spawned {
            tracing::warn!(code = "flash_thread_failed", error = %error);
            self.shared.post_stop();
        }
    }

    pub fn stop(&self) {
        if let Some(number) = self.shared.number.raise_if_busy()
            && let Err(error) = self.shared.request_close(number)
        {
            tracing::warn!(code = "flash_stop_failed", error = %error);
        }
    }
}

impl Shared {
    fn begin(&self) -> Flash {
        Flash {
            number: self.number.raise(),
            started_ms: self.deps.clock.monotonic_ms(),
        }
    }

    fn run(self: &Arc<Self>, flash: Flash) {
        let mut progress = Ok(Progress::Running);
        while progress == Ok(Progress::Running) {
            (self.deps.sleep)(STEP_MS);
            progress = self.request_step(flash);
        }
        if let Err(error) = progress {
            tracing::warn!(code = "flash_step_failed", error = %error);
            self.close_after_failure(flash.number);
        }
    }

    fn close_after_failure(self: &Arc<Self>, number: u64) {
        for _ in 0..CLOSE_TRIES {
            if self.request_close(number).is_ok() {
                return;
            }
            (self.deps.sleep)(STEP_MS);
        }
        tracing::warn!(code = "flash_window_left");
    }

    fn post_open(self: &Arc<Self>, flash: Flash, area: LogicalRect) -> Result<(), PlatformError> {
        let shared = Arc::clone(self);
        post_on_main(self.deps.runner.as_ref(), "flash_open", move || {
            shared.open(flash, area);
        })
    }

    fn post_stop(self: &Arc<Self>) {
        let Some(number) = self.number.raise_if_busy() else {
            return;
        };
        let shared = Arc::clone(self);
        let posted = post_on_main(self.deps.runner.as_ref(), "flash_close", move || {
            shared.close(number);
        });
        if let Err(error) = posted {
            tracing::warn!(code = "flash_stop_failed", error = %error);
        }
    }

    fn request_step(self: &Arc<Self>, flash: Flash) -> Result<Progress, PlatformError> {
        let shared = Arc::clone(self);
        poll_on_main(self.deps.runner.as_ref(), "flash_step", move || {
            shared.step(flash)
        })
    }

    fn request_close(self: &Arc<Self>, number: u64) -> Result<(), PlatformError> {
        let shared = Arc::clone(self);
        on_main(self.deps.runner.as_ref(), "flash_close", move || {
            shared.close(number);
        })
    }

    fn elapsed_ms(&self, flash: Flash) -> u64 {
        let now = self.deps.clock.monotonic_ms();
        now.saturating_sub(flash.started_ms)
    }

    fn open(&self, flash: Flash, area: LogicalRect) {
        self.close_window(flash.number);
        if !self.number.is_current(flash.number) {
            return;
        }
        let alpha = flash_alpha(self.elapsed_ms(flash));
        if alpha <= 0.0 || !self.deps.window.open(area, alpha) {
            tracing::warn!(code = "flash_not_shown", ms = self.elapsed_ms(flash));
            self.number.settle(flash.number);
            return;
        }
        self.shown.store(flash.number, Ordering::Release);
        tracing::debug!(
            code = "flash_shown",
            ms = self.elapsed_ms(flash),
            width = area.width,
            height = area.height
        );
    }

    fn step(&self, flash: Flash) -> Progress {
        if self.shown.load(Ordering::Acquire) != flash.number {
            return Progress::Over;
        }
        let alpha = flash_alpha(self.elapsed_ms(flash));
        if alpha > 0.0 && self.number.is_current(flash.number) {
            self.deps.window.set_alpha(alpha);
            return Progress::Running;
        }
        self.close(flash.number);
        tracing::debug!(code = "flash_gone", ms = self.elapsed_ms(flash));
        Progress::Over
    }

    fn close(&self, number: u64) {
        self.close_window(number);
        self.number.settle(number);
    }

    fn close_window(&self, number: u64) {
        let shown = self.shown.load(Ordering::Acquire);
        if (1..=number).contains(&shown) {
            self.deps.window.close();
            self.shown.store(NO_WINDOW, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Condvar, Mutex};
    use std::time::{Duration, Instant};

    use glintshot_core::clock::{EPOCH, MockClock};

    use super::*;
    use crate::main_thread::{MainJob, QueuedRunner};

    const AREA: LogicalRect = LogicalRect {
        x: -5.0,
        y: 2.0,
        width: 3.0,
        height: 1.0,
    };
    const LIMIT: Duration = Duration::from_secs(20);

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Call {
        Open(f64),
        Alpha(f64),
        Close,
    }

    #[derive(Default)]
    struct FakeWindow {
        calls: Mutex<Vec<Call>>,
        refuses: AtomicBool,
    }

    impl FakeWindow {
        fn calls(&self) -> Vec<Call> {
            self.calls.lock().unwrap().clone()
        }

        fn record(&self, call: Call) {
            self.calls.lock().unwrap().push(call);
        }

        fn open_windows(&self) -> i32 {
            let mut open = 0;
            for call in self.calls() {
                open += match call {
                    Call::Open(_) => 1,
                    Call::Close => -1,
                    Call::Alpha(_) => 0,
                };
                assert!((0..=1).contains(&open), "{open} windows");
            }
            open
        }
    }

    impl FlashWindow for FakeWindow {
        fn open(&self, area: LogicalRect, alpha: f64) -> bool {
            assert_eq!(area, AREA);
            if self.refuses.load(Ordering::SeqCst) {
                return false;
            }
            self.record(Call::Open(alpha));
            true
        }

        fn set_alpha(&self, alpha: f64) {
            self.record(Call::Alpha(alpha));
        }

        fn close(&self) {
            self.record(Call::Close);
        }
    }

    #[derive(Default)]
    struct FakeRunner {
        jobs: AtomicUsize,
        broken: AtomicBool,
    }

    impl MainThreadRunner for FakeRunner {
        fn is_main_thread(&self) -> bool {
            true
        }

        fn post(&self, job: MainJob) -> Result<(), PlatformError> {
            self.run_sync(job)
        }

        fn run_sync(&self, job: MainJob) -> Result<(), PlatformError> {
            self.jobs.fetch_add(1, Ordering::SeqCst);
            if self.broken.load(Ordering::SeqCst) {
                return Err(PlatformError::Unavailable {
                    operation: "main_thread",
                });
            }
            job();
            Ok(())
        }
    }

    struct Rig {
        flash: SteppedFlash,
        window: Arc<FakeWindow>,
        runner: Arc<FakeRunner>,
        clock: Arc<MockClock>,
    }

    impl Rig {
        fn new(on_sleep: impl Fn(&FakeRunner, u64) + Send + Sync + 'static) -> Self {
            let window = Arc::new(FakeWindow::default());
            let runner = Arc::new(FakeRunner::default());
            let clock = Arc::new(MockClock::new(1_000, 0, EPOCH));
            let sleep: Sleep = {
                let (runner, clock) = (Arc::clone(&runner), Arc::clone(&clock));
                Arc::new(move |ms| {
                    clock.advance(ms);
                    on_sleep(&runner, clock.monotonic_ms() - 1_000);
                })
            };
            let flash = SteppedFlash::new(FlashDeps {
                runner: runner.clone(),
                window: window.clone(),
                clock: clock.clone(),
                sleep,
            });
            Self {
                flash,
                window,
                runner,
                clock,
            }
        }

        fn jobs(&self) -> usize {
            self.runner.jobs.load(Ordering::SeqCst)
        }

        fn begin(&self) -> Flash {
            self.flash.shared.begin()
        }

        fn run(&self) {
            let flash = self.begin();
            self.flash.shared.post_open(flash, AREA).unwrap();
            self.flash.shared.run(flash);
        }
    }

    #[test]
    fn a_flash_fades_every_16_ms_and_its_last_step_closes_the_window() {
        let rig = Rig::new(|_, _| ());
        rig.run();
        let calls = rig.window.calls();
        let expected: Vec<Call> = (0..12)
            .map(|step| flash_alpha(step * 16))
            .enumerate()
            .map(|(step, alpha)| {
                if step == 0 {
                    Call::Open(alpha)
                } else {
                    Call::Alpha(alpha)
                }
            })
            .chain([Call::Close])
            .collect();
        assert_eq!(calls, expected);
        let jobs = rig.jobs();
        assert_eq!(jobs, 13);
        rig.flash.stop();
        assert_eq!(rig.jobs(), jobs, "an idle stop needs no main thread");
    }

    #[test]
    fn an_open_or_a_step_after_a_stop_does_nothing() {
        let rig = Rig::new(|_, _| ());
        let early = rig.begin();
        rig.flash.stop();
        rig.flash.shared.open(early, AREA);
        assert_eq!(rig.flash.shared.step(early), Progress::Over);
        assert_eq!(rig.window.calls(), []);

        let shown = rig.begin();
        rig.flash.shared.open(shown, AREA);
        rig.flash.stop();
        assert_eq!(rig.window.calls(), [Call::Open(0.7), Call::Close]);
        assert_eq!(rig.flash.shared.step(shown), Progress::Over);
        assert_eq!(rig.window.calls().len(), 2);
    }

    #[test]
    fn a_second_flash_takes_the_place_of_the_first() {
        let rig = Rig::new(|_, _| ());
        let first = rig.begin();
        rig.flash.shared.open(first, AREA);
        let second = rig.begin();
        rig.flash.shared.open(second, AREA);
        assert_eq!(rig.flash.shared.step(first), Progress::Over);
        let replaced = [Call::Open(0.7), Call::Close, Call::Open(0.7)];
        assert_eq!(rig.window.calls(), replaced);
        assert_eq!(rig.flash.shared.step(second), Progress::Running);
        assert_eq!(rig.window.open_windows(), 1);
    }

    #[test]
    fn a_flash_the_main_thread_gets_to_too_late_is_not_shown() {
        let rig = Rig::new(|_, _| ());
        let late = rig.begin();
        rig.clock.advance(180);
        rig.flash.shared.open(late, AREA);
        assert_eq!(rig.flash.shared.step(late), Progress::Over);
        assert_eq!(rig.window.calls(), []);
        let jobs = rig.jobs();
        rig.flash.stop();
        assert_eq!(rig.jobs(), jobs);
    }

    #[test]
    fn a_window_the_system_refuses_ends_the_flash() {
        let rig = Rig::new(|_, _| ());
        rig.window.refuses.store(true, Ordering::SeqCst);
        rig.run();
        assert_eq!(rig.window.calls(), []);
        assert_eq!(rig.jobs(), 2);
    }

    #[test]
    fn a_window_left_by_a_broken_main_thread_is_closed_by_the_next_call() {
        for flash_again in [false, true] {
            let rig = Rig::new(|runner, ms| {
                if ms >= 32 {
                    runner.broken.store(true, Ordering::SeqCst);
                }
            });
            rig.run();
            assert_eq!(rig.jobs(), 3 + 5);
            assert_eq!(rig.window.open_windows(), 1);
            rig.runner.broken.store(false, Ordering::SeqCst);
            if flash_again {
                rig.flash.shared.open(rig.begin(), AREA);
                assert_eq!(rig.window.open_windows(), 1);
            }
            rig.flash.stop();
            assert_eq!(rig.window.open_windows(), 0, "{flash_again}");
        }
    }

    struct MainLoop {
        jobs: Sender<MainJob>,
        runner: Arc<QueuedRunner>,
    }

    fn main_loop() -> MainLoop {
        let (jobs, queue) = channel::<MainJob>();
        let main = thread::spawn(move || queue.into_iter().for_each(|job| job()));
        let main = main.thread().id();
        let post = jobs.clone();
        let runner = Arc::new(QueuedRunner::new(
            Arc::new(move |job| {
                post.send(job).map_err(|_| PlatformError::Unavailable {
                    operation: "post_to_main",
                })
            }),
            Arc::new(move || thread::current().id() == main),
        ));
        MainLoop { jobs, runner }
    }

    fn threaded_flash(main: &MainLoop, sleep_ms: u64) -> (Arc<SteppedFlash>, Arc<FakeWindow>) {
        let window = Arc::new(FakeWindow::default());
        let clock = Arc::new(MockClock::new(0, 0, EPOCH));
        let sleep_clock = Arc::clone(&clock);
        let flash = SteppedFlash::new(FlashDeps {
            runner: main.runner.clone(),
            window: window.clone(),
            clock,
            sleep: Arc::new(move |_| {
                sleep_clock.advance(1);
                thread::sleep(Duration::from_millis(sleep_ms));
            }),
        });
        (Arc::new(flash), window)
    }

    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < LIMIT, "{what}");
            thread::yield_now();
        }
    }

    fn wait_for_workers(flash: &SteppedFlash) {
        wait_until("a flash thread is left", || {
            Arc::strong_count(&flash.shared) == 1
        });
    }

    #[test]
    fn the_window_job_is_queued_before_the_flash_call_returns() {
        let queue = Arc::new(Mutex::new(Vec::<MainJob>::new()));
        let post = Arc::clone(&queue);
        let window = Arc::new(FakeWindow::default());
        let flash = SteppedFlash::new(FlashDeps {
            runner: Arc::new(QueuedRunner::new(
                Arc::new(move |job| {
                    post.lock().unwrap().push(job);
                    Ok(())
                }),
                Arc::new(|| false),
            )),
            window: window.clone(),
            clock: Arc::new(MockClock::new(0, 0, EPOCH)),
            sleep: Arc::new(|_| thread::sleep(LIMIT)),
        });

        flash.flash(AREA);
        let before_the_sound = std::mem::take(&mut *queue.lock().unwrap());

        assert_eq!(before_the_sound.len(), 1);
        before_the_sound.into_iter().for_each(|job| job());
        assert_eq!(window.calls(), [Call::Open(0.7)]);
    }

    #[test]
    fn a_stop_on_the_main_thread_closes_at_once_without_a_deadlock() {
        let main = main_loop();
        let (flash, window) = threaded_flash(&main, 1);
        flash.flash(AREA);
        wait_until("the flash opens", || !window.calls().is_empty());
        let done = Arc::new((Mutex::new(None), Condvar::new()));
        let (stopper, seen, told) = (Arc::clone(&flash), Arc::clone(&window), Arc::clone(&done));
        let stop: MainJob = Box::new(move || {
            stopper.stop();
            *told.0.lock().unwrap() = Some(seen.open_windows());
            told.1.notify_all();
        });
        main.jobs.send(stop).unwrap();
        let waiting = done.0.lock().unwrap();
        let (left, _) = done
            .1
            .wait_timeout_while(waiting, LIMIT, |left| left.is_none())
            .unwrap();
        assert_eq!(*left, Some(0));
        wait_for_workers(&flash);
    }

    #[test]
    fn flashes_and_stops_from_two_threads_leave_no_window_and_no_thread() {
        let main = main_loop();
        let (flash, window) = threaded_flash(&main, 0);
        let callers: Vec<_> = [7_u64, 11]
            .into_iter()
            .map(|seed| {
                let flash = Arc::clone(&flash);
                thread::spawn(move || {
                    let mut state = seed;
                    for _ in 0..200 {
                        state = state.wrapping_mul(6_364_136_223_846_793_005) + 1;
                        flash.flash(AREA);
                        for _ in 0..(state >> 60) {
                            thread::yield_now();
                        }
                        flash.stop();
                    }
                })
            })
            .collect();
        for caller in callers {
            caller.join().unwrap();
        }
        assert_eq!(window.open_windows(), 0);
        wait_for_workers(&flash);
        assert_eq!(window.open_windows(), 0);
        let shown = window
            .calls()
            .iter()
            .any(|call| matches!(call, Call::Open(_)));
        assert!(shown, "no flash ever opened");
    }
}
