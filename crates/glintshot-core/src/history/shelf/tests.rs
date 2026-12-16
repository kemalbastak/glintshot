#![cfg(unix)]

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Barrier, Mutex, Weak};
use std::thread;
use std::time::Duration;

use super::*;
use crate::capture::mock::{layout_of, monitor};
use crate::clipboard::mock::{MockClipboard, MockPasteInjector};
use crate::clock::{EPOCH, MockClock};
use crate::errors::PlatformError;
use crate::fs_port::FsError;
use crate::fs_port::mock::{FsOp, MockFs};
use crate::geometry::{
    MonitorId, MonitorInfo, MonitorLayout, preview_rect, shelf_frame, shelf_range,
};
use crate::history::{ClipText, Snapshot, classify};
use crate::settings::{ClipboardSettings, Platform, SettingsPatch};
use crate::shots::ShotStore;
use crate::spans::trace_capture::capture_trace;
use crate::store::test_fs::TestFs;
use crate::store::{HistoryPaths, NewItem, Recorded};
use crate::system::mock::MockPermissions;
use crate::system::{AppRef, PermissionState};
use crate::toasts::ToastRegistry;
use crate::ui_port::ScheduledEvent;
use crate::ui_port::mock::{MockScheduler, MockUi, UiCall, UiHook, UiMethod};
use ShelfPosition::{Bottom, Left, Right, Top};

const SETTINGS: &str = "/data/settings.json";
const SENTINEL: &str = "SENTINEL-7f3a";
const OWN_PID: i32 = 1;
const NOTES_PID: i32 = 412;
const ROUNDS: usize = 200;
const ENOUGH: Duration = Duration::from_secs(10);
const MUST_STILL_WAIT: Duration = Duration::from_millis(50);

type Journal = Arc<Mutex<Vec<String>>>;
type Reading = Arc<Mutex<Option<UiHook>>>;

struct Front {
    app: Mutex<Result<Option<AppIdentity>, PlatformError>>,
    journal: Journal,
}

impl AppInfoProvider for Front {
    fn frontmost_app(&self) -> Result<Option<AppIdentity>, PlatformError> {
        self.journal.lock().unwrap().push("frontmost".to_owned());
        self.app.lock().unwrap().clone()
    }

    fn reactivate(&self, app: &AppIdentity) -> Result<(), PlatformError> {
        let call = format!("reactivate {}", app.pid);
        self.journal.lock().unwrap().push(call);
        Ok(())
    }

    fn own_pid(&self) -> i32 {
        OWN_PID
    }

    fn running_apps(&self) -> Result<Vec<AppRef>, PlatformError> {
        Ok(Vec::new())
    }

    fn identify(&self, _path: &Path) -> Result<Option<AppRef>, PlatformError> {
        Ok(None)
    }
}

struct Bed {
    shelf: Arc<ShelfService>,
    ui: Arc<MockUi>,
    front: Arc<Front>,
    scheduler: Arc<MockScheduler>,
    settings: Arc<SettingsStore>,
    files: Arc<MockFs>,
    layout: LayoutCell,
    capturing: Arc<AtomicBool>,
    reading: Reading,
    journal: Journal,
    _root: tempfile::TempDir,
}

fn app(pid: i32) -> AppIdentity {
    AppIdentity {
        pid,
        name: SENTINEL.to_owned(),
        app_id: None,
    }
}

fn laptop() -> MonitorInfo {
    monitor(1, 0.0, 1440.0, 900.0, 2.0)
}

fn desk() -> MonitorInfo {
    monitor(2, 1440.0, 2560.0, 1440.0, 1.0)
}

fn frame(position: ShelfPosition, size: f64, monitor: &MonitorInfo) -> ShelfFrame {
    ShelfFrame {
        position,
        size,
        range: shelf_range(position, monitor),
        rect: shelf_frame(position, size, monitor),
    }
}

fn preview(position: ShelfPosition, size: f64, monitor: &MonitorInfo) -> ShelfFrame {
    ShelfFrame {
        rect: preview_rect(position, size, monitor),
        ..frame(position, size, monitor)
    }
}

fn hide(generation: u64, animate: bool) -> UiCall {
    UiCall::HideShelf {
        generation,
        animate,
    }
}

fn framed(position: ShelfPosition, size: f64, monitor: &MonitorInfo) -> UiCall {
    UiCall::FrameShelf {
        frame: frame(position, size, monitor),
        monitor: monitor.id,
    }
}

fn previewed(position: ShelfPosition, size: f64, monitor: &MonitorInfo) -> UiCall {
    UiCall::FrameShelf {
        frame: preview(position, size, monitor),
        monitor: monitor.id,
    }
}

fn shown(call: &UiCall) -> Option<(&ShelfOpen, MonitorId)> {
    match call {
        UiCall::ShowShelf { open, monitor } => Some((open, *monitor)),
        _ => None,
    }
}

impl Bed {
    fn new() -> Self {
        Self::with_store(|_| Ok(()))
    }

