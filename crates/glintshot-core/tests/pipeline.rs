#![cfg(feature = "mock")]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use glintshot_core::app_state::{AppStateStore, LastArea};
use glintshot_core::capture::controller::{
    CaptureIntent, CaptureMode, CloseReason, ControllerConfig, ControllerEvent, FinishAction,
    ReadState, ToastKey,
};
use glintshot_core::capture::driver::{
    CaptureDriver, DriverDeps, DriverError, InstallGuard, LayoutEnricher, ReadGuard,
};
use glintshot_core::capture::export::{FinishMeta, FinishSource};
use glintshot_core::capture::layout_cell::LayoutCell;
use glintshot_core::capture::mock::{
    CaptureScript, DriverMocks, FrameFill, WindowScript, layout_of, monitor,
};
use glintshot_core::capture::window_list::{RawWindow, WindowTarget};
use glintshot_core::capture::{CaptureError, CaptureId};
use glintshot_core::clipboard::ClipboardFormat;
use glintshot_core::clipboard::PasteInjector;
use glintshot_core::clipboard::PasteMode;
use glintshot_core::clipboard::mock::MockPasteInjector;
use glintshot_core::clock::Clock;
use glintshot_core::drag_out::mock::MockCardTimer;
use glintshot_core::fs_port::FsError;
use glintshot_core::fs_port::mock::FsOp;
use glintshot_core::geometry::{
    DesktopRect, LogicalPoint, LogicalRect, MonitorId, MonitorLayout, PhysRect, PhysSize,
    TopologyDiff, apply_work_areas,
};
use glintshot_core::image_ops::{decode_png, encode_tiff};
use glintshot_core::ocr::mock::MockOcr;
use glintshot_core::ocr::{OcrEngine, OcrOutput, OcrRequest};
use glintshot_core::post_capture::mock::{PICTURES_DIR, PostCaptureMocks};
use glintshot_core::post_capture::{
    AfterCapture, CardAction, CardStatus, PostCaptureDeps, PostCaptureReport, PostCaptureService,
    QuickCardView, on_desktop,
};
use glintshot_core::save::SaveTarget;
use glintshot_core::settings::{Platform, SettingsStore};
use glintshot_core::shortcut::{HotkeyError, HotkeyReport, ShortcutId, UnavailableReason};
use glintshot_core::shots::{Shot, ShotHolder, ShotId, ShotInit, ShotSource};
use glintshot_core::spans::{
    MAIN_THREAD_BUDGET_MS, SPAN_CAPTURE, SPAN_CLIPBOARD_WRITE, SPAN_EXPORT, SPAN_HOTKEY,
    SPAN_MAIN_THREAD, SPAN_OVERLAY_SHOW, SPAN_SAVE, SPAN_WINDOW_LIST,
};
use glintshot_core::system::{AppIdentity, PermissionProbe, PermissionState, SessionState};
use glintshot_core::ui_port::mock::{UiCall, UiHook, UiMethod};
use glintshot_core::ui_port::{ScheduledEvent, ToastAction, ToastId};

