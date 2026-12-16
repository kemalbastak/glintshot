#![cfg(all(unix, feature = "mock"))]

#[path = "history_recorder/bed.rs"]
mod bed;
mod common;

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::Duration;

use glintshot_core::capture::controller::ToastKey;
use glintshot_core::clipboard::{
    ClipSample, ClipboardBackend, ClipboardError, ClipboardFormat, ClipboardKind, ClipboardWrite,
    PrivacyMarkers,
};
use glintshot_core::errors::PlatformError;
use glintshot_core::fs_port::FsError;
use glintshot_core::history::Wake;
use glintshot_core::history::limits::{IMAGE_BUDGET_BYTES, IMAGE_MAX_LEN};
use glintshot_core::image_ops::{PngSpeed, encode_png, encode_tiff};
use glintshot_core::settings::ExcludedApp;
use glintshot_core::shots::{Shot, ShotId, ShotInit, ShotSource};
use glintshot_core::spans::SPAN_CLIP_RECORD;
use glintshot_core::store::HistoryError;
use glintshot_core::system::AppIdentity;
use rusqlite::params;

use bed::{Bed, EDITOR, NOW, Setup, Step, app, text};
use common::capture_trace;
use common::test_fs::TestFs;

const VAULT: &str = "com.secret.vault";
const SENTINEL: &str = "SENTINEL-7f3a";
const DAY_MS: u64 = 86_400_000;
const WAIT: Duration = Duration::from_secs(10);
const RACE_ROUNDS: usize = 200;
const STOP_MUST_OUTLAST: Duration = Duration::from_millis(100);

fn pixels(shade: u8, width: u32, height: u32) -> Vec<u8> {
    [shade, 90, 40, 255].repeat((width * height) as usize)
}

#[cfg(test)]
fn png(shade: u8, width: u32, height: u32) -> Vec<u8> {
    encode_png(&pixels(shade, width, height), width, height, PngSpeed::Fast).unwrap()
}

fn picture(shade: u8) -> Vec<(ClipboardFormat, Vec<u8>)> {
    vec![(ClipboardFormat::Png, png(shade, 4, 3))]
}

fn own(format: ClipboardFormat, bytes: &[u8]) -> ClipboardWrite<'_> {
    ClipboardWrite {
        entries: vec![(format, bytes)],
        markers: PrivacyMarkers::default(),
    }
}

fn excluding_the_vault(bed: &Bed) {
    bed.set_clipboard(|clipboard| {
        clipboard.excluded_apps = vec![ExcludedApp::new(VAULT.to_owned(), "Vault".to_owned())];
    });
}

fn play_copies(bed: &Bed, on: bool) {
    bed.set_clipboard(|clipboard| clipboard.copy_sound = on);
}

fn image_temp_file(op: &str, path: &std::path::Path) -> bool {
    op == "write_new" && path.extension().is_some_and(|end| end == "tmp")
}

fn logged_once(trace: &str, code: &str, level: &str) {
    let lines: Vec<&str> = trace.lines().filter(|line| line.contains(code)).collect();
    assert_eq!(lines.len(), 1, "{code} in {trace}");
    assert!(lines[0].contains(level), "{}", lines[0]);
}

#[cfg(test)]
fn shot(shade: u8) -> Shot {
    let rgba = pixels(shade, 3, 2);
    Shot::new(ShotInit {
        id: ShotId(1),
        width: 3,
        height: 2,
        monitor: None,
        created_unix_ms: NOW,
        source_app: Some(app("com.example.browser")),
        source: ShotSource::Area,
        scale: 2.0,
        place: None,
        png: encode_png(&rgba, 3, 2, PngSpeed::Default).unwrap(),
        rgba,
    })
}

