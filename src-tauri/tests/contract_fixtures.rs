use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use glintshot_app::dto::{
    AppInfoView, AppRefView, CaptureBeginEvent, CaptureEndEvent, CaptureReadingEvent, CardStatus,
    ClipboardOverview, EditorExportActionView, EditorExportMetaView, EditorExportView,
    EditorSaveRequestedEvent, EditorSavedEvent, EditorView, FinishActionView, FinishMetaView,
    FinishOutcomeView, FinishSourceView, FrameMetaView, HistoryStateView, HistoryTextEvent,
    MonitorView, PasteResult, PermissionView, PictureReading, PinView, PinZoomView, PixelRectView,
    QuickCardHideEvent, QuickCardView, SelectionClaimedEvent, SettingsPatchView, SettingsView,
    ShelfEditResult, ShelfFileStatus, ShelfFrameView, ShelfHideEvent, ShelfItemsView, ShelfPage,
    ShelfPreview, ShelfRevealView, ShelfSectionView, ShelfShowEvent, ShelfView,
    ShortcutPressedEvent, ShowTabEvent, ToastHideEvent, ToastResultView, ToastView,
    ToolDefaultsView, ToolStateView, UpdaterView, capture_intent_name, close_reason_name,
    windows_on,
};
use glintshot_app::error::{CommandError, ErrorCode};
use glintshot_core::capture::CaptureId;
use glintshot_core::capture::controller::{CaptureIntent, CloseReason, FinishAction, ToastKey};
use glintshot_core::capture::export::{
    FinishMeta, FinishSource, MAX_FINISH_META_BYTES, parse_finish_meta,
};
use glintshot_core::capture::frame_cache::{FrameEncoding, FrameMeta};
use glintshot_core::capture::mock::monitor;
use glintshot_core::capture::window_list::WindowTarget;
use glintshot_core::clipboard::ClipboardKind;
use glintshot_core::editor::{EditorExportAction, EditorExportMeta, parse_editor_export};
use glintshot_core::geometry::{MonitorId, PhysRect, shelf_frame, shelf_range};
use glintshot_core::history::{CopyOnlyCause, HistoryState, ItemId, PasteOutcome};
use glintshot_core::i18n::Locale;
use glintshot_core::image_ops::ImageFormat;
use glintshot_core::ocr::ReadOutcome;
use glintshot_core::post_capture::EditOutcome;
use glintshot_core::sensitive::SensitiveKind;
use glintshot_core::settings::{
    ArrowStyle, ClipboardTypeKey, LanguagePref, MosaicMode, Platform, Settings, SettingsPatch,
    ShelfPosition, Shortcuts, StrokePt, Updates, encode,
};
use glintshot_core::shortcut::rules::{ALL_TOOL_KEYS, ToolKey};
use glintshot_core::shortcut::{ALL_SHORTCUTS, ShortcutId};
use glintshot_core::shots::{EditorId, ShotId};
use glintshot_core::store::{
    Counts, ItemPage, ItemPreview, ItemRow, OcrState, SectionId, UserSection,
};
use glintshot_core::system::{AppRef, AutostartError, PermissionState};
use glintshot_core::tray_model::SettingsTab;
use glintshot_core::ui_port::{ShelfFrame, ShelfOpen, ToastAction, ToastId, ToastSpec};
use glintshot_core::updater::{
    AfterInstall, CheckFailure, Offer, Origin, ReadyActivity, ReadyProblem, UpdaterState,
};
use serde::Serialize;
use serde_json::{Value, json};

const TS_ERROR_CODES: [&str; 29] = [
    "invalid-input",
    "not-found",
    "capture-inactive",
    "permission-denied",
    "capture-failed",
    "too-large",
    "display-changed",
    "clipboard-failed",
    "clipboard-busy",
    "save-failed",
    "save-folder-invalid",
    "settings-invalid",
    "autostart-failed",
    "dialog-cancelled",
    "unsupported",
    "image-invalid",
    "save-target-invalid",
    "limit-reached",
    "drag-failed",
    "shortcut-needs-modifier",
    "shortcut-duplicate",
    "shortcut-reserved",
    "shortcut-in-use",
    "tool-key-invalid",
    "tool-key-duplicate",
    "updater-busy",
    "updater-unconfigured",
    "history-failed",
    "internal",
];

fn editor_export_metas() -> Vec<EditorExportMetaView> {
    [
        (EditorExportActionView::Copy, false),
        (EditorExportActionView::Save, true),
        (EditorExportActionView::SaveAs, false),
    ]
    .into_iter()
    .map(|(action, then_close)| EditorExportMetaView {
        width: 1120,
        height: 680,
        scale: 2.0,
        revision: 12,
        action,
        then_close,
    })
    .collect()
}

fn shelf_at(position: ShelfPosition, size: f64) -> ShelfFrame {
    let display = monitor(1, 0.0, 1440.0, 900.0, 2.0);
    ShelfFrame {
        position,
        size,
        range: shelf_range(position, &display),
        rect: shelf_frame(position, size, &display),
    }
}

fn item(id: i64, kind: ClipboardKind, preview: &str) -> ItemRow {
    ItemRow {
        id: ItemId(id),
        kind,
        sensitive: None,
        tail: None,
        preview: Some(preview.to_owned()),
        title: None,
        app: Some("Notes".to_owned()),
        used_at: 1_765_500_002_000,
        pinned: false,
        truncated: false,
        reduced: false,
        width: None,
        height: None,
        chars: u32::try_from(preview.chars().count()).ok(),
        bytes: preview.len() as u64,
        file_count: None,
        plain: true,
        section: None,
    }
}

fn picture(id: i64, kind: ClipboardKind) -> ItemRow {
    ItemRow {
        preview: None,
        width: Some(1120),
        height: Some(680),
        chars: None,
        bytes: 48_213,
        plain: false,
        ..item(id, kind, "")
    }
}

fn secret(id: i64, kind: SensitiveKind, tail: &str) -> ItemRow {
    ItemRow {
        sensitive: Some(kind),
        tail: Some(tail.to_owned()),
        ..item(id, ClipboardKind::Text, "hidden text")
    }
}