const OWN_PID: i32 = 77;
const FIRST: CaptureId = CaptureId(1);
const HOOK_TIMEOUT: Duration = Duration::from_secs(10);
const AREA_TRIGGER: ControllerEvent = ControllerEvent::Trigger {
    mode: CaptureMode::Area,
};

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
        app_id: Some("com.apple.finder".to_owned()),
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
        assert_eq!(self.driver.dispatch(AREA_TRIGGER), Ok(()));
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
            ScheduledEvent::ReadTimeout { capture } => {
                Some(ControllerEvent::ReadTimeout { capture })
            }
            ScheduledEvent::CardTick { .. }
            | ScheduledEvent::ToastExpire { .. }
            | ScheduledEvent::DragCleanup { .. }
            | ScheduledEvent::Updater { .. }
            | ScheduledEvent::HistoryCleanup
            | ScheduledEvent::ShelfReveal { .. }
            | ScheduledEvent::ShelfHide { .. } => None,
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
        [
            UiCall::PrepareCursorOverlay {
                monitor: MonitorId(2)
            },
            UiCall::PresentOverlays {
                capture: FIRST,
                intent: CaptureIntent::Capture,
                frames,
                windows: Vec::new(),
                layout: two_monitors()
            }
        ]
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
        rig.mocks.ui.calls()[2..],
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
    assert_eq!(rig.driver.dispatch(AREA_TRIGGER), Ok(()));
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
        std::thread::spawn(move || driver.dispatch(AREA_TRIGGER))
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
            intent: CaptureIntent::Capture,
            frames: rig.mocks.frames.metas(capture).unwrap(),
            windows: Vec::new(),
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
            std::thread::spawn(move || tx.send(worker.dispatch(AREA_TRIGGER)));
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
        app_id: None,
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
            shutter_effect: true,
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
        self.finish_with(vec![200; 16], action, export_ms)
    }

    fn finish_with(
        &self,
        exported: Vec<u8>,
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
            rect: px(0, 0, 2, 2),
            source: FinishSource::Area,
        };
        let layout = self.rig.driver.layout();
        let monitor = layout.get(meta.monitor).unwrap();
        let area = on_desktop(monitor, meta.rect);
        self.service.shutter(action, area, monitor);
        let shot = self
            .service
            .build_shot(&meta, exported, self.rig.driver.previous_app())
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
fn every_artifact_holds_the_exported_pixels() {
    let exported: Vec<u8> = (0..16)
        .map(|i| if i % 4 == 3 { 255 } else { i * 9 })
        .collect();
    let pipeline = Pipeline::with_after(true, true, false);
    let post = &pipeline.post;
    let (shot, report) = pipeline.finish_with(exported.clone(), FinishAction::Done, None);
    assert_eq!(report.errors, []);
    let saved = pipeline
        .service
        .save_shot(&shot, SaveTarget::Configured)
        .unwrap();
    let pin = pipeline.service.pin(&shot).unwrap();
    let grabbed = LogicalPoint { x: 10.0, y: 10.0 };
    post.drag
        .start(shot.id, grabbed, Arc::new(MockCardTimer::default()))
        .unwrap();

    let copied = &post.clipboard.writes()[0].entries;
    assert_eq!(copied[0].0, ClipboardFormat::Png);
    let tiff = encode_tiff(&exported, 2, 2).unwrap();
    assert_eq!(copied[1], (ClipboardFormat::Tiff, tiff));
    let card = pipeline.rig.mocks.shots.get(shot.id).unwrap();
    let dragged = post.drag_source.begun()[0].file.clone();
    let pictures = [
        ("clipboard", copied[0].1.clone()),
        ("saved file", post.fs.file(saved.path()).unwrap()),
        ("card", card.card_thumbnail().unwrap().to_vec()),
        (
            "pin",
            pipeline.service.pinned_shot(pin).unwrap().png().to_vec(),
        ),
        ("drag file", post.fs.file(&dragged).unwrap()),
        ("recent", post.recents.read_png(shot.id).unwrap()),
    ];
    for (artifact, png) in pictures {
        let decoded = decode_png(&png);
        assert_eq!(decoded, Ok((exported.clone(), 2, 2)), "{artifact}");
    }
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
        assert_eq!(rig.driver.dispatch_hotkey(press, CaptureMode::Area), Ok(()));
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
        assert_eq!(
            rig.driver.dispatch_hotkey(failed, CaptureMode::Area),
            Ok(())
        );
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

fn run_mode(rig: &Rig, mode: CaptureMode) {
    let trigger = ControllerEvent::Trigger { mode };
    assert_eq!(rig.driver.dispatch(trigger), Ok(()));
}

fn overlay_request(rig: &Rig) -> Option<(usize, Vec<WindowTarget>)> {
    rig.mocks
        .ui
        .calls()
        .into_iter()
        .find_map(|call| match call {
            UiCall::PresentOverlays {
                frames, windows, ..
            } => Some((frames.len(), windows)),
            _ => None,
        })
}

fn px(x: i32, y: i32, width: u32, height: u32) -> PhysRect {
    PhysRect {
        x,
        y,
        width,
        height,
    }
}

fn area_on(monitor: u32, size: (u32, u32), rect: PhysRect) -> LastArea {
    LastArea {
        monitor_id: MonitorId(monitor),
        monitor_name: "SENTINEL-monitor".to_owned(),
        monitor_size: PhysSize {
            width: size.0,
            height: size.1,
        },
        rect,
        scale: 1.0,
    }
}

fn window(id: u32, pid: i32, x: f64) -> RawWindow {
    RawWindow {
        id,
        pid: pid.cast_unsigned(),
        title: Some("SENTINEL-title".to_owned()),
        app_name: None,
        bounds: DesktopRect {
            x,
            y: 0.0,
            width: 2.0,
            height: 1.0,
        },
        minimized: false,
        on_screen: true,
        overlay_layer: false,
    }
}

struct DirectRig {
    rig: Rig,
    post: PostCaptureMocks,
}

#[allow(clippy::unwrap_used)]
impl DirectRig {
    fn new(layout: MonitorLayout, full_resolution: bool) -> Self {
        let mocks = DriverMocks::new(layout.clone(), OWN_PID);
        let post = PostCaptureMocks::new(&mocks, layout.clone());
        let raw = format!(r#"{{"version":1,"editor":{{"saveRetina2x":{full_resolution}}}}}"#);
        let path = PathBuf::from("/data/settings.json");
        post.fs.add_file(&path, raw.as_bytes());
        let (settings, _) = SettingsStore::load(
            path,
            post.fs.clone(),
            mocks.clock.clone(),
            Platform::MacOs,
            Path::new(PICTURES_DIR),
        )
        .unwrap();
        let service = PostCaptureService::new(PostCaptureDeps {
            settings: Arc::new(settings),
            ..post.deps()
        });
        Self::with_sink(mocks, post, layout, Arc::new(service))
    }

    fn with_after(after: AfterCapture) -> Self {
        let layout = two_monitors();
        let mocks = DriverMocks::new(layout.clone(), OWN_PID);
        let post = PostCaptureMocks::new(&mocks, layout.clone());
        post.set_after(after);
        let service = Arc::new(post.service());
        Self::with_sink(mocks, post, layout, service)
    }

    fn with_sink(
        mocks: DriverMocks,
        post: PostCaptureMocks,
        layout: MonitorLayout,
        sink: Arc<PostCaptureService>,
    ) -> Self {
        let deps = DriverDeps {
            direct: sink,
            ..mocks.deps(Arc::new(|_| {}))
        };
        let cell = LayoutCell::new(layout);
        let driver = CaptureDriver::new(deps, ControllerConfig::default(), cell);
        driver.remember_previous_app(Some(finder()));
        Self {
            rig: Rig {
                mocks,
                driver: Arc::new(driver),
            },
            post,
        }
    }
}

#[test]
fn full_screen_captures_only_the_monitor_under_the_cursor() {
    let single = layout_of(vec![monitor(1, 0.0, 4.0, 3.0, 2.0)]);
    let negative = layout_of(vec![
        monitor(1, 0.0, 4.0, 3.0, 2.0),
        monitor(2, -6.0, 6.0, 4.0, 2.0),
    ]);
    for (layout, cursor, used, full, halved) in [
        (single, Some(1), 1, (8, 6), (4, 3)),
        (two_monitors(), Some(2), 2, (5, 3), (5, 3)),
        (two_monitors(), None, 1, (8, 6), (4, 3)),
        (negative, Some(2), 2, (12, 8), (6, 4)),
    ] {
        for (full_resolution, expected) in [(true, full), (false, halved)] {
            let case = format!("cursor={cursor:?} used={used} full={full_resolution}");
            let direct = DirectRig::new(layout.clone(), full_resolution);
            let mocks = &direct.rig.mocks;
            mocks.ui.set_cursor_monitor(cursor.map(MonitorId));
            run_mode(&direct.rig, CaptureMode::Full);
            assert_eq!(
                mocks.capturer.captured_monitors(),
                [MonitorId(used)],
                "{case}"
            );
            assert_eq!(mocks.capturer.capture_calls(), 1, "{case}");
            assert_eq!(mocks.capturer.window_calls(), 0, "{case}");
            let shot = mocks.shots.get(ShotId(1)).expect(&case);
            assert_eq!((shot.width, shot.height), expected, "{case}");
            assert_eq!(shot.monitor, Some(MonitorId(used)), "{case}");
            assert_eq!(shot.source, ShotSource::Full, "{case}");
            assert_eq!(mocks.frames.len(), 0, "{case}");
        }
    }
}

#[test]
fn direct_delivery_matches_done_truth_table() {
    for row in 0..8u8 {
        let (copy, card, sound) = (row & 1 != 0, row & 2 != 0, row & 4 != 0);
        let ctx = format!("copy={copy} card={card} sound={sound}");
        let direct = DirectRig::with_after(AfterCapture {
            copy_to_clipboard: copy,
            show_quick_card: card,
            play_sound: sound,
            shutter_effect: true,
        });
        run_mode(&direct.rig, CaptureMode::Full);
        let mocks = &direct.rig.mocks;
        assert_eq!(
            direct.post.clipboard.writes().len(),
            usize::from(copy),
            "{ctx}"
        );
        assert_eq!(
            direct.rig.count(UiMethod::ShowQuickCard),
            usize::from(card),
            "{ctx}"
        );
        assert_eq!(direct.post.sound.plays(), u32::from(sound), "{ctx}");
        assert_eq!(direct.post.recents.list().len(), 1, "{ctx}");
        assert_eq!(direct.post.history.shots(), [ShotId(1)], "{ctx}");
        assert_eq!(direct.rig.toast_keys(), [], "{ctx}");
        assert_eq!(mocks.frames.len(), 0, "{ctx}");
        assert_eq!(mocks.shots.len(), usize::from(card), "{ctx}");
    }
}

#[test]
fn direct_delivery_opens_no_overlay() {
    let direct = DirectRig::new(two_monitors(), true);
    let size = (5, 3);
    let area = area_on(2, size, px(1, 1, 3, 2));
    direct.rig.mocks.last_area.set(Some(area));
    direct.rig.mocks.ui.set_cursor_monitor(Some(MonitorId(2)));
    for mode in [CaptureMode::Full, CaptureMode::Recapture] {
        run_mode(&direct.rig, mode);
        direct.rig.mocks.clock.advance(301);
    }
    assert_eq!(direct.post.clipboard.writes().len(), 2);
    assert_eq!(direct.rig.count(UiMethod::PrepareCursorOverlay), 0);
    assert_eq!(direct.rig.count(UiMethod::PresentOverlays), 0);
    assert_eq!(direct.rig.count(UiMethod::CloseOverlays), 0);
    assert_eq!(direct.rig.mocks.app_info.reactivated(), [] as [i32; 0]);
    assert_eq!(direct.rig.driver.active_capture(), None);
}

#[test]
fn direct_delivery_keeps_source_app() {
    let direct = DirectRig::new(two_monitors(), true);
    run_mode(&direct.rig, CaptureMode::Full);
    let shot = direct.rig.mocks.shots.get(ShotId(1)).unwrap();
    assert_eq!(shot.source_app, Some(finder()));
}

#[test]
fn recapture_crops_the_stored_area_of_its_monitor() {
    let rig = Rig::new();
    rig.mocks.ui.set_cursor_monitor(Some(MonitorId(1)));
    let stored = area_on(2, (5, 3), px(1, 1, 3, 2));
    rig.mocks.last_area.set(Some(stored));
    run_mode(&rig, CaptureMode::Recapture);

    let delivered = rig.mocks.direct.delivered();
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0].capture, FIRST);
    assert_eq!(delivered[0].monitor.id, MonitorId(2));
    assert_eq!(delivered[0].rect, px(1, 1, 3, 2));
    assert_eq!(delivered[0].source, ShotSource::Recapture);
    assert_eq!(delivered[0].rgba.len(), 5 * 3 * 4);
    assert_eq!(rig.mocks.capturer.captured_monitors(), [MonitorId(2)]);
    assert_eq!(rig.mocks.frames.len(), 0);
}

