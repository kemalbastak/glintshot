#![cfg(all(unix, feature = "mock"))]

mod common;
#[path = "history_flow/bed.rs"]
mod flow_bed;
#[path = "history_recorder/bed.rs"]
mod history_bed;
#[path = "history_flow/pictures.rs"]
mod pictures;
#[path = "history_flow/queue.rs"]
mod queue;

use std::sync::{Arc, Mutex};

use glintshot_core::capture::controller::ToastKey::{
    ActionFailed, CopiedPressPaste, PasteTruncated,
};
use glintshot_core::clipboard::{ClipboardError, ClipboardFormat, PasteMode, PrivacyMarkers};
use glintshot_core::clock::Clock;
use glintshot_core::errors::PlatformError;
use glintshot_core::history::limits::TEXT_MAX_BYTES;
use glintshot_core::history::{CopyOnlyCause, ItemId, PasteFailed, PasteOutcome, ShelfClose};
use glintshot_core::image_ops::{PngSpeed, encode_png};
use glintshot_core::settings::Platform;
use glintshot_core::store::{ItemQuery, PictureText, Section};
use glintshot_core::system::PermissionState;
use glintshot_core::ui_port::ToastAction;
use glintshot_core::ui_port::mock::UiCall;

use common::capture_trace;
use flow_bed::{Flow, OWN, TARGET, error_twins, process};
use history_bed::{EDITOR, app, text};

const DENIED: Result<PermissionState, PlatformError> = Ok(PermissionState::NotGranted);
const TARGET_GONE: Result<PasteOutcome, PasteFailed> =
    Ok(PasteOutcome::CopiedOnly(CopyOnlyCause::TargetGone));

fn mac_key() -> Option<String> {
    Some("⌘V".to_owned())
}

#[test]
fn copied_text_is_found_and_pasted_into_the_app_below_the_shelf() {
    let flow = Flow::new();
    let alpha = flow.record(text("alpha"));
    flow.record(text("beta"));
    let query = ItemQuery {
        section: Section::All,
        text: "alp".to_owned(),
        after: None,
        limit: 50,
    };
    let found = flow.bed.store.page(&query).unwrap().rows;
    assert_eq!(found.iter().map(|row| row.id).collect::<Vec<_>>(), [alpha]);

    flow.bed.clock.advance(1_000);
    assert_eq!(flow.open_and_paste(alpha), Ok(PasteOutcome::Pasted));
    assert_eq!(flow.plain_text().as_deref(), Some(&b"alpha"[..]));
    assert_eq!(flow.injector.pastes(), [(TARGET, PasteMode::Normal)]);
    assert_eq!(flow.told(), []);
    assert!(!flow.shelf.is_open());

    let pasted_at = flow.bed.clock.unix_ms();
    flow.bed.clock.advance(1_000);
    flow.bed.set_front(&app(EDITOR));
    flow.bed.events.tick();
    flow.bed.drain();
    assert_eq!(flow.bed.texts(), ["alpha", "beta"]);
    assert_eq!(flow.bed.rows()[0].used_at, pasted_at);
}

#[test]
fn a_paste_runs_each_step_once_and_in_order() {
    let flow = Flow::new();
    let id = flow.record(text("alpha"));
    let recorded_at = flow.bed.rows()[0].used_at;
    flow.open_over(TARGET);
    flow.bed.clock.advance(5_000);
    let used_at_the_key_press = Arc::new(Mutex::new(None));
    let (seen, store) = (
        Arc::clone(&used_at_the_key_press),
        Arc::clone(&flow.bed.store),
    );
    flow.once_at("paste", move || {
        let all = ItemQuery {
            section: Section::All,
            text: String::new(),
            after: None,
            limit: 1,
        };
        *seen.lock().unwrap() = Some(store.page(&all).unwrap().rows[0].used_at);
    });

    assert_eq!(flow.paste(id), Ok(PasteOutcome::Pasted));
    assert_eq!(
        flow.journal(),
        [
            "clipboard_write",
            "hide_shelf",
            "accessibility",
            "reactivate",
            "sleep 60",
            "frontmost_app",
            "paste",
            "sleep 150"
        ]
    );
    let hidden = UiCall::HideShelf {
        generation: 1,
        animate: false,
    };
    assert_eq!(flow.bed.ui.calls().last(), Some(&hidden));
    assert_eq!(flow.front.reactivated(), [TARGET]);
    assert_eq!(*used_at_the_key_press.lock().unwrap(), Some(recorded_at));
    assert_eq!(flow.bed.rows()[0].used_at, flow.bed.clock.unix_ms());
}