#[test]
fn ten_changes_ten_passes() {
    let bed = Bed::watching();
    for n in 0..10 {
        bed.record(text(&format!("copy {n}")));
    }
    let newest_first: Vec<String> = (0..10).rev().map(|n| format!("copy {n}")).collect();
    assert_eq!(bed.texts(), newest_first);
    let told: Vec<u64> = bed
        .sink
        .states()
        .iter()
        .map(|state| state.counts.total)
        .collect();
    assert_eq!(told, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
}

#[test]
fn settle_last_wins() {
    let bed = Bed::watching();
    for n in 1..=5 {
        bed.copy(text(&format!("state {n}")), &app(EDITOR));
        bed.events.tick();
        assert_eq!(bed.service.step(Wake::Signal), Some(50));
        bed.clock.advance(10);
    }
    assert!(bed.probe.reads().is_empty());
    assert_eq!(bed.service.step(Wake::Timeout), Some(40));
    bed.clock.advance(40);
    assert_eq!(bed.service.step(Wake::Timeout), None);
    assert_eq!(bed.texts(), ["state 5"]);
    assert_eq!(bed.probe.read_formats(), [ClipboardFormat::PlainText]);
}

#[test]
fn trail_three_positions() {
    for (case, vault_at) in [
        ("tick before", Some(0)),
        ("detecting tick", Some(1)),
        ("after settle", Some(2)),
        ("nowhere", None),
    ] {
        let bed = Bed::watching();
        excluding_the_vault(&bed);
        let front = |position: usize, id: &str| {
            if vault_at == Some(position) {
                app(VAULT)
            } else {
                app(id)
            }
        };
        bed.clock.advance(250);
        bed.set_front(&front(0, "com.example.before"));
        bed.events.tick();
        bed.clock.advance(250);
        bed.copy(text("copied"), &front(1, "com.example.detecting"));
        bed.events.tick();
        assert_eq!(bed.service.step(Wake::Signal), Some(50), "{case}");
        bed.set_front(&front(2, "com.example.after"));
        bed.clock.advance(50);
        assert_eq!(bed.service.step(Wake::Timeout), None, "{case}");

        let rows = bed.rows();
        if vault_at.is_some() {
            assert!(rows.is_empty(), "{case}");
            assert!(bed.probe.reads().is_empty(), "{case}");
        } else {
            assert_eq!(rows.len(), 1, "{case}");
            assert_eq!(rows[0].app.as_deref(), Some("App com.example.detecting"));
        }
    }
}

#[test]
fn trail_incomplete() {
    for (case, gap_ms, exclusion, rows) in [
        ("gap at the limit", 1_000, true, 1),
        ("gap above the limit", 1_001, true, 0),
        ("gap above the limit, nothing excluded", 1_001, false, 1),
    ] {
        let bed = Bed::watching();
        bed.set_clipboard(|clipboard| clipboard.skip_password_managers = exclusion);
        bed.events.tick();
        bed.clock.advance(gap_ms);
        bed.copy(text("copied"), &app(EDITOR));
        bed.events.tick();
        bed.drain();
        assert_eq!(bed.total(), rows, "{case}");
        assert_eq!(bed.probe.reads().len() as u64, rows, "{case}");
    }
}

#[test]
fn a_failed_tick_is_no_tick() {
    let bed = Bed::watching();
    bed.events.tick();
    for _ in 0..4 {
        bed.clock.advance(250);
        bed.events.fail_next(1);
        bed.events.tick();
    }
    bed.clock.advance(1);
    bed.copy(text("source unseen"), &app(EDITOR));
    bed.events.tick();
    bed.drain();
    assert_eq!(bed.total(), 0);
    assert!(bed.probe.reads().is_empty());

    bed.clock.advance(400);
    bed.events.fail_next(1);
    bed.events.tick();
    bed.clock.advance(400);
    bed.copy(text("source seen"), &app(EDITOR));
    bed.events.tick();
    bed.drain();
    assert_eq!(bed.texts(), ["source seen"]);
}

#[test]
fn a_change_after_settle_restarts() {
    let bed = Bed::watching();
    bed.copy(text("first"), &app(EDITOR));
    bed.events.tick();
    assert_eq!(bed.service.step(Wake::Signal), Some(50));
    bed.clock.advance(50);
    bed.copy(text("second"), &app(EDITOR));
    assert_eq!(bed.service.step(Wake::Timeout), Some(50));
    assert_eq!(bed.total(), 0);
    assert!(bed.probe.reads().is_empty());
    bed.clock.advance(50);
    assert_eq!(bed.service.step(Wake::Timeout), None);
    assert_eq!(bed.texts(), ["second"]);
}

#[test]
fn a_change_during_the_read_restarts() {
    let bed = Bed::watching();
    bed.copy(text("torn"), &app(EDITOR));
    bed.events.tick();
    let (mock, events) = (bed.mock.clone(), bed.events.clone());
    bed.probe.after_next_read(move || {
        let token = mock.copy(text("whole"));
        events.set_sample(Ok(ClipSample {
            token,
            apps: vec![app(EDITOR)],
        }));
    });
    bed.drain();
    assert_eq!(bed.texts(), ["whole"]);
}

#[test]
fn a_privacy_marker_added_during_the_read_is_respected() {
    let bed = Bed::watching();
    bed.copy(text(SENTINEL), &app(EDITOR));
    bed.events.tick();
    let mock = bed.mock.clone();
    bed.probe.after_next_read(move || {
        mock.add_format("org.nspasteboard.ConcealedType");
    });
    bed.drain();
    assert_eq!(bed.probe.read_formats(), [ClipboardFormat::PlainText]);
    assert_eq!(bed.total(), 0);
}

#[test]
fn skipped_copy_leaves_nothing() {
    type Arrange = fn(&Bed);
    let cases: [(&str, Arrange); 5] = [
        ("disabled", |bed| {
            bed.copy(text(SENTINEL), &app(EDITOR));
            bed.events.tick();
            bed.set_clipboard(|clipboard| clipboard.enabled = false);
        }),
        ("excluded app", |bed| {
            excluding_the_vault(bed);
            bed.copy(text(SENTINEL), &app(VAULT));
            bed.events.tick();
        }),
        ("unknown source", |bed| {
            let unknown = AppIdentity {
                app_id: None,
                ..app(EDITOR)
            };
            bed.copy(text(SENTINEL), &unknown);
            bed.events.tick();
        }),
        ("privacy marker", |bed| {
            let mut entries = text(SENTINEL);
            let marker = "org.nspasteboard.ConcealedType".to_owned();
            entries.push((ClipboardFormat::Custom(marker), Vec::new()));
            bed.copy(entries, &app(EDITOR));
            bed.events.tick();
        }),
        ("own write", |bed| {
            let write = own(ClipboardFormat::PlainText, SENTINEL.as_bytes());
            bed.tracked.write(&write).unwrap();
            bed.set_front(&app(EDITOR));
            bed.events.tick();
        }),
    ];
    for (case, arrange) in cases {
        let bed = Bed::watching();
        play_copies(&bed, true);
        bed.events.tick();
        arrange(&bed);
        bed.drain();
        assert_eq!(bed.total(), 0, "{case}");
        assert_eq!(bed.files(), (0, 0), "{case}");
        assert!(bed.probe.reads().is_empty(), "{case}");
        assert_eq!(bed.all_toasts(), 0, "{case}");
        assert_eq!(bed.sound.copies(), 0, "{case}");

        bed.set_clipboard(|clipboard| clipboard.enabled = true);
        bed.set_front(&app(EDITOR));
        bed.record(text("kept"));
        assert_eq!(bed.texts(), ["kept"], "{case}");
        assert_eq!(bed.sound.copies(), 1, "{case}");
    }
}

#[test]
fn a_stored_copy_plays_one_sound_after_the_store_answered() {
    let bed = Bed::watching();
    play_copies(&bed, true);
    let rows_at_sound = Arc::new(Mutex::new(Vec::new()));
    let (seen, store) = (rows_at_sound.clone(), bed.store.clone());
    bed.sound.set_hook(Arc::new(move |_| {
        seen.lock().unwrap().push(store.counts().unwrap().total);
    }));
    for words in ["first", "first", "second"] {
        bed.record(text(words));
    }
    assert_eq!(*rows_at_sound.lock().unwrap(), [1, 1, 2]);
    assert_eq!((bed.sound.copies(), bed.sound.plays()), (3, 0));
}

#[test]
fn the_copy_sound_follows_its_switch_while_running() {
    let bed = Bed::watching();
    bed.record(text("by default"));
    assert_eq!(bed.sound.copies(), 0);
    for (on, copies) in [(true, 1), (false, 1)] {
        play_copies(&bed, on);
        bed.record(text(&format!("switched {on}")));
        assert_eq!(bed.sound.copies(), copies, "{on}");
    }
}

#[test]
fn a_copy_that_gets_no_row_is_silent() {
    type Gate = fn(&str, &std::path::Path) -> Result<(), FsError>;
    type Arrange = fn(&Bed);
    let open: Gate = |_, _| Ok(());
    let cases: [(&str, Gate, Arrange); 4] = [
        ("type off", open, |bed| {
            bed.set_clipboard(|clipboard| clipboard.types.text = false);
            bed.record(text("words"));
        }),
        (
            "full disk",
            |_, _| Err(FsError::NoSpace),
            |bed| {
                bed.record(text("words"));
            },
        ),
        ("images full", open, |bed| {
            fill_the_image_budget(bed);
            bed.record(picture(1));
            assert_eq!(bed.toasts(ToastKey::HistoryImagesFull), 1);
        }),
        (
            "damaged database that cannot be replaced",
            |op, _| match op {
                "rename" => Err(FsError::PermissionDenied),
                _ => Ok(()),
            },
            |bed| {
                fs::create_dir_all(&bed.paths.dir).unwrap();
                fs::write(&bed.paths.db, b"not a database ".repeat(1_000)).unwrap();
                let ((), trace) = capture_trace(|| bed.record(text("words")));
                logged_once(&trace.text, "history_record_failed", "DEBUG");
            },
        ),
    ];
    for (case, gate, arrange) in cases {
        let bed = Bed::with(Setup {
            fs: TestFs::gated(gate),
            ..Setup::default()
        });
        bed.watch();
        play_copies(&bed, true);
        arrange(&bed);
        assert_eq!(bed.sound.copies(), 0, "{case}");
    }
}

#[test]
fn a_failing_copy_sound_is_logged_and_the_recorder_goes_on() {
    let bed = Bed::watching();
    play_copies(&bed, true);
    bed.sound.set_fail(true);
    let ((), trace) = capture_trace(|| bed.record(text(SENTINEL)));
    logged_once(&trace.text, "sound_failed", "WARN");
    assert!(!trace.text.contains(SENTINEL), "{}", trace.text);
    bed.sound.set_fail(false);
    bed.record(text("next"));
    assert_eq!(bed.texts(), ["next", SENTINEL]);
    assert_eq!(bed.sound.copies(), 1);
}

#[test]
fn a_burst_plays_once_for_each_stored_state() {
    let bed = Bed::watching();
    play_copies(&bed, true);
    for n in 0..20 {
        bed.copy(text(&format!("burst {n}")), &app(EDITOR));
        bed.events.tick();
        bed.service.step(Wake::Signal);
        bed.clock.advance(20);
    }
    bed.drain();
    let stored = bed.total();
    assert!((1..20).contains(&stored), "{stored}");
    assert_eq!(u64::from(bed.sound.copies()), stored);
}

#[test]
fn the_history_marker_is_the_only_read_before_the_filter() {
    let marker = ClipboardFormat::Custom("CanIncludeInClipboardHistory".to_owned());
    for (value, reads) in [(0_u32, 1), (1, 2)] {
        let bed = Bed::watching();
        let mut entries = text("marked");
        entries.push((marker.clone(), value.to_le_bytes().to_vec()));
        bed.record(entries);
        let read = bed.probe.reads();
        assert_eq!(read.len(), reads, "{value}");
        assert_eq!(read[0], (marker.clone(), 4));
        assert_eq!(bed.total(), u64::from(value));
    }
}

#[test]
fn panic_in_pass() {
    let bed = Bed::watching();
    bed.probe.panic_on_read(Some(SENTINEL));
    let ((), trace) = capture_trace(|| bed.record(text("lost to the backend")));
    logged_once(&trace.text, "history_pass_panicked", "ERROR");
    assert!(!trace.text.contains(SENTINEL), "{}", trace.text);
    bed.probe.panic_on_read(None);

    bed.clock.panic_on_wall_time(true);
    let ((), trace) = capture_trace(|| bed.record(text("lost to the store")));
    logged_once(&trace.text, "history_pass_panicked", "ERROR");
    bed.clock.panic_on_wall_time(false);

    assert_eq!(bed.total(), 0);
    bed.record(text("kept"));
    assert_eq!(bed.texts(), ["kept"]);
}

#[test]
fn own_write_skipped() {
    let bed = Bed::watching();
    bed.record(text("shared"));
    let first_use = bed.rows()[0].used_at;

    bed.events.tick();
    let write = own(ClipboardFormat::PlainText, b"shared");
    bed.tracked.write(&write).unwrap();
    bed.set_front(&app(EDITOR));
    bed.events.tick();
    bed.drain();
    assert_eq!((bed.total(), bed.rows()[0].used_at), (1, first_use));

    bed.record(text("shared"));
    assert_eq!(bed.total(), 1);
    assert!(bed.rows()[0].used_at > first_use);
}

#[test]
fn read_errors() {
    let platform = ClipboardError::Platform(PlatformError::Os {
        operation: "clipboard_read",
        code: 5,
    });
    for step in [Step::Formats, Step::Read, Step::Token] {
        for error in [
            ClipboardError::Unavailable,
            ClipboardError::Busy,
            platform.clone(),
        ] {
            let case = format!("{step:?} {error:?}");
            let bed = Bed::watching();
            bed.probe.fail_at(Some((step, error)));
            bed.record(text("unreadable"));
            assert_eq!((bed.total(), bed.all_toasts()), (0, 0), "{case}");
            assert!(!bed.service.read_denied(), "{case}");

            bed.probe.fail_at(None);
            bed.record(text("readable"));
            assert_eq!(bed.texts(), ["readable"], "{case}");
        }
    }
}

#[test]
fn nothing_to_store_is_no_row() {
    let bed = Bed::watching();
    for entries in [Vec::new(), text(" \n\t")] {
        bed.record(entries);
        assert_eq!((bed.total(), bed.all_toasts()), (0, 0));
    }
    bed.record(text("something"));
    assert_eq!(bed.texts(), ["something"]);
}

#[test]
fn a_failed_sample_after_settle_is_retried_once() {
    for (failures, rows) in [(1, 1), (2, 0)] {
        let bed = Bed::watching();
        bed.events.tick();
        bed.copy(text("copied"), &app(EDITOR));
        bed.events.tick();
        assert_eq!(bed.service.step(Wake::Signal), Some(50));
        bed.clock.advance(50);
        bed.events.fail_next(failures);
        assert_eq!(bed.service.step(Wake::Timeout), None, "{failures}");
        assert_eq!(bed.total(), rows, "{failures}");

        bed.record(text("next"));
        assert_eq!(bed.total(), rows + 1, "{failures}");
    }
}

#[test]
fn denied_flag() {
    let bed = Bed::watching();
    let denied = |bed: &Bed| -> Vec<bool> {
        let states = bed.sink.states();
        states.iter().map(|state| state.read_denied).collect()
    };
    bed.probe
        .fail_at(Some((Step::Read, ClipboardError::Denied)));
    bed.record(text("first denied"));
    bed.record(text("second denied"));
    assert!(bed.service.read_denied());
    assert_eq!(denied(&bed), [true]);
    assert_eq!((bed.total(), bed.all_toasts()), (0, 0));

    let sampled = bed.events.samples();
    assert!(bed.events.is_subscribed());
    bed.events.tick();
    assert_eq!(bed.events.samples(), sampled + 1);

    bed.probe.fail_at(None);
    bed.record(text("readable"));
    bed.record(text("readable again"));
    assert!(!bed.service.read_denied());
    assert_eq!(denied(&bed), [true, false, false, false]);
    assert_eq!(bed.sink.states().last().unwrap().counts.total, 2);
}

#[test]
fn save_off() {
    let bed = Bed::watching();
    bed.record(text("before"));

    bed.set_clipboard(|clipboard| clipboard.enabled = false);
    bed.service.settings_changed();
    assert_eq!(bed.service.step(Wake::Signal), None);
    assert!(!bed.events.is_subscribed());
    let sampled = bed.events.samples();
    bed.copy(text("while off"), &app(EDITOR));
    bed.events.tick();
    bed.drain();
    assert_eq!(bed.events.samples(), sampled);

    bed.set_clipboard(|clipboard| clipboard.enabled = true);
    bed.service.settings_changed();
    bed.drain();
    assert!(bed.events.is_subscribed());
    bed.events.tick();
    bed.drain();
    assert_eq!(bed.texts(), ["before"]);

    bed.record(text("after"));
    assert_eq!(bed.texts(), ["after", "before"]);
}

#[test]
fn baseline() {
    let bed = Bed::new();
    bed.copy(text("copied before the start"), &app(EDITOR));
    bed.watch();
    bed.events.tick();
    bed.drain();
    assert_eq!(bed.total(), 0);
    assert!(bed.probe.reads().is_empty());

    bed.record(text("copied after"));
    assert_eq!(bed.texts(), ["copied after"]);
}

#[test]
fn read_order() {
    use ClipboardFormat::{FileUrls, Html, PlainText, Png, Rtf, Tiff};
    let png = png(9, 4, 3);
    let tiff = encode_tiff(&pixels(9, 4, 3), 4, 3).unwrap();
    let html = b"<b>plain words</b>".to_vec();
    let rtf = br"{\rtf1 plain words}".to_vec();
    let cases = [
        (
            "files win",
            vec![
                (FileUrls, b"/tmp/a.txt\n/tmp/b.txt".to_vec()),
                (PlainText, b"a.txt".to_vec()),
                (Png, png.clone()),
            ],
            ClipboardKind::File,
            vec![FileUrls],
        ),
        (
            "words keep their alternates and leave the image",
            vec![
                (PlainText, b"plain words".to_vec()),
                (Html, html.clone()),
                (Rtf, rtf),
                (Png, png.clone()),
            ],
            ClipboardKind::RichText,
            vec![PlainText, Html, Rtf],
        ),
        (
            "a link gives way to its image",
            vec![
                (PlainText, b"https://example.com/a.png".to_vec()),
                (Html, html),
                (Png, png.clone()),
            ],
            ClipboardKind::Image,
            vec![PlainText, Png],
        ),
        (
            "png before tiff",
            vec![(Tiff, tiff.clone()), (Png, png)],
            ClipboardKind::Image,
            vec![Png],
        ),
        (
            "tiff alone",
            vec![(Tiff, tiff)],
            ClipboardKind::Image,
            vec![Tiff],
        ),
    ];
    for (case, entries, kind, reads) in cases {
        let bed = Bed::watching();
        bed.record(entries);
        let rows = bed.rows();
        assert_eq!(rows.len(), 1, "{case}");
        assert_eq!(rows[0].kind, kind, "{case}");
        assert_eq!(bed.probe.read_formats(), reads, "{case}");
    }
}

#[test]
fn png_and_tiff_of_one_picture_are_one_row() {
    let bed = Bed::watching();
    bed.record(picture(9));
    let tiff = encode_tiff(&pixels(9, 4, 3), 4, 3).unwrap();
    bed.record(vec![(ClipboardFormat::Tiff, tiff)]);
    assert_eq!((bed.total(), bed.files()), (1, (1, 1)));
}

#[cfg(test)]
fn tiff_claiming(width: u32, height: u32) -> Vec<u8> {
    let mut tiff = encode_tiff(&pixels(1, 1, 1), 1, 1).unwrap();
    let directory = u32::from_le_bytes(tiff[4..8].try_into().unwrap()) as usize;
    let entries = usize::from(u16::from_le_bytes(
        tiff[directory..directory + 2].try_into().unwrap(),
    ));
    for entry in 0..entries {
        let at = directory + 2 + entry * 12;
        let value = match u16::from_le_bytes(tiff[at..at + 2].try_into().unwrap()) {
            256 => width,
            257 | 278 => height,
            _ => continue,
        };
        tiff[at + 8..at + 12].copy_from_slice(&value.to_le_bytes());
    }
    tiff
}

#[test]
fn image_limits() {
    let bed = Bed::watching();
    bed.probe.report_image_len(Some(IMAGE_MAX_LEN + 1));
    bed.record(picture(1));
    assert_eq!(bed.total(), 0);

    let mut linked = text("https://example.com/big.png");
    linked.extend(picture(1));
    bed.record(linked);
    let rows = bed.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].kind, ClipboardKind::Link);

    bed.probe.report_image_len(None);
    bed.record(vec![(ClipboardFormat::Tiff, tiff_claiming(20_000, 10_001))]);
    assert_eq!((bed.total(), bed.files()), (1, (0, 0)));

    bed.record(picture(1));
    assert_eq!((bed.total(), bed.files()), (2, (1, 1)));
}