#[test]
fn recapture_without_a_usable_area_opens_the_area_overlay() {
    let gone = area_on(9, (99, 99), px(0, 0, 4, 4));
    for stored in [None, Some(gone)] {
        let rig = Rig::new();
        rig.mocks.last_area.set(stored);
        run_mode(&rig, CaptureMode::Recapture);
        assert_eq!(overlay_request(&rig), Some((2, Vec::new())));
        assert_eq!(rig.mocks.direct.delivered(), []);
        assert_eq!(rig.toast_keys(), []);
    }
}

#[test]
fn every_capture_stops_a_running_flash_before_it_takes_its_pictures() {
    let rig = Rig::new();
    let stopped = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&stopped);
    let capturer = Arc::clone(&rig.mocks.capturer);
    rig.mocks.shutter.set_hook(Arc::new(move |call| {
        log.lock().unwrap().push((call, capturer.capture_calls()));
    }));
    let stored = area_on(2, (5, 3), px(1, 1, 3, 2));
    rig.mocks.last_area.set(Some(stored));
    let modes = [
        CaptureMode::Full,
        CaptureMode::Recapture,
        CaptureMode::Area,
        CaptureMode::Text,
    ];
    for mode in modes {
        run_mode(&rig, mode);
        if let Some(capture) = rig.driver.active_capture() {
            let cancel = ControllerEvent::Cancel { capture };
            rig.driver.dispatch(cancel).unwrap();
        }
        rig.mocks.clock.advance(301);
    }
    assert_eq!(rig.mocks.capturer.capture_calls(), 4);
    assert_eq!(
        *stopped.lock().unwrap(),
        [("stop", 0), ("stop", 1), ("stop", 2), ("stop", 3)]
    );
}

