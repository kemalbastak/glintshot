#![cfg(feature = "mock")]

mod common;

use std::collections::BTreeMap;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use glintshot_core::capture::controller::{
    CloseReason, ControllerConfig, ControllerEvent, FinishAction, ToastKey,
};
use glintshot_core::capture::driver::{CaptureDriver, DriverError, LayoutEnricher};
use glintshot_core::capture::export::FinishMeta;
use glintshot_core::capture::layout_cell::LayoutCell;
use glintshot_core::capture::mock::{CaptureScript, DriverMocks, FrameFill, layout_of, monitor};
use glintshot_core::capture::{CaptureError, CaptureId};
use glintshot_core::clipboard::PasteInjector;
use glintshot_core::clipboard::PasteMode;
use glintshot_core::clipboard::mock::MockPasteInjector;
use glintshot_core::clock::Clock;
use glintshot_core::fs_port::mock::FsOp;
use glintshot_core::geometry::{
    LogicalRect, MonitorId, MonitorLayout, TopologyDiff, apply_work_areas,
};
use glintshot_core::ocr::mock::MockOcr;
use glintshot_core::ocr::{OcrEngine, OcrOutput, OcrRequest};
use glintshot_core::post_capture::mock::PostCaptureMocks;
use glintshot_core::post_capture::{
    AfterCapture, CardAction, CardStatus, PostCaptureReport, PostCaptureService, QuickCardView,
};
use glintshot_core::shortcut::{HotkeyError, HotkeyReport, ShortcutId, UnavailableReason};
use glintshot_core::shots::{Shot, ShotHolder, ShotId, ShotInit, ShotSource};
use glintshot_core::spans::{
    MAIN_THREAD_BUDGET_MS, SPAN_CAPTURE, SPAN_CLIPBOARD_WRITE, SPAN_EXPORT, SPAN_HOTKEY,
    SPAN_MAIN_THREAD, SPAN_OVERLAY_SHOW, SPAN_SAVE,
};
use glintshot_core::system::{AppIdentity, PermissionProbe, PermissionState, SessionState};
use glintshot_core::ui_port::mock::{UiCall, UiHook, UiMethod};
use glintshot_core::ui_port::{ScheduledEvent, ToastAction, ToastId};

const OWN_PID: i32 = 77;
const FIRST: CaptureId = CaptureId(1);
const HOOK_TIMEOUT: Duration = Duration::from_secs(10);

fn two_monitors() -> MonitorLayout {
    layout_of(vec![
        monitor(1, 0.0, 4.0, 3.0, 2.0),
        monitor(2, 4.0, 5.0, 3.0, 1.0),
    ])
}

fn three_monitors() -> MonitorLayout {
    layout_of(vec![
        monitor(1, 0.0, 4.0, 3.0, 2.0),
        monitor(2, 4.0, 5.0, 3.0, 1.0),
        monitor(3, 9.0, 6.0, 3.0, 1.0),
    ])
}

fn below_menu_bar(frame: LogicalRect) -> LogicalRect {
    LogicalRect {
        y: frame.y + 1.0,
        height: frame.height - 1.0,
        ..frame
    }
}

fn menu_bar_enricher() -> LayoutEnricher {
    Arc::new(|layout| {
        let areas: Vec<(LogicalRect, LogicalRect)> = layout
            .monitors()
            .iter()
            .map(|m| (m.logical, below_menu_bar(m.logical)))
            .collect();
        apply_work_areas(layout, &areas);
    })
}

fn enriched(mut layout: MonitorLayout) -> MonitorLayout {
    menu_bar_enricher()(&mut layout);
    layout
}

fn finder() -> AppIdentity {
    AppIdentity {
        pid: 412,
        name: "Finder".to_owned(),
        bundle_id: Some("com.apple.finder".to_owned()),
    }
}

struct Rig {
    mocks: DriverMocks,
    driver: Arc<CaptureDriver>,
}

impl Rig {
    fn new() -> Self {
        Self::with_layout(two_monitors())
    }

    fn with_layout(layout: MonitorLayout) -> Self {
        let mocks = DriverMocks::new(layout.clone(), OWN_PID);
        let driver = Arc::new(CaptureDriver::new(
            mocks.deps(menu_bar_enricher()),
            ControllerConfig::default(),
            LayoutCell::new(layout),
        ));
        Self { mocks, driver }
    }

    fn trigger(&self) {
        assert_eq!(self.driver.dispatch(ControllerEvent::Trigger), Ok(()));
    }

    fn trigger_after_debounce(&self) {
        self.mocks.clock.advance(301);
        self.trigger();
    }

    fn paint(&self, capture: CaptureId, monitor: u32) {
        let painted = ControllerEvent::OverlayPainted {
            capture,
            monitor: MonitorId(monitor),
        };
        assert_eq!(self.driver.dispatch(painted), Ok(()));
    }

    fn open_overlay(&self) {
        self.trigger();
        self.paint(FIRST, 1);
        self.paint(FIRST, 2);
        assert_eq!(self.driver.active_capture(), Some(FIRST));
    }

    fn fire_timeout(&self) -> Option<ControllerEvent> {
        match self.mocks.scheduler.fire_next()? {
            ScheduledEvent::PaintTimeout { capture } => {
                Some(ControllerEvent::PaintTimeout { capture })
            }
            ScheduledEvent::StageTimeout { capture } => {
                Some(ControllerEvent::StageTimeout { capture })
            }
            ScheduledEvent::CardTick { .. } | ScheduledEvent::ToastExpire { .. } => None,
        }
    }