    fn with_store(gate: fn(&str) -> Result<(), FsError>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("history");
        let clock = Arc::new(MockClock::new(0, 1_800_000_000_000, EPOCH));
        let (journal, reading) = (Journal::default(), Reading::default());
        let (seen, hook) = (Arc::clone(&journal), Arc::clone(&reading));
        let fs = TestFs::gated(move |op, _| {
            seen.lock().unwrap().push("store".to_owned());
            let hook = hook.lock().unwrap().take();
            if let Some(hook) = hook {
                hook();
            }
            gate(op)
        });
        let store = Arc::new(HistoryStore::new(
            HistoryPaths {
                db: dir.join("history.db"),
                images: dir.join("images"),
                thumbs: dir.join("thumbs"),
                dir,
            },
            Arc::new(fs),
            clock.clone(),
        ));
        let files = Arc::new(MockFs::new());
        let (settings, _) = SettingsStore::load(
            Path::new(SETTINGS).to_path_buf(),
            files.clone(),
            clock,
            Platform::MacOs,
            Path::new("/p"),
        )
        .unwrap();
        let settings = Arc::new(settings);
        let front = Arc::new(Front {
            app: Mutex::new(Ok(Some(app(NOTES_PID)))),
            journal: Arc::clone(&journal),
        });
        let ui = Arc::new(MockUi::new());
        let scheduler = Arc::new(MockScheduler::new());
        let layout = LayoutCell::new(layout_of(vec![laptop(), desk()]));
        let capturing = Arc::new(AtomicBool::new(false));
        let is_capturing = Arc::clone(&capturing);
        let shelf = ShelfService::new(ShelfDeps {
            store,
            settings: Arc::clone(&settings),
            ui: ui.clone(),
            app_info: front.clone(),
            scheduler: scheduler.clone(),
            layout: layout.clone(),
            is_capturing: Arc::new(move || is_capturing.load(Ordering::SeqCst)),
            clipboard: Arc::new(TrackedClipboard::new(Arc::new(MockClipboard::default()))),
            paste: Arc::new(MockPasteInjector::new(false)),
            permissions: Arc::new(MockPermissions::new(PermissionState::NotGranted)),
            toasts: Arc::new(ToastPresenter::new(
                ui.clone(),
                Arc::new(ToastRegistry::new(Arc::new(ShotStore::new()))),
                layout.clone(),
            )),
            sleep: Arc::new(|_| {}),
            platform: Platform::MacOs,
        });
        Self {
            shelf,
            ui,
            front,
            scheduler,
            settings,
            files,
            layout,
            capturing,
            reading,
            journal,
            _root: root,
        }
    }

    fn open() -> Self {
        let bed = Self::new();
        bed.shelf.toggle();
        bed.shelf.painted(1);
        assert!(bed.shelf.is_open());
        bed.journal.lock().unwrap().clear();
        bed
    }

    fn calls_of(&self, act: impl FnOnce(&ShelfService)) -> Vec<UiCall> {
        let before = self.ui.calls().len();
        act(&self.shelf);
        self.ui.calls().split_off(before)
    }

    fn in_front(&self, app: Result<Option<AppIdentity>, PlatformError>) {
        *self.front.app.lock().unwrap() = app;
    }

    fn while_reading(&self, act: impl Fn(&ShelfService) + Send + Sync + 'static) {
        *self.reading.lock().unwrap() = Some(self.hook(act));
    }

    fn during(&self, method: UiMethod, act: impl Fn(&ShelfService) + Send + Sync + 'static) {
        self.ui.set_hook(method, self.hook(act));
    }

    fn hook(&self, act: impl Fn(&ShelfService) + Send + Sync + 'static) -> UiHook {
        let shelf: Weak<ShelfService> = Arc::downgrade(&self.shelf);
        Arc::new(move || act(&shelf.upgrade().unwrap()))
    }

    fn set(&self, change: impl FnOnce(&mut ClipboardSettings)) {
        let mut clipboard = self.settings.get().clipboard;
        change(&mut clipboard);
        self.settings.set_clipboard(clipboard);
    }

    fn stored(&self) -> (ShelfPosition, u32, u32) {
        let clipboard = self.settings.get().clipboard;
        (
            clipboard.shelf_position,
            clipboard.horizontal_height,
            clipboard.vertical_width,
        )
    }

    fn writes(&self) -> usize {
        self.files.count(FsOp::WriteAtomic)
    }

    fn fail_writes(&self) {
        self.files.fail(
            FsOp::WriteAtomic,
            Path::new(SETTINGS),
            FsError::PermissionDenied,
        );
    }

    fn journal(&self) -> Vec<String> {
        std::mem::take(&mut *self.journal.lock().unwrap())
    }

    fn frame(&self) -> ShelfFrame {
        self.shelf.current().unwrap().frame
    }
}

#[test]
fn the_shelf_opens_on_the_monitor_with_the_cursor() {
    for (cursor, expected) in [
        (Some(MonitorId(2)), desk()),
        (None, laptop()),
        (Some(MonitorId(9)), laptop()),
    ] {
        let bed = Bed::new();
        bed.ui.set_cursor_monitor(cursor);
        let calls = bed.calls_of(ShelfService::toggle);
        assert_eq!(calls.len(), 1, "{cursor:?}");
        let (open, on) = shown(&calls[0]).unwrap();
        assert_eq!(on, expected.id, "{cursor:?}");
        assert_eq!(open.frame, frame(Bottom, 300.0, &expected), "{cursor:?}");
    }
}

#[test]
fn a_size_stored_for_a_large_monitor_is_limited_on_a_small_one() {
    let bed = Bed::new();
    bed.set(|clipboard| clipboard.horizontal_height = 800);
    bed.shelf.toggle();
    assert_eq!(bed.frame(), frame(Bottom, 540.0, &laptop()));
    assert_eq!(bed.stored(), (Bottom, 800, 380));
}