#[test]
fn a_text_capture_opens_the_area_overlay_of_every_monitor_for_text() {
    let rig = Rig::new();
    run_mode(&rig, CaptureMode::Text);
    assert_eq!(
        rig.mocks.ui.calls(),
        [UiCall::PresentOverlays {
            capture: FIRST,
            intent: CaptureIntent::Text,
            frames: rig.mocks.frames.metas(FIRST).unwrap(),
            windows: Vec::new(),
            layout: two_monitors()
        }]
    );
    assert_eq!(rig.mocks.frames.metas(FIRST).unwrap().len(), 2);
    assert_eq!(rig.mocks.direct.delivered(), []);
}

#[test]
fn overlays_receive_the_windows_of_other_apps() {
    for mode in [CaptureMode::Area, CaptureMode::Text] {
        let rig = Rig::new();
        let list = vec![
            window(7, 412, 1.0),
            window(8, OWN_PID, 0.0),
            window(9, 413, 5.0),
        ];
        rig.mocks.capturer.set_windows(WindowScript::List(list));
        run_mode(&rig, mode);
        let targets = vec![
            WindowTarget {
                id: 7,
                monitor: MonitorId(1),
                rect: px(2, 0, 4, 2),
            },
            WindowTarget {
                id: 9,
                monitor: MonitorId(2),
                rect: px(1, 0, 2, 1),
            },
        ];
        assert_eq!(overlay_request(&rig), Some((2, targets)), "{mode:?}");
        assert_eq!(rig.mocks.capturer.window_calls(), 1);
    }
}

#[test]
fn panicking_window_list_opens_overlay_without_windows() {
    let denied = WindowScript::Err(CaptureError::PermissionDenied);
    for script in [WindowScript::Panic, denied] {
        let rig = Rig::new();
        rig.mocks.capturer.set_windows(script);
        let ((), trace) = common::capture_trace(|| run_mode(&rig, CaptureMode::Area));
        assert_eq!(overlay_request(&rig), Some((2, Vec::new())));
        assert_eq!(rig.toast_keys(), []);
        assert!(trace.text.contains("window_list_failed"), "{}", trace.text);
        rig.paint(FIRST, 1);
        assert_eq!(rig.driver.active_capture(), Some(FIRST));
    }
}

#[test]
fn windows_are_listed_while_the_frames_are_captured() {
    let rig = Rig::new();
    let gate = rig.mocks.capturer.block_next();
    let worker = {
        let driver = Arc::clone(&rig.driver);
        std::thread::spawn(move || driver.dispatch(AREA_TRIGGER))
    };
    gate.wait_entered();
    let deadline = std::time::Instant::now() + HOOK_TIMEOUT;
    while rig.mocks.capturer.window_calls() == 0 && std::time::Instant::now() < deadline {
        std::thread::yield_now();
    }
    let listed = rig.mocks.capturer.window_calls();
    gate.release();
    assert_eq!(worker.join().unwrap(), Ok(()));
    assert_eq!(listed, 1);
}

#[test]
fn the_overlay_at_the_cursor_is_prepared_while_the_frames_are_captured() {
    let rig = Rig::new();
    rig.mocks.ui.set_cursor_monitor(Some(MonitorId(2)));
    let gate = rig.mocks.capturer.block_next();
    let worker = {
        let driver = Arc::clone(&rig.driver);
        std::thread::spawn(move || driver.dispatch(AREA_TRIGGER))
    };
    gate.wait_entered();
    let deadline = std::time::Instant::now() + HOOK_TIMEOUT;
    while rig.count(UiMethod::PrepareCursorOverlay) == 0 && std::time::Instant::now() < deadline {
        std::thread::yield_now();
    }
    let prepared = rig.count(UiMethod::PrepareCursorOverlay);
    gate.release();
    assert_eq!(worker.join().unwrap(), Ok(()));
    assert_eq!(prepared, 1);
}

#[test]
fn a_capture_goes_on_when_the_overlay_at_the_cursor_cannot_be_prepared() {
    for panics in [false, true] {
        let rig = Rig::new();
        rig.mocks.ui.set_cursor_monitor(Some(MonitorId(2)));
        rig.mocks.ui.set_fail(UiMethod::PrepareCursorOverlay, true);
        if panics {
            rig.mocks.ui.set_hook(
                UiMethod::PrepareCursorOverlay,
                Arc::new(|| panic!("prepare the overlay")),
            );
        }
        let ((), trace) = common::capture_trace(|| rig.trigger());
        assert!(
            trace.text.contains("prepare_overlay_failed"),
            "{}",
            trace.text
        );
        assert_eq!(rig.count(UiMethod::PresentOverlays), 1);
        assert_eq!(rig.toast_keys(), []);
        assert_eq!(rig.driver.active_capture(), Some(FIRST));
    }
}

