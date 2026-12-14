#![cfg(feature = "test-harness")]

#[path = "app_state/history.rs"]
mod history;
#[path = "app_state/shelf.rs"]
mod shelf;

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
    CaptureIntent, CaptureMode, ControllerEvent, FinishAction, OverlayMode, ToastKey,
};
use glintshot_core::capture::export::{FinishMeta, FinishSource};
use glintshot_core::capture::mock::{MockCapturer, layout_of, monitor};
use glintshot_core::capture::{CaptureError, CaptureId};
use glintshot_core::clipboard::mock::{MockClipboard, MockClipboardEvents, MockPasteInjector};
use glintshot_core::clock::{LocalDateTime, MockClock};
use glintshot_core::drag_out::mock::MockDragSource;
use glintshot_core::drag_out::{CardTimer, DragEnd};
use glintshot_core::fs_port::FsError;
use glintshot_core::fs_port::mock::{FsOp, MockFs};
use glintshot_core::geometry::{LogicalPoint, MonitorId, PhysRect};
use glintshot_core::history::mock::MockHistorySink;
use glintshot_core::i18n::Locale;
use glintshot_core::ocr::OcrOutput;
use glintshot_core::ocr::mock::MockOcr;
use glintshot_core::post_capture::mock::MockSavedSink;
use glintshot_core::settings::Platform;
use glintshot_core::shortcut::ShortcutId;
use glintshot_core::shortcut::mock::MockRegistrar;
use glintshot_core::shots::{ShotId, ShotSource};
use glintshot_core::system::PermissionState;
use glintshot_core::system::mock::{
    MockAppInfo, MockAutostart, MockOpener, MockPermissions, MockSound, MockSystemEvents,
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
            clipboard_events: Arc::new(MockClipboardEvents::new(Some(1_000))),
            paste: Arc::new(MockPasteInjector::new(true)),
            permissions: Arc::new(MockPermissions::new(PermissionState::Granted)),
            app_info: Arc::new(MockAppInfo::new(1)),
            system_events: Arc::new(MockSystemEvents::default()),
            sound: Arc::new(MockSound::default()),
            clock: Arc::new(MockClock::new(0, 1_800_000_000_000, LOCAL)),
            fs: Arc::new(StdFs),
            ocr: Arc::new(MockOcr::new(Vec::new(), Ok(OcrOutput::default()))),
            opener: Arc::new(MockOpener::default()),
        },
        runner: inline_runner(),
        ui,
        saved: Arc::new(MockSavedSink::default()),
        history: Arc::new(MockHistorySink::default()),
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
    assemble_state(parts).unwrap();
    assert_eq!(fs.count(FsOp::ListFiles), 0);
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
    Overlay(OverlayMode, CaptureIntent),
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
            UiCall::PresentOverlays { mode, intent, .. } => Some(Outcome::Overlay(mode, intent)),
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
        (
            "capture-area",
            Outcome::Overlay(OverlayMode::Area, CaptureIntent::Capture),
        ),
        (
            "capture-window",
            Outcome::Overlay(OverlayMode::Window, CaptureIntent::Capture),
        ),
        (
            "capture-text",
            Outcome::Overlay(OverlayMode::Area, CaptureIntent::Text),
        ),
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
        (
            ShortcutId::CaptureArea,
            Outcome::Overlay(OverlayMode::Area, CaptureIntent::Capture),
        ),
        (
            ShortcutId::CaptureText,
            Outcome::Overlay(OverlayMode::Area, CaptureIntent::Text),
        ),
        (
            ShortcutId::CaptureWindow,
            Outcome::Overlay(OverlayMode::Window, CaptureIntent::Capture),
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

#[cfg(unix)]
mod drag_folder {
    use std::collections::BTreeMap;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    use glintshot_core::drag_out::DragOutError;

    use super::*;

    const OWN_NAME: &str = "Glintshot 2026-12-11 09.30.00.png";

    #[allow(clippy::unwrap_used)]
    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[allow(clippy::unwrap_used)]
    fn foreign_folder(path: &Path) {
        fs::create_dir_all(path).unwrap();
        for name in ["holiday.png", OWN_NAME] {
            fs::write(path.join(name), name).unwrap();
        }
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[allow(clippy::unwrap_used)]
    fn contents(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        files_in(folder)
            .into_iter()
            .map(|file| (file.clone(), fs::read(file).unwrap()))
            .collect()
    }

    #[allow(clippy::unwrap_used)]
    fn exit(state: AppState) {
        let app = build_app(mock_builder(), Some(TestDeps { state }))
            .build(mock_context(noop_assets()))
            .unwrap();
        on_exit(app.handle());
    }

    #[test]
    fn a_linked_drag_folder_is_neither_swept_nor_written_to() {
        let dir = tempfile::tempdir().unwrap();
        let foreign = dir.path().join("foreign");
        foreign_folder(&foreign);
        let before = contents(&foreign);
        let parts = parts(dir.path(), Arc::new(MockUi::new()), None);
        fs::create_dir_all(&parts.paths.data).unwrap();
        symlink(&foreign, &parts.paths.drag).unwrap();

        let state = assemble_state(parts).unwrap();
        assert_eq!(contents(&foreign), before);

        let shot = card_shot(&state);
        let card = Arc::clone(&state.post) as Arc<dyn CardTimer>;
        let at = LogicalPoint { x: 10.0, y: 10.0 };
        assert_eq!(
            state.drag.start(shot, at, card),
            Err(DragOutError::Folder(FsError::NotADirectory))
        );
        assert_eq!(contents(&foreign), before);
        assert_eq!(mode(&foreign), 0o755);

        exit(state);
        assert_eq!(contents(&foreign), before);
        assert_eq!(mode(&foreign), 0o755);
    }

    #[test]
    fn the_sweeps_remove_regular_files_and_leave_links_and_subfolders() {
        let dir = tempfile::tempdir().unwrap();
        let foreign = dir.path().join("foreign");
        foreign_folder(&foreign);
        let parts = parts(dir.path(), Arc::new(MockUi::new()), None);
        let folder = parts.paths.drag.clone();
        let subfolder = folder.join("Glintshot 2026-12-11 09.30.01.png");
        foreign_folder(&subfolder);
        symlink(
            foreign.join("holiday.png"),
            folder.join("Glintshot 2026-12-11 09.30.02.png"),
        )
        .unwrap();
        symlink(&foreign, folder.join("Glintshot 2026-12-11 09.30.03.png")).unwrap();
        let mut kept = files_in(&folder);
        kept.sort();
        let outside = [contents(&foreign), contents(&subfolder)];
        let own = [OWN_NAME, "Shot 7.png"];
        for name in own {
            fs::write(folder.join(name), b"x").unwrap();
        }
        let left = || {
            let mut left = files_in(&folder);
            left.sort();
            left
        };

        let state = assemble_state(parts).unwrap();
        assert_eq!(left(), kept);
        for name in own {
            fs::write(folder.join(name), b"x").unwrap();
        }
        exit(state);
        assert_eq!(left(), kept);
        assert_eq!([contents(&foreign), contents(&subfolder)], outside);
    }

    #[test]
    fn linked_data_and_recents_folders_are_used_like_real_ones() {
        let dir = tempfile::tempdir().unwrap();
        let (data, recents) = (dir.path().join("disk"), dir.path().join("recent images"));
        for folder in [&data, &recents] {
            fs::create_dir(folder).unwrap();
        }
        let parts = parts(dir.path(), Arc::new(MockUi::new()), None);
        symlink(&data, &parts.paths.data).unwrap();
        symlink(&recents, &parts.paths.recents).unwrap();

        let state = assemble_state(parts).unwrap();
        let shot = card_shot(&state);
        assert_eq!(files_in(&recents).len(), 1);
        assert!(data.join("state.json").is_file());
        drag(&state, shot);
        assert_eq!(files_in(&data.join("drag")).len(), 1);
        assert_eq!([&data, &recents].map(|folder| mode(folder)), [0o700; 2]);
        exit(state);
        assert_eq!(files_in(&data.join("drag")), [] as [PathBuf; 0]);
        assert_eq!(files_in(&recents).len(), 1);
    }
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
