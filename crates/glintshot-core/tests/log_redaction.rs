mod common;
#[cfg(all(unix, feature = "mock"))]
#[path = "history_flow/bed.rs"]
mod flow_bed;
#[cfg(all(unix, feature = "mock"))]
#[path = "history_recorder/bed.rs"]
mod history_bed;

use glintshot_core::redact::Redacted;

#[derive(Debug)]
struct Holder {
    id: u32,
    secret: Redacted<String>,
}

#[test]
fn redacted_debug_display() {
    let sentinel = "SENTINEL-7f3a";
    let value = Redacted::new(sentinel.to_owned());

    assert_eq!(format!("{value:?}"), "[redacted]");
    assert_eq!(format!("{value:#?}"), "[redacted]");
    assert_eq!(format!("{value}"), "[redacted]");

    let holder = Holder {
        id: 7,
        secret: value,
    };
    let nested = format!("{holder:?} {holder:#?}");
    assert!(!nested.contains(sentinel), "{nested}");
    assert!(nested.contains(&format!("id: {}", holder.id)), "{nested}");

    assert_eq!(holder.secret.expose(), sentinel);
    assert_eq!(holder.secret.into_inner(), sentinel);
}

#[cfg(feature = "mock")]
#[test]
fn sentinel_never_logged_by_window_lists_and_direct_captures() {
    use std::sync::Arc;

    use glintshot_core::app_state::LastArea;
    use glintshot_core::capture::controller::{CaptureMode, ControllerConfig, ControllerEvent};
    use glintshot_core::capture::driver::{CaptureDriver, DriverDeps};
    use glintshot_core::capture::layout_cell::LayoutCell;
    use glintshot_core::capture::mock::{
        CaptureScript, DriverMocks, WindowScript, layout_of, monitor,
    };
    use glintshot_core::capture::window_list::RawWindow;
    use glintshot_core::geometry::{DesktopRect, PhysRect};
    use glintshot_core::post_capture::mock::PostCaptureMocks;
    use glintshot_core::system::AppIdentity;

    const SENTINEL: &str = "SENTINEL-7f3a";

    let mut info = monitor(1, 0.0, 4.0, 3.0, 2.0);
    info.name = SENTINEL.to_owned();
    let stored = LastArea {
        monitor_id: info.id,
        monitor_name: SENTINEL.to_owned(),
        monitor_size: info.physical,
        rect: PhysRect {
            x: 1,
            y: 1,
            width: 4,
            height: 3,
        },
        scale: 2.0,
    };
    let layout = layout_of(vec![info]);
    let mocks = DriverMocks::new(layout.clone(), 77);
    let post = PostCaptureMocks::new(&mocks, layout.clone());
    mocks.last_area.set(Some(stored));
    mocks
        .capturer
        .set_windows(WindowScript::List(vec![RawWindow {
            id: 7,
            pid: 412,
            title: Some(SENTINEL.to_owned()),
            app_name: Some(SENTINEL.to_owned()),
            bounds: DesktopRect {
                x: 0.0,
                y: 0.0,
                width: 2.0,
                height: 2.0,
            },
            minimized: false,
            on_screen: true,
            overlay_layer: false,
        }]));
    let deps = DriverDeps {
        direct: Arc::new(post.service()),
        ..mocks.deps(Arc::new(|_| {}))
    };
    let driver = CaptureDriver::new(deps, ControllerConfig::default(), LayoutCell::new(layout));
    driver.remember_previous_app(Some(AppIdentity {
        pid: 412,
        name: SENTINEL.to_owned(),
        app_id: Some(SENTINEL.to_owned()),
    }));

    let ((), trace) = common::capture_trace(|| {
        for mode in [
            CaptureMode::Full,
            CaptureMode::Recapture,
            CaptureMode::Recapture,
            CaptureMode::Area,
        ] {
            if mocks.capturer.capture_calls() == 2 {
                mocks.capturer.push_script(CaptureScript::Panic);
            }
            driver.dispatch(ControllerEvent::Trigger { mode }).unwrap();
            mocks.clock.advance(301);
        }
    });

    assert_eq!(mocks.capturer.capture_calls(), 4);
    assert_eq!(post.recents.list().len(), 2);
    assert!(trace.text.contains("capture_panicked"), "{}", trace.text);
    assert!(driver.active_capture().is_some());
    assert!(!trace.text.contains(SENTINEL), "{}", trace.text);
}

