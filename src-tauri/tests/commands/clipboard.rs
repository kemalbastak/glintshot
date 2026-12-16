use std::thread;

use glintshot_app::commands::clipboard::pick_and_exclude;
use glintshot_core::clipboard::{ClipSample, ClipboardBackend, ClipboardFormat, ClipboardKind};
use glintshot_core::history::{
    Body, Classified, ClipImage, ClipText, HistoryState, ItemId, PictureFailed, Wake,
};
use glintshot_core::settings::{ClipboardSettings, ExcludedApp};
use glintshot_core::store::{ItemQuery, NewItem, Section};
use glintshot_core::system::{AppIdentity, AppRef};

use super::*;

const COMMANDS_OF_THE_TAB: [&str; 5] = [
    "clipboard_overview",
    "clipboard_clear",
    "running_apps",
    "pick_excluded_app",
    "open_pasteboard_settings",
];
const UNKNOWN_KEYS: &str =
    include_str!("../../../crates/glintshot-core/tests/fixtures/settings/unknown_keys.json");
const DAY_MS: u64 = 86_400_000;
const PATIENCE: Duration = Duration::from_secs(10);
const NOTES_APP: &str = "/Users/someone/Secret Project/Notes.app";

pub(super) fn item(kind: ClipboardKind, body: Body) -> NewItem {
    NewItem {
        item: Classified {
            kind,
            body,
            html: None,
            rtf: None,
            title: None,
        },
        source: None,
        sensitive: None,
        scale: None,
    }
}

pub(super) fn text(words: &str) -> NewItem {
    let body = Body::Text(ClipText::limited(words.to_owned(), words.len()));
    item(ClipboardKind::Text, body)
}

pub(super) fn picture() -> NewItem {
    let image = ClipImage {
        rgba: [9, 8, 7, 255].repeat(12),
        width: 4,
        height: 3,
        png: None,
    };
    item(ClipboardKind::Image, Body::Image(image))
}

pub(super) fn until(what: &str, mut holds: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !holds() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

pub(super) fn read_until_stopped(h: &Harness) -> Arc<Mutex<Vec<&'static str>>> {
    let steps = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&steps);
    h.pictures.answer(move |_, go_on| {
        seen.lock().unwrap().push("started");
        let started = Instant::now();
        while go_on() && started.elapsed() < 3 * PATIENCE {
            thread::sleep(Duration::from_millis(2));
        }
        seen.lock()
            .unwrap()
            .push(if go_on() { "left alone" } else { "stopped" });
        Err(PictureFailed::Stopped)
    });
    h.record(picture());
    h.state().pictures.wake();
    until("the read", || steps.lock().unwrap().len() == 1);
    steps
}

#[test]
fn switching_the_reading_of_pictures_on_reads_the_ones_that_wait() {
    let h = harness(PermissionState::Granted);
    let switch = |on: bool| h.patch(json!({"op": "setOcrImages", "value": on}));
    switch(false).unwrap();
    h.record(picture());
    h.pictures.answer(|_, _| Ok(Some("lantern".to_owned())));

    switch(true).unwrap();
    until("the picture was read", || h.history.texts_read().len() == 1);
    assert_eq!(h.pictures.reads().len(), 1);
}

#[test]
fn clearing_the_history_ends_the_read_of_a_picture() {
    let h = harness(PermissionState::Granted);
    let steps = read_until_stopped(&h);
    h.clear_history(false).unwrap();
    until("the read ended", || steps.lock().unwrap().len() == 2);
    assert_eq!(*steps.lock().unwrap(), ["started", "stopped"]);
}

impl Harness {
    fn clear_history(&self, keep_pinned: bool) -> Result<Value, Value> {
        let args = json!({ "keepPinned": keep_pinned });
        self.invoke("settings", "clipboard_clear", args)
    }

    fn overview(&self) -> Result<Value, Value> {
        self.invoke("settings", "clipboard_overview", json!({}))
    }

    fn exclude_chosen_app(&self) -> Result<Value, Value> {
        self.invoke("settings", "pick_excluded_app", json!({}))
    }