#[test]
fn an_image_above_50_megapixels_is_stored_reduced() {
    let bed = Bed::watching();
    bed.record(vec![(ClipboardFormat::Png, png(2, 7_500, 6_800))]);
    let rows = bed.rows();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].reduced);
}

#[test]
fn shot_rows() {
    for (enabled, images, rows) in [(true, true, 1), (false, true, 0), (true, false, 0)] {
        let case = format!("enabled {enabled}, images {images}");
        let bed = Bed::watching();
        bed.set_clipboard(|clipboard| {
            clipboard.enabled = enabled;
            clipboard.types.image = images;
        });
        let shot = shot(40);
        bed.service.record_shot(&shot);
        assert_eq!(bed.total(), rows as u64, "{case}");
        assert_eq!(bed.files(), (rows, rows), "{case}");
        if rows == 1 {
            let row = &bed.rows()[0];
            assert_eq!(row.kind, ClipboardKind::Screenshot);
            assert_eq!(row.app.as_deref(), Some("App com.example.browser"));
            let stored = bed.store.content(row.id).unwrap().png.unwrap();
            assert_ne!(shot.png(), png(40, 3, 2));
            assert_eq!(stored, shot.png());
            assert_eq!(bed.store.item_preview(row.id).unwrap().scale, Some(2.0));
            assert_eq!(bed.sink.states().last().unwrap().counts.total, 1);
        }
    }
}