#[test]
fn a_capture_runs_from_the_trigger_until_the_overlays_close() {
    let rig = Rig::new();
    assert!(!rig.driver.is_capturing());
    let gate = rig.mocks.capturer.block_next();
    let worker = {
        let driver = Arc::clone(&rig.driver);
        std::thread::spawn(move || driver.dispatch(AREA_TRIGGER))
    };
    gate.wait_entered();
    let before_the_overlays = rig.driver.is_capturing();
    gate.release();
    assert_eq!(worker.join().unwrap(), Ok(()));
    assert!(before_the_overlays);
    assert!(rig.driver.is_capturing());
    rig.driver
        .dispatch(ControllerEvent::Cancel { capture: FIRST })
        .unwrap();
    assert!(!rig.driver.is_capturing());
}

#[test]
fn the_window_list_has_its_own_span() {
    let rig = Rig::new();
    let ((), trace) = common::capture_trace(|| {
        run_mode(&rig, CaptureMode::Area);
        rig.driver
            .dispatch(ControllerEvent::Cancel { capture: FIRST })
            .unwrap();
        rig.mocks.clock.advance(301);
        run_mode(&rig, CaptureMode::Full);
    });
    assert_eq!(trace.count(SPAN_WINDOW_LIST), 1);
    assert_eq!(trace.count(SPAN_CAPTURE), 2);
    let closed = trace
        .text
        .lines()
        .any(|line| line.contains(SPAN_WINDOW_LIST) && line.contains("close"));
    assert!(closed, "{}", trace.text);
}

#[test]
fn single_monitor_budget_ignores_other_monitors() {
    let layout = layout_of(vec![
        monitor(1, 0.0, 20_000.0, 12_000.0, 1.0),
        monitor(2, 20_000.0, 5.0, 3.0, 1.0),
    ]);
    let rig = Rig::with_layout(layout);
    rig.mocks.ui.set_cursor_monitor(Some(MonitorId(2)));
    run_mode(&rig, CaptureMode::Full);
    assert_eq!(rig.mocks.direct.delivered().len(), 1);
    assert_eq!(rig.toast_keys(), []);

    rig.trigger_after_debounce();
    assert_eq!(rig.toast_keys(), [ToastKey::TooLarge]);

    rig.mocks.ui.set_cursor_monitor(Some(MonitorId(1)));
    rig.mocks.clock.advance(301);
    run_mode(&rig, CaptureMode::Full);
    assert_eq!(rig.toast_keys(), [ToastKey::TooLarge, ToastKey::TooLarge]);
    assert_eq!(rig.mocks.capturer.capture_calls(), 1);
}

#[test]
fn direct_modes_stop_at_the_gates_before_any_capture() {
    for mode in [CaptureMode::Full, CaptureMode::Recapture] {
        let denied = Rig::new();
        denied
            .mocks
            .permission
            .set_screen_recording(PermissionState::NotGranted);
        run_mode(&denied, mode);
        assert_eq!(denied.mocks.ui.methods(), [UiMethod::OpenOnboarding]);
        assert_eq!(denied.mocks.capturer.capture_calls(), 0);

        let locked = Rig::new();
        locked.mocks.system.set_session(SessionState::Locked);
        run_mode(&locked, mode);
        assert_eq!(locked.mocks.capturer.capture_calls(), 0);

        let open = Rig::new();
        open.open_overlay();
        open.mocks.clock.advance(1_000);
        run_mode(&open, mode);
        assert_eq!(open.mocks.capturer.capture_calls(), 1);
        assert_eq!(open.driver.active_capture(), Some(FIRST));
    }
}

#[test]
fn a_failing_single_capture_ends_idle_with_a_toast() {
    let failed = CaptureScript::Err(CaptureError::MonitorGone { monitor: 1 });
    for script in [failed, CaptureScript::Panic] {
        let rig = Rig::new();
        rig.mocks.capturer.push_script(script);
        run_mode(&rig, CaptureMode::Full);
        assert_eq!(rig.toast_keys(), [ToastKey::CaptureFailed]);
        assert_eq!(rig.mocks.direct.delivered(), []);
        assert_eq!(rig.mocks.frames.len(), 0);

        rig.mocks.clock.advance(301);
        run_mode(&rig, CaptureMode::Full);
        assert_eq!(rig.mocks.direct.delivered().len(), 1);
    }
    let empty = Rig::with_layout(MonitorLayout::empty());
    let none = Err(CaptureError::NoMonitors);
    empty.mocks.capturer.set_layout(none);
    run_mode(&empty, CaptureMode::Full);
    assert_eq!(empty.toast_keys(), [ToastKey::CaptureFailed]);
}

#[test]
fn a_direct_capture_after_the_watchdog_is_not_delivered() {
    let rig = Rig::new();
    let gate = rig.mocks.capturer.block_next();
    let worker = {
        let driver = Arc::clone(&rig.driver);
        std::thread::spawn(move || {
            driver.dispatch(ControllerEvent::Trigger {
                mode: CaptureMode::Full,
            })
        })
    };
    gate.wait_entered();
    let watchdog = rig.fire_timeout().unwrap();
    rig.driver.dispatch(watchdog).unwrap();
    gate.release();
    assert_eq!(worker.join().unwrap(), Ok(()));
    assert_eq!(rig.toast_keys(), [ToastKey::CaptureFailed]);
    assert_eq!(rig.mocks.direct.delivered(), []);
    assert_eq!(rig.mocks.frames.len(), 0);
}