#[test]
fn without_a_monitor_nothing_opens_until_one_is_there() {
    let bed = Bed::new();
    bed.layout.set(MonitorLayout::empty());
    assert_eq!(bed.calls_of(ShelfService::toggle), []);
    assert!(!bed.shelf.is_open());
    bed.layout.set(layout_of(vec![laptop()]));
    assert_eq!(bed.calls_of(ShelfService::toggle).len(), 1);
}

#[test]
fn the_window_is_shown_with_its_items_and_revealed_once_after_the_paint() {
    let bed = Bed::new();
    bed.shelf.deps.store.record(note("alpha")).unwrap();
    bed.journal();
    let at_show = Arc::new(Mutex::new(Vec::new()));
    let (seen, scheduler) = (Arc::clone(&at_show), Arc::clone(&bed.scheduler));
    bed.during(UiMethod::ShowShelf, move |_| {
        seen.lock().unwrap().extend(scheduler.scheduled());
    });
    let calls = bed.calls_of(ShelfService::toggle);
    let timer = (250, ScheduledEvent::ShelfReveal { generation: 1 });
    assert_eq!(*at_show.lock().unwrap(), [timer]);
    assert_eq!(bed.scheduler.scheduled(), [timer]);
    let (open, _) = shown(&calls[0]).unwrap();
    let previews: Vec<_> = open.page.iter().flat_map(|page| &page.rows).collect();
    assert_eq!(previews.len(), 1);
    assert_eq!(previews[0].preview.as_deref(), Some("alpha"));
    assert_eq!(bed.shelf.current().as_ref(), Some(open));

    assert_eq!(bed.calls_of(|shelf| shelf.painted(7)), []);
    let revealed = bed.calls_of(|shelf| shelf.painted(1));
    assert_eq!(revealed, [UiCall::RevealShelf]);
    assert_eq!(bed.calls_of(|shelf| shelf.painted(1)), []);
}

#[test]
fn the_app_in_front_is_read_before_the_items() {
    let bed = Bed::new();
    let at_show = Arc::new(Mutex::new(Vec::new()));
    let (seen, journal) = (Arc::clone(&at_show), Arc::clone(&bed.journal));
    bed.during(UiMethod::ShowShelf, move |_| {
        seen.lock().unwrap().clone_from(&journal.lock().unwrap());
    });
    bed.shelf.toggle();
    let mut order = at_show.lock().unwrap().clone();
    order.dedup();
    assert_eq!(order, ["frontmost", "store"]);
}

#[test]
fn a_history_that_cannot_be_read_opens_the_shelf_without_items() {
    let bed = Bed::with_store(|_| Err(FsError::PermissionDenied));
    let calls = bed.calls_of(ShelfService::toggle);
    let (open, _) = shown(&calls[0]).unwrap();
    assert_eq!(open.page, None);
    bed.shelf.painted(1);
    assert!(bed.shelf.is_open());
}

#[test]
fn the_shelf_is_told_what_is_saved() {
    let only = |image: bool, text: bool| {
        move |clipboard: &mut ClipboardSettings| {
            let types = &mut clipboard.types;
            (types.image, types.text) = (image, text);
            (types.link, types.file, types.color) = (false, false, false);
        }
    };
    let off = |clipboard: &mut ClipboardSettings| {
        clipboard.enabled = false;
        clipboard.mask_sensitive = false;
    };
    type Change = Box<dyn Fn(&mut ClipboardSettings)>;
    let table: [(Change, [bool; 4]); 4] = [
        (Box::new(off), [false, false, false, false]),
        (Box::new(only(false, false)), [true, false, false, true]),
        (Box::new(only(true, false)), [true, true, true, true]),
        (Box::new(only(false, true)), [true, true, false, true]),
    ];
    for (change, expected) in table {
        let bed = Bed::new();
        bed.set(change);
        bed.shelf.toggle();
        let open = bed.shelf.current().unwrap();
        let told = [
            open.saving,
            open.saving_any,
            open.saving_images,
            open.mask_sensitive,
        ];
        assert_eq!(told, expected);
    }
}

#[test]
fn every_opening_has_the_sections_of_that_moment() {
    let bed = Bed::new();
    let names = || -> Vec<String> {
        let open = bed.shelf.current().unwrap();
        assert!(open.page.is_some());
        open.sections
            .into_iter()
            .map(|section| section.name)
            .collect()
    };
    bed.shelf.toggle();
    assert_eq!(names(), [] as [&str; 0]);
    bed.shelf.deps.store.create_section("Work").unwrap();
    bed.shelf.deps.store.create_section("Home").unwrap();
    bed.shelf.painted(1);
    bed.shelf.close(ShelfClose::Paste);
    bed.shelf.toggle();
    assert_eq!(names(), ["Work", "Home"]);
    bed.set(|clipboard| clipboard.mask_sensitive = false);
    bed.shelf.follow_settings();
    assert_eq!(names(), ["Work", "Home"]);
}

#[test]
fn nothing_opens_while_a_capture_runs() {
    let bed = Bed::new();
    bed.capturing.store(true, Ordering::SeqCst);
    assert_eq!(bed.calls_of(ShelfService::toggle), []);
    assert_eq!(bed.journal(), [] as [String; 0]);
    assert_eq!(bed.scheduler.scheduled(), []);
    assert!(!bed.shelf.is_open());
    bed.capturing.store(false, Ordering::SeqCst);
    assert_eq!(bed.calls_of(ShelfService::toggle).len(), 1);
}