    fn toast_keys(&self) -> Vec<ToastKey> {
        self.mocks
            .ui
            .calls()
            .into_iter()
            .filter_map(|call| match call {
                UiCall::Toast { spec, .. } => Some(spec.key),
                _ => None,
            })
            .collect()
    }

    fn count(&self, method: UiMethod) -> usize {
        self.mocks.ui.count(method)
    }
}

#[test]
fn trigger_captures_presents_and_reveals_on_paint() {
    let rig = Rig::new();
    rig.mocks.ui.set_cursor_monitor(Some(MonitorId(2)));
    rig.trigger();

    assert_eq!(rig.mocks.capturer.capture_calls(), 1);
    assert_eq!(rig.mocks.frames.len(), 1);
    let frames = rig.mocks.frames.metas(FIRST).unwrap();
    assert_eq!(
        rig.mocks.ui.calls(),
        [UiCall::PresentOverlays {
            capture: FIRST,
            frames,
            layout: two_monitors()
        }]
    );
    assert_eq!(
        rig.mocks.scheduler.scheduled(),
        [
            (5_000, ScheduledEvent::StageTimeout { capture: FIRST }),
            (2_000, ScheduledEvent::PaintTimeout { capture: FIRST })
        ]
    );
    assert_eq!(rig.driver.active_capture(), Some(FIRST));

    rig.paint(FIRST, 1);
    rig.paint(FIRST, 2);
    assert_eq!(
        rig.mocks.ui.calls()[1..],
        [
            UiCall::RevealOverlay {
                monitor: MonitorId(1),
                focus: false
            },
            UiCall::RevealOverlay {
                monitor: MonitorId(2),
                focus: true
            }
        ]
    );
}

#[test]
fn overlay_close_empties_cache() {
    for close in [
        ControllerEvent::Cancel { capture: FIRST },
        ControllerEvent::Finish {
            capture: FIRST,
            action: FinishAction::Done,
        },
    ] {
        let rig = Rig::new();
        rig.driver.remember_previous_app(Some(finder()));
        rig.open_overlay();
        assert_eq!(rig.mocks.frames.len(), 1);
        rig.driver.dispatch(close).unwrap();
        assert_eq!(rig.mocks.frames.len(), 0);
        assert_eq!(rig.count(UiMethod::CloseOverlays), 1);
        assert_eq!(rig.mocks.app_info.reactivated(), [412]);
        assert_eq!(rig.driver.active_capture(), None);
        assert_eq!(rig.toast_keys(), []);
    }
}

#[test]
fn finish_reports_its_action_to_the_ui() {
    let rig = Rig::new();
    rig.open_overlay();
    rig.driver
        .dispatch(ControllerEvent::Finish {
            capture: FIRST,
            action: FinishAction::Save,
        })
        .unwrap();
    assert_eq!(
        rig.mocks.ui.calls().last(),
        Some(&UiCall::CloseOverlays {
            capture: FIRST,
            reason: CloseReason::Finished(FinishAction::Save)
        })
    );
}

#[test]
fn third_capture_keeps_at_most_two_cached() {
    let rig = Rig::new();
    rig.trigger();
    for capture in [FIRST, CaptureId(2)] {
        rig.driver
            .dispatch(ControllerEvent::StageTimeout {
                capture: CaptureId(99),
            })
            .unwrap();
        rig.mocks.frames.metas(capture).unwrap();
        rig.driver
            .dispatch(ControllerEvent::TopologyChanged {
                diff: TopologyDiff {
                    changed: vec![MonitorId(1)],
                    ..TopologyDiff::default()
                },
                layout: two_monitors(),
            })
            .unwrap();
        assert_eq!(rig.mocks.frames.len(), 0);
        rig.trigger_after_debounce();
    }
    assert_eq!(rig.mocks.capturer.capture_calls(), 3);
    assert_eq!(rig.mocks.frames.len(), 1);
}

#[test]
fn card_is_hidden_before_the_capture_call() {
    let rig = Rig::new();
    rig.mocks.ui.set_quick_card_visible(true);
    let captures_at_hide = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&captures_at_hide);
    let capturer = Arc::clone(&rig.mocks.capturer);
    rig.mocks.ui.set_hook(
        UiMethod::HideQuickCard,
        Arc::new(move || seen.lock().unwrap().push(capturer.capture_calls())),
    );
    rig.trigger();
    assert_eq!(*captures_at_hide.lock().unwrap(), [0]);
    assert_eq!(rig.mocks.capturer.capture_calls(), 1);
    assert_eq!(
        rig.mocks.ui.methods(),
        [UiMethod::HideQuickCard, UiMethod::PresentOverlays]
    );
}

#[test]
fn hide_card_failure_still_captures() {
    let rig = Rig::new();
    rig.mocks.ui.set_quick_card_visible(true);
    rig.mocks.ui.set_fail(UiMethod::HideQuickCard, true);
    rig.trigger();
    assert_eq!(rig.mocks.capturer.capture_calls(), 1);
    assert_eq!(rig.count(UiMethod::PresentOverlays), 1);
    assert_eq!(rig.toast_keys(), []);
}