    pub(super) fn record(&self, item: NewItem) {
        self.state().store.record(item).unwrap();
    }

    fn record_pinned_text(&self) {
        self.record(text("pinned"));
        let newest = ItemQuery {
            section: Section::All,
            text: String::new(),
            after: None,
            limit: 1,
        };
        let store = &self.state().store;
        let id = store.page(&newest).unwrap().rows[0].id;
        store.set_pinned(id, true).unwrap();
    }

    pub(super) fn total(&self) -> u64 {
        self.state().store.counts().unwrap().total
    }

    fn history_images(&self) -> usize {
        let folder = self.state().paths.history.clone();
        ["images", "thumbs"]
            .iter()
            .map(|kind| std::fs::read_dir(folder.join(kind)).map_or(0, Iterator::count))
            .sum()
    }

    pub(super) fn change_clipboard(&self, change: impl FnOnce(&mut ClipboardSettings)) {
        let mut clipboard = self.state().settings.get().clipboard;
        change(&mut clipboard);
        self.state().settings.set_clipboard(clipboard);
    }

    fn excluded(&self) -> Vec<ExcludedApp> {
        self.state().settings.get().clipboard.excluded_apps
    }

    fn offer_app(&self, path: &str, id: &str, name: &str) {
        let app = AppRef {
            id: id.to_owned(),
            name: name.to_owned(),
        };
        self.app_info.set_identified(Path::new(path), app);
        self.shell.set_chosen_app(Some(path));
    }
}

#[test]
fn each_clipboard_change_reaches_the_file_and_the_view_and_no_other_key() {
    let h = harness_seeded(
        PermissionState::Granted,
        mock_context(noop_assets()),
        |paths| {
            std::fs::create_dir_all(&paths.data).unwrap();
            std::fs::write(&paths.settings, UNKNOWN_KEYS).unwrap();
        },
    );
    let vault = json!({"id": "com.example.vault", "name": "Vault", "x_app": "kept"});
    let notes = json!({"id": "org.notes", "name": "Notes"});
    let table = [
        ("setClipboardEnabled", json!(false), "enabled", json!(false)),
        ("setRetentionDays", json!(7), "retentionDays", json!(7)),
        (
            "setRetentionDays",
            Value::Null,
            "retentionDays",
            Value::Null,
        ),
        (
            "setShelfPosition",
            json!("top"),
            "shelf/position",
            json!("top"),
        ),
        (
            "setShelfHeight",
            json!(220),
            "shelf/horizontalHeight",
            json!(220),
        ),
        (
            "setShelfWidth",
            json!(2000),
            "shelf/verticalWidth",
            json!(2000),
        ),
        (
            "setClipboardType",
            json!({"kind": "color", "on": false}),
            "types/color",
            json!(false),
        ),
        ("setOcrImages", json!(false), "ocrImages", json!(false)),
        ("setCopySound", json!(false), "copySound", json!(false)),
        (
            "setMaskSensitive",
            json!(false),
            "maskSensitive",
            json!(false),
        ),
        (
            "setSkipPasswordManagers",
            json!(false),
            "skipPasswordManagers",
            json!(false),
        ),
        ("addExcludedApp", notes.clone(), "excludedApps/1", notes),
        (
            "removeExcludedApp",
            json!({"id": "org.notes"}),
            "excludedApps",
            json!([vault]),
        ),
    ];
    let mut expected: Value = serde_json::from_str(UNKNOWN_KEYS).unwrap();
    for (op, value, key, stored) in table {
        let view = h.patch(json!({"op": op, "value": value})).unwrap();
        if key == "excludedApps/1" {
            let apps = expected["clipboard"]["excludedApps"].as_array_mut();
            apps.unwrap().push(stored);
        } else {
            let path = format!("/clipboard/{key}");
            *expected.pointer_mut(&path).unwrap() = stored;
        }
        assert_eq!(view["settings"], expected, "{op}");
        assert_eq!(h.stored_settings(), expected, "{op}");
    }
}

