use std::sync::Mutex;
use std::sync::mpsc::channel;
use std::thread;

use glintshot_app::hotkeys::paste_next_or_tell;
use glintshot_app::setup::subscribe_system_events;
use glintshot_app::shelf_window::on_window_event;
use glintshot_core::capture::controller::ToastKey;
use glintshot_core::clipboard::{ClipboardError, ClipboardFormat, ClipboardKind, PasteMode};
use glintshot_core::history::{
    Body, Classified, ClipText, CopyOnlyCause, ItemId, PasteOutcome, ShelfClose,
};
use glintshot_core::store::{NewItem, Recorded};
use glintshot_core::system::{AppIdentity, SystemEvent};
use glintshot_core::ui_port::{ToastAction, ToastId};
use tauri::WindowEvent;

use super::*;

const OWN_PID: i32 = 1;
const PATIENCE: Duration = Duration::from_secs(10);

struct Bed {
    app: tauri::App<MockRuntime>,
    ui: Arc<MockUi>,
    front: Arc<MockAppInfo>,
    capturer: Arc<MockCapturer>,
    events: Arc<MockSystemEvents>,
    clipboard: Arc<MockClipboard>,
    injector: Arc<MockPasteInjector>,
    permissions: Arc<MockPermissions>,
    _dir: tempfile::TempDir,
}

fn until(what: &str, mut holds: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !holds() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

fn app(pid: i32) -> AppIdentity {
    AppIdentity {
        pid,
        name: "App".to_owned(),
        app_id: None,
    }
}

#[allow(clippy::unwrap_used)]
impl Bed {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let ui = Arc::new(MockUi::new());
        let front = Arc::new(MockAppInfo::new(OWN_PID));
        let capturer = Arc::new(MockCapturer::new(layout_of(vec![
            monitor(1, 0.0, 20.0, 10.0, 2.0),
            monitor(2, 20.0, 20.0, 10.0, 2.0),
        ])));
        let events = Arc::new(MockSystemEvents::default());
        let clipboard = Arc::new(MockClipboard::default());
        let injector = Arc::new(MockPasteInjector::new(true));
        let permissions = Arc::new(MockPermissions::new(PermissionState::Granted));
        let mut parts = parts(dir.path(), Arc::clone(&ui), None);
        parts.services.app_info = front.clone();
        parts.services.capturer = capturer.clone();
        parts.services.system_events = events.clone();
        parts.services.clipboard = clipboard.clone();
        parts.services.paste = injector.clone();
        parts.services.permissions = permissions.clone();
        let state = assemble_state(parts).unwrap();
        let app = build_app(mock_builder(), Some(TestDeps { state }))
            .build(mock_context(noop_assets()))
            .unwrap();
        Self {
            app,
            ui,
            front,
            capturer,
            events,
            clipboard,
            injector,
            permissions,
            _dir: dir,
        }
    }

    fn open_over(pid: i32) -> Self {
        let bed = Self::new();
        bed.front.set_frontmost(Ok(Some(app(pid))));
        bed.state().shelf.toggle();
        bed.state().shelf.painted(1);
        bed.front.set_frontmost(Ok(Some(app(OWN_PID))));
        assert!(bed.state().shelf.is_open());
        bed
    }

    fn state(&self) -> tauri::State<'_, AppState> {
        self.app.state::<AppState>()
    }

    fn record(&self, words: &str) -> ItemId {
        let item = Classified {
            kind: ClipboardKind::Text,
            body: Body::Text(ClipText::limited(words.to_owned(), words.len())),
            html: None,
            rtf: None,
            title: None,
        };
        let recorded = self.state().store.record(NewItem {
            item,
            source: None,
            sensitive: None,
            scale: None,
        });
        let inserted = match recorded {
            Ok(Recorded::Inserted(id)) => Some(id),
            _ => None,
        };
        inserted.unwrap()
    }

    fn with_queue(words: &[&str]) -> Self {
        let bed = Self::new();
        for word in words {
            bed.state().shelf.toggle_queued(bed.record(word)).unwrap();
        }
        bed.permissions
            .set_accessibility(Ok(PermissionState::Granted));
        bed.front.set_frontmost(Ok(Some(app(412))));
        bed
    }

    fn toasts(&self) -> Vec<ToastKey> {
        let calls = self.ui.calls().into_iter();
        calls
            .filter_map(|call| match call {
                UiCall::Toast { spec, .. } => Some(spec.key),
                _ => None,
            })
            .collect()
    }

    fn capture(&self) {
        shortcut_pressed(self.app.handle(), ShortcutId::CaptureArea);
        until("the overlays are shown", || {
            self.ui.count(UiMethod::PresentOverlays) == 1
        });
    }
}

fn hide(generation: u64, animate: bool) -> UiCall {
    UiCall::HideShelf {
        generation,
        animate,
    }
}

type Opener = fn(&AppHandle<MockRuntime>);