#[test]
fn black_frame_is_a_normal_capture() {
    let rig = Rig::new();
    rig.mocks
        .capturer
        .push_script(CaptureScript::Frames(FrameFill::Black));
    rig.trigger();
    assert_eq!(rig.mocks.capturer.capture_calls(), 1);
    assert_eq!(rig.count(UiMethod::PresentOverlays), 1);
    assert_eq!(rig.toast_keys(), []);
    let taken = rig.mocks.frames.take(FIRST, MonitorId(2)).unwrap();
    assert!(taken.bytes.chunks(4).all(|p| p == [0, 0, 0, 255]));
}

#[test]
fn capture_error_toasts_without_overlay() {
    let rig = Rig::new();
    rig.mocks.ui.set_cursor_monitor(Some(MonitorId(2)));
    rig.mocks
        .capturer
        .push_script(CaptureScript::Err(CaptureError::MonitorGone { monitor: 2 }));
    rig.trigger();
    assert_eq!(rig.count(UiMethod::PresentOverlays), 0);
    assert_eq!(rig.toast_keys(), [ToastKey::CaptureFailed]);
    assert_eq!(ToastKey::CaptureFailed.i18n_key(), "toast.captureFailed");
    assert!(matches!(
        rig.mocks.ui.calls().last(),
        Some(UiCall::Toast {
            monitor: Some(MonitorId(2)),
            ..
        })
    ));
    assert_eq!(rig.mocks.frames.len(), 0);
    assert_eq!(rig.driver.active_capture(), None);
    rig.trigger_after_debounce();
    assert_eq!(rig.count(UiMethod::PresentOverlays), 1);
}

#[test]
fn capture_panic_returns_idle() {
    let rig = Rig::new();
    rig.mocks.capturer.push_script(CaptureScript::Panic);
    assert_eq!(rig.driver.dispatch(ControllerEvent::Trigger), Ok(()));
    assert_eq!(rig.toast_keys(), [ToastKey::CaptureFailed]);
    assert_eq!(rig.count(UiMethod::PresentOverlays), 0);
    assert_eq!(rig.driver.active_capture(), None);
    assert_eq!(rig.mocks.frames.len(), 0);

    rig.trigger_after_debounce();
    assert_eq!(rig.mocks.capturer.capture_calls(), 2);
    assert_eq!(rig.count(UiMethod::PresentOverlays), 1);
    assert_eq!(rig.driver.active_capture(), Some(CaptureId(2)));
}

#[test]
fn capture_busy_after_watchdog_toasts() {
    let rig = Rig::new();
    let gate = rig.mocks.capturer.block_next();
    let worker = {
        let driver = Arc::clone(&rig.driver);
        std::thread::spawn(move || driver.dispatch(ControllerEvent::Trigger))
    };
    gate.wait_entered();

    let watchdog = rig.fire_timeout().unwrap();
    assert_eq!(watchdog, ControllerEvent::StageTimeout { capture: FIRST });
    rig.driver.dispatch(watchdog).unwrap();
    assert_eq!(rig.toast_keys(), [ToastKey::CaptureFailed]);

    rig.trigger_after_debounce();
    assert_eq!(rig.mocks.capturer.capture_calls(), 1);
    assert_eq!(
        rig.toast_keys(),
        [ToastKey::CaptureFailed, ToastKey::CaptureFailed]
    );
    assert_eq!(rig.driver.active_capture(), None);

    gate.release();
    assert_eq!(worker.join().unwrap(), Ok(()));
    assert_eq!(rig.mocks.frames.len(), 0);
    assert_eq!(rig.count(UiMethod::PresentOverlays), 0);

    rig.trigger_after_debounce();
    assert_eq!(rig.mocks.capturer.capture_calls(), 2);
    assert_eq!(rig.count(UiMethod::PresentOverlays), 1);
}

#[test]
fn paint_timeout_closes_and_frees() {
    let rig = Rig::new();
    rig.driver.remember_previous_app(Some(finder()));
    rig.trigger();
    assert_eq!(
        rig.fire_timeout(),
        Some(ControllerEvent::StageTimeout { capture: FIRST })
    );
    let paint = rig.fire_timeout().unwrap();
    assert_eq!(paint, ControllerEvent::PaintTimeout { capture: FIRST });
    rig.driver.dispatch(paint).unwrap();
    assert_eq!(
        rig.mocks.ui.methods(),
        [
            UiMethod::PresentOverlays,
            UiMethod::CloseOverlays,
            UiMethod::Toast
        ]
    );
    assert_eq!(rig.mocks.frames.len(), 0);
    assert_eq!(rig.mocks.app_info.reactivated(), [412]);
    assert_eq!(rig.driver.active_capture(), None);
}

#[test]
fn present_failure_closes_frees_and_toasts() {
    let rig = Rig::new();
    rig.mocks.ui.set_fail(UiMethod::PresentOverlays, true);
    rig.trigger();
    assert_eq!(
        rig.mocks.ui.methods(),
        [
            UiMethod::PresentOverlays,
            UiMethod::CloseOverlays,
            UiMethod::Toast
        ]
    );
    assert_eq!(rig.toast_keys(), [ToastKey::CaptureFailed]);
    assert_eq!(rig.mocks.frames.len(), 0);
    assert_eq!(rig.driver.active_capture(), None);
}

