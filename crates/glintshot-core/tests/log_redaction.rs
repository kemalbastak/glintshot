mod common;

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
        bundle_id: Some(SENTINEL.to_owned()),
    }));

    let ((), trace) = common::capture_trace(|| {
        for mode in [
            CaptureMode::Full,
            CaptureMode::Recapture,
            CaptureMode::Recapture,
            CaptureMode::Window,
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
    });
    let service = post.service();
    driver.remember_previous_app(Some(AppIdentity {
        pid: 412,
        name: SENTINEL.to_owned(),
        bundle_id: Some(SENTINEL.to_owned()),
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
