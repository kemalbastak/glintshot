use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::{fs, hint, thread};

use glintshot_core::capture::controller::ToastKey::{ActionFailed, CopiedPressPaste};
use glintshot_core::clipboard::{ClipboardError, PasteError, PasteMode};
use glintshot_core::history::{
    CopyOnlyCause, ItemId, PasteFailed, PasteOutcome, QueueFull, ShelfClose, ShelfService,
};
use glintshot_core::system::PermissionState;
use glintshot_core::ui_port::mock::{UiCall, UiMethod};

use crate::common::capture_trace;
use crate::flow_bed::{Flow, OWN, TARGET, process};
use crate::history_bed::text;

type Next = Result<Option<PasteOutcome>, PasteFailed>;
type Change = fn(&Flow, ItemId) -> Box<dyn FnOnce() + Send>;
type Step = fn(&ShelfService, ItemId);

const PASTED: Next = Ok(Some(PasteOutcome::Pasted));
const NOTHING: Next = Ok(None);
const ROUNDS: usize = 200;

fn copied(cause: CopyOnlyCause) -> Next {
    Ok(Some(PasteOutcome::CopiedOnly(cause)))
}

#[allow(clippy::unwrap_used)]
fn queued(words: &[&str]) -> (Flow, Vec<ItemId>) {
    let flow = Flow::new();
    let ids: Vec<ItemId> = words.iter().map(|word| flow.record(text(word))).collect();
    for id in &ids {
        flow.shelf.toggle_queued(*id).unwrap();
    }
    flow.front.set_frontmost(Ok(Some(process(TARGET))));
    (flow, ids)
}

#[allow(clippy::unwrap_used)]
fn written(flow: &Flow) -> Vec<String> {
    let writes = flow.bed.mock.writes().into_iter();
    writes
        .map(|write| String::from_utf8(write.entries[0].1.clone()).unwrap())
        .collect()
}

fn refreshes(flow: &Flow) -> usize {
    flow.bed.ui.count(UiMethod::RefreshTray)
}

#[test]
fn queued_items_are_pasted_in_order_into_the_app_in_front_and_each_once() {
    let (flow, ids) = queued(&["alpha", "beta", "gamma"]);
    for left in [&ids[1..], &ids[2..], &[]] {
        let told = refreshes(&flow);
        assert_eq!(flow.shelf.paste_next(), PASTED);
        assert_eq!(flow.shelf.queue(), left);
        assert_eq!(refreshes(&flow), told + 1);
    }
    assert_eq!(flow.shelf.paste_next(), NOTHING);
    assert_eq!(written(&flow), ["alpha", "beta", "gamma"]);
    assert_eq!(flow.injector.pastes(), [(TARGET, PasteMode::Normal); 3]);
    assert_eq!(flow.told(), []);
    assert_eq!(flow.bed.rows()[0].id, ids[2]);
}

#[test]
fn with_the_shelf_open_the_app_below_it_gets_the_item_and_the_shelf_leaves() {
    let (flow, ids) = queued(&["alpha", "beta"]);
    flow.open_over(TARGET);
    assert_eq!(flow.shelf.paste_next(), PASTED);
    assert_eq!(flow.injector.pastes(), [(TARGET, PasteMode::Normal)]);
    let hidden = UiCall::HideShelf {
        generation: 1,
        animate: false,
    };
    assert!(flow.bed.ui.calls().contains(&hidden));
    assert!(!flow.shelf.is_open());
    assert_eq!(flow.shelf.queue(), ids[1..]);
}

#[test]
fn a_shelf_that_a_blur_is_closing_does_not_keep_the_item_from_the_app_in_front() {
    let (flow, ids) = queued(&["alpha", "beta"]);
    flow.open_over(TARGET);
    flow.shelf.close(ShelfClose::Blur);
    flow.front.set_frontmost(Ok(Some(process(TARGET))));
    assert!(!flow.shelf.is_open());
    assert_eq!(flow.shelf.paste_next(), PASTED);
    assert_eq!(flow.injector.pastes(), [(TARGET, PasteMode::Normal)]);
    assert_eq!(flow.shelf.queue(), ids[1..]);
}