#[test]
fn reveal_failure_closes_frees_reactivates_and_toasts() {
    let rig = Rig::new();
    rig.driver.remember_previous_app(Some(finder()));
    rig.mocks.ui.set_fail(UiMethod::RevealOverlay, true);
    rig.trigger();
    rig.paint(FIRST, 1);
    assert_eq!(
        rig.mocks.ui.calls().last().map(UiCall::method),
        Some(UiMethod::Toast)
    );
    assert_eq!(rig.count(UiMethod::CloseOverlays), 1);
    assert_eq!(rig.mocks.frames.len(), 0);
    assert_eq!(rig.mocks.app_info.reactivated(), [412]);
    assert_eq!(rig.driver.active_capture(), None);
}

#[test]
fn failing_close_effects_do_not_stop_the_rest() {
    let rig = Rig::new();
    rig.driver.remember_previous_app(Some(finder()));
    rig.open_overlay();
    rig.mocks.ui.set_fail(UiMethod::CloseOverlays, true);
    assert_eq!(
        rig.driver
            .dispatch(ControllerEvent::Cancel { capture: FIRST }),
        Ok(())
    );
    assert_eq!(rig.mocks.frames.len(), 0);
    assert_eq!(rig.mocks.app_info.reactivated(), [412]);
    assert_eq!(rig.driver.active_capture(), None);
}

#[test]
fn failed_toast_is_not_left_open() {
    let rig = Rig::new();
    rig.mocks.ui.set_fail(UiMethod::Toast, true);
    rig.mocks
        .capturer
        .push_script(CaptureScript::Err(CaptureError::NoMonitors));
    rig.trigger();
    let UiCall::Toast { spec, .. } = rig.mocks.ui.calls().remove(0) else {
        panic!("no toast call");
    };
    assert_eq!(rig.mocks.toasts.close(spec.id), None);
}

#[test]
fn denied_permission_opens_onboarding_without_capture() {
    let rig = Rig::new();
    rig.mocks
        .permission
        .set_screen_recording(PermissionState::NotGranted);
    rig.trigger();
    assert_eq!(rig.mocks.ui.calls(), [UiCall::OpenOnboarding]);
    assert_eq!(rig.mocks.capturer.capture_calls(), 0);

    rig.mocks
        .permission
        .set_screen_recording(PermissionState::Granted);
    rig.trigger_after_debounce();
    assert_eq!(rig.mocks.capturer.capture_calls(), 1);
    rig.driver
        .dispatch(ControllerEvent::Cancel { capture: FIRST })
        .unwrap();

    rig.mocks
        .permission
        .set_screen_recording(PermissionState::NotGranted);
    rig.trigger_after_debounce();
    assert_eq!(rig.count(UiMethod::OpenOnboarding), 2);
    assert_eq!(rig.mocks.capturer.capture_calls(), 1);
}

#[test]
fn locked_session_ignores_the_trigger() {
    let rig = Rig::new();
    rig.mocks.system.set_session(SessionState::Locked);
    rig.trigger();
    assert_eq!(rig.mocks.ui.calls(), []);
    assert_eq!(rig.mocks.capturer.capture_calls(), 0);
    assert_eq!(rig.mocks.scheduler.scheduled(), []);
}

#[test]
fn debounced_and_overlay_open_triggers_capture_once() {
    let rig = Rig::new();
    rig.trigger();
    rig.mocks.clock.advance(1_000);
    rig.trigger();
    assert_eq!(rig.mocks.capturer.capture_calls(), 1);
    rig.driver
        .dispatch(ControllerEvent::Cancel { capture: FIRST })
        .unwrap();
    rig.trigger();
    assert_eq!(rig.mocks.capturer.capture_calls(), 2);
    rig.driver
        .dispatch(ControllerEvent::Cancel {
            capture: CaptureId(2),
        })
        .unwrap();
    rig.mocks.clock.advance(299);
    rig.trigger();
    assert_eq!(rig.mocks.capturer.capture_calls(), 2);
}

#[test]
fn oversized_layout_is_refused_before_capture() {
    let huge = layout_of(vec![
        monitor(1, 0.0, 10_000.0, 10_000.0, 1.0),
        monitor(2, 10_000.0, 10_000.0, 10_001.0, 1.0),
    ]);
    let rig = Rig::with_layout(huge);
    rig.trigger();
    assert_eq!(rig.mocks.capturer.capture_calls(), 0);
    assert_eq!(rig.toast_keys(), [ToastKey::TooLarge]);
    assert_eq!(rig.driver.active_capture(), None);
}

#[test]
fn refresh_monitors_reapplies_work_areas() {
    let rig = Rig::new();
    assert!(
        rig.driver
            .layout()
            .monitors()
            .iter()
            .all(|m| m.work_area.is_none())
    );
    assert_eq!(rig.driver.refresh_monitors(), Ok(TopologyDiff::default()));
    assert_eq!(rig.driver.layout(), enriched(two_monitors()));
    assert_eq!(
        rig.driver.layout().monitors()[1].work_area,
        Some(LogicalRect {
            x: 4.0,
            y: 1.0,
            width: 5.0,
            height: 2.0
        })
    );
    assert_eq!(rig.mocks.capturer.monitors_calls(), 1);
    assert_eq!(rig.mocks.ui.calls(), []);
}

