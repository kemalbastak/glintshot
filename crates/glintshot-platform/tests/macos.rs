#![cfg(all(target_os = "macos", feature = "contract"))]
#![allow(clippy::print_stderr)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use glintshot_core::capture::Capturer;
use glintshot_core::capture::window_list::window_targets;
use glintshot_core::clipboard::{
    ClipboardBackend, ClipboardFormat, ClipboardWrite, PrivacyMarkers,
};
use glintshot_core::image_ops::{PngSpeed, encode_png, encode_tiff};
use glintshot_platform::capture::{XcapCapturer, convert_display_pixels, display_color_space};
use glintshot_platform::clipboard::PasteboardBackend;
use glintshot_platform::main_thread::MainJob;
use glintshot_platform::{MainThreadRunner, QueuedRunner};
use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeTIFF};

const S1_RUNS: usize = 50;
const SYNTHETIC_RUNS: usize = 20;

fn p95(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    let rank = (samples.len() * 95).div_ceil(100).max(1);
    samples[rank - 1]
}

#[test]
#[ignore = "needs a display and the Screen Recording permission"]
fn monitor_frame_sizes_match_scale() {
    let capturer = XcapCapturer::new();
    let layout = capturer.monitors().expect("monitor layout");
    for info in layout.monitors() {
        eprintln!(
            "S1 layout monitor={} primary={} logical={}x{}@{},{} scale={} physical={}x{}",
            info.id.0,
            info.is_primary,
            info.logical.width,
            info.logical.height,
            info.logical.x,
            info.logical.y,
            info.scale.get(),
            info.physical.width,
            info.physical.height
        );
    }
    let frames = capturer.capture_all(&layout).expect("capture_all");
    assert_eq!(frames.len(), layout.monitors().len());
    for frame in &frames {
        let info = layout.get(frame.monitor).expect("frame monitor in layout");
        let expected_width = (info.logical.width * info.scale.get()).round() as u32;
        let expected_height = (info.logical.height * info.scale.get()).round() as u32;
        eprintln!(
            "S1 size monitor={} logical={}x{} scale={} frame={}x{} expected={}x{}",
            frame.monitor.0,
            info.logical.width,
            info.logical.height,
            info.scale.get(),
            frame.width,
            frame.height,
            expected_width,
            expected_height
        );
        assert_eq!(frame.width, expected_width);
        assert_eq!(frame.height, expected_height);
    }
}

#[test]
#[ignore = "needs a display and the Screen Recording permission"]
fn window_list_has_no_own_window() {
    let capturer = XcapCapturer::new();
    let layout = capturer.monitors().expect("monitor layout");
    let started = Instant::now();
    let windows = capturer.windows(&layout).expect("window list");
    let list_ms = started.elapsed().as_secs_f64() * 1_000.0;
    let pids: BTreeMap<u32, u32> = windows.iter().map(|w| (w.id, w.pid)).collect();
    assert_eq!(pids.len(), windows.len(), "window ids repeat");
    assert!(
        windows
            .iter()
            .all(|w| w.title.is_none() && w.app_name.is_none())
    );

    let space = capturer.desktop_space();
    let targets = window_targets(&windows, &layout, space, std::process::id());
    let front = targets.first().expect("open a window to run this test");
    let front_pid = pids[&front.id];
    let others = window_targets(&windows, &layout, space, front_pid);
    assert!(others.iter().all(|target| pids[&target.id] != front_pid));
    eprintln!(
        "window list raw={} targets={} without_front_app={} list_ms={list_ms:.1}",
        windows.len(),
        targets.len(),
        others.len()
    );
}

#[test]
#[ignore = "needs a display and the Screen Recording permission"]
fn single_monitor_capture_matches_the_layout() {
    let capturer = XcapCapturer::new();
    let layout = capturer.monitors().expect("monitor layout");
    for info in layout.monitors() {
        let frame = capturer
            .capture_monitor(&layout, info.id)
            .expect("capture_monitor");
        assert_eq!(frame.monitor, info.id);
        assert_eq!(
            (frame.width, frame.height),
            (info.physical.width, info.physical.height)
        );
    }
}

fn png_dimensions(png: &[u8]) -> (u32, u32) {
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&png[12..16], b"IHDR");
    let read = |at: usize| u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]);
    (read(16), read(20))
}