#[test]
fn no_key_is_pressed_unless_the_remembered_app_is_in_front() {
    let nothing_to_return_to = OWN;
    for (opened_over, in_front) in [
        (TARGET, Some(process(TARGET + 1))),
        (TARGET, Some(process(OWN))),
        (TARGET, None),
        (nothing_to_return_to, Some(process(TARGET))),
    ] {
        let case = format!("{opened_over} {:?}", in_front.as_ref().map(|app| app.pid));
        let flow = Flow::new();
        let id = flow.record(text("alpha"));
        flow.comes_to_the_front(Ok(in_front));
        flow.open_over(opened_over);
        assert_eq!(flow.paste(id), TARGET_GONE, "{case}");
        assert!(!flow.journal().contains(&"paste".to_owned()), "{case}");
        assert_eq!(flow.plain_text().as_deref(), Some(&b"alpha"[..]), "{case}");
        assert_eq!(flow.told(), [(CopiedPressPaste, mac_key(), None)], "{case}");
        assert!(!flow.shelf.is_open(), "{case}");
    }
}

#[test]
fn no_key_is_pressed_when_the_permission_or_the_app_in_front_is_unknown() {
    let unknown = PlatformError::Unavailable { operation: "probe" };
    let no_permission: fn(&Flow, PlatformError) =
        |flow, error| flow.permissions.set_accessibility(Err(error));
    let no_app_in_front: fn(&Flow, PlatformError) =
        |flow, error| flow.comes_to_the_front(Err(error));
    for (case, arrange) in [
        ("permission", no_permission),
        ("app in front", no_app_in_front),
    ] {
        let flow = Flow::new();
        let id = flow.record(text("alpha"));
        arrange(&flow, unknown);
        let failed = Ok(PasteOutcome::CopiedOnly(CopyOnlyCause::Failed));
        assert_eq!(flow.open_and_paste(id), failed, "{case}");
        assert_eq!(flow.injector.pastes(), [], "{case}");
        assert_eq!(flow.plain_text().as_deref(), Some(&b"alpha"[..]), "{case}");
        assert_eq!(flow.told(), [(CopiedPressPaste, mac_key(), None)], "{case}");
        assert_eq!(flow.front.reactivated(), [TARGET], "{case}");
    }
}

#[test]
fn every_failure_leaves_the_item_on_the_clipboard_or_the_shelf_open() {
    for twin in error_twins() {
        let flow = Flow::new();
        let id = flow.record(text("alpha"));
        (twin.arrange)(&flow, id);
        let name = twin.name;
        assert_eq!(flow.open_and_paste(id), twin.expected, "{name}");
        assert_eq!(flow.injector.pastes(), [], "{name}");

        let is_copied = twin.expected.is_ok();
        assert_eq!(flow.shelf.is_open(), !is_copied, "{name}");
        assert_eq!(flow.plain_text().is_some(), is_copied, "{name}");
        let action = (name == "accessibility").then_some(ToastAction::OpenAccessibility);
        let toast = is_copied.then(|| (CopiedPressPaste, mac_key(), action));
        assert_eq!(flow.told(), Vec::from_iter(toast), "{name}");
        let given_back = if is_copied { vec![TARGET] } else { vec![] };
        assert_eq!(flow.front.reactivated(), given_back, "{name}");
    }
}

#[test]
fn a_picture_is_never_pasted_as_plain_text() {
    let flow = Flow::new();
    let png = encode_png(&[7; 16], 2, 2, PngSpeed::Fast).unwrap();
    let id = flow.record(vec![(ClipboardFormat::Png, png)]);
    flow.open_over(TARGET);
    assert_eq!(
        flow.shelf.paste(id, PasteMode::PlainText),
        Err(PasteFailed::InvalidInput)
    );
    assert_eq!(flow.journal(), [] as [&str; 0]);
    assert!(flow.shelf.is_open());
}