#[test]
fn a_shelf_that_escape_is_closing_gives_the_item_to_the_app_it_came_from() {
    let (flow, ids) = queued(&["alpha", "beta"]);
    flow.open_over(TARGET);
    flow.shelf.close(ShelfClose::Escape);
    assert_eq!(flow.shelf.paste_next(), PASTED);
    assert_eq!(flow.injector.pastes(), [(TARGET, PasteMode::Normal)]);
    assert_eq!(flow.shelf.queue(), ids[1..]);
}

#[test]
fn over_a_window_of_glintshot_the_item_is_only_copied() {
    let (flow, _) = queued(&["alpha"]);
    flow.front.set_frontmost(Ok(Some(process(OWN))));
    assert_eq!(flow.shelf.paste_next(), copied(CopyOnlyCause::TargetGone));
    assert_eq!(flow.injector.pastes(), []);
    assert_eq!(flow.front.reactivated(), [] as [i32; 0]);
    assert_eq!(written(&flow), ["alpha"]);
    assert_eq!(
        flow.told(),
        [(CopiedPressPaste, Some("⌘V".to_owned()), None)]
    );
    assert_eq!(flow.shelf.queue(), []);
}

#[test]
fn nothing_is_pasted_while_a_capture_runs() {
    let (flow, ids) = queued(&["alpha"]);
    flow.capturing.store(true, Ordering::SeqCst);
    assert_eq!(flow.shelf.paste_next(), NOTHING);
    assert_eq!(flow.shelf.queue(), ids);
    assert_eq!(written(&flow), [] as [&str; 0]);

    flow.capturing.store(false, Ordering::SeqCst);
    assert_eq!(flow.shelf.paste_next(), PASTED);
}

#[test]
fn missing_items_are_skipped_and_leave_the_queue() {
    let (flow, ids) = queued(&["alpha", "beta", "gamma"]);
    for id in &ids[..2] {
        flow.bed.store.delete(*id).unwrap();
    }
    assert_eq!(flow.shelf.paste_next(), PASTED);
    assert_eq!(written(&flow), ["gamma"]);
    assert_eq!(flow.shelf.queue(), []);

    let (flow, ids) = queued(&["alpha", "beta"]);
    for id in ids {
        flow.bed.store.delete(id).unwrap();
    }
    flow.open_over(TARGET);
    let told = refreshes(&flow);
    assert_eq!(flow.shelf.paste_next(), NOTHING);
    assert_eq!(flow.shelf.queue(), []);
    assert_eq!(refreshes(&flow), told + 1);
    assert!(flow.shelf.is_open());
}

#[test]
fn an_item_that_is_only_copied_is_done_and_told_as_for_a_paste() {
    let no_grant: fn(&Flow) = |flow| {
        let denied = Ok(PermissionState::NotGranted);
        flow.permissions.set_accessibility(denied);
    };
    let password_field: fn(&Flow) = |flow| flow.injector.set_fail(Some(PasteError::SecureInput));
    let app_quit: fn(&Flow) = |flow| flow.comes_to_the_front(Ok(None));
    for (arrange, cause) in [
        (no_grant, CopyOnlyCause::Accessibility),
        (password_field, CopyOnlyCause::SecureInput),
        (app_quit, CopyOnlyCause::TargetGone),
    ] {
        let (flow, ids) = queued(&["alpha", "beta"]);
        arrange(&flow);
        assert_eq!(flow.shelf.paste_next(), copied(cause), "{cause:?}");
        assert_eq!(flow.injector.pastes(), [], "{cause:?}");
        assert_eq!(written(&flow), ["alpha"], "{cause:?}");
        assert_eq!(flow.shelf.queue(), ids[1..], "{cause:?}");
        let told: Vec<_> = flow.told().into_iter().map(|(key, ..)| key).collect();
        assert_eq!(told, [CopiedPressPaste], "{cause:?}");
    }
}

#[test]
fn a_clipboard_taken_by_another_app_gets_no_key() {
    let (flow, _) = queued(&["alpha"]);
    let mock = Arc::clone(&flow.bed.mock);
    flow.once_at("slept", move || {
        mock.copy(text("theirs"));
    });
    assert_eq!(flow.shelf.paste_next(), copied(CopyOnlyCause::Failed));
    assert_eq!(flow.injector.pastes(), []);
    assert_eq!(flow.told(), [(ActionFailed, None, None)]);
}