fn shelf_rows() -> Vec<ItemRow> {
    let files = "/Users/me/reports/report.pdf\n/Users/me/notes.txt";
    vec![
        ItemRow {
            pinned: true,
            truncated: true,
            section: Some(SectionId(3)),
            ..item(21, ClipboardKind::Text, "A copied line")
        },
        item(20, ClipboardKind::RichText, "A bold line"),
        ItemRow {
            title: Some("Example".to_owned()),
            ..item(19, ClipboardKind::Link, "https://example.com/")
        },
        ItemRow {
            reduced: true,
            ..picture(18, ClipboardKind::Image)
        },
        ItemRow {
            app: None,
            ..picture(17, ClipboardKind::Screenshot)
        },
        ItemRow {
            file_count: Some(2),
            ..item(16, ClipboardKind::File, files)
        },
        item(15, ClipboardKind::Color, "#F2B544"),
        item(14, ClipboardKind::Code, "let x = 1;"),
        secret(13, SensitiveKind::Card, "1111"),
        secret(12, SensitiveKind::Iban, "3000"),
        secret(11, SensitiveKind::ApiKey, "x9Qz"),
        secret(10, SensitiveKind::Jwt, "w5cQ"),
        secret(9, SensitiveKind::PrivateKey, "----"),
        secret(8, SensitiveKind::Secret, "7f"),
    ]
}

fn user_sections() -> Vec<UserSection> {
    [(3, "Work"), (1, "İş notları")]
        .map(|(id, name)| UserSection {
            id: SectionId(id),
            name: name.to_owned(),
        })
        .to_vec()
}

fn shelf_views() -> Vec<ShelfView> {
    let first = ShelfOpen {
        generation: 3,
        frame: shelf_at(ShelfPosition::Bottom, 300.0),
        saving: true,
        saving_any: true,
        saving_images: true,
        mask_sensitive: true,
        page: Some(ItemPage {
            rows: shelf_rows(),
            total: 1_240,
            next: Some((1_765_500_002_000, ItemId(8))),
        }),
        sections: user_sections(),
    };
    let unmasked = ShelfOpen {
        generation: 4,
        mask_sensitive: false,
        page: Some(ItemPage {
            rows: vec![secret(13, SensitiveKind::Card, "1111")],
            total: 1,
            next: None,
        }),
        ..first.clone()
    };
    let failed = ShelfOpen {
        generation: 5,
        frame: shelf_at(ShelfPosition::Right, 380.0),
        saving: false,
        saving_any: false,
        saving_images: false,
        page: None,
        sections: Vec::new(),
        ..first.clone()
    };
    [first, unmasked, failed]
        .iter()
        .map(|open| ShelfView::new(open, &[], open.mask_sensitive))
        .collect()
}

fn shelf_previews() -> Vec<ShelfPreview> {
    let found = |row: ItemRow, text: Option<&str>, ocr: OcrState| ItemPreview {
        row,
        created_at: 1_765_400_001_000,
        text: text.map(str::to_owned),
        text_cut: false,
        ocr,
        scale: None,
    };
    let reading = PictureReading {
        is_on: true,
        can_read: true,
    };
    let off = PictureReading {
        is_on: false,
        can_read: true,
    };
    let files = "/Users/me/reports/report.pdf\n/Users/me/notes.txt";
    let line = "A copied line";
    let shot = |ocr| found(picture(17, ClipboardKind::Screenshot), None, ocr);
    let words = OcrState::Done(Some("Text in a picture".to_owned()));
    [
        (
            found(
                item(21, ClipboardKind::Text, line),
                Some(line),
                OcrState::None,
            ),
            reading,
        ),
        (
            ItemPreview {
                text_cut: true,
                ..found(
                    item(14, ClipboardKind::Code, line),
                    Some(line),
                    OcrState::None,
                )
            },
            reading,
        ),
        (
            found(
                item(16, ClipboardKind::File, files),
                Some(files),
                OcrState::None,
            ),
            reading,
        ),
        (
            found(
                secret(13, SensitiveKind::Card, "1111"),
                Some("hidden text"),
                OcrState::None,
            ),
            reading,
        ),
        (shot(OcrState::Pending), reading),
        (shot(words), reading),
        (shot(OcrState::Done(None)), reading),
        (shot(OcrState::Failed), reading),
        (shot(OcrState::Pending), off),
        (shot(OcrState::Skipped), reading),
    ]
    .map(|(found, reading)| ShelfPreview::new(found, true, reading))
    .into()
}

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ipc")
}

#[allow(clippy::unwrap_used)]
fn samples<T: Serialize>(items: &[T]) -> Value {
    Value::Array(
        items
            .iter()
            .map(|item| serde_json::to_value(item).unwrap())
            .collect(),
    )
}

fn settings() -> Settings {
    let mut settings = Settings::defaults(Platform::MacOs, Path::new("/Users/me/Pictures"));
    let folder = Path::new("/Users/me/Pictures/Glintshot");
    assert_eq!(settings.general.save.folder, folder);
    settings.general.save.folder = folder.to_path_buf();
    settings
}

fn finish_meta(action: FinishActionView, source: FinishSourceView) -> FinishMetaView {
    FinishMetaView {
        capture: 4,
        monitor: 1,
        width: 1120,
        height: 680,
        action,
        rect: PixelRectView {
            x: 400,
            y: 210,
            width: 1120,
            height: 680,
        },
        source,
    }
}

fn window(id: u32, x: i32) -> WindowTarget {
    WindowTarget {
        id,
        monitor: MonitorId(1),
        rect: PhysRect {
            x,
            y: 50,
            width: 1600,
            height: 1200,
        },
    }
}

fn quick_cards() -> Vec<QuickCardView> {
    [
        CardStatus::Copied,
        CardStatus::Saved {
            file_name: "Glintshot 2026-12-11 at 09.30.00.png".to_owned(),
        },
        CardStatus::Plain,
    ]
    .into_iter()
    .map(|status| QuickCardView {
        shot_id: ShotId(7),
        width: 1120,
        height: 680,
        status,
    })
    .collect()
}