#[test]
fn rebuild_receives_new_layout() {
    let rig = Rig::new();
    rig.mocks.capturer.set_layout(Ok(three_monitors()));
    let diff = rig.driver.refresh_monitors().unwrap();
    assert_eq!(
        diff,
        TopologyDiff {
            added: vec![MonitorId(3)],
            ..TopologyDiff::default()
        }
    );
    assert_eq!(
        rig.mocks.ui.calls(),
        [UiCall::RebuildOverlays {
            layout: enriched(three_monitors()),
            diff
        }]
    );
    assert_eq!(rig.driver.layout(), enriched(three_monitors()));
}

#[test]
fn refresh_monitors_failure_keeps_the_old_layout() {
    let rig = Rig::new();
    rig.mocks.capturer.set_layout(Err(CaptureError::NoMonitors));
    assert_eq!(
        rig.driver.refresh_monitors(),
        Err(DriverError::Capture(CaptureError::NoMonitors))
    );
    assert_eq!(rig.driver.layout(), two_monitors());
    assert_eq!(rig.mocks.ui.calls(), []);
}

#[test]
fn a_start_without_monitors_reads_them_at_the_next_capture() {
    let rig = Rig::with_layout(MonitorLayout::empty());
    rig.mocks.capturer.set_layout(Err(CaptureError::NoMonitors));
    rig.trigger();
    assert_eq!(rig.toast_keys(), [ToastKey::CaptureFailed]);
    assert_eq!(rig.mocks.capturer.monitors_calls(), 1);
    assert_eq!(rig.driver.active_capture(), None);

    rig.mocks.capturer.set_layout(Ok(two_monitors()));
    rig.trigger_after_debounce();
    let capture = rig.driver.active_capture().unwrap();
    assert_eq!(
        rig.mocks.ui.calls().last(),
        Some(&UiCall::PresentOverlays {
            capture,
            frames: rig.mocks.frames.metas(capture).unwrap(),
            layout: enriched(two_monitors())
        })
    );
    assert_eq!(rig.driver.layout(), enriched(two_monitors()));
}

#[test]
fn display_change_while_open_cancels_frees_and_rebuilds() {
    let rig = Rig::new();
    rig.driver.remember_previous_app(Some(finder()));
    rig.open_overlay();
    rig.mocks.capturer.set_layout(Ok(three_monitors()));
    rig.driver.refresh_monitors().unwrap();
    assert_eq!(
        rig.mocks.ui.methods()[3..],
        [
            UiMethod::CloseOverlays,
            UiMethod::Toast,
            UiMethod::RebuildOverlays
        ]
    );
    assert_eq!(rig.toast_keys(), [ToastKey::DisplayChanged]);
    assert_eq!(rig.mocks.frames.len(), 0);
    assert_eq!(rig.mocks.app_info.reactivated(), [412]);
    assert_eq!(rig.driver.active_capture(), None);
}

#[test]
fn wake_reregisters_and_refreshes_once() {
    let rig = Rig::new();
    rig.mocks.hotkeys.set_report(HotkeyReport {
        registered: Vec::new(),
        failed: vec![(
            ShortcutId::CaptureArea,
            HotkeyError::Unavailable {
                shortcut: "Cmd+Shift+D".to_owned(),
                reason: UnavailableReason::RegistrationFailed,
            },
        )],
    });
    rig.mocks.capturer.set_layout(Ok(three_monitors()));
    rig.driver.dispatch(ControllerEvent::DidWake).unwrap();
    assert_eq!(rig.mocks.hotkeys.calls(), 1);
    assert_eq!(rig.mocks.capturer.monitors_calls(), 1);
    assert_eq!(rig.count(UiMethod::RebuildOverlays), 1);
    assert_eq!(rig.driver.layout(), enriched(three_monitors()));

    rig.driver.dispatch(ControllerEvent::DidWake).unwrap();
    assert_eq!(rig.mocks.hotkeys.calls(), 2);
    assert_eq!(rig.count(UiMethod::RebuildOverlays), 1);
}

#[test]
fn wake_with_failing_monitor_refresh_keeps_running() {
    let rig = Rig::new();
    rig.mocks.capturer.set_layout(Err(CaptureError::NoMonitors));
    assert_eq!(rig.driver.dispatch(ControllerEvent::DidWake), Ok(()));
    assert_eq!(rig.driver.layout(), two_monitors());
    rig.trigger();
    assert_eq!(rig.mocks.capturer.capture_calls(), 1);
}

#[test]
fn effects_run_without_the_controller_lock() {
    let rig = Rig::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&seen);
    let driver = Arc::clone(&rig.driver);
    rig.mocks.ui.set_hook(
        UiMethod::PresentOverlays,
        Arc::new(move || {
            let (tx, rx) = mpsc::channel();
            let driver = Arc::clone(&driver);
            std::thread::spawn(move || tx.send(driver.active_capture()));
            let active = rx
                .recv_timeout(HOOK_TIMEOUT)
                .expect("controller lock is held while an effect runs");
            record.lock().unwrap().push(active);
        }),
    );
    rig.trigger();
    assert_eq!(*seen.lock().unwrap(), [Some(FIRST)]);
}