#[test]
fn a_clipboard_change_out_of_its_limits_is_refused_and_stores_nothing() {
    let h = harness(PermissionState::Granted);
    h.change_clipboard(|clipboard| {
        clipboard.excluded_apps = (0..500)
            .map(|n| ExcludedApp::new(format!("org.app{n}"), "App".to_owned()))
            .collect();
    });
    let before = h.files();
    let app =
        |id: &str, name: &str| json!({"op": "addExcludedApp", "value": {"id": id, "name": name}});
    let table = [
        (
            json!({"op": "setRetentionDays", "value": 0}),
            "settings-invalid",
        ),
        (
            json!({"op": "setRetentionDays", "value": 3651}),
            "settings-invalid",
        ),
        (json!({"op": "setRetentionDays"}), "invalid-input"),
        (
            json!({"op": "setRetentionDays", "value": "7"}),
            "invalid-input",
        ),
        (
            json!({"op": "setRetentionDays", "value": -1}),
            "invalid-input",
        ),
        (
            json!({"op": "setShelfHeight", "value": 219}),
            "settings-invalid",
        ),
        (
            json!({"op": "setShelfHeight", "value": 2001}),
            "settings-invalid",
        ),
        (
            json!({"op": "setShelfHeight", "value": 300.5}),
            "invalid-input",
        ),
        (
            json!({"op": "setShelfWidth", "value": 299}),
            "settings-invalid",
        ),
        (
            json!({"op": "setShelfPosition", "value": "center"}),
            "invalid-input",
        ),
        (
            json!({"op": "setClipboardType", "value": {"kind": "richText", "on": true}}),
            "invalid-input",
        ),
        (
            json!({"op": "setClipboardType", "value": {"kind": "text", "on": true, "x": 1}}),
            "invalid-input",
        ),
        (
            json!({"op": "removeExcludedApp", "value": {"id": "org.app1", "name": "App"}}),
            "invalid-input",
        ),
        (json!({"op": "setOcrImages", "value": 1}), "invalid-input"),
        (
            json!({"op": "setCopySound", "value": "on"}),
            "invalid-input",
        ),
        (app("", "Notes"), "settings-invalid"),
        (app("org.notes", &"n".repeat(257)), "settings-invalid"),
        (app("org.notes", "Notes"), "limit-reached"),
    ];
    for (patch, expected) in table {
        assert_eq!(code(h.patch(patch.clone())), expected, "{patch}");
    }
    assert_eq!(h.files(), before);
    assert_eq!(h.excluded().len(), 500);
}

#[test]
fn the_recorder_stops_listening_when_saving_is_switched_off() {
    let h = harness(PermissionState::Granted);
    let history = Arc::clone(&h.state().history);
    history.step(Wake::Signal);
    assert!(h.clipboard_events.is_subscribed());
    for on in [false, true] {
        h.patch(json!({"op": "setClipboardEnabled", "value": on}))
            .unwrap();
        history.step(Wake::Signal);
        assert_eq!(h.clipboard_events.is_subscribed(), on);
    }
}

#[test]
fn a_copied_screenshot_has_the_shutter_sound_and_a_copy_of_another_app_the_copy_sound() {
    let h = harness(PermissionState::Granted);
    for op in ["setPlaySound", "setCopySound"] {
        h.patch(json!({"op": op, "value": true})).unwrap();
    }
    let history = Arc::clone(&h.state().history);
    let observe = || {
        h.clipboard_events.set_sample(Ok(ClipSample {
            token: h.clipboard.change_token().unwrap(),
            apps: vec![AppIdentity {
                pid: 7,
                name: "Editor".to_owned(),
                app_id: Some("com.example.editor".to_owned()),
            }],
        }));
        h.clipboard_events.tick();
        let mut wait = history.step(Wake::Signal);
        while let Some(ms) = wait {
            h.clock.advance(ms);
            wait = history.step(Wake::Timeout);
        }
    };
    observe();

    let before = h.clipboard.change_token().unwrap();
    let capture = h.start_capture();
    h.finish(
        "overlay-1",
        Some(area_meta(capture, "done")),
        vec![200; 32],
        None,
    )
    .unwrap();
    until("the screenshot row", || h.total() == 1);
    assert_ne!(h.clipboard.change_token().unwrap(), before);
    observe();
    assert_eq!((h.sound.plays(), h.sound.copies()), (1, 0));

    h.clipboard
        .copy(vec![(ClipboardFormat::PlainText, b"words".to_vec())]);
    observe();
    assert_eq!((h.total(), h.sound.plays(), h.sound.copies()), (2, 1, 1));
}