fn offer(version: &str) -> Offer {
    Offer {
        version: version.to_owned(),
        notes: Some("Faster captures".to_owned()),
    }
}

fn waiting(activity: Option<ReadyActivity>, problem: Option<ReadyProblem>) -> UpdaterState {
    UpdaterState::Ready {
        version: "0.4.0".to_owned(),
        activity,
        problem,
    }
}

fn updater_view(state: &UpdaterState, auto_download: bool) -> UpdaterView {
    let switches = Updates {
        auto_check: true,
        auto_download,
    };
    UpdaterView::new(state, switches, Some(1_765_500_002_000))
}

fn updater_states() -> Vec<(UpdaterState, Value)> {
    let version = || "0.4.0".to_owned();
    let failed = |reason| UpdaterState::CheckFailed { reason };
    vec![
        (UpdaterState::Unconfigured, json!({"state": "unconfigured"})),
        (UpdaterState::Idle, json!({"state": "idle"})),
        (
            UpdaterState::Checking {
                origin: Origin::Button,
            },
            json!({"state": "checking"}),
        ),
        (
            UpdaterState::Available {
                offer: offer("0.4.0"),
            },
            json!({"state": "available", "version": "0.4.0", "notes": "Faster captures"}),
        ),
        (
            UpdaterState::Downloading {
                offer: offer("0.4.0"),
                origin: Origin::Automatic,
                percent: Some(42),
            },
            json!({
                "state": "downloading", "version": "0.4.0", "notes": "Faster captures",
                "percent": 42
            }),
        ),
        (
            waiting(None, None),
            json!({"state": "ready", "version": "0.4.0", "installsOnQuit": true}),
        ),
        (
            waiting(Some(ReadyActivity::Checking), None),
            json!({
                "state": "ready", "version": "0.4.0", "installsOnQuit": true,
                "activity": "checking"
            }),
        ),
        (
            waiting(
                Some(ReadyActivity::Downloading {
                    offer: offer("0.5.0"),
                    percent: Some(7),
                }),
                None,
            ),
            json!({
                "state": "ready", "version": "0.4.0", "installsOnQuit": true,
                "activity": "downloading", "percent": 7
            }),
        ),
        (
            waiting(None, Some(ReadyProblem::Check(CheckFailure::Offline))),
            json!({
                "state": "ready", "version": "0.4.0", "installsOnQuit": true,
                "problem": "offline"
            }),
        ),
        (
            waiting(
                None,
                Some(ReadyProblem::BadSignature {
                    version: "0.5.0".to_owned(),
                }),
            ),
            json!({
                "state": "ready", "version": "0.4.0", "installsOnQuit": true,
                "problem": "signature", "problemVersion": "0.5.0"
            }),
        ),
        (
            UpdaterState::Installing {
                version: version(),
                then: AfterInstall::Restart,
            },
            json!({"state": "ready", "version": "0.4.0", "activity": "installing"}),
        ),
        (
            UpdaterState::ManualOnly { version: version() },
            json!({"state": "manual-only", "version": "0.4.0"}),
        ),
        (
            failed(CheckFailure::Offline),
            json!({"state": "check-failed", "problem": "offline"}),
        ),
        (
            failed(CheckFailure::Server),
            json!({"state": "check-failed", "problem": "server"}),
        ),
        (
            failed(CheckFailure::Invalid),
            json!({"state": "check-failed", "problem": "invalid"}),
        ),
        (
            failed(CheckFailure::Download),
            json!({"state": "check-failed", "problem": "download"}),
        ),
        (
            UpdaterState::SignatureInvalid { version: version() },
            json!({
                "state": "signature-invalid", "problem": "signature",
                "problemVersion": "0.4.0"
            }),
        ),
        (
            UpdaterState::InstallFailed { version: version() },
            json!({"state": "install-failed", "version": "0.4.0"}),
        ),
    ]
}

#[test]
fn every_updater_state_has_its_view() {
    for (state, expected) in updater_states() {
        let mut whole = json!({
            "activity": null, "installsOnQuit": false, "version": null, "notes": null,
            "percent": null, "problem": null, "problemVersion": null,
            "lastCheck": 1_765_500_002_000_u64
        });
        for (key, value) in expected.as_object().unwrap() {
            whole[key] = value.clone();
        }
        let view = serde_json::to_value(updater_view(&state, true)).unwrap();
        assert_eq!(view, whole, "{state:?}");
    }
}

#[test]
fn an_update_is_installed_on_quit_only_with_both_switches_on() {
    for (auto_check, auto_download, expected) in [
        (true, true, true),
        (true, false, false),
        (false, true, false),
    ] {
        let switches = Updates {
            auto_check,
            auto_download,
        };
        let view = UpdaterView::new(&waiting(None, None), switches, None);
        assert_eq!(view.installs_on_quit, expected);
    }
}