#[test]
fn a_capture_that_starts_while_the_items_are_read_wins() {
    let bed = Bed::new();
    let capturing = Arc::clone(&bed.capturing);
    bed.while_reading(move |_| capturing.store(true, Ordering::SeqCst));
    assert_eq!(bed.calls_of(ShelfService::toggle), []);
    assert!(!bed.shelf.is_open());
}

#[test]
fn the_target_is_the_app_in_front_but_never_this_app() {
    let unreadable = PlatformError::Unavailable {
        operation: "frontmost_app",
    };
    for (front, target) in [
        (Ok(Some(app(NOTES_PID))), Some(app(NOTES_PID))),
        (Ok(Some(app(OWN_PID))), None),
        (Err(unreadable), None),
    ] {
        let bed = Bed::new();
        assert_eq!(bed.shelf.take_target(), None);
        bed.in_front(front);
        bed.shelf.toggle();
        assert!(bed.shelf.is_open());
        assert_eq!(bed.shelf.take_target(), target);
        assert_eq!(bed.shelf.take_target(), None);
    }
}

#[test]
fn a_toggle_gives_the_focus_back_before_the_animation_and_hides_once() {
    let bed = Bed::open();
    let at_hide = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&at_hide);
    let (journal, scheduler) = (Arc::clone(&bed.journal), Arc::clone(&bed.scheduler));
    bed.during(UiMethod::HideShelf, move |_| {
        let state = (journal.lock().unwrap().clone(), scheduler.scheduled());
        seen.lock().unwrap().push(state);
    });
    bed.scheduler.fire_next();
    assert_eq!(bed.calls_of(ShelfService::toggle), [hide(1, true)]);
    let given_back = vec![format!("reactivate {NOTES_PID}")];
    let timer = vec![(150, ScheduledEvent::ShelfHide { generation: 1 })];
    assert_eq!(*at_hide.lock().unwrap(), [(given_back, timer)]);
    assert!(!bed.shelf.is_open());
    assert_eq!(bed.shelf.current(), None);

    assert_eq!(bed.calls_of(|shelf| shelf.hidden(1)), [hide(1, false)]);
    assert_eq!(bed.calls_of(|shelf| shelf.hidden(1)), []);
}

#[test]
fn each_reason_to_close_decides_about_the_focus_and_the_animation() {
    for (why, reactivated, animate) in [
        (ShelfClose::Escape, 1, true),
        (ShelfClose::Toggle, 1, true),
        (ShelfClose::Blur, 0, true),
        (ShelfClose::Capture, 0, false),
        (ShelfClose::Paste, 0, false),
        (ShelfClose::Settings, 0, false),
        (ShelfClose::Editor, 0, false),
    ] {
        let bed = Bed::open();
        let calls = bed.calls_of(|shelf| shelf.close(why));
        assert_eq!(calls, [hide(1, animate)], "{why:?}");
        assert_eq!(bed.journal().len(), reactivated, "{why:?}");
        assert!(!bed.shelf.is_open(), "{why:?}");
        let late = bed.calls_of(|shelf| {
            shelf.close(why);
            shelf.painted(1);
            shelf.hidden(1);
        });
        let expected: &[UiCall] = if animate { &[hide(1, false)] } else { &[] };
        assert_eq!(late, expected, "{why:?}");
    }
}

#[test]
fn a_capture_during_the_out_animation_hides_the_shelf_now() {
    let bed = Bed::open();
    bed.shelf.close(ShelfClose::Escape);
    assert_eq!(bed.shelf.take_target(), Some(app(NOTES_PID)));
    let calls = bed.calls_of(|shelf| shelf.close(ShelfClose::Capture));
    assert_eq!(calls, [hide(1, false)]);
    assert_eq!(bed.calls_of(|shelf| shelf.hidden(1)), []);
}

#[test]
fn a_shelf_without_the_focus_is_not_closed_by_a_blur() {
    let bed = Bed::new();
    bed.shelf.toggle();
    assert_eq!(bed.calls_of(|shelf| shelf.close(ShelfClose::Blur)), []);
    bed.shelf.painted(1);
    let calls = bed.calls_of(|shelf| shelf.close(ShelfClose::Blur));
    assert_eq!(calls, [hide(1, true)]);
    assert_eq!(bed.shelf.take_target(), None);
}

#[test]
fn a_shelf_that_is_closing_opens_again_as_a_new_one() {
    let bed = Bed::open();
    bed.shelf.close(ShelfClose::Escape);
    bed.in_front(Ok(Some(app(OWN_PID))));
    let calls = bed.calls_of(ShelfService::toggle);
    assert_eq!(calls.len(), 1);
    assert_eq!(shown(&calls[0]).unwrap().0.generation, 2);
    let late = bed.calls_of(|shelf| {
        shelf.hidden(1);
        shelf.close(ShelfClose::Blur);
        shelf.painted(1);
    });
    assert_eq!(late, []);
    let revealed = bed.calls_of(|shelf| shelf.painted(2));
    assert_eq!(revealed, [UiCall::RevealShelf]);
    assert_eq!(bed.shelf.take_target(), Some(app(NOTES_PID)));
}