#[test]
fn a_shorter_retention_removes_old_rows_behind_the_answer() {
    const ROWS: u64 = 5_000;
    const ANSWER_LIMIT: Duration = Duration::from_millis(50);
    let h = harness(PermissionState::Granted);
    for n in 0..ROWS {
        h.record(text(&format!("row {n}")));
    }
    h.clock.advance(10 * DAY_MS);
    h.record(text("new"));
    let asked = Instant::now();
    h.patch(json!({"op": "setRetentionDays", "value": 7}))
        .unwrap();
    let answered = asked.elapsed();
    assert!(answered <= ANSWER_LIMIT, "{answered:?}");
    until("the cleanup", || !h.history.states().is_empty());
    assert_eq!(h.total(), 1);
    assert_eq!(h.history.states().len(), 1);
}

#[test]
fn an_open_shelf_follows_a_stored_change_once_and_a_failed_one_never() {
    let h = harness(PermissionState::Granted);
    h.state().shelf.toggle();
    h.state().shelf.painted(1);
    let position = |to: &str| h.patch(json!({"op": "setShelfPosition", "value": to}));

    h.fs.disk_full.store(true, Ordering::SeqCst);
    assert_eq!(code(position("left")), "internal");
    assert_eq!(h.ui.count(UiMethod::FrameShelf), 0);

    h.fs.disk_full.store(false, Ordering::SeqCst);
    position("left").unwrap();
    assert_eq!(h.ui.count(UiMethod::FrameShelf), 1);
}

#[test]
fn the_overview_holds_the_counts_and_the_limits_of_the_monitor_with_the_settings() {
    let h = harness(PermissionState::Granted);
    h.record_pinned_text();
    h.record(text("not pinned"));
    let first = json!({
        "total": 2,
        "pinned": 1,
        "kept": 1,
        "oldCopy": false,
        "readDenied": false,
        "horizontal": {"min": 52.0, "max": 52.0},
        "vertical": {"min": 100.0, "max": 100.0},
    });
    assert_eq!(h.overview(), Ok(first.clone()), "no window frame");
    h.shell.move_window_to(120.0);
    assert_eq!(h.overview(), Ok(first.clone()));
    h.shell.move_window_to(180.0);
    let mut second = first.clone();
    second["horizontal"] = json!({"min": 120.0, "max": 120.0});
    second["vertical"] = json!({"min": 150.0, "max": 150.0});
    assert_eq!(h.overview(), Ok(second));
    h.shell.move_window_to(-9_000.0);
    assert_eq!(h.overview(), Ok(first), "outside of every monitor");
}

#[test]
fn a_history_that_cannot_open_fails_the_overview_and_the_clear() {
    let h = harness(PermissionState::Granted);
    std::fs::write(&h.state().paths.history, b"in the way").unwrap();
    let failed =
        json!({"code": "history-failed", "messageKey": "error.history-failed", "params": {}});
    assert_eq!(h.overview(), Err(failed.clone()));
    assert_eq!(h.clear_history(false), Err(failed));
}

#[test]
fn clearing_the_history_removes_rows_and_files_and_tells_what_is_left() {
    let h = harness(PermissionState::Granted);
    h.record_pinned_text();
    h.record(picture());
    assert_eq!(h.history_images(), 2);
    assert_eq!(
        code(h.invoke("settings", "clipboard_clear", json!({"keepPinned": "yes"}))),
        "invalid-input"
    );
    assert_eq!(h.total(), 2);

    for (keep_pinned, left) in [(true, 1), (false, 0)] {
        let told = h.history.states().len();
        let view = h.clear_history(keep_pinned).unwrap();
        assert_eq!(
            (&view["total"], &view["pinned"]),
            (&json!(left), &json!(left))
        );
        assert!(view["vertical"]["max"].is_number());
        assert_eq!((h.total(), h.history_images()), (left, 0));
        let states: Vec<HistoryState> = h.history.states().split_off(told);
        let totals: Vec<u64> = states.iter().map(|state| state.counts.total).collect();
        assert_eq!(totals, [left]);
    }
}