#[allow(clippy::unwrap_used)]
fn fixtures() -> BTreeMap<&'static str, Value> {
    let settings = settings();
    let display = monitor(1, 0.0, 1728.0, 1117.0, 2.0);
    let frame = FrameMeta {
        capture: CaptureId(4),
        monitor: MonitorId(1),
        width: 3456,
        height: 2234,
        encoding: FrameEncoding::Rgba8,
    };
    let errors: Vec<CommandError> = ErrorCode::ALL
        .into_iter()
        .map(CommandError::new)
        .chain([
            CommandError::from(AutostartError::Failed {
                operation: "enable",
            }),
            CommandError::new(ErrorCode::SaveFailed).with_param("folder", "Glintshot"),
        ])
        .collect();
    let toast = |key, param: Option<(&'static str, &str)>, action| {
        ToastView::from(&ToastSpec {
            id: ToastId(3),
            key,
            params: param
                .map(|(name, value)| (name, value.to_owned()))
                .into_iter()
                .collect(),
            action,
        })
    };
    let folder = Some(("folder", "Glintshot"));
    let toasts: Vec<ToastView> = [
        toast(
            ToastKey::SaveFailed,
            folder,
            Some(ToastAction::ChooseFolder { shot: ShotId(7) }),
        ),
        toast(ToastKey::SaveFailed, folder, None),
        toast(
            ToastKey::CopiedPressPaste,
            Some(("key", "⌘V")),
            Some(ToastAction::OpenAccessibility),
        ),
        toast(ToastKey::SaveFolderFallback, folder, None),
    ]
    .into_iter()
    .chain(
        [
            ToastKey::CaptureFailed,
            ToastKey::DisplayChanged,
            ToastKey::TooLarge,
            ToastKey::ClipboardFailed,
            ToastKey::SettingsReset,
            ToastKey::ImageInvalid,
            ToastKey::TooManyEditors,
            ToastKey::TooManyPins,
            ToastKey::TextCopied,
            ToastKey::NoTextFound,
            ToastKey::OcrTooLarge,
            ToastKey::OcrTimeout,
            ToastKey::OcrNoEngine,
            ToastKey::OcrBusy,
            ToastKey::OcrFailed,
            ToastKey::ActionFailed,
            ToastKey::PasteTruncated,
            ToastKey::HistoryLowDisk,
            ToastKey::HistoryImagesFull,
            ToastKey::HistoryReset,
            ToastKey::HistoryNewer,
        ]
        .map(|key| toast(key, None, None)),
    )
    .collect();
    let granted = PermissionView::new(PermissionState::Granted, false, Platform::MacOs);
    let not_granted = PermissionView::new(PermissionState::NotGranted, true, Platform::MacOs);
    let not_required = PermissionView::new(PermissionState::Granted, false, Platform::Windows);
    let with_stroke = |points: u8| {
        let mut settings = settings.clone();
        settings.editor.stroke_width = StrokePt::new(points.into()).unwrap();
        SettingsView::new(
            &settings,
            Some(Path::new("/Users/me")),
            Platform::MacOs,
            Locale::En,
            Some("en-US"),
            granted.clone(),
            None,
        )
        .unwrap()
    };
    let strokes = [with_stroke(StrokePt::MIN), with_stroke(StrokePt::MAX)];
    BTreeMap::from([
        ("command_error_view", samples(&errors)),
        ("quick_card_view", samples(&quick_cards())),
        ("toast_view", samples(&toasts)),
        (
            "toast_result_view",
            samples(&[
                ToastResultView::Saved {
                    file_name: "a.png".to_owned(),
                },
                ToastResultView::Cancelled,
                ToastResultView::Opened,
            ]),
        ),
        (
            "permission_view",
            samples(&[granted.clone(), not_granted.clone(), not_required]),
        ),
        (
            "settings_view",
            samples(&[
                SettingsView::new(
                    &settings,
                    Some(Path::new("/Users/me")),
                    Platform::MacOs,
                    Locale::En,
                    Some("en-US"),
                    granted,
                    None,
                )
                .unwrap(),
                SettingsView::new(
                    &settings,
                    None,
                    Platform::MacOs,
                    Locale::Tr,
                    Some("tr-TR"),
                    not_granted,
                    Some(AutostartError::Failed {
                        operation: "enable",
                    }),
                )
                .unwrap(),
                strokes[0].clone(),
                strokes[1].clone(),
            ]),
        ),
        (
            "app_info_view",
            samples(&[
                AppInfoView {
                    version: "0.1.0".to_owned(),
                    platform: "macos",
                    locale: "tr",
                    window_label: "overlay-1".to_owned(),
                    license: None,
                    links: false,
                },
                AppInfoView {
                    version: "0.2.0".to_owned(),
                    platform: "windows",
                    locale: "en",
                    window_label: "settings".to_owned(),
                    license: Some("MIT".to_owned()),
                    links: true,
                },
            ]),
        ),
        (
            "finish_meta_view",
            samples(&[
                finish_meta(FinishActionView::Done, FinishSourceView::Area),
                finish_meta(FinishActionView::Copy, FinishSourceView::Window),
                finish_meta(FinishActionView::Save, FinishSourceView::Area),
                finish_meta(FinishActionView::Pin, FinishSourceView::Window),
                finish_meta(FinishActionView::Ocr, FinishSourceView::Area),
            ]),
        ),
        (
            "pin_view",
            samples(&[PinView {
                shot_id: 7,
                logical_width: 560.0,
                logical_height: 340.5,
                scale: 1.5,
                min_scale: 0.1,
                max_scale: 8.0,
                title: "Pinned screenshot".to_owned(),
            }]),
        ),
        ("pin_zoom_view", samples(&[PinZoomView { scale: 1.25 }])),
        (
            "finish_outcome_view",
            samples(&[
                FinishOutcomeView::Shot { shot_id: 7 },
                ReadOutcome::Copied { chars: 1_234 }.into(),
                ReadOutcome::NoText.into(),
                ReadOutcome::TooLarge.into(),
                ReadOutcome::NoEngine.into(),
                ReadOutcome::Busy.into(),
                ReadOutcome::Failed.into(),
                ReadOutcome::ClipboardFailed.into(),
                ReadOutcome::TimedOut.into(),
                ReadOutcome::Cancelled.into(),
            ]),
        ),
        (
            "editor_view",
            samples(&[EditorView {
                editor_id: 2,
                shot_id: 7,
                width: 1120,
                height: 680,
                scale: 2.0,
                title: "Glintshot 2026-12-11 at 09.30.00.png".to_owned(),
                tools: ToolDefaultsView::new(&settings, None),
                platform: "macos",
            }]),
        ),
        (
            "editor_export_view",
            samples(&[
                EditorExportView::Copied,
                EditorExportView::Saved {
                    file_name: "a.png".to_owned(),
                    clean: true,
                    close: false,
                },
            ]),
        ),
        ("editor_export_meta_view", samples(&editor_export_metas())),
        (
            "editor_save_requested_event",
            samples(&[EditorSaveRequestedEvent { then_close: true }]),
        ),
        (
            "editor_saved_event",
            samples(&[EditorSavedEvent {
                revision: 12,
                file_name: "a.png".to_owned(),
                clean: false,
                close: true,
            }]),
        ),
        (
            "capture_begin_event",
            samples(
                &[
                    (CaptureIntent::Capture, Vec::new()),
                    (CaptureIntent::Capture, vec![window(42, 0), window(17, 400)]),
                    (CaptureIntent::Text, Vec::new()),
                ]
                .map(|(intent, windows)| CaptureBeginEvent {
                    capture_id: 4,
                    monitor: MonitorView::from(&display),
                    frame: FrameMetaView::from(&frame),
                    tools: ToolDefaultsView::new(&settings, None),
                    platform: "macos",
                    cursor_here: true,
                    intent: capture_intent_name(intent),
                    windows: windows_on(MonitorId(1), &windows),
                }),
            ),
        ),
        (
            "capture_end_event",
            samples(
                &[
                    CloseReason::Finished(FinishAction::Done),
                    CloseReason::ReadTimeout,
                ]
                .map(|reason| CaptureEndEvent {
                    capture_id: 4,
                    reason: close_reason_name(&reason),
                }),
            ),
        ),
        (
            "capture_reading_event",
            samples(&[CaptureReadingEvent { capture_id: 4 }]),
        ),
        (
            "selection_claimed_event",
            samples(&[SelectionClaimedEvent {
                capture_id: 4,
                monitor_id: 1,
            }]),
        ),
        (
            "quick_card_hide_event",
            samples(&[QuickCardHideEvent { shot_id: 7 }]),
        ),
        ("toast_hide_event", samples(&[ToastHideEvent { id: 3 }])),
        (
            "tool_state_view",
            samples(&[
                ToolStateView {
                    tool: Some("arrow".to_owned()),
                    color: "#F2B544".to_owned(),
                    stroke: 4,
                },
                ToolStateView {
                    tool: Some("select".to_owned()),
                    color: "#4C9AFF".to_owned(),
                    stroke: 1,
                },
                ToolStateView {
                    tool: None,
                    color: "#112233".to_owned(),
                    stroke: 60,
                },
            ]),
        ),
        (
            "settings_patch_view",
            json!([
                {"op": "setCopyToClipboard", "value": false},
                {"op": "setShowQuickCard", "value": true},
                {"op": "setPlaySound", "value": true},
                {"op": "setShutterEffect", "value": false},
                {"op": "setFormat", "value": "webp"},
                {"op": "setFilenamePattern", "value": "Shot {date} {n}"},
                {"op": "setLanguage", "value": "tr"},
                {"op": "setLaunchAtLogin", "value": false},
                {"op": "setShortcut", "value": {"id": "captureArea", "accelerator": "Cmd+Shift+X", "acceptReserved": false}},
                {"op": "setShortcut", "value": {"id": "openRecent", "accelerator": null, "acceptReserved": true}},
                {"op": "setToolKey", "value": {"tool": "highlight", "key": "7"}},
                {"op": "resetShortcuts"},
                {"op": "restoreShortcuts", "value": settings_json()["shortcuts"]},
                {"op": "setDefaultColor", "value": "#112233"},
                {"op": "setStrokeWidth", "value": 12},
                {"op": "setFontSize", "value": 32},
                {"op": "setArrowStyle", "value": "straight"},
                {"op": "setMosaicMode", "value": "pixelate"},
                {"op": "setMosaicIntensity", "value": 9},
                {"op": "setRememberLastTool", "value": false},
                {"op": "setCloseAfterSave", "value": false},
                {"op": "setSaveRetina2x", "value": false},
                {"op": "setAutoCheck", "value": false},
                {"op": "setAutoDownload", "value": true},
                {"op": "setClipboardEnabled", "value": false},
                {"op": "setRetentionDays", "value": 7},
                {"op": "setRetentionDays", "value": null},
                {"op": "setShelfPosition", "value": "bottom"},
                {"op": "setShelfPosition", "value": "top"},
                {"op": "setShelfPosition", "value": "left"},
                {"op": "setShelfPosition", "value": "right"},
                {"op": "setShelfHeight", "value": 300},
                {"op": "setShelfWidth", "value": 380},
                {"op": "setClipboardType", "value": {"kind": "text", "on": false}},
                {"op": "setClipboardType", "value": {"kind": "image", "on": false}},
                {"op": "setClipboardType", "value": {"kind": "link", "on": true}},
                {"op": "setClipboardType", "value": {"kind": "file", "on": true}},
                {"op": "setClipboardType", "value": {"kind": "color", "on": false}},
                {"op": "setOcrImages", "value": false},
                {"op": "setCopySound", "value": true},
                {"op": "setMaskSensitive", "value": false},
                {"op": "setSkipPasswordManagers", "value": false},
                {"op": "addExcludedApp", "value": {"id": "com.example.notes", "name": "Notes"}},
                {"op": "removeExcludedApp", "value": {"id": "com.example.notes"}}
            ]),
        ),
        (
            "tools_changed_event",
            samples(&[ToolDefaultsView::new(&settings, None)]),
        ),
        (
            "settings_show_tab_event",
            samples(
                &[
                    SettingsTab::General,
                    SettingsTab::Shortcuts,
                    SettingsTab::Editor,
                    SettingsTab::Clipboard,
                    SettingsTab::About,
                ]
                .map(|tab| ShowTabEvent { tab: tab.as_str() }),
            ),
        ),
        (
            "shortcut_pressed_event",
            samples(&ALL_SHORTCUTS.map(|id| ShortcutPressedEvent { id: id.as_str() })),
        ),
        (
            "history_state",
            samples(&[HistoryStateView::from(&HistoryState {
                counts: Counts {
                    total: 1_240,
                    pinned: 12,
                    kept: 15,
                    old_copy: true,
                },
                read_denied: false,
            })]),
        ),
        (
            "clipboard_overview",
            samples(&[ClipboardOverview::new(
                &HistoryState {
                    counts: Counts {
                        total: 1_240,
                        pinned: 12,
                        kept: 15,
                        old_copy: true,
                    },
                    read_denied: true,
                },
                Some(&monitor(1, 0.0, 1440.0, 900.0, 2.0)),
            )]),
        ),
        (
            "running_apps",
            samples(&[
                vec![AppRefView::from(AppRef {
                    id: "com.example.notes".to_owned(),
                    name: "Notes".to_owned(),
                })],
                Vec::new(),
            ]),
        ),
        (
            "history_text_event",
            samples(&[HistoryTextEvent { id: 21 }]),
        ),
        ("shelf_show", samples(&[ShelfShowEvent { generation: 3 }])),
        ("shelf_view", samples(&shelf_views())),
        (
            "shelf_sections",
            samples(&[
                user_sections().iter().map(ShelfSectionView::from).collect(),
                Vec::new(),
            ]),
        ),
        (
            "shelf_hide",
            samples(&[true, false].map(|animate| ShelfHideEvent {
                generation: 3,
                animate,
            })),
        ),
        (
            "shelf_frame",
            samples(
                &[
                    (ShelfPosition::Bottom, 220.0),
                    (ShelfPosition::Top, 540.0),
                    (ShelfPosition::Left, 380.5),
                    (ShelfPosition::Right, 300.0),
                ]
                .map(|(position, size)| ShelfFrameView::from(&shelf_at(position, size))),
            ),
        ),
        (
            "shelf_page",
            samples(
                &shelf_views()
                    .into_iter()
                    .filter_map(|view| view.page)
                    .collect::<Vec<ShelfPage>>(),
            ),
        ),
        (
            "shelf_items",
            samples(
                &shelf_views()
                    .into_iter()
                    .filter_map(|view| view.page)
                    .map(|page| ShelfItemsView {
                        page,
                        queue: Vec::new(),
                    })
                    .collect::<Vec<_>>(),
            ),
        ),
        (
            "shelf_file_status",
            samples(&[
                vec![
                    ShelfFileStatus {
                        id: 21,
                        missing: false,
                        bytes: Some(48_213),
                    },
                    ShelfFileStatus {
                        id: 20,
                        missing: true,
                        bytes: None,
                    },
                ],
                Vec::new(),
            ]),
        ),
        (
            "shelf_paste_result",
            samples(
                &[
                    PasteOutcome::Pasted,
                    PasteOutcome::CopiedOnly(CopyOnlyCause::Accessibility),
                    PasteOutcome::CopiedOnly(CopyOnlyCause::SecureInput),
                    PasteOutcome::CopiedOnly(CopyOnlyCause::TargetGone),
                    PasteOutcome::CopiedOnly(CopyOnlyCause::Elevated),
                    PasteOutcome::CopiedOnly(CopyOnlyCause::Failed),
                ]
                .map(PasteResult::from),
            ),
        ),
        (
            "shelf_reveal",
            samples(&[ShelfRevealView {
                text: "A copied line".to_owned(),
            }]),
        ),
        (
            "shelf_edit_result",
            samples(
                &[EditOutcome::Created(EditorId(1)), EditOutcome::LimitReached]
                    .map(ShelfEditResult::from),
            ),
        ),
        ("shelf_preview", samples(&shelf_previews())),
        (
            "shelf_args",
            json!([
                {"command": "shelf_ready", "args": {}},
                {"command": "shelf_close", "args": {}},
                {"command": "shelf_open_settings", "args": {"tab": "clipboard"}},
                {"command": "shelf_open_settings", "args": {"tab": "shortcuts"}},
                {"command": "shelf_painted", "args": {"generation": 3}},
                {"command": "shelf_hidden", "args": {"generation": 3}},
                {"command": "shelf_items", "args": {"query": {"section": "all", "text": "", "after": null, "limit": 50}}},
                {"command": "shelf_items", "args": {"query": {"section": "pinned", "text": "report", "after": {"usedAt": 1_765_500_002_000_u64, "id": 8}, "limit": 100}}},
                {"command": "shelf_items", "args": {"query": {"section": "screenshots", "text": "", "after": null, "limit": 1}}},
                {"command": "shelf_items", "args": {"query": {"section": "links", "text": "", "after": null, "limit": 1}}},
                {"command": "shelf_items", "args": {"query": {"section": "code", "text": "", "after": null, "limit": 1}}},
                {"command": "shelf_items", "args": {"query": {"section": {"user": 3}, "text": "", "after": null, "limit": 1}}},
                {"command": "shelf_file_status", "args": {"ids": []}},
                {"command": "shelf_paste", "args": {"id": 21, "plain": true}},
                {"command": "shelf_pin", "args": {"id": 21, "pinned": true}},
                {"command": "shelf_delete", "args": {"id": 21}},
                {"command": "shelf_reveal", "args": {"id": 21}},
                {"command": "shelf_preview", "args": {"id": 21}},
                {"command": "shelf_preview_frame", "args": {"open": true}},
                {"command": "shelf_copy_text", "args": {"id": 21}},
                {"command": "shelf_edit", "args": {"id": 21}},
                {"command": "shelf_resize", "args": {"size": 380.5, "commit": false}},
                {"command": "shelf_set_position", "args": {"position": "left"}},
                {"command": "shelf_section_create", "args": {"name": "Work"}},
                {"command": "shelf_section_rename", "args": {"id": 3, "name": "Job"}},
                {"command": "shelf_section_delete", "args": {"id": 3}},
                {"command": "shelf_section_move", "args": {"id": 3, "index": 1}},
                {"command": "shelf_set_section", "args": {"id": 21, "section": 3}},
                {"command": "shelf_set_section", "args": {"id": 21, "section": null}},
                {"command": "shelf_queue_toggle", "args": {"id": 21}},
                {"command": "shelf_queue_clear", "args": {}},
                {"command": "shelf_queue_paste", "args": {}}
            ]),
        ),
        (
            "updater_view",
            samples(
                &updater_states()
                    .into_iter()
                    .map(|(state, _)| updater_view(&state, true))
                    .chain([updater_view(&waiting(None, None), false)])
                    .collect::<Vec<_>>(),
            ),
        ),
    ])
}