#[test]
fn trigger_during_close_effects_ignored() {
    let rig = Rig::new();
    rig.open_overlay();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&seen);
    let driver = Arc::clone(&rig.driver);
    let clock = Arc::clone(&rig.mocks.clock);
    let capturer = Arc::clone(&rig.mocks.capturer);
    rig.mocks.ui.set_hook(
        UiMethod::CloseOverlays,
        Arc::new(move || {
            clock.advance(1_000);
            let (tx, rx) = mpsc::channel();
            let worker = Arc::clone(&driver);
            std::thread::spawn(move || tx.send(worker.dispatch(ControllerEvent::Trigger)));
            let dispatched = rx
                .recv_timeout(HOOK_TIMEOUT)
                .expect("controller lock is held while an effect runs");
            record.lock().unwrap().push((
                dispatched,
                driver.active_capture(),
                capturer.capture_calls(),
            ));
        }),
    );
    rig.driver
        .dispatch(ControllerEvent::Cancel { capture: FIRST })
        .unwrap();
    assert_eq!(*seen.lock().unwrap(), [(Ok(()), None, 1)]);
    assert_eq!(rig.count(UiMethod::PresentOverlays), 1);

    rig.trigger();
    assert_eq!(rig.mocks.capturer.capture_calls(), 2);
    assert_eq!(rig.driver.active_capture(), Some(CaptureId(2)));
}

#[test]
fn remember_previous_app_drops_own_pid() {
    let rig = Rig::new();
    rig.driver.remember_previous_app(Some(finder()));
    rig.driver.remember_previous_app(Some(AppIdentity {
        pid: OWN_PID,
        name: "Glintshot".to_owned(),
        bundle_id: None,
    }));
    assert_eq!(rig.driver.previous_app(), Some(finder()));
    rig.open_overlay();
    rig.driver
        .dispatch(ControllerEvent::Cancel { capture: FIRST })
        .unwrap();
    assert_eq!(rig.mocks.app_info.reactivated(), [412]);

    rig.driver.remember_previous_app(None);
    assert_eq!(rig.driver.previous_app(), None);
}

#[test]
fn driver_toast_evicting_choose_folder_releases_hold() {
    let rig = Rig::new();
    let shot = Shot::new(ShotInit {
        id: ShotId(9),
        width: 1,
        height: 1,
        monitor: Some(MonitorId(1)),
        created_unix_ms: 1_000,
        source_app: None,
        source: ShotSource::Area,
        scale: 1.0,
        place: None,
        rgba: vec![0; 4],
        png: vec![1],
    });
    rig.mocks.shots.insert(shot, ShotHolder::Toast);
    let (held, _) = rig.mocks.toasts.open(
        ToastKey::SaveFailed,
        BTreeMap::from([("folder", "Screenshots".to_owned())]),
        Some(ToastAction::ChooseFolder { shot: ShotId(9) }),
    );
    for failures in 1..=3 {
        rig.mocks
            .capturer
            .push_script(CaptureScript::Err(CaptureError::NoMonitors));
        rig.trigger_after_debounce();
        let expected_shots = if failures < 3 { 1 } else { 0 };
        assert_eq!(rig.mocks.shots.len(), expected_shots, "after {failures}");
    }
    assert_eq!(rig.toast_keys(), [ToastKey::CaptureFailed; 3]);
    assert_eq!(rig.mocks.toasts.action(held.id), None);
    assert_eq!(rig.mocks.toasts.close(held.id), None);
}

#[test]
fn driver_toast_eviction_closes_the_evicted_toast_window() {
    let rig = Rig::new();
    let opened: Vec<ToastId> = (0..3)
        .map(|_| {
            rig.mocks
                .toasts
                .open(ToastKey::CaptureFailed, BTreeMap::new(), None)
                .0
                .id
        })
        .collect();
    rig.mocks
        .capturer
        .push_script(CaptureScript::Err(CaptureError::NoMonitors));
    rig.trigger();
    let closes: Vec<UiCall> = rig
        .mocks
        .ui
        .calls()
        .into_iter()
        .filter(|c| c.method() == UiMethod::CloseToast)
        .collect();
    assert_eq!(closes, [UiCall::CloseToast { id: opened[0] }]);
}

struct Pipeline {
    rig: Rig,
    post: PostCaptureMocks,
    service: PostCaptureService,
}

#[allow(clippy::unwrap_used)]
impl Pipeline {
    fn with_after(copy: bool, card: bool, sound: bool) -> Self {
        let rig = Rig::new();
        let post = PostCaptureMocks::new(&rig.mocks, enriched(two_monitors()));
        post.set_after(AfterCapture {
            copy_to_clipboard: copy,
            show_quick_card: card,
            play_sound: sound,
        });
        let service = post.service();
        rig.driver.remember_previous_app(Some(finder()));
        Self { rig, post, service }
    }

    fn finish(
        &self,
        action: FinishAction,
        export_ms: Option<u32>,
    ) -> (Arc<Shot>, PostCaptureReport) {
        self.rig.open_overlay();
        self.rig
            .driver
            .dispatch(ControllerEvent::Finish {
                capture: FIRST,
                action,
            })
            .unwrap();
        let meta = FinishMeta {
            capture: FIRST,
            monitor: MonitorId(1),
            width: 2,
            height: 2,
            action,
        };
        let shot = self
            .service
            .build_shot(&meta, vec![200; 16], self.rig.driver.previous_app())
            .unwrap();
        let report = self.service.run(&shot, action, export_ms);
        (shot, report)
    }