#[test]
fn the_card_leaves_the_screen_before_a_direct_capture() {
    let direct = DirectRig::new(two_monitors(), true);
    let mocks = &direct.rig.mocks;
    mocks.ui.set_quick_card_visible(true);
    let calls = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&calls);
    let capturer = Arc::clone(&mocks.capturer);
    mocks.ui.set_hook(
        UiMethod::HideQuickCard,
        Arc::new(move || record.lock().unwrap().push(capturer.capture_calls())),
    );
    run_mode(&direct.rig, CaptureMode::Full);
    assert_eq!(*calls.lock().unwrap(), [0]);
    assert_eq!(mocks.capturer.capture_calls(), 1);
    assert_eq!(
        mocks.ui.methods(),
        [
            UiMethod::HideQuickCard,
            UiMethod::ShowQuickCard,
            UiMethod::RefreshTray
        ]
    );
}

#[test]
fn a_direct_hotkey_capture_closes_its_span_without_a_paint_time() {
    let rig = Rig::new();
    let ((), trace) = common::capture_trace(|| {
        let press = rig.driver.hotkey_pressed();
        assert_eq!(rig.driver.dispatch_hotkey(press, CaptureMode::Full), Ok(()));
        rig.trigger_after_debounce();
    });
    let closed = trace
        .text
        .lines()
        .position(|line| line.contains("hotkey{capture=1}: ") && line.contains("close"));
    let presented = trace
        .text
        .lines()
        .position(|line| line.contains(SPAN_OVERLAY_SHOW));
    assert_eq!(rig.mocks.direct.delivered().len(), 1);
    assert!(closed.is_some() && closed < presented, "{}", trace.text);
    assert_eq!(painted_times(&trace), [] as [&str; 0]);
}

#[test]
fn a_remembered_area_survives_a_reload_and_a_failed_write_keeps_the_old_one() {
    let direct = DirectRig::new(two_monitors(), true);
    let PostCaptureMocks { fs, state, .. } = &direct.post;
    let service = direct.post.service();
    let first = area_on(2, (5, 3), px(1, 1, 3, 2));
    service.remember_area(first.clone());
    let path = Path::new("/data/state.json");
    let (reloaded, _) =
        AppStateStore::load(path.to_owned(), fs.clone(), direct.rig.mocks.clock.clone()).unwrap();
    assert_eq!(reloaded.snapshot().last_area, Some(first.clone()));

    fs.fail(FsOp::WriteAtomic, path, FsError::NoSpace);
    let second = area_on(2, (5, 3), px(0, 0, 5, 3));
    let ((), trace) = common::capture_trace(|| service.remember_area(second));
    assert_eq!(state.snapshot().last_area, Some(first));
    assert!(
        trace.text.contains("last_area_store_failed"),
        "{}",
        trace.text
    );
    assert!(!trace.text.contains("SENTINEL"), "{}", trace.text);
    assert_eq!(direct.rig.toast_keys(), []);
}

#[test]
fn full_and_unfinished_area_captures_keep_the_stored_area() {
    let direct = DirectRig::new(two_monitors(), true);
    let stored = Some(area_on(2, (5, 3), px(1, 1, 3, 2)));
    direct
        .post
        .state
        .update(|state| state.last_area = stored.clone())
        .unwrap();
    run_mode(&direct.rig, CaptureMode::Full);
    direct.rig.mocks.clock.advance(301);
    run_mode(&direct.rig, CaptureMode::Area);
    assert_eq!(direct.rig.count(UiMethod::PresentOverlays), 1);
    assert_eq!(direct.post.state.snapshot().last_area, stored);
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
    let pixels = Arc::new(shot.pixels().unwrap().into_owned());
    let tile = PhysRect {
        x: 0,
        y: 0,
        width: shot.width,
        height: shot.height,
    };
    let request = OcrRequest {
        pixels: &pixels,
        stride: shot.width * 4,
        tile,
        languages: &languages,
        word_seams: &[],
    };
    assert_eq!(
        engine.recognize(&request, &|| false),
        Ok(OcrOutput::default())
    );
    let requests = ocr.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!((tile.width, tile.height), (2, 2));
    assert_eq!(requests[0].tile, tile);
    assert!(Arc::ptr_eq(&requests[0].pixels, &pixels));

    let paste = MockPasteInjector::new(true);
    let injector: &dyn PasteInjector = &paste;
    assert_eq!(injector.paste(&finder(), PasteMode::Normal), Ok(()));
    assert_eq!(paste.pastes(), [(412, PasteMode::Normal)]);
}

const READ_LIMIT_MS: u64 = 13_000;
const FINISH_ACTIONS: [FinishAction; 5] = [
    FinishAction::Done,
    FinishAction::Copy,
    FinishAction::Save,
    FinishAction::Pin,
    FinishAction::Ocr,
];

#[allow(clippy::expect_used)]
fn elsewhere<T: Send + 'static>(
    driver: &Arc<CaptureDriver>,
    ask: impl FnOnce(&CaptureDriver) -> T + Send + 'static,
) -> T {
    let (tx, rx) = mpsc::channel();
    let driver = Arc::clone(driver);
    std::thread::spawn(move || tx.send(ask(&driver)));
    rx.recv_timeout(HOOK_TIMEOUT)
        .expect("controller lock is held while an effect runs")
}

#[allow(clippy::unwrap_used)]
impl Rig {
    fn reading() -> (Self, ReadGuard) {
        let rig = Self::new();
        rig.open_overlay();
        let guard = rig.driver.begin_reading(FIRST, READ_LIMIT_MS);
        (rig, guard.unwrap().unwrap())
    }

    fn with_idle_count() -> (Self, Arc<AtomicUsize>) {
        let mut rig = Self::new();
        let idles = Arc::new(AtomicUsize::new(0));
        let told = Arc::clone(&idles);
        rig.driver = Arc::new_cyclic(|driver: &Weak<CaptureDriver>| {
            let driver = Weak::clone(driver);
            let on_idle = Arc::new(move || {
                let driver = driver.upgrade().unwrap();
                assert!(!elsewhere(&driver, CaptureDriver::is_busy));
                told.fetch_add(1, Ordering::SeqCst);
            });
            let deps = DriverDeps {
                on_idle,
                ..rig.mocks.deps(menu_bar_enricher())
            };
            let cell = LayoutCell::new(two_monitors());
            CaptureDriver::new(deps, ControllerConfig::default(), cell)
        });
        (rig, idles)
    }
}