const OPENERS: [(&str, Opener); 2] = [
    ("hotkey", |app| {
        shortcut_pressed(app, ShortcutId::ClipboardHistory);
    }),
    ("tray row", |app| {
        tray::on_menu(app, MenuId::new("clipboard-history"));
    }),
];

#[test]
fn the_hotkey_and_the_tray_row_open_the_shelf_at_the_cursor_and_close_it_again() {
    for (name, open) in OPENERS {
        let bed = Bed::new();
        bed.ui.set_cursor_monitor(Some(MonitorId(2)));
        open(bed.app.handle());
        until("the shelf opens", || bed.ui.count(UiMethod::ShowShelf) == 1);
        let shown = bed.ui.calls().into_iter().find_map(|call| match call {
            UiCall::ShowShelf { monitor, .. } => Some(monitor),
            _ => None,
        });
        assert_eq!(shown, Some(MonitorId(2)), "{name}");
        bed.state().shelf.painted(1);

        open(bed.app.handle());
        until("the shelf closes", || {
            bed.ui.calls().last() == Some(&hide(1, true))
        });
        assert_eq!(bed.ui.count(UiMethod::ShowShelf), 1, "{name}");
    }
}

const NEXT: [(&str, Opener); 2] = [
    ("hotkey", |app| {
        shortcut_pressed(app, ShortcutId::PasteNextQueued);
    }),
    ("tray row", |app| {
        tray::on_menu(app, MenuId::new("paste-next-queued"));
    }),
];

#[test]
fn the_hotkey_and_the_tray_row_paste_the_next_item_into_the_app_in_front() {
    for (name, next) in NEXT {
        let bed = Bed::with_queue(&["alpha", "beta"]);
        next(bed.app.handle());
        until("the item leaves the queue", || {
            bed.state().shelf.queue().len() == 1
        });
        assert_eq!(bed.injector.pastes(), [(412, PasteMode::Normal)], "{name}");
        let text = (ClipboardFormat::PlainText, b"alpha".to_vec());
        assert_eq!(bed.clipboard.writes()[0].entries, [text], "{name}");
        assert_eq!(bed.toasts(), [], "{name}");
    }
}

#[test]
fn a_paste_of_the_next_item_that_fails_away_from_the_shelf_is_told_by_a_toast() {
    for (name, next) in NEXT {
        let bed = Bed::with_queue(&["alpha"]);
        bed.clipboard.set_fail(Some(ClipboardError::Busy));
        next(bed.app.handle());
        until("the failure is told", || !bed.toasts().is_empty());
        assert_eq!(bed.toasts(), [ToastKey::ActionFailed], "{name}");
        assert_eq!(bed.state().shelf.queue().len(), 1, "{name}");
    }
}

#[test]
fn a_second_press_during_a_paste_tells_nothing() {
    let bed = Bed::with_queue(&["alpha"]);
    let handle = bed.app.handle().clone();
    let (done, second) = channel();
    let done = Mutex::new(Some(done));
    bed.injector.set_hook(Arc::new(move |_| {
        let Some(done) = done.lock().unwrap().take() else {
            return;
        };
        let state = handle.state::<AppState>();
        paste_next_or_tell(&state);
        done.send(()).unwrap();
    }));
    shortcut_pressed(bed.app.handle(), ShortcutId::PasteNextQueued);
    assert_eq!(second.recv_timeout(PATIENCE), Ok(()));
    until("the item leaves the queue", || {
        bed.state().shelf.queue().is_empty()
    });
    assert_eq!(bed.injector.pastes().len(), 1);
    assert_eq!(bed.toasts(), []);
}

#[test]
fn a_press_meant_for_the_recorder_pastes_nothing() {
    let bed = Bed::with_queue(&["alpha"]);
    let state = bed.state();
    assert!(state.flags.shortcut_recording.start());
    shortcut_pressed(bed.app.handle(), ShortcutId::PasteNextQueued);
    state.flags.shortcut_recording.stop();
    shortcut_pressed(bed.app.handle(), ShortcutId::ClipboardHistory);
    until("the next press is heard", || state.shelf.is_open());
    assert_eq!(bed.clipboard.writes().len(), 0);
    assert_eq!(state.shelf.queue().len(), 1);
}

#[test]
fn a_press_of_the_shelf_hotkey_never_waits_for_the_shelf() {
    let bed = Bed::new();
    let (go, gate) = channel::<()>();
    let gate = Mutex::new(gate);
    bed.ui.set_hook(
        UiMethod::ShowShelf,
        Arc::new(move || {
            assert!(gate.lock().unwrap().recv_timeout(PATIENCE).is_ok());
        }),
    );
    shortcut_pressed(bed.app.handle(), ShortcutId::ClipboardHistory);
    go.send(()).unwrap();
    until("the shelf opens", || bed.ui.count(UiMethod::ShowShelf) == 1);
}