    fn cancel(&self) {
        self.rig.open_overlay();
        self.rig
            .driver
            .dispatch(ControllerEvent::Cancel { capture: FIRST })
            .unwrap();
    }

    fn probe(&self, log: &Arc<Mutex<Vec<String>>>, label: &'static str) -> UiHook {
        let log = Arc::clone(log);
        let clipboard = Arc::clone(&self.post.clipboard);
        let sound = Arc::clone(&self.post.sound);
        let frames = Arc::clone(&self.rig.mocks.frames);
        let app_info = Arc::clone(&self.rig.mocks.app_info);
        let recents = Arc::clone(&self.post.recents);
        Arc::new(move || {
            log.lock().unwrap().push(format!(
                "{label} clip={} sound={} frames={} reactivated={} recents={}",
                clipboard.writes().len(),
                sound.plays(),
                frames.len(),
                app_info.reactivated().len(),
                recents.list().len()
            ));
        })
    }

    fn assert_no_post_effects(&self) {
        assert_eq!(self.post.clipboard.writes().len(), 0);
        assert_eq!(self.rig.count(UiMethod::ShowQuickCard), 0);
        assert_eq!(self.post.sound.plays(), 0);
        assert_eq!(self.post.fs.count(FsOp::WriteNew), 0);
        assert!(self.post.recents.list().is_empty());
        assert_eq!(self.rig.mocks.shots.len(), 0);
        assert_eq!(self.rig.toast_keys(), []);
        assert_eq!(self.rig.count(UiMethod::CloseOverlays), 1);
        assert_eq!(self.rig.mocks.frames.len(), 0);
    }
}

#[test]
fn full_done_pipeline_effect_order() {
    let pipeline = Pipeline::with_after(true, true, true);
    let log = Arc::new(Mutex::new(Vec::new()));
    let ui = &pipeline.rig.mocks.ui;
    ui.set_hook(UiMethod::CloseOverlays, pipeline.probe(&log, "close"));
    ui.set_hook(UiMethod::ShowQuickCard, pipeline.probe(&log, "card"));
    ui.set_hook(UiMethod::RefreshTray, pipeline.probe(&log, "tray"));

    let (shot, report) = pipeline.finish(FinishAction::Done, Some(12));

    assert_eq!(report.errors, []);
    assert_eq!(
        *log.lock().unwrap(),
        [
            "close clip=0 sound=0 frames=1 reactivated=0 recents=0",
            "card clip=1 sound=1 frames=0 reactivated=1 recents=0",
            "tray clip=1 sound=1 frames=0 reactivated=1 recents=1",
        ]
    );
    let after_reveal: Vec<UiMethod> = ui
        .methods()
        .into_iter()
        .skip_while(|m| *m != UiMethod::CloseOverlays)
        .collect();
    assert_eq!(
        after_reveal,
        [
            UiMethod::CloseOverlays,
            UiMethod::ShowQuickCard,
            UiMethod::RefreshTray
        ]
    );
    assert!(ui.calls().contains(&UiCall::ShowQuickCard {
        view: QuickCardView {
            shot_id: shot.id,
            width: 2,
            height: 2,
            status: CardStatus::Copied
        },
        monitor: MonitorId(1)
    }));
    let shots = &pipeline.rig.mocks.shots;
    assert!(!shots.release(shot.id, ShotHolder::Pipeline));
    assert!(shots.release(shot.id, ShotHolder::Card));
}

#[test]
fn post_capture_truth_table_8_rows() {
    for row in 0..8u8 {
        let (copy, card, sound) = (row & 1 != 0, row & 2 != 0, row & 4 != 0);
        let ctx = format!("copy={copy} card={card} sound={sound}");
        let pipeline = Pipeline::with_after(copy, card, sound);
        let (_, report) = pipeline.finish(FinishAction::Done, None);
        assert_eq!(report.errors, [], "{ctx}");
        assert_eq!((report.copied, report.card_shown), (copy, card), "{ctx}");
        assert_eq!(
            pipeline.post.clipboard.writes().len(),
            usize::from(copy),
            "{ctx}"
        );
        assert_eq!(
            pipeline.rig.count(UiMethod::ShowQuickCard),
            usize::from(card),
            "{ctx}"
        );
        assert_eq!(pipeline.post.sound.plays(), u32::from(sound), "{ctx}");
        assert_eq!(pipeline.rig.count(UiMethod::CloseOverlays), 1, "{ctx}");
        assert_eq!(pipeline.rig.mocks.frames.len(), 0, "{ctx}");
        assert_eq!(pipeline.rig.mocks.shots.len(), usize::from(card), "{ctx}");
    }
    let cancelled = Pipeline::with_after(true, true, true);
    cancelled.cancel();
    cancelled.assert_no_post_effects();
}

#[test]
fn cancel_has_zero_side_effects() {
    let pipeline = Pipeline::with_after(true, true, true);
    pipeline.cancel();
    pipeline.assert_no_post_effects();
    assert_eq!(pipeline.rig.driver.active_capture(), None);
    assert!(
        pipeline
            .rig
            .mocks
            .scheduler
            .scheduled()
            .iter()
            .all(|(_, ev)| !matches!(
                ev,
                ScheduledEvent::CardTick { .. } | ScheduledEvent::ToastExpire { .. }
            ))
    );
}