#[test]
fn the_permission_is_asked_for_once_and_offered_in_every_toast() {
    let flow = Flow::new();
    let id = flow.record(text("alpha"));
    assert_eq!(flow.permissions.accessibility_prompts(), 0);
    flow.permissions.set_accessibility(DENIED);
    for _ in 0..2 {
        let denied = Ok(PasteOutcome::CopiedOnly(CopyOnlyCause::Accessibility));
        assert_eq!(flow.open_and_paste(id), denied);
        assert_eq!(flow.permissions.accessibility_prompts(), 1);
    }
    let toast = (
        CopiedPressPaste,
        mac_key(),
        Some(ToastAction::OpenAccessibility),
    );
    assert_eq!(flow.told(), [toast.clone(), toast]);
}

#[test]
fn the_toast_on_windows_names_its_keys_and_offers_no_permission() {
    let flow = Flow::on(Platform::Windows);
    let id = flow.record(text("alpha"));
    flow.permissions.set_accessibility(DENIED);
    flow.open_and_paste(id).unwrap();
    let keys = Some("Ctrl+V".to_owned());
    assert_eq!(flow.told(), [(CopiedPressPaste, keys, None)]);
}

#[test]
fn a_shortened_text_is_announced_once_per_paste() {
    let flow = Flow::new();
    let id = flow.record(text(&"a".repeat(TEXT_MAX_BYTES + 1)));
    assert_eq!(flow.open_and_paste(id), Ok(PasteOutcome::Pasted));
    assert_eq!(flow.told(), [(PasteTruncated, None, None)]);

    flow.comes_to_the_front(Ok(None));
    assert_eq!(flow.open_and_paste(id), TARGET_GONE);
    assert_eq!(
        flow.told()[1..],
        [
            (CopiedPressPaste, mac_key(), None),
            (PasteTruncated, None, None)
        ]
    );
}

#[test]
fn a_paste_that_cannot_be_noted_is_still_a_paste() {
    let flow = Flow::new();
    let id = flow.record(text("alpha"));
    flow.bed
        .db()
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE UPDATE ON items
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    let (pasted, trace) = capture_trace(|| flow.open_and_paste(id));
    assert_eq!(pasted, Ok(PasteOutcome::Pasted));
    assert_eq!(flow.injector.pastes().len(), 1);
    assert_eq!(flow.told(), []);
    assert!(
        trace.text.contains("WARN") && trace.text.contains("paste_not_noted"),
        "{}",
        trace.text
    );
}

#[test]
fn a_second_paste_during_the_first_is_refused() {
    let flow = Flow::new();
    let id = flow.record(text("alpha"));
    flow.open_over(TARGET);
    let second = Arc::new(Mutex::new(None));
    let (seen, shelf) = (Arc::clone(&second), Arc::clone(&flow.shelf));
    flow.once_at("slept", move || {
        *seen.lock().unwrap() = Some(shelf.paste(id, PasteMode::Normal));
    });
    assert_eq!(flow.paste(id), Ok(PasteOutcome::Pasted));
    assert_eq!(*second.lock().unwrap(), Some(Err(PasteFailed::Busy)));
    assert_eq!(flow.bed.mock.writes().len(), 1);
    assert_eq!(flow.injector.pastes().len(), 1);

    assert_eq!(flow.open_and_paste(id), Ok(PasteOutcome::Pasted));
}

#[test]
fn a_shelf_reopened_over_another_app_during_the_write_gets_no_paste() {
    let other = TARGET + 1;
    let flow = Flow::new();
    let id = flow.record(text("alpha"));
    flow.open_over(TARGET);
    flow.comes_to_the_front(Ok(Some(process(other))));
    let (shelf, front) = (Arc::clone(&flow.shelf), Arc::clone(&flow.front));
    flow.once_at("clipboard_write", move || {
        shelf.close(ShelfClose::Escape);
        shelf.hidden(1);
        front.set_frontmost(Ok(Some(process(other))));
        shelf.toggle();
        shelf.painted(2);
    });

    assert_eq!(flow.paste(id), TARGET_GONE);
    assert_eq!(flow.injector.pastes(), []);
    assert_eq!(flow.told(), [(CopiedPressPaste, mac_key(), None)]);
    let open = flow.shelf.current().map(|open| open.generation);
    assert_eq!(open, Some(2));
    assert_eq!(flow.shelf.take_target(), Some(process(other)));
}