#[test]
fn a_capture_copied_to_the_clipboard_is_one_screenshot_row() {
    let bed = Bed::watching();
    let shot = shot(40);
    bed.events.tick();
    bed.tracked
        .write(&own(ClipboardFormat::Png, shot.png()))
        .unwrap();
    bed.set_front(&app(EDITOR));
    play_copies(&bed, true);
    bed.service.record_shot(&shot);
    bed.events.tick();
    bed.drain();
    assert_eq!(bed.sound.copies(), 0);
    let rows = bed.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].kind, ClipboardKind::Screenshot);
    assert!(bed.probe.reads().is_empty());
}

#[test]
fn a_shot_the_store_refuses_is_dropped() {
    let bed = Bed::with(Setup {
        fs: TestFs::gated(|op, path| {
            if image_temp_file(op, path) {
                Err(FsError::PermissionDenied)
            } else {
                Ok(())
            }
        }),
        ..Setup::default()
    });
    bed.watch();
    bed.service.record_shot(&shot(40));
    assert_eq!((bed.total(), bed.files(), bed.all_toasts()), (0, (0, 0), 0));
    bed.record(text("kept"));
    assert_eq!(bed.texts(), ["kept"]);
}

#[test]
fn notices_once() {
    let full = Arc::new(AtomicBool::new(true));
    let disk = full.clone();
    let bed = Bed::with(Setup {
        fs: TestFs::gated(move |op, path| {
            if image_temp_file(op, path) && disk.load(Ordering::SeqCst) {
                Err(FsError::NoSpace)
            } else {
                Ok(())
            }
        }),
        ..Setup::default()
    });
    bed.watch();
    for shade in 1..=3 {
        bed.record(picture(shade));
        bed.record(text(&format!("words {shade}")));
    }
    bed.service.record_shot(&shot(40));
    assert_eq!(bed.toasts(ToastKey::HistoryLowDisk), 1);
    assert_eq!((bed.total(), bed.files()), (3, (0, 0)));

    full.store(false, Ordering::SeqCst);
    bed.record(picture(4));
    assert_eq!((bed.total(), bed.files()), (4, (1, 1)));
    full.store(true, Ordering::SeqCst);
    bed.record(picture(5));
    bed.record(picture(6));
    assert_eq!(bed.toasts(ToastKey::HistoryLowDisk), 2);
    assert_eq!(bed.all_toasts(), 2);
}

