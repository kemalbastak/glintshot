#![cfg_attr(
    target_os = "macos",
    allow(
        clippy::expect_used,
        clippy::print_stderr,
        clippy::print_stdout,
        clippy::unwrap_used
    )
)]

#[cfg(target_os = "macos")]
mod live {
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    use glintshot_core::capture::Capturer;
    use glintshot_core::capture::controller::FinishAction;
    use glintshot_core::capture::mock::{DriverMocks, layout_of, monitor};
    use glintshot_core::clock::Clock;
    use glintshot_core::geometry::{MonitorInfo, MonitorLayout};
    use glintshot_core::post_capture::mock::PostCaptureMocks;
    use glintshot_core::post_capture::{AfterCapture, PostCaptureDeps, PostCaptureService};
    use glintshot_core::shutter::FLASH_MS;
    use glintshot_core::system::{SessionState, ShutterEffect, SoundPlayer, SystemEvents};
    use glintshot_platform::capture::XcapCapturer;
    use glintshot_platform::clock::SystemClock;
    use glintshot_platform::main_loop::perform_on_main_loop;
    use glintshot_platform::shutter::MacShutter;
    use glintshot_platform::sound::NsSoundPlayer;
    use glintshot_platform::system_events::MacSystemEvents;
    use glintshot_platform::window_native::NS_SCREEN_SAVER_WINDOW_LEVEL;
    use glintshot_platform::{MainThreadRunner, QueuedRunner, on_main};
    use objc2::MainThreadMarker;
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSWindowSharingType, NSWorkspace,
    };
    use objc2_core_foundation::{CFRunLoop, kCFRunLoopDefaultMode};

    const OVERLAY_RUNS: usize = 20;
    const CALLS: usize = 100;
    const CALL_LIMIT_MS: f64 = 2.0;
    const SHOWN_LIMIT_MS: u64 = 50;
    const GONE_LIMIT_MS: u64 = 250;
    const MID_FLASH: Duration = Duration::from_millis(60);
    const TIME_TO_SWITCH: Duration = Duration::from_secs(10);
    const SETTLE: Duration = Duration::from_millis(400);

    unsafe extern "C" {
        safe fn CGDisplayIsAsleep(display: u32) -> i32;
    }

    #[derive(Clone, Default)]
    struct Marks(Arc<Mutex<Vec<u8>>>);

    impl Write for Marks {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Marks {
        fn max_ms(&self, code: &str) -> (usize, u64) {
            let text = String::from_utf8(self.0.lock().unwrap().clone()).unwrap();
            let code = format!("code=\"{code}\"");
            let marks: Vec<u64> = text
                .lines()
                .filter(|line| line.contains(&code))
                .filter_map(|line| line.split("ms=").last()?.split(' ').next()?.parse().ok())
                .collect();
            (marks.len(), marks.iter().copied().max().unwrap_or(u64::MAX))
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Front {
        app: Option<i32>,
        window: Option<u32>,
    }

    struct Check {
        runner: Arc<dyn MainThreadRunner>,
        shutter: Arc<MacShutter>,
        sound: Arc<NsSoundPlayer>,
        with_sound: bool,
        capturer: XcapCapturer,
        layout: MonitorLayout,
        monitor: MonitorInfo,
        marks: Marks,
    }

    impl Check {
        fn is_awake(&self) -> bool {
            MacSystemEvents::new().session_state() == SessionState::Active
                && CGDisplayIsAsleep(self.monitor.id.0) == 0
        }

        fn front(&self) -> Front {
            let app = on_main(self.runner.as_ref(), "front_app", || {
                NSWorkspace::sharedWorkspace()
                    .frontmostApplication()
                    .map(|app| app.processIdentifier())
            })
            .unwrap();
            let window = self
                .capturer
                .windows(&self.layout)
                .unwrap()
                .into_iter()
                .find(|window| Some(window.pid.cast_signed()) == app && !window.overlay_layer)
                .map(|window| window.id);
            Front { app, window }
        }

        fn flash_windows(&self) -> Vec<bool> {
            on_main(self.runner.as_ref(), "flash_windows", || {
                let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
                app.windows()
                    .iter()
                    .filter(|window| window.level() == NS_SCREEN_SAVER_WINDOW_LEVEL)
                    .map(|window| {
                        window.isVisible()
                            && window.ignoresMouseEvents()
                            && window.sharingType() == NSWindowSharingType::None
                            && !window.canBecomeKeyWindow()
                            && !window.isKeyWindow()
                            && !window.isMainWindow()
                    })
                    .collect()
            })
            .unwrap()
        }

        fn overlay_runs(&self) -> bool {
            let before = self.front();
            let (mut same, mut shown) = (0, 0);
            for _ in 0..OVERLAY_RUNS {
                self.shutter.flash(self.monitor.logical, &self.monitor);
                if self.with_sound {
                    self.sound.play_shutter().unwrap();
                }
                thread::sleep(MID_FLASH);
                shown += usize::from(self.flash_windows() == [true]);
                let during = self.front();
                thread::sleep(SETTLE);
                same += usize::from(during == before && self.front() == before);
            }
            let left = self.flash_windows().len();
            let (first_frames, first_ms) = self.marks.max_ms("flash_shown");
            let (ends, gone_ms) = self.marks.max_ms("flash_gone");
            println!(
                "S29 front_app={} front_window={} same={same}/{OVERLAY_RUNS} click_through={shown}/{OVERLAY_RUNS} left={left}",
                before.app.is_some(),
                before.window.is_some()
            );
            println!(
                "NFR3 sound={} first_frame_max_ms={first_ms} ({first_frames}) gone_max_ms={gone_ms} ({ends})",
                self.with_sound
            );
            before.app.is_some()
                && before.window.is_some()
                && (same, shown, left) == (OVERLAY_RUNS, OVERLAY_RUNS, 0)
                && (first_frames, ends) == (OVERLAY_RUNS, OVERLAY_RUNS)
                && first_ms <= SHOWN_LIMIT_MS
                && gone_ms <= GONE_LIMIT_MS
        }

        fn stops(&self) -> bool {
            self.shutter.flash(self.monitor.logical, &self.monitor);
            thread::sleep(MID_FLASH);
            self.shutter.stop();
            let left = self.flash_windows().len();
            println!("stop windows_left={left}");
            left == 0
        }

        fn calls(&self) -> bool {
            let driver = DriverMocks::new(self.layout.clone(), 1);
            let post = PostCaptureMocks::new(&driver, self.layout.clone());
            post.set_after(AfterCapture {
                copy_to_clipboard: false,
                show_quick_card: false,
                play_sound: self.with_sound,
                shutter_effect: true,
            });
            let service = PostCaptureService::new(PostCaptureDeps {
                shutter: self.shutter.clone(),
                sound: self.sound.clone(),
                ..post.deps()
            });
            let mut samples: Vec<f64> = (0..CALLS)
                .map(|_| {
                    let started = Instant::now();
                    service.shutter(FinishAction::Done, self.monitor.logical, &self.monitor);
                    let ms = started.elapsed().as_secs_f64() * 1_000.0;
                    thread::sleep(Duration::from_millis(20));
                    ms
                })
                .collect();
            samples.sort_by(f64::total_cmp);
            let p95 = samples[(CALLS * 95).div_ceil(100) - 1];
            thread::sleep(SETTLE);
            println!(
                "NFR2 sound={} calls={CALLS} median_ms={:.3} p95_ms={p95:.3} max_ms={:.3}",
                self.with_sound,
                samples[CALLS / 2],
                samples[CALLS - 1]
            );
            p95 <= CALL_LIMIT_MS
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Verdict {
        Pass,
        Fail,
        Pending,
    }

    fn check(runner: Arc<dyn MainThreadRunner>, marks: Marks, with_sound: bool) -> Verdict {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let capturer = XcapCapturer::new();
        let layout = capturer.monitors().unwrap_or_else(|error| {
            println!("no display: {error}");
            layout_of(vec![monitor(1, 0.0, 1_440.0, 900.0, 2.0)])
        });
        let monitor = layout.monitors()[0].clone();
        let check = Check {
            shutter: Arc::new(MacShutter::new(Arc::clone(&runner), clock)),
            sound: Arc::new(NsSoundPlayer::new(Arc::clone(&runner))),
            with_sound,
            runner,
            capturer,
            layout,
            monitor,
            marks,
        };
        let awake = check.is_awake();
        if awake {
            println!("bring the full-screen app to the front now");
            thread::sleep(TIME_TO_SWITCH);
        }
        println!("reduced_motion={}", check.shutter.reduces_motion());
        let passed = [check.overlay_runs(), check.stops(), check.calls()];
        if !awake || !check.is_awake() {
            return Verdict::Pending;
        }
        if passed.contains(&false) {
            Verdict::Fail
        } else {
            Verdict::Pass
        }
    }

    pub fn run(with_sound: bool) -> Verdict {
        let mtm = MainThreadMarker::new().expect("main thread");
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        app.finishLaunching();
        let marks = Marks::default();
        let sink = marks.clone();
        tracing_subscriber::fmt()
            .with_writer(move || sink.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::DEBUG)
            .init();
        let runner = Arc::new(QueuedRunner::new(
            Arc::new(perform_on_main_loop),
            Arc::new(|| MainThreadMarker::new().is_some()),
        ));
        let worker = thread::spawn(move || check(runner, marks, with_sound));
        while !worker.is_finished() {
            let turn = Duration::from_millis(FLASH_MS).as_secs_f64();
            CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, turn, false);
        }
        worker.join().expect("live check")
    }
}

#[cfg(target_os = "macos")]
fn main() {
    const NAME: &str = "shutter_flash_over_the_front_app";
    const VARIABLE: &str = "GLINTSHOT_REAL_FLASH";

    let asked = std::env::var(VARIABLE).unwrap_or_default();
    let ignored = std::env::args().any(|arg| arg == "--ignored");
    if !ignored || !["silent", "sound"].contains(&asked.as_str()) {
        println!(
            "test {NAME} ... ignored, flashes the screen, needs --ignored and {VARIABLE}=silent or sound"
        );
        return;
    }
    let verdict = live::run(asked == "sound");
    println!("test {NAME} ... {verdict:?}");
    if verdict != live::Verdict::Pass {
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