#[cfg(feature = "mock")]
#[test]
fn sentinel_never_logged() {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use glintshot_core::capture::CaptureId;
    use glintshot_core::capture::controller::{
        CaptureMode, ControllerConfig, ControllerEvent, FinishAction,
    };
    use glintshot_core::capture::driver::CaptureDriver;
    use glintshot_core::capture::export::{FinishMeta, FinishSource};
    use glintshot_core::capture::layout_cell::LayoutCell;
    use glintshot_core::capture::mock::{
        CaptureScript, DriverMocks, FrameFill, layout_of, monitor,
    };
    use glintshot_core::geometry::{MonitorId, PhysRect};
    use glintshot_core::post_capture::mock::{DEFAULT_FOLDER, PostCaptureMocks};
    use glintshot_core::post_capture::{AfterCapture, CardAction};
    use glintshot_core::save::SaveTarget;
    use glintshot_core::system::AppIdentity;

    const SENTINEL: &str = "SENTINEL-7f3a";
    const FRAME_SENTINEL: [u8; 4] = *b"SNTL";
    const CAPTURE: CaptureId = CaptureId(1);

    let folder = PathBuf::from(format!("/Users/{SENTINEL}/{SENTINEL}"));
    let layout = layout_of(vec![monitor(1, 0.0, 4.0, 3.0, 2.0)]);
    let mocks = DriverMocks::new(layout.clone(), 77);
    mocks
        .capturer
        .push_script(CaptureScript::Frames(FrameFill::Solid(FRAME_SENTINEL)));
    let driver = CaptureDriver::new(
        mocks.deps(Arc::new(|_| {})),
        ControllerConfig::default(),
        LayoutCell::new(layout.clone()),
    );
    let post = PostCaptureMocks::new(&mocks, layout);
    post.fs.add_dir(&folder);
    post.settings.set_save_folder(folder.clone()).unwrap();
    post.set_after(AfterCapture {
        copy_to_clipboard: true,
        show_quick_card: true,
        play_sound: true,
        shutter_effect: true,
    });
    let service = post.service();
    driver.remember_previous_app(Some(AppIdentity {
        pid: 412,
        name: SENTINEL.to_owned(),
        app_id: Some(SENTINEL.to_owned()),
    }));
    let (width, height) = (13, 4);
    let pixels: Vec<u8> = SENTINEL.bytes().cycle().take(width * height * 4).collect();

    let ((), trace) = common::capture_trace(|| {
        driver
            .dispatch(ControllerEvent::Trigger {
                mode: CaptureMode::Area,
            })
            .unwrap();
        driver
            .dispatch(ControllerEvent::OverlayPainted {
                capture: CAPTURE,
                monitor: MonitorId(1),
            })
            .unwrap();
        driver
            .dispatch(ControllerEvent::Finish {
                capture: CAPTURE,
                action: FinishAction::Save,
            })
            .unwrap();
        let meta = FinishMeta {
            capture: CAPTURE,
            monitor: MonitorId(1),
            width: width as u32,
            height: height as u32,
            action: FinishAction::Save,
            rect: PhysRect {
                x: 0,
                y: 0,
                width: width as u32,
                height: height as u32,
            },
            source: FinishSource::Area,
        };
        let shot = service
            .build_shot(&meta, pixels, driver.previous_app())
            .unwrap();
        let report = service.run(&shot, FinishAction::Save, Some(9));
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert!(report.saved.is_some());
        service.card_action(shot.id, CardAction::Copy).unwrap();
        let chosen = folder.join(format!("{SENTINEL}.webp"));
        let saved = service
            .save_shot(&shot, SaveTarget::Chosen(chosen.clone()))
            .unwrap();
        post.fs.set_modified(&chosen, 1);
        let original = SaveTarget::Original(saved.saved_file().clone());
        service.save_shot(&shot, original).unwrap();
        let invalid = SaveTarget::Chosen(folder.join(format!("{SENTINEL}.gif")));
        assert!(service.save_shot(&shot, invalid).is_err());

        post.fs.set_writable(&folder, false);
        post.fs.add_dir(Path::new(DEFAULT_FOLDER));
        post.fs.set_writable(Path::new(DEFAULT_FOLDER), false);
        assert!(service.card_action(shot.id, CardAction::Save).is_err());
    });

    assert!(trace.count("save") >= 2, "the pipeline did not run");
    assert!(
        trace.text.contains("save_folder_fallback"),
        "{}",
        trace.text
    );
    let byte_list = |bytes: &[u8]| format!("{bytes:?}").trim_matches(['[', ']']).to_owned();
    for needle in [
        SENTINEL.to_owned(),
        String::from_utf8(FRAME_SENTINEL.to_vec()).unwrap(),
        byte_list(&SENTINEL.as_bytes()[..4]),
        byte_list(&FRAME_SENTINEL),
    ] {
        assert!(
            !trace.text.contains(&needle),
            "{needle} leaked into the log:\n{}",
            trace.text
        );
    }
}