#[test]
fn text_lost_to_a_full_disk_is_logged_as_an_error() {
    let full = Arc::new(AtomicBool::new(true));
    let disk = full.clone();
    let bed = Bed::with(Setup {
        fs: TestFs::gated(move |_, _| {
            if disk.load(Ordering::SeqCst) {
                Err(FsError::NoSpace)
            } else {
                Ok(())
            }
        }),
        ..Setup::default()
    });
    bed.watch();
    let ((), trace) = capture_trace(|| bed.record(text("lost")));
    logged_once(&trace.text, "history_full", "ERROR");
    assert_eq!(bed.all_toasts(), 0);

    full.store(false, Ordering::SeqCst);
    bed.record(text("kept"));
    assert_eq!(bed.texts(), ["kept"]);
}

#[cfg(test)]
fn fill_the_image_budget(bed: &Bed) {
    bed.store.counts().unwrap();
    for dir in [&bed.paths.images, &bed.paths.thumbs] {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("pinned.png"), b"image").unwrap();
    }
    bed.db()
        .execute(
            "INSERT INTO items (kind, created_at, last_used_at, content_hash, image_path,
                thumb_path, byte_size, is_pinned, preview, text)
             VALUES ('image', ?1, ?1, 'pinned', 'images/pinned.png', 'thumbs/pinned.png', ?2, 1,
                'pinned', 'pinned')",
            params![NOW as i64, IMAGE_BUDGET_BYTES as i64],
        )
        .unwrap();
}

