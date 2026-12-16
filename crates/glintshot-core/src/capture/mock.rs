use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use super::direct::{DirectCapture, DirectError, DirectSink};
use super::driver::{DriverDeps, HotkeyService, LayoutEnricher};
use super::frame_cache::{FrameCache, FrameEncoding};
use super::last_area::LastAreaSource;
use super::window_list::RawWindow;
use super::{CaptureError, Capturer, ColorProfile, Frame};
use crate::app_state::LastArea;
use crate::clock::{LocalDateTime, MockClock};
use crate::geometry::{
    DesktopSpace, LogicalRect, MonitorId, MonitorInfo, MonitorLayout, PhysSize, ScaleFactor,
    expected_physical,
};
use crate::shortcut::HotkeyReport;
use crate::shots::ShotStore;
use crate::system::PermissionState;
use crate::system::mock::{MockAppInfo, MockPermissions, MockShutter, MockSystemEvents};
use crate::toasts::ToastRegistry;
use crate::ui_port::mock::{MockScheduler, MockUi, UiHook};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[allow(clippy::panic)]
pub fn monitor(id: u32, x: f64, width: f64, height: f64, scale: f64) -> MonitorInfo {
    let Ok(scale) = ScaleFactor::new(scale) else {
        panic!("mock scale factor is invalid")
    };
    let mut info = MonitorInfo {
        id: MonitorId(id),
        name: format!("Mock {id}"),
        logical: LogicalRect {
            x,
            y: 0.0,
            width,
            height,
        },
        physical: PhysSize {
            width: 0,
            height: 0,
        },
        scale,
        work_area: None,
        is_primary: x == 0.0,
    };
    info.physical = expected_physical(&info);
    info
}