#[test]
fn no_key_is_pressed_when_another_app_took_the_clipboard() {
    let flow = Flow::new();
    let id = flow.record(text("alpha"));
    flow.open_over(TARGET);
    let mock = Arc::clone(&flow.bed.mock);
    flow.once_at("frontmost_app", move || {
        mock.copy(text("theirs"));
    });

    let failed = Ok(PasteOutcome::CopiedOnly(CopyOnlyCause::Failed));
    assert_eq!(flow.paste(id), failed);
    assert_eq!(flow.injector.pastes(), []);
    assert_eq!(flow.told(), [(ActionFailed, None, None)]);
}

#[test]
fn a_locked_database_does_not_hold_up_the_key_press() {
    let flow = Flow::new();
    let id = flow.record(text("alpha"));
    flow.record(text("beta"));
    flow.open_over(TARGET);
    let writer = flow.bed.db();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    flow.once_at("paste", move || writer.execute_batch("COMMIT").unwrap());
    flow.bed.clock.advance(1_000);

    let (pasted, trace) = capture_trace(|| flow.paste(id));
    assert_eq!(pasted, Ok(PasteOutcome::Pasted));
    assert!(!trace.text.contains("WARN"), "{}", trace.text);
    assert_eq!(flow.bed.rows()[0].id, id);
}

#[allow(clippy::unwrap_used)]
fn picture(shade: u8) -> Vec<(ClipboardFormat, Vec<u8>)> {
    let pixels = [shade, 40, 90, 255].repeat(16);
    let png = encode_png(&pixels, 4, 4, PngSpeed::Fast).unwrap();
    vec![(ClipboardFormat::Png, png)]
}

#[test]
fn the_text_of_an_item_is_copied_in_full_without_a_row_or_a_sound() {
    let flow = Flow::new();
    let words = flow.record(vec![
        (ClipboardFormat::PlainText, b"alpha".to_vec()),
        (ClipboardFormat::Html, b"<b>alpha</b>".to_vec()),
    ]);
    let read = flow.record(picture(1));
    let long = "ş".repeat(125_000);
    let stored = PictureText::Text(long.clone());
    assert_eq!(
        flow.bed
            .store
            .set_picture_text(read, flow.bed.store.resets(), &stored),
        Ok(true)
    );
    flow.bed
        .set_clipboard(|clipboard| clipboard.copy_sound = true);
    flow.open_over(TARGET);
    let (rows, sounds) = (flow.bed.rows(), flow.bed.sound.copies());

    for (id, expected) in [(read, long.as_bytes()), (words, &b"alpha"[..])] {
        assert_eq!(flow.shelf.copy_text(id), Ok(()));
        let writes = flow.bed.mock.writes();
        let written = writes.last().unwrap();
        let entries = [(ClipboardFormat::PlainText, expected.to_vec())];
        assert!(written.entries == entries, "{id:?}");
        let hidden = PrivacyMarkers {
            transient: true,
            concealed: false,
            exclude_from_history: true,
        };
        assert_eq!(written.markers, hidden);
        flow.bed.set_front(&process(OWN));
        flow.bed.events.tick();
        flow.bed.drain();
    }
    assert!(flow.shelf.is_open());
    assert_eq!(flow.injector.pastes(), []);
    assert_eq!((flow.bed.rows(), flow.bed.sound.copies()), (rows, sounds));
}

#[test]
fn an_item_without_text_or_a_busy_clipboard_copies_nothing() {
    let flow = Flow::new();
    let words = flow.record(text("alpha"));
    let unread = flow.record(picture(1));
    let empty = flow.record(picture(2));
    let stored =
        flow.bed
            .store
            .set_picture_text(empty, flow.bed.store.resets(), &PictureText::Empty);
    assert_eq!(stored, Ok(true));
    for id in [unread, empty, ItemId(9_999)] {
        let copied = flow.shelf.copy_text(id);
        assert_eq!(copied, Err(PasteFailed::NotFound), "{id:?}");
    }
    flow.bed.mock.set_fail(Some(ClipboardError::Busy));
    let copied = flow.shelf.copy_text(words);
    assert_eq!(copied, Err(PasteFailed::Clipboard(ClipboardError::Busy)));
    assert_eq!(flow.bed.mock.writes().len(), 0);
}