#[test]
fn spans_present_in_trace() {
    let pipeline = Pipeline::with_after(true, true, false);
    let ((), trace) = common::capture_trace(|| {
        let (shot, report) = pipeline.finish(FinishAction::Done, Some(12));
        assert_eq!(report.errors, []);
        pipeline
            .service
            .card_action(shot.id, CardAction::Save)
            .unwrap();
    });
    let names: Vec<&str> = trace.spans.iter().map(|s| s.name).collect();
    for name in [
        SPAN_CAPTURE,
        SPAN_OVERLAY_SHOW,
        SPAN_EXPORT,
        SPAN_CLIPBOARD_WRITE,
        SPAN_SAVE,
    ] {
        assert!(trace.count(name) >= 1, "span {name} missing in {names:?}");
    }
    assert_eq!(
        trace.named(SPAN_EXPORT)[0].fields.get("export_ms"),
        Some(&"12".to_owned())
    );
}

fn painted_times(trace: &common::Trace) -> Vec<&str> {
    trace
        .text
        .split_whitespace()
        .filter_map(|word| word.strip_prefix("hotkey_to_painted_ms="))
        .collect()
}

#[test]
fn a_hotkey_capture_logs_the_time_to_the_first_painted_overlay() {
    let rig = Rig::new();
    let ((), trace) = common::capture_trace(|| {
        let press = rig.driver.hotkey_pressed();
        rig.mocks.clock.advance(20);
        assert_eq!(rig.driver.dispatch_hotkey(press), Ok(()));
        rig.mocks.clock.advance(75);
        rig.paint(FIRST, 1);
        rig.mocks.clock.advance(10);
        rig.paint(FIRST, 2);
    });
    assert_eq!(trace.count(SPAN_HOTKEY), 1);
    assert_eq!(painted_times(&trace), ["95"], "{}", trace.text);
}

#[test]
fn a_hotkey_press_is_not_measured_against_a_later_capture() {
    let rig = Rig::new();
    let failure = CaptureScript::Err(CaptureError::NoMonitors);
    rig.mocks.capturer.push_script(failure);
    let ((), trace) = common::capture_trace(|| {
        let failed = rig.driver.hotkey_pressed();
        assert_eq!(rig.driver.dispatch_hotkey(failed), Ok(()));
        rig.trigger_after_debounce();
        let capture = rig.driver.active_capture().unwrap();
        rig.paint(capture, 1);
    });
    let closed = trace
        .text
        .lines()
        .position(|line| line.contains("hotkey{capture=1}: ") && line.contains("close"));
    let presented = trace
        .text
        .lines()
        .position(|line| line.contains(SPAN_OVERLAY_SHOW));
    assert!(closed.is_some() && closed < presented, "{}", trace.text);
    assert_eq!(painted_times(&trace), [] as [&str; 0]);
}

#[test]
fn main_thread_ms_le_16() {
    let pipeline = Pipeline::with_after(true, true, false);
    let (_, trace) = common::capture_trace(|| pipeline.finish(FinishAction::Done, None));
    let records = trace.named(SPAN_MAIN_THREAD);
    assert!(records.len() >= 3, "{records:?}");
    let ops: Vec<&str> = records.iter().map(|r| r.fields["op"].as_str()).collect();
    for op in ["clipboard_write", "show_quick_card", "reactivate"] {
        assert!(ops.contains(&op), "{op} missing in {ops:?}");
    }
    for record in records {
        let ms: u64 = record.fields["main_thread_ms"].parse().unwrap();
        assert!(ms <= MAIN_THREAD_BUDGET_MS, "{record:?}");
    }
    assert!(
        !trace.text.contains("main_thread_over_budget"),
        "{}",
        trace.text
    );
}

#[test]
fn each_prd_trait_exercised_through_its_mock() {
    let pipeline = Pipeline::with_after(true, true, false);
    let (shot, _) = pipeline.finish(FinishAction::Done, None);
    let mocks = &pipeline.rig.mocks;

    assert_eq!(mocks.capturer.capture_calls(), 1);
    assert_eq!(pipeline.post.clipboard.writes().len(), 1);
    assert_eq!(mocks.app_info.reactivated(), [412]);
    let clock: &dyn Clock = mocks.clock.as_ref();
    assert_eq!(shot.created_unix_ms, clock.unix_ms());

    let probe: &dyn PermissionProbe = mocks.permission.as_ref();
    assert_eq!(
        probe.request_screen_recording(),
        Ok(PermissionState::Granted)
    );
    assert_eq!(mocks.permission.requests(), 1);

    let languages = vec!["en-US".to_owned()];
    let ocr = MockOcr::new(languages.clone(), Ok(OcrOutput::default()));
    let engine: &dyn OcrEngine = &ocr;
    let pixels = shot.pixels().unwrap();
    let request = OcrRequest {
        rgba: &pixels,
        width: shot.width,
        height: shot.height,
        languages: &languages,
    };
    assert_eq!(engine.recognize(&request), Ok(OcrOutput::default()));
    assert_eq!(ocr.requests(), [(2, 2)]);

    let paste = MockPasteInjector::new(true);
    let injector: &dyn PasteInjector = &paste;
    assert_eq!(injector.paste(&finder(), PasteMode::Normal), Ok(()));
    assert_eq!(paste.pastes(), [(412, PasteMode::Normal)]);
}