#[test]
fn a_read_is_armed_before_the_overlays_show_it() {
    let rig = Rig::new();
    rig.open_overlay();
    let armed = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&armed);
    let scheduler = Arc::clone(&rig.mocks.scheduler);
    rig.mocks.ui.set_hook(
        UiMethod::OverlaysReading,
        Arc::new(move || record.lock().unwrap().extend(scheduler.scheduled().pop())),
    );
    let guard = rig.driver.begin_reading(FIRST, READ_LIMIT_MS).unwrap();
    assert!(guard.is_some());
    assert_eq!(
        *armed.lock().unwrap(),
        [(
            READ_LIMIT_MS,
            ScheduledEvent::ReadTimeout { capture: FIRST }
        )]
    );
    assert_eq!(
        rig.mocks.ui.calls().last(),
        Some(&UiCall::OverlaysReading { capture: FIRST })
    );
    assert_eq!(rig.mocks.frames.len(), 0);
    assert_eq!(rig.driver.active_capture(), Some(FIRST));
    assert_eq!(rig.driver.selectable_capture(), None);
    assert_eq!(rig.driver.read_state(FIRST), ReadState::Reading);
}

#[test]
fn a_read_started_before_the_second_page_painted_keeps_its_frame_until_the_end() {
    let rig = Rig::new();
    rig.trigger();
    rig.paint(FIRST, 1);
    assert_eq!(rig.driver.selectable_capture(), Some(FIRST));
    let guard = rig.driver.begin_reading(FIRST, READ_LIMIT_MS).unwrap();
    let kept = rig.mocks.frames.metas(FIRST).unwrap();
    assert!(kept.iter().any(|frame| frame.monitor == MonitorId(2)));
    rig.paint(FIRST, 2);
    assert_eq!(rig.count(UiMethod::RevealOverlay), 1);
    assert_eq!(guard.unwrap().finish(), Ok(true));
    assert_eq!(rig.mocks.frames.len(), 0);
}

#[test]
fn a_refused_read_gets_no_guard_and_leaves_the_running_read_alone() {
    let idle = Rig::new();
    assert!(
        idle.driver
            .begin_reading(FIRST, READ_LIMIT_MS)
            .unwrap()
            .is_none()
    );
    let (rig, guard) = Rig::reading();
    assert!(
        rig.driver
            .begin_reading(FIRST, READ_LIMIT_MS)
            .unwrap()
            .is_none()
    );
    assert_eq!(rig.driver.read_state(FIRST), ReadState::Reading);
    assert_eq!(guard.finish(), Ok(true));
}

#[test]
fn finish_tells_whether_this_call_closed_the_capture() {
    for action in FINISH_ACTIONS {
        let reads = action == FinishAction::Ocr;
        let (reading, _guard) = Rig::reading();
        assert_eq!(
            reading.driver.finish(FIRST, action),
            Ok(reads),
            "{action:?}"
        );
        assert_eq!(reading.count(UiMethod::CloseOverlays), usize::from(reads));

        let active = Rig::new();
        active.open_overlay();
        let answers = [(); 2].map(|()| active.driver.finish(FIRST, action));
        assert_eq!(answers, [Ok(!reads), Ok(false)], "{action:?}");
        assert_eq!(active.count(UiMethod::CloseOverlays), usize::from(!reads));
    }
}

#[test]
fn a_read_over_its_limit_closes_once_and_its_late_end_does_nothing() {
    let (rig, guard) = Rig::reading();
    let timeout = std::iter::from_fn(|| rig.fire_timeout())
        .find(|event| matches!(event, ControllerEvent::ReadTimeout { .. }))
        .unwrap();
    rig.driver.dispatch(timeout).unwrap();
    assert_eq!(rig.driver.read_state(FIRST), ReadState::TimedOut);
    assert_eq!(guard.finish(), Ok(false));
    drop(guard);
    assert_eq!(rig.toast_keys(), [ToastKey::OcrTimeout]);
    assert_eq!(rig.count(UiMethod::CloseOverlays), 1);
    assert_eq!(rig.driver.active_capture(), None);
}

#[test]
fn a_read_cannot_outlive_its_guard() {
    type Leave = fn(ReadGuard);
    let panicking: Leave = |guard| {
        let joined = std::thread::spawn(move || {
            let _guard = guard;
            panic!("reader");
        })
        .join();
        assert!(joined.is_err());
    };
    let finished: Leave = |guard| assert_eq!(guard.finish(), Ok(true));
    for (name, leave, toasts) in [
        ("dropped", drop as Leave, vec![ToastKey::OcrFailed]),
        ("panicked", panicking, vec![ToastKey::OcrFailed]),
        ("finished", finished, vec![]),
    ] {
        let (rig, guard) = Rig::reading();
        leave(guard);
        assert_eq!(rig.driver.active_capture(), None, "{name}");
        assert_eq!(rig.count(UiMethod::CloseOverlays), 1, "{name}");
        assert_eq!(rig.toast_keys(), toasts, "{name}");
    }
}

#[test]
fn a_cancelled_read_shows_nothing() {
    let (rig, guard) = Rig::reading();
    rig.driver
        .dispatch(ControllerEvent::Cancel { capture: FIRST })
        .unwrap();
    assert_eq!(rig.driver.read_state(FIRST), ReadState::Ended);
    drop(guard);
    assert_eq!(rig.toast_keys(), []);
    assert_eq!(rig.count(UiMethod::CloseOverlays), 1);
}