#[allow(clippy::unwrap_used)]
fn settings_json() -> Value {
    serde_json::from_slice(&encode(&settings()).unwrap()).unwrap()
}

#[test]
fn committed_fixtures_match_the_rust_dtos() {
    let dir = fixture_dir();
    let update = std::env::var_os("GLINTSHOT_UPDATE_IPC_FIXTURES").is_some();
    if update {
        std::fs::create_dir_all(&dir).unwrap();
    }
    let expected = fixtures();
    for (name, value) in &expected {
        let path = dir.join(format!("{name}.json"));
        let text = format!("{}\n", serde_json::to_string_pretty(value).unwrap());
        if update {
            std::fs::write(&path, &text).unwrap();
        }
        let committed = std::fs::read_to_string(&path).unwrap_or_else(|_| {
            panic!("{name}.json missing; run with GLINTSHOT_UPDATE_IPC_FIXTURES=1")
        });
        if cfg!(unix) || *name != "settings_view" {
            assert_eq!(committed, text, "{name}.json is stale");
        }
    }
    let mut on_disk: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    on_disk.sort();
    let mut names: Vec<String> = expected.keys().map(|n| format!("{n}.json")).collect();
    names.sort();
    assert_eq!(on_disk, names);
}

#[test]
fn quick_card_view_fields_match_ts() {
    let values: Vec<Value> = quick_cards()
        .iter()
        .map(|view| serde_json::to_value(view).unwrap())
        .collect();
    for value in &values {
        let mut keys: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["height", "shotId", "status", "width"]);
        assert_eq!(value["shotId"], json!(7));
    }
    assert_eq!(
        values
            .iter()
            .map(|v| v["status"].clone())
            .collect::<Vec<_>>(),
        [
            json!({"kind": "copied"}),
            json!({"kind": "saved", "fileName": "Glintshot 2026-12-11 at 09.30.00.png"}),
            json!({"kind": "plain"}),
        ]
    );
}

