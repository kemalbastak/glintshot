use std::sync::atomic::{AtomicU8, Ordering};

use glintshot_core::errors::PlatformError;
use glintshot_core::system::{SessionState, SystemEvent, SystemEventSink};

use super::{SinkList, session_code, session_from_code};

pub const CLOSE: u32 = 0x0010;
pub const SETTING_CHANGE: u32 = 0x001A;
pub const DISPLAY_CHANGE: u32 = 0x007E;
pub const TIMER: u32 = 0x0113;
pub const POWER_BROADCAST: u32 = 0x0218;
pub const SESSION_CHANGE: u32 = 0x02B1;
pub const STOP: u32 = 0x8001;

pub const RESUME_AUTOMATIC: usize = 0x12;
pub const SESSION_LOCK: usize = 7;
pub const SESSION_UNLOCK: usize = 8;
pub const SET_WORK_AREA: usize = 0x2F;
pub const RETRY_TIMER: usize = 1;

pub const SESSION_RETRY_DELAYS_MS: [u32; 5] = [500, 1_000, 2_000, 4_000, 8_000];

pub fn map_message(msg: u32, wparam: usize) -> Option<SystemEvent> {
    match (msg, wparam) {
        (SESSION_CHANGE, SESSION_LOCK) => Some(SystemEvent::Session(SessionState::Locked)),
        (SESSION_CHANGE, SESSION_UNLOCK) => Some(SystemEvent::Session(SessionState::Active)),
        (POWER_BROADCAST, RESUME_AUTOMATIC) => Some(SystemEvent::DidWake),
        (DISPLAY_CHANGE, _) | (SETTING_CHANGE, SET_WORK_AREA) => Some(SystemEvent::DisplaysChanged),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcAction {
    Forward,
    Swallow,
    RegisterSession,
    Stop,
}

pub fn proc_action(msg: u32, wparam: usize) -> ProcAction {
    match (msg, wparam) {
        (STOP, _) => ProcAction::Stop,
        (CLOSE, _) => ProcAction::Swallow,
        (TIMER, RETRY_TIMER) => ProcAction::RegisterSession,
        _ => ProcAction::Forward,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrationStep {
    Registered,
    RetryIn(u32),
    Unavailable,
}

pub fn after_registration(failed_before: usize, registered: bool) -> RegistrationStep {
    if registered {
        return RegistrationStep::Registered;
    }
    SESSION_RETRY_DELAYS_MS
        .get(failed_before)
        .map_or(RegistrationStep::Unavailable, |delay| {
            RegistrationStep::RetryIn(*delay)
        })
}

#[derive(Default)]
pub struct EventFeed {
    sinks: SinkList,
    session: AtomicU8,
}

impl EventFeed {
    pub fn add(&self, sink: SystemEventSink) -> Result<(), PlatformError> {
        self.sinks.add(sink)
    }

    pub fn session(&self) -> SessionState {
        session_from_code(self.session.load(Ordering::Acquire))
    }

    pub fn on_message(&self, msg: u32, wparam: usize) {
        let Some(event) = map_message(msg, wparam) else {
            return;
        };
        if let SystemEvent::Session(state) = event {
            self.session.store(session_code(state), Ordering::Release);
        }
        self.sinks.broadcast(event);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use glintshot_core::capture::controller::{
        CaptureMode, ControllerConfig, ControllerEvent, ToastKey,
    };
    use glintshot_core::capture::driver::CaptureDriver;
    use glintshot_core::capture::layout_cell::LayoutCell;
    use glintshot_core::capture::mock::{DriverMocks, layout_of, monitor};
    use glintshot_core::geometry::{LogicalRect, MonitorId, MonitorLayout, TopologyDiff};
    use glintshot_core::ui_port::mock::{UiCall, UiMethod};

    use super::*;

    const RESUME_SUSPEND: usize = 7;
    const SUSPEND: usize = 4;
    const POWER_STATUS: usize = 10;

    #[test]
    fn messages_map_to_system_events() {
        let displays = Some(SystemEvent::DisplaysChanged);
        for (msg, wparam, expected) in [
            (
                SESSION_CHANGE,
                SESSION_LOCK,
                Some(SystemEvent::Session(SessionState::Locked)),
            ),
            (
                SESSION_CHANGE,
                SESSION_UNLOCK,
                Some(SystemEvent::Session(SessionState::Active)),
            ),
            (SESSION_CHANGE, 1, None),
            (SESSION_CHANGE, 2, None),
            (SESSION_CHANGE, 5, None),
            (
                POWER_BROADCAST,
                RESUME_AUTOMATIC,
                Some(SystemEvent::DidWake),
            ),
            (POWER_BROADCAST, RESUME_SUSPEND, None),
            (POWER_BROADCAST, SUSPEND, None),
            (POWER_BROADCAST, POWER_STATUS, None),
            (DISPLAY_CHANGE, 32, displays),
            (DISPLAY_CHANGE, 0, displays),
            (SETTING_CHANGE, SET_WORK_AREA, displays),
            (SETTING_CHANGE, 0, None),
            (SETTING_CHANGE, SESSION_LOCK, None),
            (CLOSE, 0, None),
            (0, RESUME_AUTOMATIC, None),
        ] {
            assert_eq!(map_message(msg, wparam), expected, "{msg:#x} {wparam}");
        }
    }

    #[test]
    fn the_window_ends_only_on_its_own_stop_message() {
        for (msg, wparam, expected) in [
            (STOP, 0, ProcAction::Stop),
            (CLOSE, 0, ProcAction::Swallow),
            (TIMER, RETRY_TIMER, ProcAction::RegisterSession),
            (TIMER, RETRY_TIMER + 1, ProcAction::Forward),
            (SESSION_CHANGE, SESSION_LOCK, ProcAction::Forward),
            (DISPLAY_CHANGE, 0, ProcAction::Forward),
            (0, 0, ProcAction::Forward),
        ] {
            assert_eq!(proc_action(msg, wparam), expected, "{msg:#x} {wparam}");
        }
    }

    #[test]
    fn a_failed_registration_is_repeated_five_times() {
        let steps: Vec<RegistrationStep> = (0..7)
            .map(|failed_before| after_registration(failed_before, false))
            .collect();
        let mut expected: Vec<RegistrationStep> = [500, 1_000, 2_000, 4_000, 8_000]
            .map(RegistrationStep::RetryIn)
            .to_vec();
        expected.extend([RegistrationStep::Unavailable; 2]);
        assert_eq!(steps, expected);
        for failed_before in [0, 4, 5] {
            assert_eq!(
                after_registration(failed_before, true),
                RegistrationStep::Registered
            );
        }
    }

    #[test]
    fn the_feed_remembers_the_session_and_passes_events_on() {
        let feed = EventFeed::default();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        feed.add(Arc::new(move |event| log.lock().unwrap().push(event)))
            .unwrap();
        assert_eq!(feed.session(), SessionState::Active);
        feed.on_message(SESSION_CHANGE, SESSION_LOCK);
        assert_eq!(feed.session(), SessionState::Locked);
        feed.on_message(DISPLAY_CHANGE, 0);
        feed.on_message(CLOSE, 0);
        assert_eq!(feed.session(), SessionState::Locked);
        feed.on_message(SESSION_CHANGE, SESSION_UNLOCK);
        assert_eq!(feed.session(), SessionState::Active);
        assert_eq!(
            *seen.lock().unwrap(),
            [
                SystemEvent::Session(SessionState::Locked),
                SystemEvent::DisplaysChanged,
                SystemEvent::Session(SessionState::Active),
            ]
        );
    }

    struct Rig {
        feed: EventFeed,
        mocks: DriverMocks,
        driver: Arc<CaptureDriver>,
    }

    fn one_monitor() -> MonitorLayout {
        layout_of(vec![monitor(1, 0.0, 4.0, 3.0, 1.0)])
    }

    fn two_monitors() -> MonitorLayout {
        layout_of(vec![
            monitor(1, 0.0, 4.0, 3.0, 1.0),
            monitor(2, 4.0, 4.0, 3.0, 1.5),
        ])
    }

    fn rig() -> Rig {
        let mocks = DriverMocks::new(one_monitor(), 1);
        let driver = Arc::new(CaptureDriver::new(
            mocks.deps(Arc::new(|_| {})),
            ControllerConfig::default(),
            LayoutCell::new(one_monitor()),
        ));
        let feed = EventFeed::default();
        let system = Arc::clone(&mocks.system);
        let target = Arc::clone(&driver);
        feed.add(Arc::new(move |event| match event {
            SystemEvent::Session(state) => system.set_session(state),
            SystemEvent::DidWake => target.dispatch(ControllerEvent::DidWake).unwrap(),
            SystemEvent::DisplaysChanged => {
                target.refresh_monitors().unwrap();
            }
        }))
        .unwrap();
        Rig {
            feed,
            mocks,
            driver,
        }
    }

    fn trigger(rig: &Rig) {
        rig.mocks.clock.advance(1_000);
        rig.driver
            .dispatch(ControllerEvent::Trigger {
                mode: CaptureMode::Area,
            })
            .unwrap();
    }

    #[test]
    fn a_locked_windows_session_ignores_captures_until_it_is_unlocked() {
        let rig = rig();
        rig.feed.on_message(SESSION_CHANGE, SESSION_LOCK);
        trigger(&rig);
        assert_eq!(rig.mocks.capturer.capture_calls(), 0);
        assert_eq!(rig.driver.active_capture(), None);
        rig.feed.on_message(SESSION_CHANGE, SESSION_UNLOCK);
        trigger(&rig);
        assert_eq!(rig.mocks.capturer.capture_calls(), 1);
        assert!(rig.driver.active_capture().is_some());
    }

    #[test]
    fn one_windows_resume_registers_again_and_reads_the_monitors_once() {
        let rig = rig();
        rig.feed.on_message(POWER_BROADCAST, SUSPEND);
        rig.feed.on_message(POWER_BROADCAST, RESUME_AUTOMATIC);
        rig.feed.on_message(POWER_BROADCAST, RESUME_SUSPEND);
        assert_eq!(rig.mocks.hotkeys.calls(), 1);
        assert_eq!(rig.mocks.capturer.monitors_calls(), 1);
    }

    #[test]
    fn a_windows_display_change_rebuilds_only_for_a_new_topology() {
        let rig = rig();
        rig.feed.on_message(DISPLAY_CHANGE, 32);
        assert_eq!(rig.mocks.capturer.monitors_calls(), 1);
        assert_eq!(rig.mocks.ui.calls(), []);

        rig.mocks.capturer.set_layout(Ok(two_monitors()));
        rig.feed.on_message(DISPLAY_CHANGE, 32);
        assert_eq!(
            rig.mocks.ui.calls(),
            [UiCall::RebuildOverlays {
                layout: two_monitors(),
                diff: TopologyDiff {
                    added: vec![MonitorId(2)],
                    ..TopologyDiff::default()
                },
            }]
        );
    }

    #[test]
    fn a_windows_display_change_during_a_capture_cancels_it() {
        let rig = rig();
        trigger(&rig);
        assert!(rig.driver.active_capture().is_some());
        rig.mocks.capturer.set_layout(Ok(two_monitors()));
        rig.feed.on_message(DISPLAY_CHANGE, 32);
        assert_eq!(rig.driver.active_capture(), None);
        let toasts: Vec<ToastKey> = rig
            .mocks
            .ui
            .calls()
            .into_iter()
            .filter_map(|call| match call {
                UiCall::Toast { spec, .. } => Some(spec.key),
                _ => None,
            })
            .collect();
        assert_eq!(toasts, [ToastKey::DisplayChanged]);
        assert!(rig.mocks.ui.methods().contains(&UiMethod::CloseOverlays));
    }

    #[test]
    fn a_moved_taskbar_replaces_the_work_area_without_a_rebuild() {
        let rig = rig();
        let mut moved = one_monitor();
        let area = LogicalRect {
            x: 1.0,
            y: 0.0,
            width: 3.0,
            height: 3.0,
        };
        moved.set_work_area(MonitorId(1), area).unwrap();
        rig.mocks.capturer.set_layout(Ok(moved.clone()));
        rig.feed.on_message(SETTING_CHANGE, SET_WORK_AREA);
        assert_eq!(rig.driver.layout(), moved);
        assert_eq!(rig.mocks.ui.calls(), []);
    }
}