#[test]
fn pinned_images_that_fill_the_budget_are_told_once() {
    let bed = Bed::watching();
    fill_the_image_budget(&bed);
    for shade in 1..=3 {
        bed.record(picture(shade));
    }
    assert_eq!(bed.toasts(ToastKey::HistoryImagesFull), 1);
    assert_eq!((bed.total(), bed.all_toasts()), (1, 1));
}

#[test]
fn a_reset_or_newer_history_is_told_once() {
    let reset = Bed::watching();
    fs::create_dir_all(&reset.paths.dir).unwrap();
    fs::write(&reset.paths.db, b"not a database ".repeat(1_000)).unwrap();
    for n in 0..3 {
        reset.record(text(&format!("after the reset {n}")));
    }
    reset.service.cleanup();
    assert_eq!(reset.toasts(ToastKey::HistoryReset), 1);
    assert_eq!((reset.total(), reset.all_toasts()), (3, 1));

    let newer = Bed::watching();
    fs::create_dir_all(&newer.paths.dir).unwrap();
    newer
        .db()
        .execute_batch(
            "PRAGMA journal_mode = WAL; CREATE TABLE future (x); PRAGMA user_version = 3;",
        )
        .unwrap();
    for n in 0..3 {
        newer.record(text(&format!("not stored {n}")));
    }
    newer.service.cleanup();
    assert_eq!(newer.toasts(ToastKey::HistoryNewer), 1);
    assert_eq!((newer.total(), newer.all_toasts()), (0, 1));
}