#[test]
fn error_codes_are_kebab_case() {
    let codes: Vec<Value> = ErrorCode::ALL
        .iter()
        .map(|code| serde_json::to_value(code).unwrap())
        .collect();
    assert_eq!(codes, TS_ERROR_CODES.map(|c| json!(c)));
    for code in ErrorCode::ALL {
        let error = serde_json::to_value(CommandError::new(code)).unwrap();
        let name = serde_json::to_value(code).unwrap();
        assert_eq!(
            error,
            json!({"code": name, "messageKey": format!("error.{}", name.as_str().unwrap()), "params": {}})
        );
    }
}

#[test]
fn finish_meta_view_is_the_core_export_header() {
    for (action, core_action) in [
        (FinishActionView::Done, FinishAction::Done),
        (FinishActionView::Copy, FinishAction::Copy),
        (FinishActionView::Save, FinishAction::Save),
        (FinishActionView::Pin, FinishAction::Pin),
        (FinishActionView::Ocr, FinishAction::Ocr),
    ] {
        for (source, core_source) in [
            (FinishSourceView::Area, FinishSource::Area),
            (FinishSourceView::Window, FinishSource::Window),
        ] {
            let header = serde_json::to_string(&finish_meta(action, source)).unwrap();
            assert!(header.len() <= MAX_FINISH_META_BYTES);
            assert_eq!(
                parse_finish_meta(&header),
                Ok(FinishMeta {
                    capture: CaptureId(4),
                    monitor: MonitorId(1),
                    width: 1120,
                    height: 680,
                    action: core_action,
                    rect: PhysRect {
                        x: 400,
                        y: 210,
                        width: 1120,
                        height: 680,
                    },
                    source: core_source,
                })
            );
        }
    }
    let meta = finish_meta(FinishActionView::Done, FinishSourceView::Area);
    let valid = serde_json::to_value(meta).unwrap();
    assert!(serde_json::from_value::<FinishMetaView>(valid.clone()).is_ok());
    for pointer in ["", "/rect"] {
        let mut extended = valid.clone();
        extended.pointer_mut(pointer).unwrap()["extra"] = json!(1);
        assert!(
            serde_json::from_value::<FinishMetaView>(extended).is_err(),
            "{pointer}"
        );
    }
}