#[test]
fn the_driver_is_busy_until_the_overlays_are_closed_and_tells_it_once() {
    for mode in [CaptureMode::Area, CaptureMode::Text] {
        let (rig, idles) = Rig::with_idle_count();
        assert!(!rig.driver.is_busy());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (record, told) = (Arc::clone(&seen), Arc::clone(&idles));
        let driver = Arc::clone(&rig.driver);
        rig.mocks.ui.set_hook(
            UiMethod::CloseOverlays,
            Arc::new(move || {
                let late = ControllerEvent::PaintTimeout { capture: FIRST };
                elsewhere(&driver, move |driver| driver.dispatch(late)).unwrap();
                let busy = elsewhere(&driver, CaptureDriver::is_busy);
                record
                    .lock()
                    .unwrap()
                    .push((busy, told.load(Ordering::SeqCst)));
            }),
        );
        run_mode(&rig, mode);
        rig.paint(FIRST, 1);
        rig.paint(FIRST, 2);
        assert!(rig.driver.is_busy(), "{mode:?}");
        if mode == CaptureMode::Text {
            let guard = rig.driver.begin_reading(FIRST, READ_LIMIT_MS).unwrap();
            assert!(rig.driver.is_busy());
            assert_eq!(idles.load(Ordering::SeqCst), 0);
            assert_eq!(guard.unwrap().finish(), Ok(true));
        } else {
            assert_eq!(rig.driver.finish(FIRST, FinishAction::Done), Ok(true));
        }
        assert_eq!(*seen.lock().unwrap(), [(true, 0)], "{mode:?}");
        assert!(!rig.driver.is_busy(), "{mode:?}");
        while let Some(stale) = rig.fire_timeout() {
            rig.driver.dispatch(stale).unwrap();
        }
        assert_eq!(idles.load(Ordering::SeqCst), 1, "{mode:?}");
    }
}

#[test]
fn a_direct_delivery_keeps_the_driver_busy_and_closed_for_an_install() {
    for mode in [CaptureMode::Full, CaptureMode::Recapture] {
        let (rig, idles) = Rig::with_idle_count();
        let stored = area_on(2, (5, 3), px(1, 1, 3, 2));
        rig.mocks.last_area.set(Some(stored));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (record, told) = (Arc::clone(&seen), Arc::clone(&idles));
        let driver = Arc::clone(&rig.driver);
        rig.mocks.direct.set_hook(Arc::new(move || {
            record.lock().unwrap().push((
                driver.active_capture(),
                driver.is_busy(),
                driver.close_for_install().is_none(),
                told.load(Ordering::SeqCst),
            ));
        }));
        run_mode(&rig, mode);
        assert_eq!(*seen.lock().unwrap(), [(None, true, true, 0)], "{mode:?}");
        assert!(!rig.driver.is_busy(), "{mode:?}");
        assert_eq!(idles.load(Ordering::SeqCst), 1, "{mode:?}");
    }
}

#[test]
fn a_capture_that_fails_to_start_also_ends_idle() {
    let (rig, idles) = Rig::with_idle_count();
    rig.mocks
        .capturer
        .push_script(CaptureScript::Err(CaptureError::NoMonitors));
    rig.trigger();
    assert!(!rig.driver.is_busy());
    assert_eq!(idles.load(Ordering::SeqCst), 1);
}

#[test]
fn captures_stay_closed_only_while_an_install_guard_lives() {
    type Leave = fn(InstallGuard);
    let panicking: Leave = |guard| {
        let joined = std::thread::spawn(move || {
            let _guard = guard;
            panic!("install");
        })
        .join();
        assert!(joined.is_err());
    };
    for leave in [drop as Leave, panicking] {
        let rig = Rig::new();
        let guard = rig.driver.close_for_install().unwrap();
        rig.trigger();
        assert_eq!(rig.mocks.capturer.capture_calls(), 0);
        assert!(!rig.driver.is_busy());
        leave(guard);
        rig.trigger();
        assert_eq!(rig.mocks.capturer.capture_calls(), 1);
        assert!(rig.driver.close_for_install().is_none());
    }
    let (reading, _guard) = Rig::reading();
    assert!(reading.driver.close_for_install().is_none());
}

#[test]
fn one_of_two_install_guards_keeps_captures_closed() {
    let rig = Rig::new();
    let first = rig.driver.close_for_install();
    let second = rig.driver.close_for_install();
    drop(first);
    rig.trigger();
    assert_eq!(rig.mocks.capturer.capture_calls(), 0);
    drop(second);
}

#[test]
fn an_install_and_a_trigger_never_both_win() {
    let rig = Rig::new();
    let stop = Arc::new(AtomicBool::new(false));
    let worker = {
        let (driver, clock) = (Arc::clone(&rig.driver), Arc::clone(&rig.mocks.clock));
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                clock.advance(301);
                driver.dispatch(AREA_TRIGGER).unwrap();
                if let Some(capture) = driver.active_capture() {
                    driver
                        .dispatch(ControllerEvent::Cancel { capture })
                        .unwrap();
                }
            }
        })
    };
    let (mut installs, mut refusals) = (0, 0);
    let mut overlapped = false;
    while !overlapped && (installs < 300_000 || refusals < 1_000) {
        match rig.driver.close_for_install() {
            Some(guard) => {
                overlapped = rig.driver.is_busy();
                drop(guard);
                installs += 1;
            }
            None => refusals += 1,
        }
    }
    stop.store(true, Ordering::SeqCst);
    worker.join().unwrap();
    assert!(!overlapped, "a capture runs although an install has begun");
}