#[test]
fn a_clear_takes_out_of_the_queue_what_is_gone_and_a_full_one_empties_it() {
    let h = harness(PermissionState::Granted);
    h.record_pinned_text();
    h.record(text("not pinned"));
    for id in [1, 2] {
        h.state().shelf.toggle_queued(ItemId(id)).unwrap();
    }
    h.clear_history(true).unwrap();
    assert_eq!(h.state().shelf.queue(), [ItemId(1)]);
    h.clear_history(false).unwrap();
    assert_eq!(h.state().shelf.queue(), []);
}

#[test]
fn a_file_that_stays_fails_the_clear() {
    let h = harness(PermissionState::Granted);
    h.record(picture());
    h.fs.keeps_files.store(true, Ordering::SeqCst);
    assert_eq!(code(h.clear_history(false)), "history-failed");
    h.fs.keeps_files.store(false, Ordering::SeqCst);
    h.clear_history(false).unwrap();
    assert_eq!(h.history_images(), 0);
}

#[test]
fn a_second_clear_waits_for_the_first_away_from_the_calling_thread() {
    let h = harness(PermissionState::Granted);
    h.record(picture());
    let (removing, started) = mpsc::channel();
    let (go_on, gate) = mpsc::channel::<()>();
    *h.fs.while_removing.lock().unwrap() = Some(Box::new(move || {
        removing.send(thread::current().id()).unwrap();
        gate.recv_timeout(PATIENCE).unwrap();
    }));
    thread::scope(|scope| {
        let clear = || {
            let window = h.windows["settings"].clone();
            scope.spawn(move || {
                let args = InvokeBody::Json(json!({"keepPinned": false}));
                let view = send(&window, "clipboard_clear", args, HeaderMap::new());
                (
                    thread::current().id(),
                    view.map(|body| body.deserialize::<Value>().unwrap()),
                )
            })
        };
        let first = clear();
        let worker = started.recv_timeout(PATIENCE).unwrap();
        let second = clear();
        thread::sleep(Duration::from_millis(50));
        assert!(!second.is_finished());
        go_on.send(()).unwrap();
        for clear in [first, second] {
            let (caller, view) = clear.join().unwrap();
            assert_ne!(caller, worker);
            assert_eq!(view.unwrap()["total"], json!(0));
        }
    });
}

#[test]
fn the_running_apps_are_listed_as_far_as_they_can_be_excluded() {
    let h = harness(PermissionState::Granted);
    let app = |id: String, name: String| AppRef { id, name };
    h.app_info.set_running(Ok(vec![
        app("org.long".to_owned(), "n".repeat(300)),
        app("i".repeat(513), "Too long".to_owned()),
        app("org.notes".to_owned(), "Notes".to_owned()),
    ]));
    assert_eq!(
        h.invoke("settings", "running_apps", json!({})),
        Ok(json!([
            {"id": "org.long", "name": "n".repeat(256)},
            {"id": "org.notes", "name": "Notes"},
        ]))
    );
    h.app_info.set_running(Err(PlatformError::Unsupported {
        operation: "running_apps",
    }));
    let failed = h.invoke("settings", "running_apps", json!({}));
    assert_eq!(code(failed), "internal");
}

#[test]
fn a_chosen_app_is_stored_and_shown() {
    let h = harness(PermissionState::Granted);
    let changes = h.events("settings:changed");
    h.offer_app(NOTES_APP, "org.notes", "Notes");
    let view = h.exclude_chosen_app().unwrap();
    let listed = json!([{"id": "org.notes", "name": "Notes"}]);
    assert_eq!(view["settings"]["clipboard"]["excludedApps"], listed);
    assert_eq!(h.stored_settings()["clipboard"]["excludedApps"], listed);
    assert!(!view.to_string().contains("Secret Project"));
    assert_eq!(*changes.lock().unwrap(), [view]);
    assert_eq!(h.shell.calls(), ["pick_app:settings"]);
}

