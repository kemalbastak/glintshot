#![cfg(feature = "test-harness")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use glintshot_app::app_state::{AppState, StateParts, assemble_state};
use glintshot_app::hotkeys::shortcut_pressed;
use glintshot_app::paths::AppPaths;
use glintshot_app::scheduler::deliver;
use glintshot_app::setup::{on_exit, show_settings_reset};
use glintshot_app::{TestDeps, build_app, tray};
use glintshot_core::app_state::LastArea;
use glintshot_core::capture::controller::{
    CaptureMode, ControllerEvent, FinishAction, OverlayMode, ToastKey,
};
use glintshot_core::capture::export::{FinishMeta, FinishSource};
use glintshot_core::capture::mock::{MockCapturer, layout_of, monitor};
use glintshot_core::capture::{CaptureError, CaptureId};
use glintshot_core::clipboard::mock::MockClipboard;
use glintshot_core::clock::{LocalDateTime, MockClock};
use glintshot_core::drag_out::mock::MockDragSource;
use glintshot_core::drag_out::{CardTimer, DragEnd};
use glintshot_core::fs_port::FsError;
use glintshot_core::fs_port::mock::{FsOp, MockFs};
use glintshot_core::geometry::{LogicalPoint, MonitorId, PhysRect};
use glintshot_core::i18n::Locale;
use glintshot_core::post_capture::mock::MockSavedSink;
use glintshot_core::settings::Platform;
use glintshot_core::shortcut::ShortcutId;
use glintshot_core::shortcut::mock::MockRegistrar;
use glintshot_core::shots::{ShotId, ShotSource};
use glintshot_core::system::PermissionState;
use glintshot_core::system::mock::{
    MockAppInfo, MockAutostart, MockPermissions, MockSound, MockSystemEvents,
};
use glintshot_core::ui_port::ScheduledEvent;
use glintshot_core::ui_port::mock::{MockScheduler, MockUi, UiCall, UiMethod};
use glintshot_platform::fs::StdFs;
use glintshot_platform::{MainThreadRunner, PlatformServices, QueuedRunner};
use tauri::menu::MenuId;
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::{AppHandle, Manager};

const LOCAL: LocalDateTime = LocalDateTime {
    year: 2026,
    month: 12,
    day: 11,
    hour: 9,
    minute: 30,
    second: 0,
};

fn inline_runner() -> Arc<dyn MainThreadRunner> {
    Arc::new(QueuedRunner::new(
        Arc::new(|job| {
            job();
            Ok(())
        }),
        Arc::new(|| true),
    ))
}

fn parts(dir: &Path, ui: Arc<MockUi>, system_locale: Option<&str>) -> StateParts {
    let layout = layout_of(vec![monitor(1, 0.0, 1728.0, 1117.0, 2.0)]);
    StateParts {
        services: PlatformServices {
            capturer: Arc::new(MockCapturer::new(layout)),
            clipboard: Arc::new(MockClipboard::default()),
            permissions: Arc::new(MockPermissions::new(PermissionState::Granted)),
            app_info: Arc::new(MockAppInfo::new(1)),
            system_events: Arc::new(MockSystemEvents::default()),
            sound: Arc::new(MockSound::default()),
            clock: Arc::new(MockClock::new(0, 1_800_000_000_000, LOCAL)),
            fs: Arc::new(StdFs),
        },
        runner: inline_runner(),
        ui,
        saved: Arc::new(MockSavedSink::default()),
        drag: Arc::new(MockDragSource::default()),
        scheduler: Arc::new(MockScheduler::new()),
        registrar: Arc::new(MockRegistrar::new()),
        autostart: Arc::new(MockAutostart::default()),
        enrich_layout: Arc::new(|_| {}),
        paths: AppPaths::in_dirs(&dir.join("data"), &dir.join("pictures")),
        platform: Platform::MacOs,
        system_locale: system_locale.map(str::to_owned),
    }
}

#[test]
fn build_app_under_mock_builder_manages_state_without_panic() {
    let dir = tempfile::tempdir().unwrap();
    let state = assemble_state(parts(dir.path(), Arc::new(MockUi::new()), None)).unwrap();
    let app = build_app(mock_builder(), Some(TestDeps { state }))
        .build(mock_context(noop_assets()))
        .unwrap();
    let managed = app.try_state::<AppState>();
    assert!(managed.is_some());
    assert!(app.handle().menu().is_none());
}