#[test]
fn a_late_hide_of_the_old_shelf_does_not_cut_the_animation_of_the_new_one() {
    let bed = Bed::open();
    bed.shelf.close(ShelfClose::Escape);
    bed.shelf.toggle();
    bed.shelf.painted(2);
    bed.shelf.close(ShelfClose::Escape);
    assert_eq!(bed.calls_of(|shelf| shelf.hidden(1)), []);
    assert_eq!(bed.calls_of(|shelf| shelf.hidden(2)), [hide(2, false)]);
}

#[test]
fn a_toggle_while_the_items_are_read_leaves_nothing_on_the_screen() {
    let bed = Bed::new();
    bed.while_reading(ShelfService::toggle);
    assert_eq!(bed.calls_of(ShelfService::toggle), []);
    assert!(!bed.shelf.is_open());
}

#[test]
fn a_reopened_shelf_that_is_closed_before_it_is_shown_hides_the_old_window() {
    let bed = Bed::open();
    bed.shelf.close(ShelfClose::Escape);
    bed.capturing.store(true, Ordering::SeqCst);
    assert_eq!(bed.calls_of(ShelfService::toggle), []);
    bed.capturing.store(false, Ordering::SeqCst);

    bed.layout.set(MonitorLayout::empty());
    assert_eq!(bed.calls_of(ShelfService::toggle), [hide(2, false)]);
    assert!(!bed.shelf.is_open());
}

#[test]
fn a_toggle_while_the_window_is_being_shown_hides_it_after_that() {
    let bed = Bed::new();
    bed.during(UiMethod::ShowShelf, ShelfService::toggle);
    let calls = bed.calls_of(ShelfService::toggle);
    assert_eq!(calls.len(), 2);
    assert!(shown(&calls[0]).is_some());
    assert_eq!(calls[1], hide(1, true));
}

#[test]
fn two_toggles_at_once_open_and_close_one_shelf() {
    let bed = Bed::new();
    for round in 0..ROUNDS {
        let together = Barrier::new(2);
        let calls = bed.calls_of(|shelf| {
            thread::scope(|scope| {
                for _ in 0..2 {
                    scope.spawn(|| {
                        together.wait();
                        shelf.toggle();
                    });
                }
            });
        });
        assert!(!bed.shelf.is_open(), "{round}");
        let methods: Vec<UiMethod> = calls.iter().map(UiCall::method).collect();
        let is_paired = methods.is_empty() || methods == [UiMethod::ShowShelf, UiMethod::HideShelf];
        assert!(is_paired, "{round}: {methods:?}");
        while let Some(timer) = bed.scheduler.fire_next() {
            match timer {
                ScheduledEvent::ShelfReveal { generation } => bed.shelf.painted(generation),
                ScheduledEvent::ShelfHide { generation } => bed.shelf.hidden(generation),
                other => panic!("{other:?}"),
            }
        }
        if let Some(last) = bed.ui.calls().last() {
            assert!(matches!(last, UiCall::HideShelf { animate: false, .. }));
        }
    }
}

#[test]
fn a_capture_waits_until_the_window_is_hidden() {
    let bed = Bed::new();
    let (entered, showing) = channel();
    let (release, released) = channel::<()>();
    let released = Mutex::new(released);
    bed.during(UiMethod::ShowShelf, move |_| {
        entered.send(()).unwrap();
        released.lock().unwrap().recv_timeout(ENOUGH).unwrap();
    });
    thread::scope(|scope| {
        scope.spawn(|| bed.shelf.toggle());
        showing.recv_timeout(ENOUGH).unwrap();
        let (done, closed) = channel();
        let bed = &bed;
        scope.spawn(move || {
            bed.shelf.close(ShelfClose::Capture);
            done.send(bed.ui.count(UiMethod::HideShelf)).unwrap();
        });
        let early = closed.recv_timeout(MUST_STILL_WAIT);
        release.send(()).unwrap();
        assert_eq!(early, Err(RecvTimeoutError::Timeout));
        assert_eq!(closed.recv_timeout(ENOUGH), Ok(1));
    });
}

#[test]
fn no_other_paste_starts_before_the_pasted_item_left_the_queue() {
    let bed = Bed::open();
    let recorded = bed.shelf.deps.store.record(note("queued")).unwrap();
    let Recorded::Inserted(id) = recorded else {
        panic!("{recorded:?}");
    };
    bed.shelf.toggle_queued(id).unwrap();
    let (leave, leaving) = channel();
    let (hold, held) = channel();
    let held = Mutex::new(held);
    bed.during(UiMethod::HideShelf, move |_| {
        leave.send(()).unwrap();
        held.lock().unwrap().recv_timeout(ENOUGH).unwrap();
    });
    thread::scope(|scope| {
        let paste = scope.spawn(|| bed.shelf.paste_next());
        leaving.recv_timeout(ENOUGH).unwrap();
        let queued = bed.shelf.queued();
        hold.send(()).unwrap();
        let since = Instant::now();
        let mut may_start = false;
        while !may_start && since.elapsed() < MUST_STILL_WAIT {
            may_start = bed.shelf.pasting.try_lock().is_ok();
            thread::yield_now();
        }
        let front = queued.queue.front();
        drop(queued);
        assert_eq!((front, may_start), (Some(id), false));
        assert!(matches!(paste.join().unwrap(), Ok(Some(_))));
    });
    assert_eq!(bed.shelf.queue(), []);
}