#[cfg(feature = "mock")]
#[test]
fn sentinel_never_logged_by_editors() {
    use std::path::{Path, PathBuf};

    use glintshot_core::capture::CaptureId;
    use glintshot_core::capture::controller::FinishAction;
    use glintshot_core::capture::export::{FinishMeta, FinishSource};
    use glintshot_core::capture::mock::{DriverMocks, layout_of, monitor};
    use glintshot_core::editor::{
        CloseDecision, EditorExportAction, EditorExportMeta, QuitDecision,
    };
    use glintshot_core::geometry::{MonitorId, PhysRect};
    use glintshot_core::post_capture::mock::{DEFAULT_FOLDER, PostCaptureMocks};
    use glintshot_core::post_capture::{CardAction, EditOutcome};
    use glintshot_core::save::SaveTarget;
    use glintshot_core::settings::SettingsPatch;
    use glintshot_core::shots::{EditorId, ShotHolder};
    use glintshot_core::system::AppIdentity;
    use glintshot_core::ui_port::mock::UiMethod;

    const SENTINEL: &str = "SENTINEL-7f3a";

    let folder = PathBuf::from(format!("/Users/{SENTINEL}/{SENTINEL}"));
    let layout = layout_of(vec![monitor(1, 0.0, 4.0, 3.0, 1.0)]);
    let mocks = DriverMocks::new(layout.clone(), 77);
    let post = PostCaptureMocks::new(&mocks, layout);
    post.fs.add_dir(&folder);
    post.settings.set_save_folder(folder.clone()).unwrap();
    post.settings
        .apply(SettingsPatch::SetFilenamePattern(format!(
            "{SENTINEL} {{n}}"
        )))
        .unwrap();
    let service = post.service();
    let finish = FinishMeta {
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
    let app = AppIdentity {
        pid: 412,
        name: SENTINEL.to_owned(),
        app_id: Some(SENTINEL.to_owned()),
    };
    let export = |revision: u64| EditorExportMeta {
        width: 2,
        height: 1,
        scale: 1.0,
        revision,
        action: EditorExportAction::Save,
        then_close: true,
    };

    let ((), trace) = common::capture_trace(|| {
        let shot = service
            .build_shot(&finish, vec![9; 8], Some(app.clone()))
            .unwrap();
        service.run(&shot, FinishAction::Done, None);
        service.card_action(shot.id, CardAction::Edit).unwrap();
        let entry = post.editors.get(EditorId(1)).unwrap();
        assert!(entry.title.contains(SENTINEL));
        tracing::info!(entry = ?entry, "editor_entry");
        assert!(service.editor_painted(entry.id));
        assert!(post.editors.set_dirty(entry.id, 1, true));

        let copied = service.export_shot(&entry, &export(1), vec![9; 8]).unwrap();
        service.copy_shot(&copied).unwrap();
        let saved = service.export_shot(&entry, &export(1), vec![9; 8]).unwrap();
        service.save_export(&saved, SaveTarget::Configured).unwrap();
        let entry = post.editors.get(entry.id).unwrap();
        tracing::info!(entry = ?entry, "editor_entry");
        let original = SaveTarget::Original(entry.saved.clone().unwrap());
        let again = service.export_shot(&entry, &export(2), vec![9; 8]).unwrap();
        assert!(!service.save_export(&again, original).unwrap().clean);

        let chosen = folder.join(format!("{SENTINEL}.gif"));
        let invalid = service.export_shot(&entry, &export(2), vec![9; 8]).unwrap();
        assert!(
            service
                .save_export(&invalid, SaveTarget::Chosen(chosen))
                .is_err()
        );
        post.fs.set_writable(&folder, false);
        post.fs.add_dir(Path::new(DEFAULT_FOLDER));
        post.fs.set_writable(Path::new(DEFAULT_FOLDER), false);
        let failed = service.export_shot(&entry, &export(2), vec![9; 8]).unwrap();
        assert!(
            service
                .save_export(&failed, SaveTarget::Configured)
                .is_err()
        );
        post.fs.set_writable(&folder, true);
        service
            .save_after_folder_change(failed.id, &folder)
            .unwrap();

        assert!(post.editors.set_dirty(entry.id, 3, true));
        let close = post.editors.request_close(entry.id);
        let quit = post.editors.request_quit();
        assert!(matches!(close, CloseDecision::Prompt(_)));
        assert!(matches!(quit, QuitDecision::Prompt { dirty: 1, .. }));
        tracing::info!(close = ?close, quit = ?quit, "prompts");

        mocks.ui.set_fail(UiMethod::OpenEditor, true);
        let second = service.build_shot(&finish, vec![9; 8], Some(app)).unwrap();
        assert!(service.edit(&second).is_err());
        mocks.ui.set_fail(UiMethod::OpenEditor, false);
        for _ in 0..3 {
            let next = service.build_shot(&finish, vec![9; 8], None).unwrap();
            assert!(matches!(service.edit(&next), Ok(EditOutcome::Created(_))));
            mocks.shots.release(next.id, ShotHolder::Pipeline);
        }
        mocks.ui.set_fail(UiMethod::FocusEditor, true);
        assert_eq!(service.edit(&second), Ok(EditOutcome::LimitReached));
        service.editor_closed(entry.id);
    });

    assert_eq!(post.saved.calls().len(), 1);
    assert!(trace.count("save") >= 3, "no editor save ran");
    assert!(trace.text.contains("editor_entry"), "{}", trace.text);
    assert!(trace.text.contains("focus_editor_failed"), "{}", trace.text);
    assert!(
        !trace.text.contains(SENTINEL),
        "the sentinel leaked into the log:\n{}",
        trace.text
    );
}

#[cfg(feature = "mock")]
#[test]
fn sentinel_never_logged_by_pins() {
    use std::path::{Path, PathBuf};

    use glintshot_core::capture::CaptureId;
    use glintshot_core::capture::controller::FinishAction;
    use glintshot_core::capture::export::{FinishMeta, FinishSource};
    use glintshot_core::capture::mock::{DriverMocks, layout_of, monitor};
    use glintshot_core::clipboard::ClipboardError;
    use glintshot_core::geometry::{MonitorId, PhysRect};
    use glintshot_core::pin::PinId;
    use glintshot_core::post_capture::PostCaptureError;
    use glintshot_core::post_capture::mock::{DEFAULT_FOLDER, PostCaptureMocks};
    use glintshot_core::system::AppIdentity;
    use glintshot_core::ui_port::mock::UiMethod;

    const SENTINEL: &str = "SENTINEL-7f3a";

    let folder = PathBuf::from(format!("/Users/{SENTINEL}/{SENTINEL}"));
    let mut screen = monitor(1, 0.0, 4.0, 3.0, 1.0);
    screen.name = SENTINEL.to_owned();
    let layout = layout_of(vec![screen]);
    let mocks = DriverMocks::new(layout.clone(), 77);
    let post = PostCaptureMocks::new(&mocks, layout);
    post.fs.add_dir(&folder);
    post.settings.set_save_folder(folder.clone()).unwrap();
    let service = post.service();
    let finish = FinishMeta {
        capture: CaptureId(1),
        monitor: MonitorId(1),
        width: 2,
        height: 1,
        action: FinishAction::Pin,
        rect: PhysRect {
            x: 0,
            y: 0,
            width: 2,
            height: 1,
        },
        source: FinishSource::Area,
    };
    let app = AppIdentity {
        pid: 412,
        name: SENTINEL.to_owned(),
        app_id: Some(SENTINEL.to_owned()),
    };

    let ((), trace) = common::capture_trace(|| {
        let pin = || {
            let shot = service
                .build_shot(&finish, vec![9; 8], Some(app.clone()))
                .unwrap();
            service.run(&shot, FinishAction::Pin, None).errors
        };
        assert_eq!(pin(), []);
        let id = PinId(1);
        tracing::info!(pin = ?post.pins.get(id), shot = ?service.pinned_shot(id), "pin_entry");
        service.copy_pin(id).unwrap();
        service.save_pin(id).unwrap();
        post.clipboard.set_fail(Some(ClipboardError::Unavailable));
        assert!(service.copy_pin(id).is_err());
        post.fs.set_writable(&folder, false);
        post.fs.add_dir(Path::new(DEFAULT_FOLDER));
        post.fs.set_writable(Path::new(DEFAULT_FOLDER), false);
        assert!(service.save_pin(id).is_err());
        service.report_pin_failure(id);

        mocks.ui.set_fail(UiMethod::OpenPin, true);
        assert_eq!(pin().len(), 1);
        mocks.ui.set_fail(UiMethod::OpenPin, false);
        while post.pins.len() < 12 {
            assert_eq!(pin(), []);
        }
        assert_eq!(pin(), [PostCaptureError::PinLimit]);
        service.pin_closed(id);
    });

    assert!(trace.text.contains("pin_entry"), "{}", trace.text);
    assert!(trace.text.contains("pin_limit_reached"), "{}", trace.text);
    assert!(
        !trace.text.contains(SENTINEL),
        "the sentinel leaked into the log:\n{}",
        trace.text
    );
}

#[cfg(feature = "mock")]
#[test]
fn sentinel_never_logged_by_text_recognition() {
    use std::sync::Arc;

    use glintshot_core::errors::PlatformError;
    use glintshot_core::geometry::PhysRect;
    use glintshot_core::ocr::mock::{MockOcr, OcrScript};
    use glintshot_core::ocr::{
        OCR_MAX_BOXES_PER_TILE, OCR_MAX_TEXT_BYTES, OCR_TILE_SIDE, OcrEngine, OcrError, OcrLine,
        OcrOutput, OcrRequest, OcrWord, join_lines, merge_lines, tile_plan,
    };

    const SENTINEL: &str = "SENTINEL-TEXT-7f3a";
    const LANGUAGE: &str = "SENTINEL-LANGUAGE-7f3a";

    let bounds = PhysRect {
        x: 1_377,
        y: 77,
        width: 97,
        height: 27,
    };
    let line = |text: &str| OcrLine {
        text: Redacted::new(text.to_owned()),
        bounds,
        words: vec![OcrWord {
            text: Redacted::new(text.to_owned()),
            bounds,
        }],
    };
    let output = |text: &str| OcrOutput {
        lines: vec![line(text)],
    };
    let languages = vec![LANGUAGE.to_owned()];
    let mock = MockOcr::new(languages.clone(), Ok(output(SENTINEL)));
    let plan = tile_plan(2_880, 700, OCR_TILE_SIDE).unwrap();
    let pixels = Arc::new(SENTINEL.as_bytes().repeat(8));

    let read = || {
        let mut parts = Vec::new();
        for tile in &plan.tiles {
            let request = OcrRequest {
                pixels: &pixels,
                stride: 2_880 * 4,
                tile: tile.rect,
                languages: &languages,
                word_seams: &[bounds],
            };
            let answer = mock.recognize(&request, &|| false);
            tracing::info!(request = ?request, answer = ?answer, "ocr");
            match answer {
                Ok(output) => parts.push((*tile, output)),
                Err(error) => {
                    tracing::warn!(error = %error, "ocr_failed");
                    return None;
                }
            }
        }
        let lines = merge_lines(parts);
        let text = join_lines(&lines);
        tracing::info!(lines = ?lines, text = ?text, "ocr_text");
        text
    };

    let ((), trace) = common::capture_trace(|| {
        assert_eq!(read().unwrap().expose(), SENTINEL);

        mock.set_output(Ok(output(" \t")));
        assert_eq!(read(), None);

        for error in [
            OcrError::NoEngine,
            OcrError::LanguageUnavailable,
            OcrError::ImageTooLarge,
            OcrError::Cancelled,
            OcrError::Panicked,
            OcrError::Platform(PlatformError::Unavailable { operation: "ocr" }),
        ] {
            mock.push_script(OcrScript::Answer(Err(error)));
            assert_eq!(read(), None);
            assert!(!format!("{error:?}").contains("7f3a"));
        }

        let most_lines = OCR_MAX_BOXES_PER_TILE / 2;
        let crowded = OcrOutput {
            lines: (0..=most_lines)
                .map(|index| {
                    let mut line = line(SENTINEL);
                    line.bounds.y = i32::try_from(index).unwrap() * 30;
                    line
                })
                .collect(),
        };
        assert_eq!(
            merge_lines(vec![(plan.tiles[0], crowded)]).len(),
            most_lines
        );

        let long = Redacted::new(SENTINEL.repeat(OCR_MAX_TEXT_BYTES / SENTINEL.len() + 1));
        let joined = join_lines(&[long]).unwrap();
        assert_eq!(joined.expose().len(), OCR_MAX_TEXT_BYTES);

        tracing::info!(mock = ?mock, recorded = ?mock.requests(), plan = ?plan, "ocr_mock");
    });

    for code in ["ocr_output_cut", "ocr_text_cut", "ocr_failed", "ocr_mock"] {
        assert!(trace.text.contains(code), "{code}: {}", trace.text);
    }
    let bytes = format!("{:?}", &SENTINEL.as_bytes()[..4]);
    let pixel_list = bytes.trim_matches(['[', ']']);
    for secret in ["SENTINEL", "7f3a", "x: 1377", "width: 97", pixel_list] {
        assert!(
            !trace.text.contains(secret),
            "{secret} leaked into the log:\n{}",
            trace.text
        );
    }
}

#[cfg(feature = "mock")]
#[test]
fn sentinel_never_logged_by_the_text_reader() {
    use std::sync::Arc;

    use glintshot_core::capture::controller::{CaptureMode, ControllerConfig, ControllerEvent};
    use glintshot_core::capture::driver::CaptureDriver;
    use glintshot_core::capture::layout_cell::LayoutCell;
    use glintshot_core::capture::mock::{DriverMocks, layout_of, monitor};
    use glintshot_core::clipboard::ClipboardError;
    use glintshot_core::geometry::PhysRect;
    use glintshot_core::ocr::mock::{MockOcr, OcrScript};
    use glintshot_core::ocr::{
        ExportedPixels, OcrError, OcrLine, OcrOutput, ReadOutcome, TextReader, TextReaderDeps,
    };
    use glintshot_core::post_capture::mock::PostCaptureMocks;

    const SENTINEL: &str = "SENTINEL-TEXT-7f3a";
    const LANGUAGE: &str = "en-SENTINEL-7f3a";

    let layout = layout_of(vec![monitor(1, 0.0, 4.0, 3.0, 2.0)]);
    let mocks = DriverMocks::new(layout.clone(), 77);
    let post = PostCaptureMocks::new(&mocks, layout.clone());
    let driver = Arc::new(CaptureDriver::new(
        mocks.deps(Arc::new(|_| {})),
        ControllerConfig::default(),
        LayoutCell::new(layout),
    ));
    let output = |text: &str| OcrOutput {
        lines: vec![OcrLine {
            text: Redacted::new(text.to_owned()),
            bounds: PhysRect {
                x: 1_377,
                y: 77,
                width: 97,
                height: 27,
            },
            words: Vec::new(),
        }],
    };
    let engine = Arc::new(MockOcr::new(
        vec![LANGUAGE.to_owned()],
        Ok(output(SENTINEL)),
    ));
    let reader = TextReader::new(TextReaderDeps {
        engine: engine.clone(),
        driver: Arc::clone(&driver),
        clipboard: post.clipboard.clone(),
        sound: post.sound.clone(),
        settings: Arc::clone(&post.settings),
        clock: mocks.clock.clone(),
    });
    let read = || {
        mocks.clock.advance(301);
        driver
            .dispatch(ControllerEvent::Trigger {
                mode: CaptureMode::Text,
            })
            .unwrap();
        let capture = driver.active_capture().unwrap();
        let guard = driver.begin_reading(capture, 10_000).unwrap().unwrap();
        let image = ExportedPixels {
            width: 18,
            height: 4,
            rgba: Arc::new(SENTINEL.as_bytes().repeat(16)),
        };
        let outcome = reader.read(guard, image, &[LANGUAGE.to_owned()]);
        tracing::info!(outcome = ?outcome, "read");
        outcome
    };

    let ((), trace) = common::capture_trace(|| {
        assert_eq!(read(), ReadOutcome::Copied { chars: 18 });
        engine.push_script(OcrScript::Answer(Ok(output(" "))));
        assert_eq!(read(), ReadOutcome::NoText);
        engine.push_script(OcrScript::Answer(Err(OcrError::NoEngine)));
        assert_eq!(read(), ReadOutcome::NoEngine);
        engine.push_script(OcrScript::Panic);
        assert_eq!(read(), ReadOutcome::Failed);
        post.clipboard.set_fail(Some(ClipboardError::WriteRejected));
        assert_eq!(read(), ReadOutcome::ClipboardFailed);
    });

    assert_eq!(trace.text.matches("ocr_done").count(), 5, "{}", trace.text);
    let bytes = format!("{:?}", &SENTINEL.as_bytes()[..4]);
    let pixel_list = bytes.trim_matches(['[', ']']);
    for secret in ["SENTINEL", "7f3a", "1377", "width: 97", pixel_list] {
        assert!(
            !trace.text.contains(secret),
            "{secret} leaked into the log:\n{}",
            trace.text
        );
    }
    let calls = format!("{:?}", mocks.ui.calls());
    assert!(!calls.contains("SENTINEL"), "{calls}");
}

#[cfg(feature = "mock")]
#[test]
fn sentinel_never_logged_by_the_types_of_the_picture_reader() {
    use std::sync::Arc;

    use glintshot_core::geometry::PhysRect;
    use glintshot_core::history::PictureLanguages;
    use glintshot_core::i18n::Locale;
    use glintshot_core::ocr::mock::{MockOcr, OcrScript};
    use glintshot_core::ocr::{ExportedPixels, OcrError, OcrLine, OcrOutput, read_tiles};

    const SENTINEL: &str = "SENTINEL-TEXT-7f3a";
    const LANGUAGE: &str = "en-SENTINEL-7f3a";

    let bounds = PhysRect {
        x: 0,
        y: 0,
        width: 18,
        height: 4,
    };
    let output = OcrOutput {
        lines: vec![OcrLine {
            text: Redacted::new(SENTINEL.to_owned()),
            bounds,
            words: Vec::new(),
        }],
    };
    let engine = MockOcr::new(vec![LANGUAGE.to_owned()], Ok(output));
    let image = ExportedPixels {
        width: 18,
        height: 4,
        rgba: Arc::new(SENTINEL.as_bytes().repeat(16)),
    };
    let languages = PictureLanguages {
        app: Locale::En,
        system: vec![LANGUAGE.to_owned()],
    };
    let (found, trace) = common::capture_trace(|| {
        let read = || {
            let (app, system) = (languages.app, &languages.system);
            let found = read_tiles(&engine, &image, app, system, &|| true, &|| {});
            tracing::info!(found = ?found, languages = ?languages, "read");
            found
        };
        let found = read();
        engine.push_script(OcrScript::Answer(Err(OcrError::NoEngine)));
        assert!(read().is_err());
        found
    });

    let text = found.ok().and_then(|found| found.text);
    assert_eq!(text, Some(Redacted::new(SENTINEL.to_owned())));
    assert!(trace.text.contains("system: 1"), "{}", trace.text);
    for secret in ["SENTINEL", "7f3a"] {
        assert!(!trace.text.contains(secret), "{secret}: {}", trace.text);
    }
}

#[test]
fn sentinel_never_logged_by_the_check_of_picture_text() {
    use glintshot_core::history::keep_safe_lines;
    use glintshot_core::sensitive::check_lines;

    const SENTINEL: &str = "SENTINEL-7f3a";
    const CARD: &str = "4111 1111 1111 1111";

    for (text, check, kept) in [
        (format!("a {SENTINEL}\nb"), "Clean", "Text"),
        (
            format!("a {SENTINEL}\npay {CARD} to {SENTINEL} now\nb"),
            "Drop { lines: 1 }",
            "Text",
        ),
        (format!("{SENTINEL}\n{CARD}\n{SENTINEL}"), "Spans", "Hidden"),
    ] {
        let lines: Vec<&str> = text.split('\n').collect();
        let ((), trace) = common::capture_trace(|| {
            let checked = check_lines(&lines);
            let read = keep_safe_lines(&text);
            tracing::info!(?checked, ?read);
        });
        assert!(trace.text.contains(check), "{check}: {}", trace.text);
        assert!(trace.text.contains(kept), "{kept}: {}", trace.text);
        for leak in [SENTINEL, "4111"] {
            assert!(!trace.text.contains(leak), "{leak}: {}", trace.text);
        }
    }
}

#[cfg(feature = "mock")]
#[test]
fn sentinel_never_logged_by_drags() {
    use std::path::Path;
    use std::sync::Arc;

    use glintshot_core::capture::CaptureId;
    use glintshot_core::capture::controller::FinishAction;
    use glintshot_core::capture::export::{FinishMeta, FinishSource};
    use glintshot_core::capture::mock::{DriverMocks, layout_of, monitor};
    use glintshot_core::drag_out::{CardTimer, DragEnd, DragError};
    use glintshot_core::fs_port::FsError;
    use glintshot_core::fs_port::mock::FsOp;
    use glintshot_core::geometry::{LogicalPoint, MonitorId, PhysRect};
    use glintshot_core::post_capture::mock::{DRAG_DIR, PostCaptureMocks};
    use glintshot_core::settings::SettingsPatch;
    use glintshot_core::system::AppIdentity;

    const SENTINEL: &str = "SENTINEL-7f3a";

    let layout = layout_of(vec![monitor(1, 0.0, 4.0, 3.0, 1.0)]);
    let mocks = DriverMocks::new(layout.clone(), 77);
    let post = PostCaptureMocks::new(&mocks, layout);
    let pattern = format!("{SENTINEL} {{app}}");
    post.settings
        .apply(SettingsPatch::SetFilenamePattern(pattern))
        .unwrap();
    let service = Arc::new(post.service());
    let finish = FinishMeta {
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
    let app = AppIdentity {
        pid: 412,
        name: SENTINEL.to_owned(),
        app_id: None,
    };

    let ((), trace) = common::capture_trace(|| {
        let shot = service.build_shot(&finish, vec![9; 8], Some(app)).unwrap();
        assert!(service.run(&shot, FinishAction::Done, None).card_shown);
        let drag = || {
            let card = Arc::clone(&service) as Arc<dyn CardTimer>;
            let started = post
                .drag
                .start(shot.id, LogicalPoint { x: 1.0, y: 1.0 }, card);
            tracing::info!(started = ?started, begun = ?post.drag_source.begun().len(), "drag");
            started.is_ok()
        };
        let files = || post.fs.files_in(Path::new(DRAG_DIR));
        assert!(drag());
        assert!(files()[0].to_string_lossy().contains(SENTINEL));
        post.drag_source.end(0, DragEnd::Dropped);
        assert!(drag());
        post.drag_source.release_button();
        post.drag_source.set_fail(Some(DragError::NotPressed));
        assert!(!drag());
        for file in files() {
            post.fs.fail(FsOp::RemoveFile, &file, FsError::NoSpace);
        }
        post.drag.sweep();
        post.fs
            .fail(FsOp::EnsureDir, Path::new(DRAG_DIR), FsError::NoSpace);
        assert!(!drag());
    });

    for code in ["drag_end_lost", "drag_begin_failed", "drag_cleanup_failed"] {
        assert!(trace.text.contains(code), "{code}: {}", trace.text);
    }
    assert!(
        !trace.text.contains(SENTINEL),
        "the sentinel leaked into the log:\n{}",
        trace.text
    );
}

#[cfg(all(unix, feature = "mock"))]
#[test]
fn sentinel_never_logged_by_history() {
    use glintshot_core::clipboard::{
        ClipboardBackend, ClipboardError, ClipboardFormat, ClipboardWrite, PrivacyMarkers,
    };
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use glintshot_core::errors::PlatformError;
    use glintshot_core::history::mock::MockPictureReader;
    use glintshot_core::history::{PictureDeps, PictureIndexer, PictureLanguages};
    use glintshot_core::i18n::Locale;
    use glintshot_core::image_ops::{PngSpeed, encode_png};
    use glintshot_core::settings::ExcludedApp;
    use glintshot_core::shots::{Shot, ShotId, ShotInit, ShotSource};
    use glintshot_core::store::PictureText;
    use glintshot_core::system::AppIdentity;

    use history_bed::{Bed, EDITOR, NOW, Step, app};

    const SENTINEL: &str = "SENTINEL-7f3a";
    const VAULT: &str = "com.secret.vault";

    let named = |id: &str| AppIdentity {
        name: format!("{SENTINEL} app"),
        ..app(id)
    };
    let source = named(EDITOR);
    let words = |n: usize| {
        (
            ClipboardFormat::PlainText,
            format!("{SENTINEL} words {n}").into_bytes(),
        )
    };
    let link = format!("https://example.com/{SENTINEL}");
    let html = format!("<a href=\"{link}\">{SENTINEL} title</a>").into_bytes();
    let rtf = format!("{{\\rtf1 {SENTINEL}}}").into_bytes();
    let files = format!("/Users/{SENTINEL}/{SENTINEL}.txt\n/tmp/{SENTINEL}").into_bytes();
    let pixels = [83, 78, 84, 255].repeat(6);
    let png = encode_png(&pixels, 3, 2, PngSpeed::Fast).unwrap();
    let copies = vec![
        vec![words(1)],
        vec![
            words(2),
            (ClipboardFormat::Html, html.clone()),
            (ClipboardFormat::Rtf, rtf),
        ],
        vec![
            (ClipboardFormat::PlainText, link.into_bytes()),
            (ClipboardFormat::Html, html),
        ],
        vec![(ClipboardFormat::FileUrls, files)],
        vec![(ClipboardFormat::Png, png.clone())],
    ];

    let bed = Bed::watching();
    let (printed, trace) = common::capture_trace(|| {
        for entries in &copies {
            bed.record_from(entries.clone(), &source);
            bed.record_from(vec![words(0)], &source);
            bed.record_from(entries.clone(), &source);
        }
        assert_eq!(bed.total(), copies.len() as u64 + 1);

        let platform = ClipboardError::Platform(PlatformError::Os {
            operation: "clipboard_read",
            code: 5,
        });
        let failures = [
            ClipboardError::Unavailable,
            ClipboardError::Busy,
            ClipboardError::Denied,
            ClipboardError::TooLarge { len: 9 },
            platform,
        ];
        for step in [Step::Formats, Step::Read, Step::Token] {
            for error in &failures {
                bed.probe.fail_at(Some((step, error.clone())));
                bed.record_from(vec![words(3)], &source);
            }
        }
        bed.probe.fail_at(None);
        bed.events.fail_next(1);
        bed.events.tick();
        bed.copy(vec![words(4)], &source);
        bed.events.tick();
        bed.events.fail_next(2);
        bed.drain();
        bed.probe.panic_on_read(Some(SENTINEL));
        bed.record_from(vec![words(5)], &source);
        bed.probe.panic_on_read(None);

        bed.set_clipboard(|clipboard| {
            let listed = ExcludedApp::new(VAULT.to_owned(), format!("{SENTINEL} vault"));
            clipboard.excluded_apps = vec![listed];
        });
        bed.record_from(vec![words(6)], &named(VAULT));
        bed.set_front(&source);
        let unknown = AppIdentity {
            app_id: None,
            ..source.clone()
        };
        bed.record_from(vec![words(7)], &unknown);
        bed.set_front(&source);
        bed.events.tick();
        let own = format!("{SENTINEL} own");
        bed.tracked
            .write(&ClipboardWrite {
                entries: vec![(ClipboardFormat::PlainText, own.as_bytes())],
                markers: PrivacyMarkers::default(),
            })
            .unwrap();
        bed.set_front(&source);
        bed.events.tick();
        bed.drain();
        bed.set_clipboard(|clipboard| clipboard.types.text = false);
        bed.record_from(vec![words(8)], &source);

        bed.service.record_shot(&Shot::new(ShotInit {
            id: ShotId(1),
            width: 3,
            height: 2,
            monitor: None,
            created_unix_ms: NOW,
            source_app: Some(source.clone()),
            source: ShotSource::Area,
            scale: 1.0,
            place: None,
            rgba: [84, 78, 83, 255].repeat(6),
            png,
        }));
        let text = format!("{SENTINEL} in a picture\n{SENTINEL} 4111 1111 1111 1111");
        let reader = Arc::new(MockPictureReader::answering(move |_, _| {
            Ok(Some(text.clone()))
        }));
        let indexer = PictureIndexer::start(PictureDeps {
            store: bed.store.clone(),
            settings: bed.settings.clone(),
            reader: reader.clone(),
            sink: bed.sink.clone(),
            clock: bed.clock.clone(),
            is_capturing: Arc::new(|| false),
            languages: Arc::new(|| PictureLanguages {
                app: Locale::En,
                system: vec![SENTINEL.to_owned()],
            }),
        });
        let until = |done: &dyn Fn() -> bool| {
            let started = Instant::now();
            while !done() {
                assert!(started.elapsed() < Duration::from_secs(10));
                indexer.wake();
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        bed.db()
            .execute_batch(&format!(
                "CREATE TRIGGER unread BEFORE UPDATE ON items
                 BEGIN SELECT RAISE(ABORT, '{SENTINEL}'); END;"
            ))
            .unwrap();
        until(&|| reader.reads().len() >= 2);
        bed.db().execute_batch("DROP TRIGGER unread").unwrap();
        until(&|| bed.sink.texts_read().len() == 2);
        indexer.stop();
        let unread = "UPDATE items SET ocr_status = 'pending' WHERE image_path IS NOT NULL";
        assert_eq!(bed.db().execute(unread, []), Ok(2));

        let mut previews = String::new();
        let read = PictureText::Text(format!("{SENTINEL} in a picture"));
        while let Some((id, _)) = bed.store.next_unread(None).unwrap() {
            assert_eq!(
                bed.store.set_picture_text(id, bed.store.resets(), &read),
                Ok(true)
            );
            bed.store.image(id).unwrap();
            bed.store.picture_text(id).unwrap();
        }
        for row in bed.rows() {
            previews += &format!("{:?}", bed.store.item_preview(row.id).unwrap());
        }
        assert_eq!(bed.db().execute(unread, []), Ok(2));
        for entry in std::fs::read_dir(&bed.paths.images).unwrap() {
            std::fs::remove_file(entry.unwrap().path()).unwrap();
        }
        assert_eq!(bed.store.next_unread(None), Ok(None));
        bed.db()
            .execute_batch(&format!(
                "CREATE TRIGGER refuse BEFORE INSERT ON items
                 BEGIN SELECT RAISE(ABORT, '{SENTINEL}'); END;"
            ))
            .unwrap();
        bed.set_clipboard(|clipboard| clipboard.types.text = true);
        bed.record_from(vec![words(9)], &source);

        let id = bed.rows()[0].id;
        bed.store.delete(id).unwrap();
        bed.service.removed();
        bed.drain();
        bed.service.cleanup();
        bed.drain();
        let cleared = bed.store.clear(false);
        bed.service.stop();
        format!(
            "{cleared:?} {previews} {read:?} {indexer:?} {reader:?} {:?} {:?} {:?}",
            bed.sink.states(),
            bed.ui.calls(),
            bed.service
        )
    });

    for code in [
        "history_recorded",
        "history_copy_skipped",
        "history_read_failed",
        "history_tick_failed",
        "history_sample_failed",
        "history_pass_panicked",
        "history_record_failed",
        "history_cleaned",
        "history_scrubbed",
        "history_pictures_without_file",
        "picture_read",
        "picture_text_not_stored",
    ] {
        assert!(trace.text.contains(code), "{code}: {}", trace.text);
    }
    let spans: Vec<String> = trace.spans.iter().map(|span| format!("{span:?}")).collect();
    for (place, text) in [
        ("log", &trace.text),
        ("spans", &spans.concat()),
        ("errors", &printed),
    ] {
        assert!(
            !text.contains(SENTINEL),
            "the sentinel leaked into the {place}:\n{text}"
        );
    }
}

#[cfg(all(unix, feature = "mock"))]
#[test]
fn sentinel_never_logged_by_a_paste() {
    use glintshot_core::clipboard::ClipboardFormat;
    use glintshot_core::history::PasteOutcome;

    use flow_bed::{Flow, Twin, error_twins};

    const SENTINEL: &str = "SENTINEL-7f3a";

    let success = Twin {
        name: "success",
        arrange: |_, _| {},
        expected: Ok(PasteOutcome::Pasted),
    };
    for twin in std::iter::once(success).chain(error_twins()) {
        let flow = Flow::new();
        let id = flow.record(vec![
            (ClipboardFormat::PlainText, SENTINEL.into()),
            (ClipboardFormat::Html, format!("<b>{SENTINEL}</b>").into()),
        ]);
        (twin.arrange)(&flow, id);
        let ((pasted, copied), trace) =
            common::capture_trace(|| (flow.open_and_paste(id), flow.shelf.copy_text(id)));
        assert_eq!(pasted, twin.expected, "{}", twin.name);
        for code in ["shelf_paste", "shelf_text_"] {
            assert!(trace.text.contains(code), "{code}: {}", trace.text);
        }

        let error = pasted.as_ref().err().map(ToString::to_string);
        for (place, text) in [
            ("log", trace.text),
            ("spans", format!("{:?}", trace.spans)),
            ("result", format!("{pasted:?} {error:?} {copied:?}")),
            ("toasts", format!("{:?}", flow.toasts())),
        ] {
            assert!(
                !text.contains(SENTINEL),
                "{}: the sentinel leaked into the {place}:\n{text}",
                twin.name
            );
        }
    }
}