#[test]
fn assemble_state_resolves_translator_from_system_locale() {
    let dir = tempfile::tempdir().unwrap();
    let state = assemble_state(parts(dir.path(), Arc::new(MockUi::new()), Some("tr-TR"))).unwrap();
    let translator = state.translator.read().unwrap();
    assert_eq!(translator.locale(), Locale::Tr);
    assert_eq!(translator.t("tray.captureArea"), "Alan yakala");
    assert!(!state.flags.settings_reset_pending.load(Ordering::SeqCst));
    assert!(state.paths.settings.exists());
}

#[test]
fn the_app_starts_without_monitors_and_builds_overlays_when_one_appears() {
    let dir = tempfile::tempdir().unwrap();
    let layout = layout_of(vec![monitor(1, 0.0, 1728.0, 1117.0, 2.0)]);
    let capturer = Arc::new(MockCapturer::new(layout.clone()));
    capturer.set_layout(Err(CaptureError::NoMonitors));
    let ui = Arc::new(MockUi::new());
    let mut parts = parts(dir.path(), Arc::clone(&ui), None);
    parts.services.capturer = capturer.clone();
    let state = assemble_state(parts).unwrap();
    assert!(state.driver.layout().is_empty());

    capturer.set_layout(Ok(layout.clone()));
    let diff = state.driver.refresh_monitors().unwrap();
    assert_eq!(diff.added, [MonitorId(1)]);
    assert_eq!(ui.calls(), [UiCall::RebuildOverlays { layout, diff }]);
}

#[test]
fn corrupt_settings_flag_one_time_reset_toast() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::in_dirs(&dir.path().join("data"), &dir.path().join("pictures"));
    std::fs::create_dir_all(&paths.data).unwrap();
    std::fs::write(&paths.settings, b"[not an object").unwrap();
    let ui = Arc::new(MockUi::new());
    let state = assemble_state(parts(dir.path(), Arc::clone(&ui), None)).unwrap();
    assert!(state.flags.settings_reset_pending.load(Ordering::SeqCst));

    show_settings_reset(&state);
    show_settings_reset(&state);

    let toasts: Vec<ToastKey> = ui
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            UiCall::Toast { spec, .. } => Some(spec.key),
            _ => None,
        })
        .collect();
    assert_eq!(toasts, [ToastKey::SettingsReset]);
    assert!(!state.flags.settings_reset_pending.load(Ordering::SeqCst));
}

#[test]
fn unwritable_data_files_start_in_memory_with_the_reset_toast() {
    let dir = tempfile::tempdir().unwrap();
    let ui = Arc::new(MockUi::new());
    let mut parts = parts(dir.path(), Arc::clone(&ui), None);
    let fs = Arc::new(MockFs::new());
    for file in [&parts.paths.settings, &parts.paths.state] {
        fs.fail(FsOp::WriteAtomic, file, FsError::PermissionDenied);
    }
    parts.services.fs = fs;
    let state = assemble_state(parts).unwrap();
    show_settings_reset(&state);
    let toasts: Vec<ToastKey> = ui
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            UiCall::Toast { spec, .. } => Some(spec.key),
            _ => None,
        })
        .collect();
    assert_eq!(toasts, [ToastKey::SettingsReset]);
}

#[test]
fn an_unwritable_state_file_leaves_the_recent_images_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut parts = parts(dir.path(), Arc::new(MockUi::new()), None);
    let fs = Arc::new(MockFs::new());
    fs.fail(
        FsOp::WriteAtomic,
        &parts.paths.state,
        FsError::PermissionDenied,
    );
    parts.services.fs = fs.clone();
    let drag = parts.paths.drag.clone();
    assemble_state(parts).unwrap();
    let listed: Vec<PathBuf> = fs
        .calls()
        .into_iter()
        .filter_map(|(op, path)| (op == FsOp::ListFiles).then_some(path))
        .collect();
    assert_eq!(listed, [drag]);
}

#[test]
fn a_shot_on_a_monitor_added_after_the_start_gets_its_scale() {
    let dir = tempfile::tempdir().unwrap();
    let capturer = Arc::new(MockCapturer::new(layout_of(vec![monitor(
        1, 0.0, 1728.0, 1117.0, 2.0,
    )])));
    let mut parts = parts(dir.path(), Arc::new(MockUi::new()), None);
    parts.services.capturer = capturer.clone();
    let state = assemble_state(parts).unwrap();
    capturer.set_layout(Ok(layout_of(vec![monitor(2, 0.0, 1000.0, 500.0, 3.0)])));
    state.driver.refresh_monitors().unwrap();
    let meta = FinishMeta {
        capture: CaptureId(1),
        monitor: MonitorId(2),
        width: 1,
        height: 1,
        action: FinishAction::Done,
        rect: PhysRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        },
        source: FinishSource::Area,
    };
    let shot = state.post.build_shot(&meta, vec![9; 4], None).unwrap();
    assert_eq!(shot.scale.to_bits(), 3.0_f64.to_bits());
}