#[test]
fn a_drag_moves_the_frame_and_is_stored_once_at_its_end() {
    let bed = Bed::open();
    let writes = bed.writes();
    let calls = bed.calls_of(|shelf| {
        let moved = shelf.resize(420.0, false);
        assert_eq!(moved, Ok(frame(Bottom, 420.0, &laptop())));
    });
    assert_eq!(calls, [framed(Bottom, 420.0, &laptop())]);
    assert_eq!((bed.stored(), bed.writes()), ((Bottom, 300, 380), writes));

    let calls = bed.calls_of(|shelf| {
        shelf.resize(450.0, true).unwrap();
    });
    assert_eq!(calls, [framed(Bottom, 450.0, &laptop())]);
    assert_eq!(
        (bed.stored(), bed.writes()),
        ((Bottom, 450, 380), writes + 1)
    );
    assert!(bed.shelf.is_open());
}

#[test]
fn a_blur_during_a_drag_stores_the_size_and_closes_at_the_end_if_the_focus_is_away() {
    for comes_back in [false, true] {
        let bed = Bed::open();
        let writes = bed.writes();
        bed.shelf.resize(420.0, false).unwrap();
        assert_eq!(bed.calls_of(|shelf| shelf.close(ShelfClose::Blur)), []);
        assert!(bed.shelf.is_open());
        assert_eq!(bed.stored(), (Bottom, 420, 380));
        if comes_back {
            bed.shelf.focused();
        }
        let calls = bed.calls_of(|shelf| {
            shelf.resize(420.0, true).unwrap();
        });
        let expected: &[UiCall] = if comes_back { &[] } else { &[hide(1, true)] };
        assert_eq!(calls, expected);
        assert_eq!(bed.shelf.is_open(), comes_back);
        assert_eq!(bed.writes(), writes + 1);
        assert_eq!(bed.journal(), [] as [String; 0]);
    }
}

#[test]
fn a_size_outside_the_limits_is_limited_and_a_number_that_is_none_is_refused() {
    let bed = Bed::open();
    for (asked, size) in [(1.0, 220.0), (4000.0, 540.0), (219.0, 220.0)] {
        assert_eq!(
            bed.shelf.resize(asked, false),
            Ok(frame(Bottom, size, &laptop()))
        );
    }
    for none in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let refused = bed.shelf.resize(none, true);
        assert!(matches!(
            refused,
            Err(ShelfError::Settings(SettingsError::Invalid { .. }))
        ));
    }
    assert_eq!(bed.frame().size, 220.0);
    bed.shelf.close(ShelfClose::Capture);
    assert_eq!(bed.shelf.resize(300.0, true), Err(ShelfError::NotOpen));
    assert_eq!(bed.stored(), (Bottom, 300, 380));
}

#[test]
fn a_size_is_stored_for_its_dock_within_the_limits_of_the_settings() {
    let huge = || monitor(1, 0.0, 8000.0, 4000.0, 1.0);
    let tiny = || monitor(1, 0.0, 400.0, 300.0, 1.0);
    for (dock, screen, asked, size, stored) in [
        (Top, laptop(), 333.4, 333.4, (Top, 333, 380)),
        (Right, laptop(), 500.0, 500.0, (Right, 300, 500)),
        (Bottom, huge(), 4000.0, 2400.0, (Bottom, 2000, 380)),
        (Left, huge(), 4000.0, 4000.0, (Left, 300, 2000)),
        (Bottom, tiny(), 1.0, 180.0, (Bottom, 220, 380)),
    ] {
        let bed = Bed::new();
        bed.layout.set(layout_of(vec![screen]));
        bed.set(|clipboard| clipboard.shelf_position = dock);
        bed.shelf.toggle();
        bed.shelf.painted(1);
        assert_eq!(bed.shelf.resize(asked, true).unwrap().size, size);
        assert_eq!(bed.stored(), stored);
    }
}

#[test]
fn a_window_that_cannot_be_moved_keeps_its_size() {
    let bed = Bed::open();
    bed.ui.set_fail(UiMethod::FrameShelf, true);
    let failed = UiError::Tauri {
        operation: "frame_shelf",
    };
    assert_eq!(bed.shelf.resize(420.0, true), Err(failed.into()));
    assert_eq!(bed.frame(), frame(Bottom, 300.0, &laptop()));
    assert_eq!(bed.stored(), (Bottom, 300, 380));
    bed.ui.set_fail(UiMethod::FrameShelf, false);
    let calls = bed.calls_of(|shelf| {
        shelf.resize(420.0, true).unwrap();
    });
    assert_eq!(calls, [framed(Bottom, 420.0, &laptop())]);
}

#[test]
fn another_dock_moves_the_open_shelf_with_the_size_of_that_dock() {
    let bed = Bed::open();
    let calls = bed.calls_of(|shelf| {
        let moved = shelf.set_position(Left);
        assert_eq!(moved, Ok(frame(Left, 380.0, &laptop())));
    });
    assert_eq!(calls, [framed(Left, 380.0, &laptop())]);
    assert_eq!(bed.stored(), (Left, 300, 380));
    let open = bed.shelf.current().unwrap();
    assert_eq!(
        (open.generation, open.frame),
        (1, frame(Left, 380.0, &laptop()))
    );
}