#[test]
fn a_choice_that_is_no_app_names_its_reason_and_never_its_path() {
    let h = harness(PermissionState::Granted);
    assert_eq!(code(h.exclude_chosen_app()), "dialog-cancelled");

    let not_an_app =
        json!({"code": "invalid-input", "messageKey": "settings.clipboard.notAnApp", "params": {}});
    h.shell
        .set_chosen_app(Some("/Users/someone/Secret Project/list.txt"));
    assert_eq!(h.exclude_chosen_app(), Err(not_an_app.clone()));
    h.offer_app(NOTES_APP, &"i".repeat(513), "Notes");
    assert_eq!(h.exclude_chosen_app(), Err(not_an_app));

    h.change_clipboard(|clipboard| {
        clipboard.excluded_apps = (0..500)
            .map(|n| ExcludedApp::new(format!("org.app{n}"), "App".to_owned()))
            .collect();
    });
    h.offer_app(NOTES_APP, "org.notes", "Notes");
    assert_eq!(code(h.exclude_chosen_app()), "limit-reached");
}

#[derive(Clone, Default)]
pub(super) struct Log(pub(super) Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_path_and_the_name_of_a_chosen_file_are_never_logged() {
    let h = harness(PermissionState::Granted);
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        tracing::info!("listening");
        h.shell
            .set_chosen_app(Some("/Users/someone/Secret Project/list.txt"));
        pick_and_exclude(h.app.handle(), "settings").unwrap_err();
        h.offer_app(NOTES_APP, "org.notes", "Secret Project");
        pick_and_exclude(h.app.handle(), "settings").unwrap();
    });
    let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(text.contains("listening"));
    assert!(!text.contains("Secret Project"), "{text}");
    assert!(!text.contains("org.notes"), "{text}");
}

#[test]
fn a_second_app_dialog_is_refused_until_the_first_one_closes() {
    let h = harness(PermissionState::Granted);
    h.offer_app(NOTES_APP, "org.notes", "Notes");
    let window = h.windows["settings"].clone();
    let (refusal, refused) = mpsc::channel();
    h.shell.while_picking(move || {
        let args = InvokeBody::Json(json!({}));
        let again = thread::spawn(move || {
            send(&window, "pick_excluded_app", args, HeaderMap::new()).unwrap_err()
        });
        refusal.send(again.join().unwrap()).unwrap();
    });
    h.exclude_chosen_app().unwrap();
    assert_eq!(refused.recv().unwrap()["code"], json!("invalid-input"));
    assert_eq!(h.shell.calls(), ["pick_app:settings"]);
    h.exclude_chosen_app().unwrap();
    assert_eq!(h.excluded().len(), 1);
}

#[test]
fn the_privacy_pane_of_the_clipboard_is_opened() {
    let h = harness(PermissionState::Granted);
    let opened = h.invoke("settings", "open_pasteboard_settings", json!({}));
    assert_eq!(opened, Ok(Value::Null));
    assert_eq!(h.permissions.pasteboard_settings_opened(), 1);
}

#[test]
fn only_the_settings_window_may_use_the_commands_of_the_clipboard_tab() {
    let h = harness(PermissionState::Granted);
    h.record(text("stays"));
    for label in LABELS.into_iter().filter(|label| *label != "settings") {
        for cmd in COMMANDS_OF_THE_TAB {
            let refused = h.invoke(label, cmd, json!({"keepPinned": false}));
            assert_eq!(code(refused), "invalid-input", "{label} {cmd}");
        }
    }
    assert_eq!(h.total(), 1);
    assert_eq!(h.shell.calls(), [] as [String; 0]);
    assert_eq!(h.permissions.pasteboard_settings_opened(), 0);
}