#[allow(clippy::panic)]
pub fn layout_of(monitors: Vec<MonitorInfo>) -> MonitorLayout {
    match MonitorLayout::new(monitors) {
        Ok(layout) => layout,
        Err(error) => panic!("mock layout is invalid: {error}"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameFill {
    Black,
    Solid([u8; 4]),
    Noise { seed: u64 },
}

#[derive(Debug, Default)]
struct GateState {
    entered: bool,
    released: bool,
}

#[derive(Debug, Default)]
pub struct CaptureGate {
    state: Mutex<GateState>,
    changed: Condvar,
}

impl CaptureGate {
    pub fn wait_entered(&self) {
        let mut state = lock(&self.state);
        while !state.entered {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub fn release(&self) {
        lock(&self.state).released = true;
        self.changed.notify_all();
    }

    fn block(&self) {
        let mut state = lock(&self.state);
        state.entered = true;
        self.changed.notify_all();
        while !state.released {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

#[derive(Debug, Clone)]
pub enum CaptureScript {
    Frames(FrameFill),
    Err(CaptureError),
    Panic,
    Blocked(Arc<CaptureGate>),
}

#[derive(Debug, Clone)]
pub enum WindowScript {
    List(Vec<RawWindow>),
    Err(CaptureError),
    Panic,
}

#[derive(Debug)]
struct CapturerState {
    layout: Result<MonitorLayout, CaptureError>,
    scripts: VecDeque<CaptureScript>,
    windows: WindowScript,
    monitors_calls: u32,
    capture_calls: u32,
    captured_monitors: Vec<MonitorId>,
    window_calls: u32,
}

#[derive(Debug)]
pub struct MockCapturer {
    state: Mutex<CapturerState>,
}

impl MockCapturer {
    pub fn new(layout: MonitorLayout) -> Self {
        Self {
            state: Mutex::new(CapturerState {
                layout: Ok(layout),
                scripts: VecDeque::new(),
                windows: WindowScript::List(Vec::new()),
                monitors_calls: 0,
                capture_calls: 0,
                captured_monitors: Vec::new(),
                window_calls: 0,
            }),
        }
    }

    pub fn set_layout(&self, layout: Result<MonitorLayout, CaptureError>) {
        lock(&self.state).layout = layout;
    }

    pub fn push_script(&self, script: CaptureScript) {
        lock(&self.state).scripts.push_back(script);
    }

    pub fn block_next(&self) -> Arc<CaptureGate> {
        let gate = Arc::new(CaptureGate::default());
        self.push_script(CaptureScript::Blocked(Arc::clone(&gate)));
        gate
    }

    pub fn monitors_calls(&self) -> u32 {
        lock(&self.state).monitors_calls
    }

    pub fn capture_calls(&self) -> u32 {
        lock(&self.state).capture_calls
    }

    pub fn captured_monitors(&self) -> Vec<MonitorId> {
        lock(&self.state).captured_monitors.clone()
    }

    pub fn set_windows(&self, script: WindowScript) {
        lock(&self.state).windows = script;
    }

    pub fn window_calls(&self) -> u32 {
        lock(&self.state).window_calls
    }
}

const DEFAULT_FILL: FrameFill = FrameFill::Noise { seed: 1 };

fn fill_pixels(fill: FrameFill, monitor: MonitorId, len: usize) -> Vec<u8> {
    match fill {
        FrameFill::Black => [0, 0, 0, 255].repeat(len / 4),
        FrameFill::Solid(rgba) => rgba.repeat(len / 4),
        FrameFill::Noise { seed } => {
            let mut state = seed ^ (u64::from(monitor.0) << 32) | 1;
            (0..len)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    (state & 0xff) as u8
                })
                .collect()
        }
    }
}

fn frame_for(m: &MonitorInfo, fill: FrameFill) -> Result<Frame, CaptureError> {
    let len = m.physical.width as usize * m.physical.height as usize * 4;
    Frame::new(
        m.id,
        m.physical.width,
        m.physical.height,
        ColorProfile::Srgb,
        fill_pixels(fill, m.id, len),
    )
}

#[allow(clippy::panic)]
fn scripted_panic() -> ! {
    panic!("mock capture panic")
}

impl Capturer for MockCapturer {
    fn monitors(&self) -> Result<MonitorLayout, CaptureError> {
        let mut state = lock(&self.state);
        state.monitors_calls += 1;
        state.layout.clone()
    }

    fn capture_all(&self, layout: &MonitorLayout) -> Result<Vec<Frame>, CaptureError> {
        let fill = self.play_script()?;
        layout
            .monitors()
            .iter()
            .map(|monitor| frame_for(monitor, fill))
            .collect()
    }

    fn capture_monitor(
        &self,
        layout: &MonitorLayout,
        id: MonitorId,
    ) -> Result<Frame, CaptureError> {
        lock(&self.state).captured_monitors.push(id);
        let fill = self.play_script()?;
        let monitor = layout
            .get(id)
            .ok_or(CaptureError::MonitorGone { monitor: id.0 })?;
        frame_for(monitor, fill)
    }

    fn windows(&self, _layout: &MonitorLayout) -> Result<Vec<RawWindow>, CaptureError> {
        let script = {
            let mut state = lock(&self.state);
            state.window_calls += 1;
            state.windows.clone()
        };
        match script {
            WindowScript::List(windows) => Ok(windows),
            WindowScript::Err(error) => Err(error),
            WindowScript::Panic => scripted_panic(),
        }
    }

    fn desktop_space(&self) -> DesktopSpace {
        DesktopSpace::Points
    }
}

impl MockCapturer {
    fn play_script(&self) -> Result<FrameFill, CaptureError> {
        let script = {
            let mut state = lock(&self.state);
            state.capture_calls += 1;
            state.scripts.pop_front()
        };
        match script.unwrap_or(CaptureScript::Frames(DEFAULT_FILL)) {
            CaptureScript::Frames(fill) => Ok(fill),
            CaptureScript::Err(error) => Err(error),
            CaptureScript::Panic => scripted_panic(),
            CaptureScript::Blocked(gate) => {
                gate.block();
                Ok(DEFAULT_FILL)
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct MockHotkeys {
    calls: Mutex<u32>,
    report: Mutex<HotkeyReport>,
}

impl MockHotkeys {
    pub fn set_report(&self, report: HotkeyReport) {
        *lock(&self.report) = report;
    }

    pub fn calls(&self) -> u32 {
        *lock(&self.calls)
    }
}

impl HotkeyService for MockHotkeys {
    fn reregister(&self) -> HotkeyReport {
        *lock(&self.calls) += 1;
        lock(&self.report).clone()
    }
}

#[derive(Default)]
pub struct MockDirectSink {
    delivered: Mutex<Vec<DirectCapture>>,
    hook: Mutex<Option<UiHook>>,
}

impl MockDirectSink {
    pub fn delivered(&self) -> Vec<DirectCapture> {
        lock(&self.delivered).clone()
    }

    pub fn set_hook(&self, hook: UiHook) {
        *lock(&self.hook) = Some(hook);
    }
}

impl DirectSink for MockDirectSink {
    fn deliver(&self, direct: DirectCapture) -> Result<(), DirectError> {
        lock(&self.delivered).push(direct);
        let hook = lock(&self.hook).clone();
        if let Some(hook) = hook {
            hook();
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct MockLastArea {
    area: Mutex<Option<LastArea>>,
}

impl MockLastArea {
    pub fn set(&self, area: Option<LastArea>) {
        *lock(&self.area) = area;
    }
}

impl LastAreaSource for MockLastArea {
    fn last_area(&self) -> Option<LastArea> {
        lock(&self.area).clone()
    }
}

pub struct DriverMocks {
    pub direct: Arc<MockDirectSink>,
    pub last_area: Arc<MockLastArea>,
    pub capturer: Arc<MockCapturer>,
    pub permission: Arc<MockPermissions>,
    pub system: Arc<MockSystemEvents>,
    pub app_info: Arc<MockAppInfo>,
    pub clock: Arc<MockClock>,
    pub ui: Arc<MockUi>,
    pub scheduler: Arc<MockScheduler>,
    pub frames: Arc<FrameCache>,
    pub hotkeys: Arc<MockHotkeys>,
    pub shutter: Arc<MockShutter>,
    pub shots: Arc<ShotStore>,
    pub toasts: Arc<ToastRegistry>,
}

impl DriverMocks {
    pub fn new(layout: MonitorLayout, own_pid: i32) -> Self {
        let shots = Arc::new(ShotStore::new());
        let noon = LocalDateTime {
            year: 2026,
            month: 12,
            day: 11,
            hour: 12,
            minute: 0,
            second: 0,
        };
        Self {
            direct: Arc::new(MockDirectSink::default()),
            last_area: Arc::new(MockLastArea::default()),
            capturer: Arc::new(MockCapturer::new(layout)),
            permission: Arc::new(MockPermissions::new(PermissionState::Granted)),
            system: Arc::new(MockSystemEvents::default()),
            app_info: Arc::new(MockAppInfo::new(own_pid)),
            clock: Arc::new(MockClock::new(10_000, 1_800_000_000_000, noon)),
            ui: Arc::new(MockUi::new()),
            scheduler: Arc::new(MockScheduler::new()),
            frames: Arc::new(FrameCache::new(FrameEncoding::Rgba8)),
            hotkeys: Arc::new(MockHotkeys::default()),
            shutter: Arc::new(MockShutter::default()),
            toasts: Arc::new(ToastRegistry::new(Arc::clone(&shots))),
            shots,
        }
    }

    pub fn deps(&self, enrich_layout: LayoutEnricher) -> DriverDeps {
        DriverDeps {
            capturer: self.capturer.clone(),
            permission: self.permission.clone(),
            system: self.system.clone(),
            app_info: self.app_info.clone(),
            clock: self.clock.clone(),
            ui: self.ui.clone(),
            scheduler: self.scheduler.clone(),
            frames: Arc::clone(&self.frames),
            hotkeys: self.hotkeys.clone(),
            shutter: self.shutter.clone(),
            toasts: Arc::clone(&self.toasts),
            direct: self.direct.clone(),
            last_area: self.last_area.clone(),
            enrich_layout,
            on_idle: Arc::new(|| {}),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small_layout() -> MonitorLayout {
        layout_of(vec![monitor(1, 0.0, 2.0, 1.0, 2.0)])
    }

    #[test]
    fn scripts_run_in_order_then_default_to_noise() {
        let layout = small_layout();
        let mock = MockCapturer::new(layout.clone());
        mock.push_script(CaptureScript::Frames(FrameFill::Black));
        mock.push_script(CaptureScript::Frames(FrameFill::Solid([9, 8, 7, 6])));
        mock.push_script(CaptureScript::Err(CaptureError::NoMonitors));

        let black = mock.capture_all(&layout).unwrap();
        assert_eq!((black[0].width, black[0].height), (4, 2));
        assert!(black[0].pixels().chunks(4).all(|p| p == [0, 0, 0, 255]));
        let solid = mock.capture_all(&layout).unwrap();
        assert!(solid[0].pixels().chunks(4).all(|p| p == [9, 8, 7, 6]));
        assert_eq!(mock.capture_all(&layout), Err(CaptureError::NoMonitors));

        let noise = mock.capture_all(&layout).unwrap();
        assert_eq!(noise, mock.capture_all(&layout).unwrap());
        assert!(noise[0].pixels().windows(2).any(|w| w[0] != w[1]));
        assert_eq!(mock.capture_calls(), 5);
    }

    #[test]
    fn panic_script_unwinds_and_layout_errors_are_scripted() {
        let layout = small_layout();
        let mock = MockCapturer::new(layout.clone());
        mock.push_script(CaptureScript::Panic);
        let unwound =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mock.capture_all(&layout)));
        assert!(unwound.is_err());
        assert_eq!(mock.capture_calls(), 1);

        mock.set_layout(Err(CaptureError::NoMonitors));
        assert_eq!(mock.monitors(), Err(CaptureError::NoMonitors));
        assert_eq!(mock.monitors_calls(), 1);
    }

    #[test]
    fn blocked_capture_waits_for_release() {
        let layout = small_layout();
        let mock = Arc::new(MockCapturer::new(layout.clone()));
        let gate = mock.block_next();
        let worker = {
            let mock = Arc::clone(&mock);
            std::thread::spawn(move || mock.capture_all(&layout))
        };
        gate.wait_entered();
        assert_eq!(mock.capture_calls(), 1);
        assert!(!worker.is_finished());
        gate.release();
        assert!(worker.join().unwrap().is_ok());
    }
}