fn removable(bed: &Bed, count: usize) -> Vec<glintshot_core::history::ItemId> {
    for n in 0..count {
        bed.record(text(&format!("removable {n}")));
    }
    bed.rows().iter().map(|row| row.id).collect()
}

#[test]
fn scrub_follows_a_burst_of_removals_once() {
    let bed = Bed::watching();
    let ids = removable(&bed, 10);
    bed.set_clipboard(|clipboard| clipboard.enabled = false);
    bed.service.settings_changed();
    bed.drain();
    assert!(!bed.events.is_subscribed());

    let ((), trace) = capture_trace(|| {
        for id in &ids {
            bed.store.delete(*id).unwrap();
            bed.service.removed();
            assert_eq!(bed.service.step(Wake::Signal), Some(500));
            bed.clock.advance(100);
        }
        assert_eq!(bed.service.step(Wake::Timeout), Some(400));
        bed.clock.advance(399);
        assert_eq!(bed.service.step(Wake::Timeout), Some(1));
        assert!(bed.wal_len() > 0);
        bed.clock.advance(1);
        assert_eq!(bed.service.step(Wake::Timeout), None);
        assert_eq!(bed.wal_len(), 0);
        bed.clock.advance(60_000);
        assert_eq!(bed.service.step(Wake::Timeout), None);
    });
    assert_eq!(trace.text.matches("history_scrubbed").count(), 1);
}

#[test]
fn scrub_waits_at_most_five_seconds_for_a_quiet_moment() {
    let bed = Bed::watching();
    let ids = removable(&bed, 13);
    for (n, id) in ids.iter().enumerate() {
        bed.store.delete(*id).unwrap();
        bed.service.removed();
        let since_first = n as u64 * 400;
        let wait = 500.min(5_000 - since_first);
        assert_eq!(bed.service.step(Wake::Signal), Some(wait), "removal {n}");
        if n + 1 < ids.len() {
            bed.clock.advance(400);
        }
    }
    bed.clock.advance(199);
    assert_eq!(bed.service.step(Wake::Timeout), Some(1));
    assert!(bed.wal_len() > 0);
    bed.clock.advance(1);
    assert_eq!(bed.service.step(Wake::Timeout), None);
    assert_eq!(bed.wal_len(), 0);
}

#[test]
fn scrub_gives_up_on_a_busy_reader_after_five_tries() {
    let bed = Bed::watching();
    let ids = removable(&bed, 1);
    let reader = bed.db();
    reader.execute_batch("BEGIN").unwrap();
    let seen: i64 = reader
        .query_row("SELECT count(*) FROM items", [], |row| row.get(0))
        .unwrap();
    assert_eq!(seen, 1);
    bed.store.delete(ids[0]).unwrap();
    bed.service.removed();

    let (waits, trace) = capture_trace(|| {
        let mut waits = Vec::new();
        let mut wait = bed.service.step(Wake::Signal);
        while let Some(ms) = wait {
            waits.push(ms);
            bed.clock.advance(ms);
            wait = bed.service.step(Wake::Timeout);
        }
        waits
    });
    assert_eq!(waits, [500, 1_000, 1_000, 1_000, 1_000]);
    logged_once(&trace.text, "history_scrub_busy", "WARN");
    assert!(bed.wal_len() > 0);

    reader.execute_batch("COMMIT").unwrap();
    bed.service.removed();
    bed.drain();
    assert_eq!(bed.wal_len(), 0);
}

#[test]
fn rows_removed_without_a_notice_are_scrubbed_by_cleanup_and_stop() {
    let bed = Bed::watching();
    let ids = removable(&bed, 2);
    bed.store.delete(ids[0]).unwrap();
    bed.clock.advance(3_600_000);
    assert_eq!(bed.service.step(Wake::Timeout), None);
    assert!(bed.wal_len() > 0);

    bed.service.cleanup();
    assert_eq!(bed.service.step(Wake::Signal), Some(500));
    bed.clock.advance(500);
    assert_eq!(bed.service.step(Wake::Timeout), None);
    assert_eq!(bed.wal_len(), 0);

    bed.store.delete(ids[1]).unwrap();
    assert!(bed.wal_len() > 0);
    bed.service.stop();
    assert_eq!(bed.wal_len(), 0);
}

#[test]
fn clearing_tells_the_counts_that_are_left() {
    let bed = Bed::watching();
    bed.record(text("pinned"));
    bed.store.set_pinned(bed.rows()[0].id, true).unwrap();
    bed.record(text("not pinned"));
    bed.record(picture(10));
    assert_eq!(bed.files(), (1, 1));

    for (keep_pinned, left) in [(true, 1), (false, 0)] {
        let told = bed.sink.states().len();
        let state = bed.service.clear(keep_pinned).unwrap();
        assert_eq!((state.counts.total, state.counts.pinned), (left, left));
        assert_eq!(bed.sink.states()[told..], [state], "{keep_pinned}");
        assert_eq!((bed.total(), bed.files()), (left, (0, 0)));
    }
}