#[test]
fn a_dock_that_cannot_be_stored_or_has_no_shelf_changes_nothing() {
    let bed = Bed::open();
    bed.fail_writes();
    let calls = bed.calls_of(|shelf| {
        let refused = shelf.set_position(Left);
        let unwritable = SettingsError::Io(FsError::PermissionDenied);
        assert_eq!(refused, Err(unwritable.into()));
    });
    assert_eq!(calls, []);
    assert_eq!(bed.frame(), frame(Bottom, 300.0, &laptop()));

    let closed = Bed::new();
    assert_eq!(closed.shelf.set_position(Left), Err(ShelfError::NotOpen));
    assert_eq!(closed.stored(), (Bottom, 300, 380));
}

#[test]
fn an_open_shelf_follows_settings_that_change_elsewhere() {
    let bed = Bed::open();
    assert_eq!(bed.calls_of(ShelfService::follow_settings), []);
    let applied = |patch| bed.settings.apply(patch).unwrap();
    applied(SettingsPatch::SetShelfHeight(400));
    let calls = bed.calls_of(ShelfService::follow_settings);
    assert_eq!(calls, [framed(Bottom, 400.0, &laptop())]);
    applied(SettingsPatch::SetShelfPosition(Right));
    bed.set(|clipboard| clipboard.mask_sensitive = false);
    let calls = bed.calls_of(ShelfService::follow_settings);
    assert_eq!(calls, [framed(Right, 380.0, &laptop())]);
    assert!(!bed.shelf.current().unwrap().mask_sensitive);

    bed.shelf.resize(400.4, true).unwrap();
    assert_eq!(bed.calls_of(ShelfService::follow_settings), []);

    bed.shelf.close(ShelfClose::Capture);
    applied(SettingsPatch::SetShelfPosition(Top));
    assert_eq!(bed.calls_of(ShelfService::follow_settings), []);
}

#[test]
fn a_preview_grows_the_shelf_once_and_gives_the_old_frame_back() {
    let bed = Bed::open();
    let small = frame(Bottom, 300.0, &laptop());
    let large = preview(Bottom, 300.0, &laptop());
    for (open, expected, moved) in [
        (false, small, vec![]),
        (true, large, vec![previewed(Bottom, 300.0, &laptop())]),
        (true, large, vec![]),
        (false, small, vec![framed(Bottom, 300.0, &laptop())]),
    ] {
        let calls = bed.calls_of(|shelf| {
            assert_eq!(shelf.set_preview(open), Ok(expected));
        });
        assert_eq!(calls, moved, "{open}");
        assert_eq!(bed.frame(), expected);
    }
    bed.shelf.close(ShelfClose::Capture);
    assert_eq!(bed.shelf.set_preview(true), Err(ShelfError::NotOpen));
}

#[test]
fn a_shelf_closed_with_its_preview_opens_without_it() {
    let bed = Bed::open();
    let writes = bed.writes();
    bed.shelf.set_preview(true).unwrap();
    bed.shelf.close(ShelfClose::Escape);
    bed.shelf.toggle();
    assert_eq!(bed.frame(), frame(Bottom, 300.0, &laptop()));
    let calls = bed.calls_of(|shelf| {
        shelf.set_preview(true).unwrap();
    });
    assert_eq!(calls, [previewed(Bottom, 300.0, &laptop())]);
    assert_eq!((bed.stored(), bed.writes()), ((Bottom, 300, 380), writes));
}

#[test]
fn a_shelf_with_a_preview_ignores_a_drag_and_still_closes_on_a_blur() {
    let bed = Bed::open();
    let writes = bed.writes();
    bed.shelf.set_preview(true).unwrap();
    let calls = bed.calls_of(|shelf| {
        for commit in [false, true, false] {
            let kept = preview(Bottom, 300.0, &laptop());
            assert_eq!(shelf.resize(420.0, commit), Ok(kept), "{commit}");
        }
    });
    assert_eq!(calls, []);
    assert_eq!((bed.stored(), bed.writes()), ((Bottom, 300, 380), writes));
    let calls = bed.calls_of(|shelf| shelf.close(ShelfClose::Blur));
    assert_eq!(calls, [hide(1, true)]);
}

#[test]
fn a_drag_that_ends_in_a_preview_keeps_its_size_and_the_focus_rule() {
    let bed = Bed::open();
    bed.shelf.resize(420.0, false).unwrap();
    bed.shelf.set_preview(true).unwrap();
    let kept = preview(Bottom, 420.0, &laptop());
    assert_eq!(bed.shelf.resize(500.0, false), Ok(kept));
    let calls = bed.calls_of(|shelf| shelf.close(ShelfClose::Blur));
    assert_eq!(calls, []);
    let calls = bed.calls_of(|shelf| assert_eq!(shelf.resize(500.0, true), Ok(kept)));
    assert_eq!(calls, [hide(1, true)]);
    assert_eq!(bed.stored(), (Bottom, 420, 380));
}

#[test]
fn another_dock_closes_the_preview_before_the_shelf_moves() {
    type Move = fn(&Bed);
    let on_the_shelf: Move = |bed| {
        let moved = bed.shelf.set_position(Left);
        assert_eq!(moved, Ok(frame(Left, 380.0, &laptop())));
    };
    let in_the_settings: Move = |bed| {
        let patch = SettingsPatch::SetShelfPosition(Left);
        bed.settings.apply(patch).unwrap();
        bed.shelf.follow_settings();
    };
    for place in [on_the_shelf, in_the_settings] {
        let bed = Bed::open();
        bed.shelf.set_preview(true).unwrap();
        let calls = bed.calls_of(|_| place(&bed));
        let expected = [
            framed(Bottom, 300.0, &laptop()),
            framed(Left, 380.0, &laptop()),
        ];
        assert_eq!(calls, expected);
        let calls = bed.calls_of(|shelf| {
            shelf.set_preview(true).unwrap();
        });
        assert_eq!(calls, [previewed(Left, 380.0, &laptop())]);
    }
}