#[test]
fn editor_export_meta_view_is_the_core_export_header() {
    let actions = [
        EditorExportAction::Copy,
        EditorExportAction::Save,
        EditorExportAction::SaveAs,
    ];
    for (view, action) in editor_export_metas().into_iter().zip(actions) {
        let header = serde_json::to_string(&view).unwrap();
        assert_eq!(
            parse_editor_export(&header, 1120 * 680 * 4),
            Ok(EditorExportMeta {
                width: 1120,
                height: 680,
                scale: 2.0,
                revision: 12,
                action,
                then_close: view.then_close,
            })
        );
        let mut extended = serde_json::to_value(&view).unwrap();
        extended["path"] = json!("/tmp/x.png");
        assert!(serde_json::from_value::<EditorExportMetaView>(extended).is_err());
    }
}

fn clipboard_type(kind: ClipboardTypeKey, on: bool) -> SettingsPatch {
    SettingsPatch::SetClipboardType { kind, on }
}

#[test]
fn settings_patch_fixture_parses_into_core_patches() {
    use SettingsPatch::*;
    let expected = [
        SetCopyToClipboard(false),
        SetShowQuickCard(true),
        SetPlaySound(true),
        SetShutterEffect(false),
        SetFormat(ImageFormat::Webp),
        SetFilenamePattern("Shot {date} {n}".to_owned()),
        SetLanguage(LanguagePref::Tag("tr".to_owned())),
        SetLaunchAtLogin(false),
        SetShortcut {
            id: ShortcutId::CaptureArea,
            accelerator: Some("Cmd+Shift+X".to_owned()),
            accept_reserved: false,
        },
        SetShortcut {
            id: ShortcutId::OpenRecent,
            accelerator: None,
            accept_reserved: true,
        },
        SetToolKey {
            tool: ToolKey::Highlight,
            key: "7".to_owned(),
        },
        ResetShortcuts,
        RestoreShortcuts(Box::new(Shortcuts::defaults())),
        SetDefaultColor("#112233".to_owned()),
        SetStrokeWidth(StrokePt::new(12).unwrap()),
        SetFontSize(32),
        SetArrowStyle(ArrowStyle::Straight),
        SetMosaicMode(MosaicMode::Pixelate),
        SetMosaicIntensity(9),
        SetRememberLastTool(false),
        SetCloseAfterSave(false),
        SetSaveRetina2x(false),
        SetAutoCheck(false),
        SetAutoDownload(true),
        SetClipboardEnabled(false),
        SetRetentionDays(Some(7)),
        SetRetentionDays(None),
        SetShelfPosition(ShelfPosition::Bottom),
        SetShelfPosition(ShelfPosition::Top),
        SetShelfPosition(ShelfPosition::Left),
        SetShelfPosition(ShelfPosition::Right),
        SetShelfHeight(300),
        SetShelfWidth(380),
        clipboard_type(ClipboardTypeKey::Text, false),
        clipboard_type(ClipboardTypeKey::Image, false),
        clipboard_type(ClipboardTypeKey::Link, true),
        clipboard_type(ClipboardTypeKey::File, true),
        clipboard_type(ClipboardTypeKey::Color, false),
        SetOcrImages(false),
        SetCopySound(true),
        SetMaskSensitive(false),
        SetSkipPasswordManagers(false),
        AddExcludedApp {
            id: "com.example.notes".to_owned(),
            name: "Notes".to_owned(),
        },
        RemoveExcludedApp {
            id: "com.example.notes".to_owned(),
        },
    ];
    let patches = fixtures().remove("settings_patch_view").unwrap();
    let parsed: Vec<SettingsPatch> = patches
        .as_array()
        .unwrap()
        .iter()
        .map(|patch| {
            let view: SettingsPatchView = serde_json::from_value(patch.clone()).unwrap();
            view.into_patch().unwrap()
        })
        .collect();
    assert_eq!(parsed, expected);
}