#[test]
fn an_item_the_clipboard_refuses_stays_in_front() {
    let (flow, ids) = queued(&["gone", "alpha", "beta"]);
    flow.bed.store.delete(ids[0]).unwrap();
    flow.bed.mock.set_fail(Some(ClipboardError::Busy));
    let refused = Err(PasteFailed::Clipboard(ClipboardError::Busy));
    let told = refreshes(&flow);
    assert_eq!(flow.shelf.paste_next(), refused);
    assert_eq!(flow.shelf.queue(), ids[1..]);
    assert_eq!(refreshes(&flow), told + 1, "the missing item left");
    assert_eq!(flow.told(), []);

    flow.bed.mock.set_fail(None);
    assert_eq!(flow.shelf.paste_next(), PASTED);
    assert_eq!(written(&flow), ["alpha"]);
}

#[test]
fn two_presses_at_once_never_paste_one_item_twice() {
    let (flow, _) = queued(&[]);
    let items = ["alpha", "beta"].map(|word| flow.record(text(word)));
    let busy = AtomicUsize::new(0);
    for round in 0..ROUNDS {
        for id in items {
            flow.shelf.toggle_queued(id).unwrap();
        }
        let (before, start) = (written(&flow).len(), Barrier::new(2));
        let press_until_taken = || {
            start.wait();
            loop {
                match flow.shelf.paste_next() {
                    Err(PasteFailed::Busy) => busy.fetch_add(1, Ordering::SeqCst),
                    next => return next,
                };
                hint::spin_loop();
            }
        };
        let pressed = thread::scope(|scope| {
            let other = scope.spawn(press_until_taken);
            [press_until_taken(), other.join().unwrap()]
        });
        assert_eq!(pressed, [PASTED, PASTED], "{round}");
        assert_eq!(written(&flow)[before..], ["alpha", "beta"], "{round}");
        assert_eq!(flow.shelf.queue(), [], "{round}");
    }
    assert!(busy.into_inner() > 0, "the presses never met");
}

#[test]
fn a_press_during_a_paste_is_busy_and_keeps_the_queue() {
    let (flow, ids) = queued(&["alpha", "beta"]);
    for paste in [
        |shelf: &ShelfService, id| shelf.paste(id, PasteMode::Normal).map(Some),
        |shelf: &ShelfService, _| shelf.paste_next(),
    ] {
        flow.open_over(TARGET);
        let during = Arc::new(Mutex::new(None));
        let (seen, shelf) = (Arc::clone(&during), Arc::clone(&flow.shelf));
        flow.once_at("slept", move || {
            *seen.lock().unwrap() = Some((shelf.paste_next(), shelf.queue()));
        });
        assert_eq!(paste(&flow.shelf, ids[0]), PASTED);
        let expected = (Err(PasteFailed::Busy), ids.clone());
        assert_eq!(*during.lock().unwrap(), Some(expected));
    }
    assert_eq!(flow.told(), []);
}

#[test]
fn a_press_while_the_app_reads_the_clipboard_after_the_key_is_busy() {
    let (flow, ids) = queued(&["alpha", "beta"]);
    for paste in [
        |shelf: &ShelfService, id| shelf.paste(id, PasteMode::Normal).map(Some),
        |shelf: &ShelfService, _| shelf.paste_next(),
    ] {
        flow.open_over(TARGET);
        let during = Arc::new(Mutex::new(None));
        let (seen, shelf) = (Arc::clone(&during), Arc::clone(&flow.shelf));
        flow.once_after_key(move || {
            *seen.lock().unwrap() = Some((shelf.paste_next(), shelf.queue()));
        });
        assert_eq!(paste(&flow.shelf, ids[0]), PASTED);
        let expected = (Err(PasteFailed::Busy), ids.clone());
        assert_eq!(*during.lock().unwrap(), Some(expected));
    }
    assert_eq!(written(&flow), ["alpha", "alpha"]);
}