#[test]
#[ignore = "writes the general pasteboard of the logged-in user"]
fn clipboard_write_readback_dims() {
    let (width, height) = (37_u32, 23_u32);
    let rgba: Vec<u8> = (0..width * height * 4).map(|i| (i % 251) as u8).collect();
    let png = encode_png(&rgba, width, height, PngSpeed::Fast).expect("png");
    let tiff = encode_tiff(&rgba, width, height).expect("tiff");
    let runner: Arc<dyn MainThreadRunner> = Arc::new(QueuedRunner::new(
        Arc::new(|job: MainJob| {
            job();
            Ok(())
        }),
        Arc::new(|| true),
    ));
    let backend = PasteboardBackend::new(runner);
    let before = backend.change_token().expect("change token");

    let token = backend
        .write(&ClipboardWrite {
            entries: vec![
                (ClipboardFormat::Png, png.as_slice()),
                (ClipboardFormat::Tiff, tiff.as_slice()),
            ],
            markers: PrivacyMarkers::default(),
        })
        .expect("pasteboard write");

    assert!(token > before);
    let pasteboard = NSPasteboard::generalPasteboard();
    let read_png = pasteboard
        .dataForType(unsafe { NSPasteboardTypePNG })
        .expect("public.png on the pasteboard")
        .to_vec();
    assert_eq!(png_dimensions(&read_png), (width, height));
    assert!(
        pasteboard
            .dataForType(unsafe { NSPasteboardTypeTIFF })
            .is_some()
    );
    eprintln!(
        "clipboard readback {width}x{height} png_bytes={}",
        read_png.len()
    );
}

#[test]
#[ignore = "needs a display and the Screen Recording permission"]
fn display_color_space_recorded() {
    let capturer = XcapCapturer::new();
    let layout = capturer.monitors().expect("monitor layout");
    for info in layout.monitors() {
        let space = display_color_space(info.id.0).expect("display colour space");
        eprintln!(
            "S1 colour monitor={} name={:?} icc_description={:?} icc_len={} wide_gamut={} profile={:?}",
            info.id.0,
            space.name,
            space.icc_description,
            space.icc_len,
            space.wide_gamut,
            space.profile()
        );
        let (width, height) = (info.physical.width, info.physical.height);
        let synthetic: Vec<u8> = (0..width as usize * height as usize * 4)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        let mut convert_ms = Vec::with_capacity(SYNTHETIC_RUNS);
        let mut path = None;
        for _ in 0..SYNTHETIC_RUNS {
            let input = synthetic.clone();
            let started = Instant::now();
            let (out, profile, taken) =
                convert_display_pixels(info.id.0, input, width, height).expect("convert");
            convert_ms.push(started.elapsed().as_secs_f64() * 1_000.0);
            assert_eq!(out.len(), synthetic.len());
            assert_eq!(profile, space.profile());
            path = Some(taken);
        }
        eprintln!(
            "S1 synthetic-convert monitor={} pixels={}x{} path={:?} runs={} p95_ms={:.1} median_ms={:.1}",
            info.id.0,
            width,
            height,
            path,
            SYNTHETIC_RUNS,
            p95(convert_ms.clone()),
            {
                convert_ms.sort_by(f64::total_cmp);
                convert_ms[convert_ms.len() / 2]
            }
        );
    }

    let mut totals = Vec::with_capacity(S1_RUNS);
    let mut captures = Vec::with_capacity(S1_RUNS * layout.monitors().len());
    let mut converts = Vec::with_capacity(S1_RUNS * layout.monitors().len());
    let mut last = Vec::new();
    for _ in 0..S1_RUNS {
        let started = Instant::now();
        let (frames, stats) = capturer
            .capture_all_with_stats(&layout)
            .expect("capture_all_with_stats");
        totals.push(started.elapsed().as_secs_f64() * 1_000.0);
        drop(frames);
        captures.extend(stats.iter().map(|s| s.capture_ms));
        converts.extend(stats.iter().map(|s| s.convert_ms));
        last = stats;
    }
    for stat in &last {
        let space = display_color_space(stat.monitor.0).expect("display colour space");
        assert_eq!(stat.profile, space.profile());
        eprintln!(
            "S1 run monitor={} pixels={}x{} profile={:?} path={:?}",
            stat.monitor.0, stat.width, stat.height, stat.profile, stat.path
        );
    }
    eprintln!(
        "S1 timing runs={} total_p95_ms={:.1} capture_p95_ms={:.1} convert_p95_ms={:.1} total_median_ms={:.1}",
        S1_RUNS,
        p95(totals.clone()),
        p95(captures),
        p95(converts),
        {
            let mut sorted = totals;
            sorted.sort_by(f64::total_cmp);
            sorted[sorted.len() / 2]
        }
    );
}