#[test]
fn restored_shortcuts_keep_their_place_and_need_every_key() {
    let mut value = settings_json()["shortcuts"].clone();
    let names = ALL_SHORTCUTS.map(ShortcutId::as_str);
    for (index, name) in names.iter().enumerate() {
        value[name] = json!({"mac": format!("Ctrl+{index}"), "win": format!("Alt+{index}")});
    }
    for (tool, key) in ALL_TOOL_KEYS.into_iter().zip('1'..) {
        value["tools"][tool.as_str()] = json!(key);
    }
    value["later"] = json!({"mac": "Ctrl+9"});
    value["tools"]["later"] = json!("Z");
    let parse = |value: &Value| {
        serde_json::from_value::<SettingsPatchView>(
            json!({"op": "restoreShortcuts", "value": value}),
        )
    };
    let SettingsPatch::RestoreShortcuts(parsed) = parse(&value).unwrap().into_patch().unwrap()
    else {
        panic!("not a restore");
    };
    for (index, id) in ALL_SHORTCUTS.into_iter().enumerate() {
        assert_eq!(parsed.pair(id).mac, Some(format!("Ctrl+{index}")));
        assert_eq!(parsed.pair(id).win, Some(format!("Alt+{index}")));
    }
    for (tool, key) in ALL_TOOL_KEYS.into_iter().zip('1'..) {
        assert_eq!(parsed.tools.get(tool), key, "{tool:?}");
    }
    for path in ["/captureArea", "/openRecent/mac", "/tools", "/tools/image"] {
        let mut broken = value.clone();
        let (parent, key) = path.rsplit_once('/').unwrap();
        let parent = broken.pointer_mut(parent).unwrap();
        parent.as_object_mut().unwrap().remove(key);
        assert!(parse(&broken).is_err(), "{path}");
    }
}

#[test]
fn settings_view_shows_the_save_folder_as_its_system_writes_it() {
    let shown = |platform, folder: &str, home: &str| {
        let mut settings = settings();
        settings.general.save.folder = folder.into();
        let view = SettingsView::new(
            &settings,
            Some(Path::new(home)),
            platform,
            Locale::En,
            None,
            PermissionView::new(PermissionState::Granted, false, platform),
            None,
        )
        .unwrap();
        let full = view.settings["general"]["save"]["folder"].clone();
        (full, view.save_folder_parent, view.save_folder_name)
    };
    assert_eq!(
        shown(
            Platform::Windows,
            r"\\?\C:\Users\me\Work\Shots",
            r"C:\Users\me"
        ),
        (
            json!(r"C:\Users\me\Work\Shots"),
            r"~\Work\".to_owned(),
            "Shots".to_owned()
        )
    );
    #[cfg(unix)]
    assert_eq!(
        shown(Platform::MacOs, "/Users/me/Work/Shots", "/Users/me"),
        (
            json!("/Users/me/Work/Shots"),
            "~/Work/".to_owned(),
            "Shots".to_owned()
        )
    );
}

#[test]
fn settings_view_reports_launch_error_as_autostart_failed() {
    let view = SettingsView::new(
        &settings(),
        None,
        Platform::MacOs,
        Locale::En,
        Some("tr-TR"),
        PermissionView::new(PermissionState::Granted, false, Platform::MacOs),
        Some(AutostartError::Unsupported),
    )
    .unwrap();
    let value = serde_json::to_value(&view).unwrap();
    assert_eq!(
        value["launchError"],
        json!({"code": "autostart-failed", "messageKey": "settings.general.launchError", "params": {}})
    );
    assert_eq!(value["systemLanguageName"], json!("Türkçe"));
    assert_eq!(value["saveFolderName"], json!("Glintshot"));
    assert_eq!(value["resolvedLocale"], json!("en"));
    assert_eq!(value["settings"]["general"]["save"]["format"], json!("png"));
}