#[test]
fn an_item_taken_out_during_its_paste_is_not_pasted_again() {
    let changes: [(&str, Change); 3] = [
        ("toggle", |flow, id| {
            let shelf = Arc::clone(&flow.shelf);
            Box::new(move || assert_eq!(shelf.toggle_queued(id).map(|ids| ids.len()), Ok(1)))
        }),
        ("clear", |flow, _| {
            let shelf = Arc::clone(&flow.shelf);
            Box::new(move || shelf.clear_queue())
        }),
        ("delete", |flow, id| {
            let (shelf, store) = (Arc::clone(&flow.shelf), Arc::clone(&flow.bed.store));
            Box::new(move || {
                store.delete(id).unwrap();
                shelf.drop_queued(id);
            })
        }),
    ];
    for (name, change) in changes {
        let (flow, ids) = queued(&["alpha", "beta"]);
        flow.once_at("slept", change(&flow, ids[0]));
        assert_eq!(flow.shelf.paste_next(), PASTED, "{name}");
        let left: &[ItemId] = if name == "clear" { &[] } else { &ids[1..] };
        assert_eq!(flow.shelf.queue(), left, "{name}");
        flow.shelf.paste_next().unwrap();
        let expected: &[&str] = if name == "clear" {
            &["alpha"]
        } else {
            &["alpha", "beta"]
        };
        assert_eq!(written(&flow), expected, "{name}");
    }
}

#[test]
fn the_tray_is_told_of_each_change_of_the_queue_and_of_nothing_else() {
    let (flow, ids) = queued(&["alpha", "beta", "gamma"]);
    assert_eq!(refreshes(&flow), 3);
    let steps: [(&str, Step, usize); 6] = [
        (
            "toggle",
            |shelf, id| assert!(shelf.toggle_queued(id).is_ok()),
            1,
        ),
        ("drop unknown", |shelf, id| shelf.drop_queued(id), 0),
        ("nothing gone", |shelf, _| shelf.drop_gone(), 0),
        ("clear", |shelf, _| shelf.clear_queue(), 1),
        ("clear again", |shelf, _| shelf.clear_queue(), 0),
        (
            "nothing to paste",
            |shelf, _| assert_eq!(shelf.paste_next(), NOTHING),
            0,
        ),
    ];
    for (name, step, expected) in steps {
        let before = refreshes(&flow);
        step(&flow.shelf, ids[0]);
        assert_eq!(refreshes(&flow) - before, expected, "{name}");
    }
}

#[test]
fn a_full_queue_refuses_the_next_item_and_tells_nothing() {
    let (flow, _) = queued(&[]);
    for id in 1..=100 {
        assert!(flow.shelf.toggle_queued(ItemId(id)).is_ok());
    }
    let told = refreshes(&flow);
    assert_eq!(flow.shelf.toggle_queued(ItemId(101)), Err(QueueFull));
    assert_eq!(flow.shelf.queue().len(), 100);
    assert_eq!(refreshes(&flow), told);
}

#[test]
fn only_items_that_are_gone_leave_the_queue_after_a_clear_that_keeps_some() {
    let (flow, ids) = queued(&["alpha", "beta", "gamma"]);
    flow.bed.store.set_pinned(ids[1], true).unwrap();
    flow.bed.store.clear(true).unwrap();
    flow.shelf.drop_gone();
    assert_eq!(flow.shelf.queue(), [ids[1]]);
}

#[test]
fn a_history_that_starts_over_empties_the_queue() {
    let (flow, ids) = queued(&["alpha", "beta"]);
    let garbage = b"not a database ".repeat(1_000);
    for name in ["history.db", "history.db-wal", "history.db-shm"] {
        fs::write(flow.bed.paths.dir.join(name), &garbage).unwrap();
    }
    let reused = [flow.record(text("gamma")), flow.record(text("delta"))];
    assert_eq!(reused.as_slice(), ids, "the new history counts from one");
    assert_eq!(flow.shelf.queue(), []);
    for told in [1, 0] {
        let before = refreshes(&flow);
        assert_eq!(flow.shelf.paste_next(), NOTHING);
        assert_eq!(refreshes(&flow) - before, told, "the row leaves the tray");
    }
    assert_eq!(flow.injector.pastes(), []);
}

#[test]
fn the_log_names_items_of_the_queue_by_number_only() {
    let ((flow, _), trace) = capture_trace(|| {
        let (flow, ids) = queued(&["SENTINEL-7f3a", "SENTINEL-7f3a two"]);
        assert_eq!(flow.shelf.paste_next(), PASTED);
        flow.bed.mock.set_fail(Some(ClipboardError::Busy));
        assert!(flow.shelf.paste_next().is_err());
        (flow, ids)
    });
    assert_eq!(flow.shelf.queue().len(), 1);
    assert!(trace.text.contains("queued_pasted"), "{}", trace.text);
    assert!(!trace.text.contains("SENTINEL"), "{}", trace.text);
}