#[test]
fn the_shelf_timers_reveal_and_hide_the_window() {
    let bed = Bed::new();
    let state = bed.state();
    state.shelf.toggle();
    deliver(&state, ScheduledEvent::ShelfReveal { generation: 1 });
    assert_eq!(bed.ui.calls().last(), Some(&UiCall::RevealShelf));
    state.shelf.toggle();
    deliver(&state, ScheduledEvent::ShelfHide { generation: 1 });
    assert_eq!(bed.ui.calls()[2..], [hide(1, true), hide(1, false)]);
}

#[test]
fn a_capture_hides_the_open_shelf_first_and_returns_to_the_app_below_it() {
    let bed = Bed::open_over(412);
    let captured_before = Arc::new(Mutex::new(None));
    let (seen, capturer) = (Arc::clone(&captured_before), Arc::clone(&bed.capturer));
    bed.ui.set_hook(
        UiMethod::HideShelf,
        Arc::new(move || *seen.lock().unwrap() = Some(capturer.capture_calls())),
    );
    bed.capture();
    assert_eq!(*captured_before.lock().unwrap(), Some(0));
    assert!(bed.ui.calls().contains(&hide(1, false)));
    assert!(!bed.state().shelf.is_open());
    assert_eq!(bed.state().driver.previous_app(), Some(app(412)));
    assert_eq!(bed.front.reactivated(), [] as [i32; 0]);
}

#[test]
fn a_capture_without_the_shelf_returns_to_the_app_in_front() {
    let bed = Bed::open_over(412);
    bed.state().shelf.close(ShelfClose::Blur);
    bed.state().shelf.hidden(1);
    let hides = bed.ui.count(UiMethod::HideShelf);
    bed.front.set_frontmost(Ok(Some(app(500))));
    bed.capture();
    assert_eq!(bed.ui.count(UiMethod::HideShelf), hides);
    assert_eq!(bed.state().driver.previous_app(), Some(app(500)));
}

#[test]
fn the_shelf_stays_closed_while_the_capture_runs() {
    let bed = Bed::new();
    bed.capture();
    bed.state().shelf.toggle();
    assert_eq!(bed.ui.count(UiMethod::ShowShelf), 0);
}

#[test]
fn a_window_that_loses_the_focus_closes_unless_it_is_resized() {
    let bed = Bed::open_over(412);
    let state = bed.state();
    let event = |focused| on_window_event(bed.app.handle(), &WindowEvent::Focused(focused));
    state.shelf.resize(5.0, false).unwrap();
    let before = state.settings.get().clipboard.horizontal_height;
    event(false);
    until("the size is stored", || {
        state.settings.get().clipboard.horizontal_height != before
    });
    event(true);
    state.shelf.resize(5.0, true).unwrap();
    assert!(state.shelf.is_open());

    event(false);
    until("the shelf closes", || {
        bed.ui.calls().last() == Some(&hide(1, true))
    });
    assert_eq!(bed.front.reactivated(), [] as [i32; 0]);
}

#[test]
fn the_shelf_closes_when_its_monitor_goes_away() {
    for event in [SystemEvent::DisplaysChanged, SystemEvent::DidWake] {
        let bed = Bed::new();
        bed.ui.set_cursor_monitor(Some(MonitorId(2)));
        bed.state().shelf.toggle();
        subscribe_system_events(bed.app.handle(), &bed.state());
        let left = layout_of(vec![monitor(1, 0.0, 20.0, 10.0, 2.0)]);
        bed.capturer.set_layout(Ok(left));
        bed.events.emit(event);
        until("the shelf is closed", || !bed.state().shelf.is_open());
        assert_eq!(bed.ui.calls().last(), Some(&hide(1, false)), "{event:?}");
    }
}

#[test]
fn a_paste_reaches_the_app_below_the_shelf_after_a_real_wait() {
    let bed = Bed::open_over(412);
    let state = bed.state();
    let id = bed.record("alpha");
    bed.front.set_frontmost(Ok(Some(app(412))));
    let granted = PermissionState::Granted;
    bed.permissions.set_accessibility(Ok(granted));

    let started = Instant::now();
    let pasted = state.shelf.paste(id, PasteMode::Normal);
    assert_eq!(pasted, Ok(PasteOutcome::Pasted));
    assert!(started.elapsed() >= Duration::from_millis(60));
    assert_eq!(bed.injector.pastes(), [(412, PasteMode::Normal)]);
    let written = bed.clipboard.writes();
    let text = (ClipboardFormat::PlainText, b"alpha".to_vec());
    assert_eq!(written[0].entries, [text]);

    let denied = PermissionState::NotGranted;
    bed.permissions.set_accessibility(Ok(denied));
    bed.front.set_frontmost(Ok(Some(app(412))));
    state.shelf.toggle();
    assert_eq!(
        state.shelf.paste(id, PasteMode::Normal),
        Ok(PasteOutcome::CopiedOnly(CopyOnlyCause::Accessibility))
    );
    assert_eq!(
        state.toasts.action(ToastId(1)),
        Some(ToastAction::OpenAccessibility)
    );
}