#[test]
fn an_open_preview_follows_its_monitor_and_the_size_in_the_settings() {
    let bed = Bed::open();
    bed.shelf.set_preview(true).unwrap();
    let smaller = monitor(1, 0.0, 1000.0, 700.0, 2.0);
    bed.layout.set(layout_of(vec![smaller.clone(), desk()]));
    let calls = bed.calls_of(ShelfService::follow_layout);
    assert_eq!(calls, [previewed(Bottom, 300.0, &smaller)]);

    let patch = SettingsPatch::SetShelfHeight(250);
    bed.settings.apply(patch).unwrap();
    let calls = bed.calls_of(ShelfService::follow_settings);
    assert_eq!(calls, [previewed(Bottom, 250.0, &smaller)]);
    let calls = bed.calls_of(|shelf| {
        shelf.set_preview(false).unwrap();
    });
    assert_eq!(calls, [framed(Bottom, 250.0, &smaller)]);
}

#[test]
fn a_preview_the_window_refuses_leaves_the_state_the_window_has() {
    let failed = UiError::Tauri {
        operation: "frame_shelf",
    };
    let refused: Result<ShelfFrame, ShelfError> = Err(failed.into());
    let bed = Bed::open();
    let refuse = |on| bed.ui.set_fail(UiMethod::FrameShelf, on);
    let set = |open: bool| {
        bed.calls_of(|shelf| {
            shelf.set_preview(open).unwrap();
        })
    };

    refuse(true);
    assert_eq!(bed.shelf.set_preview(true), refused);
    assert_eq!(bed.frame(), frame(Bottom, 300.0, &laptop()));
    refuse(false);
    for size in [310.0, 300.0] {
        let resized = bed.shelf.resize(size, true);
        assert_eq!(resized, Ok(frame(Bottom, size, &laptop())));
    }
    assert_eq!(set(true), [previewed(Bottom, 300.0, &laptop())]);

    refuse(true);
    assert_eq!(bed.shelf.set_preview(false), refused);
    assert_eq!(bed.frame(), preview(Bottom, 300.0, &laptop()));
    assert_eq!(bed.shelf.set_position(Left), refused);
    assert_eq!(bed.frame(), preview(Bottom, 300.0, &laptop()));
    refuse(false);
    let kept = bed.shelf.resize(310.0, true);
    assert_eq!(kept, Ok(preview(Bottom, 300.0, &laptop())));
    assert_eq!(set(false), [framed(Bottom, 300.0, &laptop())]);
}

#[test]
fn a_shelf_whose_monitor_is_gone_closes_and_gives_no_focus_away() {
    let bed = Bed::open();
    assert_eq!(bed.calls_of(ShelfService::follow_layout), []);
    let smaller = monitor(1, 0.0, 1000.0, 400.0, 2.0);
    bed.layout.set(layout_of(vec![smaller.clone(), desk()]));
    let calls = bed.calls_of(ShelfService::follow_layout);
    assert_eq!(calls, [framed(Bottom, 240.0, &smaller)]);

    bed.layout.set(layout_of(vec![desk()]));
    let calls = bed.calls_of(ShelfService::follow_layout);
    assert_eq!(calls, [hide(1, false)]);
    assert!(!bed.shelf.is_open());
    assert_eq!(bed.journal(), [] as [String; 0]);
}

#[test]
fn a_shelf_that_cannot_be_shown_or_revealed_is_closed_and_opens_next_time() {
    for method in [UiMethod::ShowShelf, UiMethod::RevealShelf] {
        let bed = Bed::new();
        bed.ui.set_fail(method, true);
        let calls = bed.calls_of(|shelf| {
            shelf.toggle();
            shelf.painted(1);
        });
        assert_eq!(calls.last(), Some(&hide(1, false)), "{method:?}");
        assert!(!bed.shelf.is_open(), "{method:?}");
        bed.ui.set_fail(method, false);
        let calls = bed.calls_of(ShelfService::toggle);
        assert_eq!(shown(&calls[0]).unwrap().0.generation, 2, "{method:?}");
    }
}

#[test]
fn opening_is_measured_and_nothing_private_is_logged() {
    let bed = Bed::new();
    bed.shelf.deps.store.record(note(SENTINEL)).unwrap();
    let ((), trace) = capture_trace(|| {
        bed.shelf.toggle();
        bed.shelf.painted(1);
        tracing::info!(shelf = ?bed.shelf.current(), target = ?app(NOTES_PID));
        bed.shelf.toggle();
        bed.shelf.hidden(1);
    });
    assert!(
        trace.contains("shelf_open{generation=1 rows=1 shelf_open_ms="),
        "{trace}"
    );
    assert!(trace.contains("reason=Toggle"), "{trace}");
    assert!(!trace.contains(SENTINEL), "{trace}");
}

fn note(text: &str) -> NewItem {
    let snapshot = Snapshot {
        text: Some(ClipText {
            text: text.to_owned(),
            full_len: text.len(),
        }),
        ..Snapshot::default()
    };
    NewItem {
        item: classify(snapshot, None).unwrap(),
        source: Some(app(NOTES_PID)),
        sensitive: None,
        scale: None,
    }
}