#[test]
fn a_file_that_stays_fails_the_clear_and_the_rows_that_are_gone_are_told() {
    let is_locked = Arc::new(AtomicBool::new(true));
    let locked = Arc::clone(&is_locked);
    let bed = Bed::with(Setup {
        fs: TestFs::gated(move |op, path| {
            let is_image = path.extension().is_some_and(|end| end == "png");
            if op == "remove_file" && is_image && locked.load(Ordering::SeqCst) {
                return Err(FsError::PermissionDenied);
            }
            Ok(())
        }),
        ..Setup::default()
    });
    bed.watch();
    bed.record(picture(10));
    let refused = Err(HistoryError::Fs(FsError::PermissionDenied));
    assert_eq!(bed.service.clear(false), refused);
    let told = bed.sink.states().last().copied().unwrap();
    assert_eq!(told.counts.total, 0);
    is_locked.store(false, Ordering::SeqCst);
    assert_eq!(bed.service.clear(false), Ok(told));
    assert_eq!(bed.files(), (0, 0));
}

#[test]
fn cleanup_removes_what_is_older_than_the_retention() {
    let bed = Bed::watching();
    bed.record(text("old"));
    bed.clock.advance(2 * DAY_MS);
    bed.record(text("new"));
    bed.set_clipboard(|clipboard| clipboard.retention_days = Some(1));
    bed.service.cleanup();
    assert_eq!(bed.texts(), ["new"]);
    assert_eq!(bed.sink.states().last().unwrap().counts.total, 1);
}

#[test]
fn stop_joins() {
    let bed = Bed::with(Setup {
        real_time: true,
        ..Setup::default()
    });
    bed.start();
    assert!(bed.events.is_subscribed());

    let (entered, in_pass) = channel();
    let (release, released) = channel::<()>();
    bed.probe.after_next_read(move || {
        entered.send(()).unwrap();
        released.recv_timeout(WAIT).unwrap();
    });
    bed.copy(text("in flight"), &app(EDITOR));
    bed.events.tick();
    in_pass.recv_timeout(WAIT).unwrap();

    let (returned, stop_returned) = channel();
    thread::scope(|scope| {
        scope.spawn(|| {
            bed.service.stop();
            returned.send(()).unwrap();
        });
        assert_eq!(
            stop_returned.recv_timeout(STOP_MUST_OUTLAST),
            Err(RecvTimeoutError::Timeout)
        );
        release.send(()).unwrap();
        stop_returned.recv_timeout(WAIT).unwrap();
        assert_eq!(bed.texts(), ["in flight"]);
    });
    assert_eq!(bed.wal_len(), 0);
    assert!(!bed.events.is_subscribed());

    bed.service.stop();
    bed.copy(text("after the stop"), &app(EDITOR));
    bed.events.tick();
    assert_eq!(bed.service.step(Wake::Signal), None);
    assert_eq!(bed.total(), 1);
}

#[test]
fn samples_of_two_threads_never_overlap() {
    let bed = Bed::watching();
    for round in 0..RACE_ROUNDS {
        bed.copy(text(&format!("round {round}")), &app(EDITOR));
        bed.events.tick();
        assert_eq!(bed.service.step(Wake::Signal), Some(50));
        bed.clock.advance(50);
        let together = Barrier::new(2);
        thread::scope(|scope| {
            scope.spawn(|| {
                together.wait();
                bed.events.tick();
            });
            together.wait();
            bed.service.step(Wake::Timeout);
        });
    }
    assert_eq!(bed.events.overlapping_samples(), 0);
    assert_eq!(bed.total(), RACE_ROUNDS as u64);
}

#[test]
fn a_copy_of_an_excluded_app_during_a_pass_is_never_stored() {
    for round in 0..RACE_ROUNDS {
        let bed = Bed::watching();
        excluding_the_vault(&bed);
        bed.copy(text("harmless"), &app(EDITOR));
        bed.events.tick();
        assert_eq!(bed.service.step(Wake::Signal), Some(50));
        bed.clock.advance(50);
        let together = Barrier::new(2);
        thread::scope(|scope| {
            scope.spawn(|| {
                together.wait();
                bed.copy(text(SENTINEL), &app(VAULT));
                bed.events.tick();
            });
            together.wait();
            bed.service.step(Wake::Timeout);
        });
        bed.drain();
        let stored = bed.texts();
        assert!(stored.len() <= 1, "round {round}: {}", stored.len());
        assert!(
            stored.iter().all(|text| text == "harmless"),
            "round {round}"
        );
    }
}

#[test]
fn burst_60s() {
    let bed = Bed::watching();
    for n in 0..1_200 {
        bed.copy(text(&format!("burst {n}")), &app(EDITOR));
        bed.events.tick();
        bed.service.step(Wake::Signal);
        bed.clock.advance(50);
    }
    bed.drain();
    assert_eq!(bed.total(), 200);
    assert_eq!(bed.sink.states().len(), 200);
    let newest = bed.rows()[0].id;
    assert_eq!(bed.text_of(newest), "burst 1199");
}

#[test]
fn record_latency() {
    const COPIES: usize = 1_000;
    let bed = Bed::with(Setup {
        real_time: true,
        ..Setup::default()
    });
    bed.watch();
    let ((), trace) = capture_trace(|| {
        for n in 0..COPIES {
            bed.record(text(&format!("words of the copy with the number {n}")));
        }
    });
    let mut record_ms: Vec<u64> = trace
        .named(SPAN_CLIP_RECORD)
        .iter()
        .map(|span| span.fields["record_ms"].parse().unwrap())
        .collect();
    assert_eq!(record_ms.len(), COPIES);
    record_ms.sort_unstable();
    let p95 = record_ms[COPIES * 95 / 100 - 1];
    assert!(p95 <= 50, "p95 {p95} ms");
}