#[derive(Debug, PartialEq)]
enum Outcome {
    Overlay(OverlayMode),
    Direct(ShotSource),
}

#[allow(clippy::unwrap_used)]
fn outcome_of(start: impl FnOnce(&AppHandle<MockRuntime>)) -> Option<Outcome> {
    let dir = tempfile::tempdir().unwrap();
    let ui = Arc::new(MockUi::new());
    let layout = layout_of(vec![monitor(1, 0.0, 20.0, 10.0, 2.0)]);
    let area = LastArea {
        monitor_id: MonitorId(1),
        monitor_name: "Mock 1".to_owned(),
        monitor_size: layout.monitors()[0].physical,
        rect: PhysRect {
            x: 4,
            y: 2,
            width: 12,
            height: 6,
        },
        scale: 2.0,
    };
    let mut parts = parts(dir.path(), Arc::clone(&ui), None);
    parts.services.capturer = Arc::new(MockCapturer::new(layout));
    let state = assemble_state(parts).unwrap();
    state
        .app_state
        .update(|s| s.last_area = Some(area))
        .unwrap();
    let app = build_app(mock_builder(), Some(TestDeps { state }))
        .build(mock_context(noop_assets()))
        .unwrap();
    start(app.handle());
    let state = app.state::<AppState>();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let presented = ui.calls().into_iter().find_map(|call| match call {
            UiCall::PresentOverlays { mode, .. } => Some(Outcome::Overlay(mode)),
            _ => None,
        });
        let delivered = state
            .shots
            .get(ShotId(1))
            .map(|s| Outcome::Direct(s.source));
        if let Some(outcome) = presented.or(delivered) {
            return Some(outcome);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    None
}

#[test]
fn each_tray_capture_row_starts_its_mode() {
    for (row, outcome) in [
        ("capture-area", Outcome::Overlay(OverlayMode::Area)),
        ("capture-window", Outcome::Overlay(OverlayMode::Window)),
        ("capture-full", Outcome::Direct(ShotSource::Full)),
        ("recapture-last", Outcome::Direct(ShotSource::Recapture)),
    ] {
        let seen = outcome_of(|app| tray::on_menu(app, MenuId::new(row)));
        assert_eq!(seen, Some(outcome), "{row}");
    }
}

#[test]
fn each_capture_shortcut_starts_its_mode() {
    for (id, outcome) in [
        (ShortcutId::CaptureArea, Outcome::Overlay(OverlayMode::Area)),
        (
            ShortcutId::CaptureWindow,
            Outcome::Overlay(OverlayMode::Window),
        ),
        (ShortcutId::CaptureFull, Outcome::Direct(ShotSource::Full)),
        (
            ShortcutId::RecaptureLast,
            Outcome::Direct(ShotSource::Recapture),
        ),
    ] {
        let seen = outcome_of(|app| shortcut_pressed(app, id));
        assert_eq!(seen, Some(outcome), "{id:?}");
    }
}

#[test]
fn direct_captures_use_the_stored_area_and_the_post_capture_service() {
    let dir = tempfile::tempdir().unwrap();
    let ui = Arc::new(MockUi::new());
    let layout = layout_of(vec![monitor(1, 0.0, 20.0, 10.0, 2.0)]);
    let size = layout.monitors()[0].physical;
    let mut parts = parts(dir.path(), Arc::clone(&ui), None);
    parts.services.capturer = Arc::new(MockCapturer::new(layout));
    let clock = Arc::new(MockClock::new(0, 1_800_000_000_000, LOCAL));
    parts.services.clock = clock.clone();
    let state = assemble_state(parts).unwrap();
    let area = LastArea {
        monitor_id: MonitorId(1),
        monitor_name: "Mock 1".to_owned(),
        monitor_size: size,
        rect: PhysRect {
            x: 4,
            y: 2,
            width: 12,
            height: 6,
        },
        scale: 2.0,
    };
    state
        .app_state
        .update(|s| s.last_area = Some(area.clone()))
        .unwrap();
    for mode in [CaptureMode::Full, CaptureMode::Recapture] {
        state
            .driver
            .dispatch(ControllerEvent::Trigger { mode })
            .unwrap();
        clock.advance(301);
    }
    let sizes: Vec<(u32, u32)> = state
        .recents
        .list()
        .iter()
        .map(|entry| (entry.width, entry.height))
        .collect();
    assert_eq!(sizes, [(12, 6), (40, 20)]);
    assert_eq!(ui.count(UiMethod::PresentOverlays), 0);
    assert_eq!(state.app_state.snapshot().last_area, Some(area));
}

#[allow(clippy::unwrap_used)]
fn files_in(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect()
}

#[allow(clippy::unwrap_used)]
fn card_shot(state: &AppState) -> ShotId {
    let meta = FinishMeta {
        capture: CaptureId(1),
        monitor: MonitorId(1),
        width: 2,
        height: 1,
        action: FinishAction::Done,
        rect: PhysRect {
            x: 0,
            y: 0,
            width: 2,
            height: 1,
        },
        source: FinishSource::Area,
    };
    let shot = state.post.build_shot(&meta, vec![9; 8], None).unwrap();
    assert!(state.post.run(&shot, FinishAction::Done, None).card_shown);
    shot.id
}

#[allow(clippy::unwrap_used)]
fn drag(state: &AppState, shot: ShotId) {
    let card = Arc::clone(&state.post) as Arc<dyn CardTimer>;
    let at = LogicalPoint { x: 10.0, y: 10.0 };
    state.drag.start(shot, at, card).unwrap();
}

#[test]
fn drag_files_of_an_earlier_run_are_removed_at_startup() {
    let dir = tempfile::tempdir().unwrap();
    let parts = parts(dir.path(), Arc::new(MockUi::new()), None);
    let folder = parts.paths.drag.clone();
    std::fs::create_dir_all(&folder).unwrap();
    for name in ["Glintshot.png", "Glintshot (2).png"] {
        std::fs::write(folder.join(name), b"x").unwrap();
    }
    let _state = assemble_state(parts).unwrap();
    assert_eq!(files_in(&folder), [] as [PathBuf; 0]);
}

#[test]
fn a_dropped_file_is_private_and_removed_by_its_scheduled_cleanup() {
    let dir = tempfile::tempdir().unwrap();
    let source = Arc::new(MockDragSource::default());
    let scheduler = Arc::new(MockScheduler::new());
    let state = assemble_state(StateParts {
        drag: source.clone(),
        scheduler: scheduler.clone(),
        ..parts(dir.path(), Arc::new(MockUi::new()), None)
    })
    .unwrap();
    drag(&state, card_shot(&state));
    let [file] = files_in(&state.paths.drag).try_into().unwrap();
    assert_eq!(source.begun()[0].file, file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(&state.paths.drag), 0o700);
    }
    source.end(0, DragEnd::Dropped);
    assert!(file.exists());
    let cleanup = scheduler
        .scheduled()
        .into_iter()
        .find_map(|(_, ev)| matches!(ev, ScheduledEvent::DragCleanup { .. }).then_some(ev))
        .unwrap();
    deliver(&state, cleanup);
    assert!(!file.exists());
}

#[test]
fn the_app_removes_the_file_of_an_open_drag_when_it_exits() {
    let dir = tempfile::tempdir().unwrap();
    let state = assemble_state(parts(dir.path(), Arc::new(MockUi::new()), None)).unwrap();
    drag(&state, card_shot(&state));
    let folder = state.paths.drag.clone();
    assert_eq!(files_in(&folder).len(), 1);
    let app = build_app(mock_builder(), Some(TestDeps { state }))
        .build(mock_context(noop_assets()))
        .unwrap();
    on_exit(app.handle());
    assert_eq!(files_in(&folder), [] as [PathBuf; 0]);
}

#[test]
fn scheduled_toast_expiry_closes_the_toast_window() {
    let dir = tempfile::tempdir().unwrap();
    let ui = Arc::new(MockUi::new());
    let state = assemble_state(parts(dir.path(), Arc::clone(&ui), None)).unwrap();
    let (spec, _) = state
        .toasts
        .open(ToastKey::SaveFailed, BTreeMap::new(), None);
    deliver(&state, ScheduledEvent::ToastExpire { id: spec.id });
    assert_eq!(ui.calls(), [UiCall::CloseToast { id: spec.id }]);
    assert_eq!(state.toasts.close(spec.id), None);
}
