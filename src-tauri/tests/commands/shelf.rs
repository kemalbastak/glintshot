use std::os::unix::fs::symlink;
use std::thread;

use glintshot_app::dto::{PictureReading, ShelfPreview, ShelfView};
use glintshot_core::clipboard::{ClipboardKind, PasteError, PasteMode};
use glintshot_core::history::{Body, ClipImage, ItemId, ShelfClose, Wake};
use glintshot_core::sensitive::{Finding, SensitiveKind};
use glintshot_core::settings::SettingsPatch;
use glintshot_core::store::{ItemQuery, ItemRow, NewItem, PictureText, Recorded, Section};
use glintshot_core::system::AppIdentity;
use glintshot_platform::current_platform;

use super::clipboard::{item, picture, read_until_stopped, text, until};
use super::*;

pub(super) const SHELF_COMMANDS: [&str; 25] = [
    "shelf_ready",
    "shelf_close",
    "shelf_open_settings",
    "shelf_painted",
    "shelf_hidden",
    "shelf_items",
    "shelf_file_status",
    "shelf_paste",
    "shelf_pin",
    "shelf_delete",
    "shelf_reveal",
    "shelf_preview",
    "shelf_preview_frame",
    "shelf_copy_text",
    "shelf_edit",
    "shelf_resize",
    "shelf_set_position",
    "shelf_section_create",
    "shelf_section_rename",
    "shelf_section_delete",
    "shelf_section_move",
    "shelf_set_section",
    "shelf_queue_toggle",
    "shelf_queue_clear",
    "shelf_queue_paste",
];
const ARGS: &str = include_str!("../fixtures/ipc/shelf_args.json");
const SENTINEL: &str = "SENTINEL-7f3a";
const BELOW: i32 = 412;
const UNKNOWN_ID: i64 = 9_999;

fn contract_args() -> Vec<(String, Value)> {
    let samples: Vec<Value> = serde_json::from_str(ARGS).unwrap();
    samples
        .into_iter()
        .map(|sample| {
            let command = sample["command"].as_str().unwrap().to_owned();
            (command, sample["args"].clone())
        })
        .collect()
}

fn app(pid: i32) -> AppIdentity {
    AppIdentity {
        pid,
        name: "App".to_owned(),
        app_id: None,
    }
}

fn files(paths: &[PathBuf]) -> NewItem {
    item(ClipboardKind::File, Body::Files(paths.to_vec()))
}

fn secret(kind: ClipboardKind, words: &str, tail: &str) -> NewItem {
    let mut secret = text(words);
    secret.item.kind = kind;
    secret.sensitive = Some(Finding {
        kind: SensitiveKind::Secret,
        tail: tail.to_owned(),
    });
    secret
}

fn small_picture() -> NewItem {
    let image = ClipImage {
        rgba: [1, 2, 3, 255].repeat(4),
        width: 2,
        height: 2,
        png: None,
    };
    item(ClipboardKind::Image, Body::Image(image))
}

fn query(section: &str, words: &str) -> Value {
    json!({"section": section, "text": words, "after": null, "limit": 50})
}

fn previews(page: &Value) -> Vec<&str> {
    let items = page["items"].as_array().unwrap();
    items
        .iter()
        .map(|item| item["preview"].as_str().unwrap())
        .collect()
}

impl Harness {
    fn shelf(&self, cmd: &str, args: Value) -> Result<Value, Value> {
        self.invoke("shelf", cmd, args)
    }

    fn add(&self, item: NewItem) -> i64 {
        match self.state().store.record(item).unwrap() {
            Recorded::Inserted(ItemId(id)) => id,
            other => panic!("{other:?}"),
        }
    }

    fn rows(&self) -> Vec<ItemRow> {
        let all = ItemQuery {
            section: Section::All,
            text: String::new(),
            after: None,
            limit: 100,
        };
        self.state().store.page(&all).unwrap().rows
    }

    fn items(&self, query: Value) -> Result<Value, Value> {
        self.shelf("shelf_items", json!({ "query": query }))
    }

    fn open_shelf(&self) {
        self.app_info.set_frontmost(Ok(Some(app(BELOW))));
        self.state().shelf.toggle();
        let generation = self.state().shelf.current().unwrap().generation;
        self.state().shelf.painted(generation);
    }

    fn without_history(&self) {
        std::fs::write(&self.state().paths.history, b"in the way").unwrap();
    }

    fn history_totals(&self) -> Vec<(u64, u64)> {
        let states = self.history.states();
        states
            .iter()
            .map(|state| (state.counts.total, state.counts.pinned))
            .collect()
    }
}

#[test]
fn only_the_shelf_may_use_its_commands() {
    let h = harness(PermissionState::Granted);
    let id = h.add(text("stays"));
    let file = h.add(files(&[h.dir.path().join("a.txt")]));
    h.state().shelf.toggle_queued(ItemId(file)).unwrap();
    h.open_shelf();
    let before = (h.rows(), h.ui.calls(), h.files(), h.history.states());
    let others = LABELS
        .into_iter()
        .filter(|label| !["shelf", "shelf-2"].contains(label));
    for label in others {
        for (cmd, mut args) in contract_args() {
            if args.get("id").is_some() {
                args["id"] = json!(id);
            }
            if args.get("ids").is_some() {
                args["ids"] = json!([file]);
            }
            let refused = h.invoke(label, &cmd, args);
            assert_eq!(code(refused), "invalid-input", "{label} {cmd}");
        }
    }
    let after = (h.rows(), h.ui.calls(), h.files(), h.history.states());
    assert!(before == after);
    assert_eq!(h.state().shelf.queue(), [ItemId(file)]);
    assert_eq!(h.clipboard.writes().len(), 0);
    assert!(h.fs.stamped.lock().unwrap().is_empty());
}

#[test]
fn only_the_window_in_use_gets_the_view_of_the_shelf() {
    let h = harness(PermissionState::Granted);
    h.app
        .manage(Arc::new(WindowManager::new(h.app.handle().clone())));
    h.open_shelf();
    let view = |label: &str| h.invoke(label, "shelf_ready", json!({})).unwrap();
    assert_eq!(view("shelf")["generation"], json!(1));
    assert_eq!(view("shelf-2"), Value::Null);
}

#[test]
fn every_shelf_command_takes_the_arguments_of_the_contract() {
    let h = harness(PermissionState::Granted);
    let args = contract_args();
    let mut named: Vec<&str> = args.iter().map(|(cmd, _)| cmd.as_str()).collect();
    named.dedup();
    assert_eq!(named, SHELF_COMMANDS);
    for (cmd, args) in &args {
        h.open_shelf();
        match h.shelf(cmd, args.clone()) {
            Ok(_) => {}
            Err(error) => assert_eq!(error["code"], json!("not-found"), "{cmd} {args}"),
        }
        h.state().shelf.close(ShelfClose::Paste);
        for key in args.as_object().unwrap().keys() {
            let mut broken = args.clone();
            broken.as_object_mut().unwrap().remove(key);
            assert_eq!(code(h.shelf(cmd, broken)), "invalid-input", "{cmd} {key}");
        }
    }
}

#[test]
fn a_query_outside_of_its_limits_is_refused() {
    let h = harness(PermissionState::Granted);
    let with = |key: &str, value: Value| changed(query("all", ""), "", key, value);
    let after = |used_at: i64, id: i64| with("after", json!({"usedAt": used_at, "id": id}));
    for accepted in [
        with("text", json!("ğ".repeat(200))),
        with("limit", json!(1)),
        with("limit", json!(100)),
        with("section", json!({"user": 3})),
        after(0, 0),
    ] {
        assert!(h.items(accepted.clone()).is_ok(), "{accepted}");
    }
    for refused in [
        with("text", json!("ğ".repeat(201))),
        with("limit", json!(0)),
        with("limit", json!(101)),
        with("limit", json!(65_537)),
        with("section", json!("trash")),
        with("section", json!("user")),
        with("section", json!({"user": 0})),
        with("section", json!({"user": "3"})),
        with("section", json!({"user": 1, "x": 1})),
        after(0, -1),
        after(-1, 0),
        with("path", json!("/etc/passwd")),
        with(
            "after",
            json!({"usedAt": 1, "id": 1, "path": "/etc/passwd"}),
        ),
    ] {
        assert_eq!(code(h.items(refused.clone())), "invalid-input", "{refused}");
    }
}

#[test]
fn the_pages_of_each_section_and_of_a_search_follow_each_other() {
    let h = harness(PermissionState::Granted);
    let of = |kind, words: &str| {
        h.clock.advance(1);
        let mut row = text(words);
        row.item.kind = kind;
        h.add(row)
    };
    h.state()
        .store
        .set_pinned(ItemId(of(ClipboardKind::Text, "first words")), true)
        .unwrap();
    of(ClipboardKind::Link, "https://example.com/");
    of(ClipboardKind::Code, "let last = words;");
    for (section, words, expected) in [
        (
            "all",
            "",
            vec!["let last = words;", "https://example.com/", "first words"],
        ),
        ("pinned", "", vec!["first words"]),
        ("screenshots", "", vec![]),
        ("links", "", vec!["https://example.com/"]),
        ("code", "", vec!["let last = words;"]),
        ("all", "words", vec!["let last = words;", "first words"]),
    ] {
        let page = h.items(query(section, words)).unwrap();
        assert_eq!(previews(&page), expected, "{section} {words}");
        assert_eq!(page["total"], json!(expected.len()));
    }
    let first = h
        .items(changed(query("all", "words"), "", "limit", json!(1)))
        .unwrap();
    assert_eq!(previews(&first), ["let last = words;"]);
    let rest = changed(query("all", "words"), "", "after", first["next"].clone());
    assert_eq!(previews(&h.items(rest).unwrap()), ["first words"]);
}

#[test]
fn a_sensitive_item_is_masked_in_every_section_and_never_found() {
    let h = harness(PermissionState::Granted);
    for (kind, words) in [
        (ClipboardKind::Text, "SENTINEL-7f3a text 11"),
        (ClipboardKind::Link, "https://SENTINEL-7f3a.example/22"),
        (ClipboardKind::Code, "let key = 'SENTINEL-7f3a33';"),
    ] {
        let tail = &words[words.len() - 2..];
        let id = h.add(secret(kind, words, tail));
        h.state().store.set_pinned(ItemId(id), true).unwrap();
    }
    for (section, count) in [("all", 3), ("pinned", 3), ("links", 1), ("code", 1)] {
        let page = h.items(query(section, "")).unwrap();
        let items = page["items"].as_array().unwrap();
        assert_eq!(items.len(), count, "{section}");
        assert!(!page.to_string().contains(SENTINEL), "{section}");
        for item in items {
            assert_eq!(item["masked"], json!(true));
            assert_eq!(item["tail"].as_str().unwrap().len(), 2);
            assert_eq!(
                (&item["preview"], &item["title"]),
                (&json!(null), &json!(null))
            );
        }
    }
    let found = h.items(query("all", SENTINEL)).unwrap();
    let nothing = json!({"items": [], "total": 0, "next": null, "queue": []});
    assert_eq!(found, nothing);

    h.change_clipboard(|clipboard| clipboard.mask_sensitive = false);
    let shown = h.items(query("links", "")).unwrap();
    assert_eq!(previews(&shown), ["https://SENTINEL-7f3a.example/22"]);
}

#[test]
fn a_masked_item_is_revealed_by_its_id_and_a_folder_never() {
    let h = harness(PermissionState::Granted);
    let reveal = |id: i64| h.shelf("shelf_reveal", json!({ "id": id }));
    let long = h.add(secret(ClipboardKind::Text, &"ğ".repeat(1_001), "ğğ"));
    assert_eq!(reveal(long), Ok(json!({"text": "ğ".repeat(1_000)})));
    let file = h.add(files(&[PathBuf::from("/Users/someone/Secret/a.txt")]));
    for id in [UNKNOWN_ID, file, h.add(picture())] {
        assert_eq!(code(reveal(id)), "not-found", "{id}");
    }
    assert_eq!(code(reveal(-1)), "invalid-input");
}

fn preview(h: &Harness, id: i64) -> Result<Value, Value> {
    h.shelf("shelf_preview", json!({ "id": id }))
}

#[test]
fn a_preview_has_the_first_20_000_characters_or_the_names_of_the_files() {
    let h = harness(PermissionState::Granted);
    for (count, is_cut) in [(20_000, false), (20_001, true)] {
        let id = h.add(text(&"ğ".repeat(count)));
        let shown = preview(&h, id).unwrap();
        assert!(shown["text"] == json!("ğ".repeat(20_000)), "{count}");
        assert_eq!(shown["textCut"], json!(is_cut));
        assert_eq!(shown["createdAt"], json!(h.rows()[0].used_at));
        assert_eq!(shown["item"]["id"], json!(id));
        assert_eq!(shown["picture"], Value::Null);
        h.clock.advance(1);
    }
    let paths = ["/Users/someone/Secret/a.txt", "/Users/someone/b.txt"];
    let id = h.add(files(&paths.map(PathBuf::from)));
    let shown = preview(&h, id).unwrap();
    assert_eq!(shown["text"], json!("a.txt\nb.txt"));
    assert!(!shown.to_string().contains("someone"));

    h.state().store.delete(ItemId(id)).unwrap();
    assert_eq!(code(preview(&h, id)), "not-found");
}

#[test]
fn a_masked_item_has_no_text_and_no_picture_in_its_preview() {
    let h = harness(PermissionState::Granted);
    let words = format!("{SENTINEL} {}", "x".repeat(20_000));
    let note = h.add(secret(ClipboardKind::Code, &words, "3a"));
    let shot = NewItem {
        sensitive: Some(Finding {
            kind: SensitiveKind::Secret,
            tail: "3a".to_owned(),
        }),
        ..picture()
    };
    let shot = h.add(shot);
    for id in [note, shot] {
        let hidden = preview(&h, id).unwrap();
        assert_eq!(hidden["item"]["masked"], json!(true));
        for (key, nothing) in [
            ("text", Value::Null),
            ("textCut", json!(false)),
            ("picture", Value::Null),
        ] {
            assert_eq!(hidden[key], nothing, "{key}");
        }
        assert!(!hidden.to_string().contains(SENTINEL));
    }

    h.change_clipboard(|clipboard| clipboard.mask_sensitive = false);
    let shown = preview(&h, note).unwrap();
    assert!(shown["text"].as_str().unwrap().starts_with(SENTINEL));
    assert_eq!(shown["textCut"], json!(true));
    assert_eq!(preview(&h, shot).unwrap()["picture"], Value::Null);
}

#[test]
fn the_preview_of_an_unread_picture_reads_it_before_the_others() {
    let h = harness(PermissionState::Granted);
    h.pictures.answer(|_, _| Ok(Some("lantern".to_owned())));
    let asked = h.add(picture());
    h.clock.advance(1);
    let newer = h.add(small_picture());
    let png = |id: i64| h.state().store.image(ItemId(id)).unwrap();

    h.change_clipboard(|clipboard| clipboard.ocr_images = false);
    let picture_of = |id: i64| preview(&h, id).unwrap()["picture"].clone();
    assert_eq!(picture_of(asked), json!({"state": "off", "text": null}));
    h.change_clipboard(|clipboard| clipboard.ocr_images = true);
    let reading = json!({"state": "reading", "text": null});
    assert_eq!(picture_of(asked), reading);
    until("both pictures were read", || {
        h.history.texts_read().len() == 2
    });
    assert_eq!(h.history.texts_read(), [asked, newer].map(ItemId));
    assert_eq!(h.pictures.reads(), [png(asked), png(newer)]);
    let done = json!({"state": "done", "text": "lantern"});
    assert_eq!(picture_of(asked), done);
}

#[test]
fn the_preview_of_a_picture_asks_for_no_read_while_reading_is_off() {
    let h = harness(PermissionState::Granted);
    h.pictures.answer(|_, _| Ok(Some("lantern".to_owned())));
    h.change_clipboard(|clipboard| clipboard.ocr_images = false);
    let older = h.add(picture());
    h.clock.advance(1);
    let newer = h.add(small_picture());
    assert_eq!(
        preview(&h, older).unwrap()["picture"]["state"],
        json!("off")
    );
    h.change_clipboard(|clipboard| clipboard.ocr_images = true);
    h.state().pictures.wake();
    until("both pictures were read", || {
        h.history.texts_read().len() == 2
    });
    assert_eq!(h.history.texts_read(), [newer, older].map(ItemId));
}

#[test]
fn the_preview_grows_the_open_shelf_and_keeps_its_size() {
    let h = harness(PermissionState::Granted);
    let show = |open: Value| h.shelf("shelf_preview_frame", json!({ "open": open }));
    assert_eq!(code(show(json!(true))), "invalid-input", "closed");
    h.open_shelf();
    assert_eq!(code(show(json!("yes"))), "invalid-input");
    assert_eq!(h.ui.count(UiMethod::FrameShelf), 0);
    h.shelf("shelf_set_position", json!({"position": "left"}))
        .unwrap();
    let left = json!({"position": "left", "size": 100.0, "min": 100.0, "max": 100.0});
    for (open, frames) in [(true, 2), (true, 2), (false, 3)] {
        assert_eq!(show(json!(open)), Ok(left.clone()), "{open}");
        assert_eq!(h.ui.count(UiMethod::FrameShelf), frames, "{open}");
    }
}

#[test]
fn the_text_of_a_picture_or_a_note_is_copied_and_a_failure_names_its_reason() {
    let h = harness(PermissionState::Granted);
    let note = h.add(text("a note"));
    let shot = h.add(picture());
    let copy = |id: i64| h.shelf("shelf_copy_text", json!({ "id": id }));
    for id in [shot, UNKNOWN_ID] {
        assert_eq!(code(copy(id)), "not-found", "{id}");
    }
    let read = PictureText::Text("lantern".to_owned());
    assert_eq!(
        h.state()
            .store
            .set_picture_text(ItemId(shot), h.state().store.resets(), &read),
        Ok(true)
    );
    for (id, expected) in [(shot, "lantern"), (note, "a note")] {
        assert_eq!(copy(id), Ok(Value::Null));
        let entries = h.clipboard.writes().last().unwrap().entries.clone();
        let plain = (ClipboardFormat::PlainText, expected.as_bytes().to_vec());
        assert_eq!(entries, [plain]);
    }
    h.clipboard.set_fail(Some(ClipboardError::Busy));
    assert_eq!(code(copy(note)), "clipboard-busy");
    h.clipboard.set_fail(Some(ClipboardError::WriteRejected));
    assert_eq!(code(copy(note)), "clipboard-failed");
    assert_eq!(h.total(), 2);
}

fn edit(h: &Harness, id: i64) -> Result<Value, Value> {
    h.shelf("shelf_edit", json!({ "id": id }))
}

#[test]
fn a_picture_opens_in_the_editor_and_the_shelf_leaves_at_once() {
    let kept = NewItem {
        source: Some(app(BELOW)),
        scale: Some(2.0),
        ..picture()
    };
    let named = AppIdentity {
        pid: 0,
        name: "App".to_owned(),
        app_id: None,
    };
    for (item, scale, source) in [(picture(), 1.0_f64, None), (kept, 2.0, Some(named))] {
        let h = harness(PermissionState::Granted);
        let id = h.add(item);
        let copied_at = h.state().store.item_preview(ItemId(id)).unwrap().created_at;
        h.clock.advance(1);
        h.open_shelf();
        assert_eq!(edit(&h, id), Ok(json!({"kind": "opened"})));
        let entry = h.state().editors.get(EditorId(1)).unwrap();
        assert_eq!((entry.size.width, entry.size.height), (4, 3));
        assert_eq!(entry.scale.to_bits(), scale.to_bits());
        let shot = h.state().shots.get(entry.shot).unwrap();
        assert_eq!(
            (&shot.source_app, shot.created_unix_ms),
            (&source, copied_at)
        );
        assert!(!h.state().shelf.is_open());
        let hidden = UiCall::HideShelf {
            generation: 1,
            animate: false,
        };
        assert!(h.ui.calls().contains(&hidden));
        assert!(h.app_info.reactivated().is_empty());
    }
}

#[test]
fn a_picture_that_opens_in_no_editor_keeps_the_shelf() {
    let h = harness(PermissionState::Granted);
    let images = h.state().paths.history.join("images");
    let stored = |item: NewItem| {
        let before: Vec<PathBuf> = h.files().into_keys().collect();
        let id = h.add(item);
        let mut added = h.files().into_keys();
        let file = added.find(|path| path.starts_with(&images) && !before.contains(path));
        (id, file.unwrap())
    };
    let (broken, file) = stored(picture());
    std::fs::write(file, b"no picture").unwrap();
    let (missing, file) = stored(small_picture());
    std::fs::remove_file(file).unwrap();
    let note = h.add(text("a note"));
    h.open_shelf();
    for (id, expected) in [
        (note, "invalid-input"),
        (UNKNOWN_ID, "not-found"),
        (broken, "history-failed"),
        (missing, "history-failed"),
    ] {
        assert_eq!(code(edit(&h, id)), expected, "{id}");
        assert!(h.state().shelf.is_open(), "{expected}");
        assert!(h.state().shots.is_empty(), "{expected}");
    }
}

#[test]
fn a_fifth_editor_is_refused_with_a_toast_and_the_shelf_stays() {
    let h = harness(PermissionState::Granted);
    let id = h.add(picture());
    for shot in 101..=104 {
        h.dirty_editor(shot);
    }
    h.open_shelf();
    assert_eq!(edit(&h, id), Ok(json!({"kind": "limit"})));
    assert_eq!(h.ui.count(UiMethod::Toast), 1);
    assert!(h.state().shots.from_item(ItemId(id)).is_none());
    assert!(h.state().shelf.is_open());
}

#[test]
fn the_editor_leaves_the_history_alone_and_outlives_its_item() {
    let h = harness(PermissionState::Granted);
    let id = h.add(picture());
    let png = || h.state().store.image(ItemId(id)).unwrap();
    let before = (h.rows(), png());
    h.clock.advance(1_000);
    edit(&h, id).unwrap();
    let state = h.state();
    state
        .editor_pages
        .open(EditorId(1), state.platform.clock.monotonic_ms());
    h.pictures();
    for action in ["copy", "save"] {
        let exported = h.export("editor-1", Some(export_meta(action, 1)), vec![3; 8]);
        assert!(exported.is_ok(), "{action} {exported:?}");
        assert!((h.rows(), png()) == before, "{action}");
    }

    h.shelf("shelf_delete", json!({ "id": id })).unwrap();
    let shot = h.state().editors.get(EditorId(1)).unwrap().shot;
    let shown = h.state().shots.get(shot).unwrap();
    assert_eq!(
        shown.pixels().unwrap().into_owned(),
        [9, 8, 7, 255].repeat(12)
    );
}

#[test]
fn an_id_that_is_no_row_id_is_refused() {
    let h = harness(PermissionState::Granted);
    for (cmd, key, args) in [
        ("shelf_preview", "id", json!({})),
        ("shelf_copy_text", "id", json!({})),
        ("shelf_edit", "id", json!({})),
        ("shelf_section_rename", "id", json!({"name": "Work"})),
        ("shelf_section_delete", "id", json!({})),
        ("shelf_section_move", "id", json!({"index": 0})),
        ("shelf_set_section", "id", json!({"section": null})),
        ("shelf_set_section", "section", json!({"id": 1})),
        ("shelf_queue_toggle", "id", json!({})),
    ] {
        for id in [
            json!(0),
            json!(-1),
            json!(1.5),
            json!("1"),
            json!({"id": 1, "path": "/etc/passwd"}),
        ] {
            let mut wrong = args.clone();
            wrong[key] = id.clone();
            let refused = h.shelf(cmd, wrong);
            assert_eq!(code(refused), "invalid-input", "{cmd} {key} {id}");
        }
    }
}

#[test]
fn a_file_is_missing_only_if_it_is_not_there_and_has_a_size_only_if_it_is_alone() {
    let h = harness(PermissionState::Granted);
    let dir = h.dir.path().join("Secret Project");
    std::fs::create_dir(&dir).unwrap();
    let path = |name: &str| dir.join(name);
    for name in ["one.txt", "two.txt", "denied.txt"] {
        std::fs::write(path(name), b"12345").unwrap();
    }
    symlink(path("one.txt"), path("link")).unwrap();
    *h.fs.denied.lock().unwrap() = Some(path("denied.txt"));
    let cases = [
        (vec![path("one.txt")], false, json!(5)),
        (vec![path("gone.txt")], true, json!(null)),
        (vec![dir.clone()], false, json!(null)),
        (vec![path("link")], false, json!(null)),
        (vec![path("denied.txt")], false, json!(null)),
        (
            vec![path("one.txt"), path("two.txt"), dir.clone()],
            false,
            json!(null),
        ),
        (vec![path("one.txt"), path("gone.txt")], true, json!(null)),
    ];
    let mut expected = Vec::new();
    for (paths, missing, bytes) in cases {
        let id = h.add(files(&paths));
        expected.push(json!({"id": id, "missing": missing, "bytes": bytes}));
    }
    let mut ids: Vec<Value> = expected.iter().map(|status| status["id"].clone()).collect();
    ids.extend([json!(h.add(text("no file"))), json!(UNKNOWN_ID)]);
    let status = |ids: Value| h.shelf("shelf_file_status", json!({ "ids": ids }));
    let answer = status(json!(ids)).unwrap();
    assert_eq!(answer, json!(expected));
    assert!(!answer.to_string().contains("Secret"));
    assert_eq!(status(json!([UNKNOWN_ID])), Ok(json!([])));
    assert_eq!(status(json!([])), Ok(json!([])));
}

#[test]
fn the_file_status_looks_at_20_paths_of_at_most_50_items() {
    let h = harness(PermissionState::Granted);
    let many: Vec<PathBuf> = (0..21)
        .map(|n| PathBuf::from(format!("/nowhere/{n}")))
        .collect();
    let id = h.add(files(&many));
    let status = |ids: Vec<i64>| h.shelf("shelf_file_status", json!({ "ids": ids }));
    let padded = |count: i64| (0..count).map(|n| id + n).collect();
    assert_eq!(code(status(padded(51))), "invalid-input");
    assert_eq!(code(status(vec![id, -1])), "invalid-input");
    assert!(h.fs.stamped.lock().unwrap().is_empty());
    status(padded(50)).unwrap();
    assert_eq!(*h.fs.stamped.lock().unwrap(), many[..20]);
}

#[test]
fn a_paste_tells_its_outcome_away_from_the_calling_thread() {
    let h = harness(PermissionState::Granted);
    let id = h.add(text("pasted"));
    let pasting = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&pasting);
    h.paste.set_hook(Arc::new(move |_| {
        seen.lock().unwrap().push(thread::current().id());
    }));
    let granted = Ok(PermissionState::Granted);
    let platform = PasteError::Platform(PlatformError::Unsupported { operation: "paste" });
    let copied = |cause: &str| json!({"kind": "copied", "cause": cause});
    for (accessibility, error, expected) in [
        (granted, None, json!({"kind": "pasted"})),
        (
            Ok(PermissionState::NotGranted),
            None,
            copied("accessibility"),
        ),
        (
            granted,
            Some(PasteError::SecureInput),
            copied("secureInput"),
        ),
        (granted, Some(PasteError::TargetGone), copied("targetGone")),
        (
            granted,
            Some(PasteError::TargetElevated),
            copied("elevated"),
        ),
        (granted, Some(platform), copied("failed")),
    ] {
        h.permissions.set_accessibility(accessibility);
        h.paste.set_fail(error);
        h.open_shelf();
        let pasted = h.shelf("shelf_paste", json!({"id": id, "plain": false}));
        assert_eq!(pasted, Ok(expected));
        assert!(!h.state().shelf.is_open());
    }
    h.paste.set_fail(None);
    h.open_shelf();
    h.shelf("shelf_paste", json!({"id": id, "plain": true}))
        .unwrap();
    let modes: Vec<PasteMode> = h.paste.pastes().iter().map(|(_, mode)| *mode).collect();
    assert_eq!(modes.first(), Some(&PasteMode::Normal));
    assert_eq!(modes.last(), Some(&PasteMode::PlainText));
    let pasting = pasting.lock().unwrap();
    assert!(!pasting.is_empty() && !pasting.contains(&thread::current().id()));
}

#[test]
fn a_paste_that_fails_keeps_the_shelf_and_names_its_reason() {
    let h = harness(PermissionState::Granted);
    let id = h.add(text("pasted"));
    let image = h.add(picture());
    h.open_shelf();
    let paste = |id: i64, plain: bool| {
        let pasted = h.shelf("shelf_paste", json!({"id": id, "plain": plain}));
        code(pasted)
    };
    assert_eq!(paste(UNKNOWN_ID, false), "not-found");
    assert_eq!(paste(image, true), "invalid-input");
    h.clipboard.set_fail(Some(ClipboardError::Busy));
    assert_eq!(paste(id, false), "clipboard-busy");
    h.clipboard.set_fail(Some(ClipboardError::WriteRejected));
    assert_eq!(paste(id, false), "clipboard-failed");
    assert!(h.state().shelf.is_open());
}

#[test]
fn a_pinned_and_a_deleted_item_are_told_and_the_deleted_text_is_scrubbed() {
    let h = harness(PermissionState::Granted);
    let id = h.add(text("pinned"));
    h.add(text("other"));
    let history = Arc::clone(&h.state().history);
    let pin = |id: i64, pinned: bool| h.shelf("shelf_pin", json!({"id": id, "pinned": pinned}));
    let delete = |id: i64| h.shelf("shelf_delete", json!({ "id": id }));
    assert_eq!(pin(id, true), Ok(Value::Null));
    assert_eq!(pin(id, false), Ok(Value::Null));
    assert_eq!(code(pin(UNKNOWN_ID, true)), "not-found");
    assert_eq!(code(delete(UNKNOWN_ID)), "not-found");
    assert_eq!(h.history_totals(), [(2, 1), (2, 0)]);
    assert_eq!(history.step(Wake::Timeout), None);

    assert_eq!(delete(id), Ok(Value::Null));
    assert_eq!(h.history_totals().last(), Some(&(1, 0)));
    assert_eq!(h.total(), 1);
    assert_eq!(history.step(Wake::Timeout), Some(500));
}

impl Harness {
    fn queue(&self, cmd: &str) -> Result<Value, Value> {
        self.shelf(cmd, json!({}))
    }

    fn toggle_queued(&self, id: i64) -> Result<Value, Value> {
        self.shelf("shelf_queue_toggle", json!({ "id": id }))
    }

    fn assign_paste_next(&self, platform: Platform) {
        let settings = &self.state().settings;
        let mut shortcuts = settings.get().shortcuts.clone();
        shortcuts
            .paste_next_queued
            .set(platform, Some("Ctrl+Alt+V".to_owned()));
        settings
            .apply(SettingsPatch::RestoreShortcuts(Box::new(shortcuts)))
            .unwrap();
    }

    fn queued_row(&self) -> Option<String> {
        tray::menu_model(&self.state(), "0.1.0".to_owned())
            .into_iter()
            .find_map(|entry| match entry {
                MenuEntry::Item {
                    id: MenuItemId::PasteNextQueued,
                    label,
                    ..
                } => Some(label),
                _ => None,
            })
    }
}

#[test]
fn every_change_of_the_queue_answers_with_its_items_in_order() {
    let h = harness(PermissionState::Granted);
    let [first, second] = ["first", "second"].map(|words| h.add(text(words)));
    assert_eq!(h.toggle_queued(second), Ok(json!([second])));
    assert_eq!(h.toggle_queued(first), Ok(json!([second, first])));
    assert_eq!(code(h.toggle_queued(UNKNOWN_ID)), "not-found");
    h.open_shelf();
    assert_eq!(
        h.queue("shelf_ready").unwrap()["queue"],
        json!([second, first])
    );
    let page = h.items(query("all", "")).unwrap();
    assert_eq!(page["queue"], json!([second, first]));
    assert_eq!(h.queued_row().as_deref(), Some("Paste next from queue (2)"));

    assert_eq!(h.toggle_queued(second), Ok(json!([first])));
    assert_eq!(h.queue("shelf_queue_clear"), Ok(json!([])));
    assert_eq!(h.state().shelf.queue(), []);
    assert_eq!(h.queued_row(), None);
}

#[test]
fn the_shelf_is_told_whether_the_queue_has_a_shortcut_on_this_system() {
    let h = harness(PermissionState::Granted);
    h.open_shelf();
    let other = match current_platform() {
        Platform::MacOs => Platform::Windows,
        Platform::Windows => Platform::MacOs,
    };
    let is_set = || h.queue("shelf_ready").unwrap()["hasQueueShortcut"].clone();
    assert_eq!(is_set(), json!(false));
    h.assign_paste_next(other);
    assert_eq!(is_set(), json!(false));
    h.assign_paste_next(current_platform());
    assert_eq!(is_set(), json!(true));
}

#[test]
fn a_full_queue_says_so_and_keeps_its_items() {
    let h = harness(PermissionState::Granted);
    let id = h.add(text("one too many"));
    let queued: Vec<ItemId> = (1_000..1_100).map(ItemId).collect();
    for id in &queued {
        h.state().shelf.toggle_queued(*id).unwrap();
    }
    let full = json!({"code": "limit-reached", "messageKey": "shelf.queue.full", "params": {}});
    assert_eq!(h.toggle_queued(id), Err(full));
    assert_eq!(h.state().shelf.queue(), queued);
}

#[test]
fn the_next_item_is_pasted_from_the_shelf_and_a_failure_is_told_to_it_alone() {
    let h = harness(PermissionState::Granted);
    h.permissions
        .set_accessibility(Ok(PermissionState::Granted));
    let id = h.add(text("queued"));
    h.toggle_queued(id).unwrap();
    h.open_shelf();
    h.clipboard.set_fail(Some(ClipboardError::Busy));
    assert_eq!(code(h.queue("shelf_queue_paste")), "clipboard-busy");
    assert_eq!(h.state().shelf.queue(), [ItemId(id)]);
    assert!(h.state().shelf.is_open());
    assert_eq!(h.ui.count(UiMethod::Toast), 0);

    h.clipboard.set_fail(None);
    let pasted = h.queue("shelf_queue_paste");
    assert_eq!(pasted, Ok(json!({"kind": "pasted"})));
    assert_eq!(h.paste.pastes(), [(BELOW, PasteMode::Normal)]);
    assert_eq!(h.queue("shelf_queue_paste"), Ok(Value::Null));
}

#[test]
fn a_deleted_item_leaves_the_queue() {
    let h = harness(PermissionState::Granted);
    let ids = ["first", "second"].map(|words| h.add(text(words)));
    for id in ids {
        h.state().shelf.toggle_queued(ItemId(id)).unwrap();
    }
    h.shelf("shelf_delete", json!({"id": ids[0]})).unwrap();
    assert_eq!(h.state().shelf.queue(), [ItemId(ids[1])]);
}

fn names(answer: &Value) -> Vec<&str> {
    let sections = answer.as_array().unwrap();
    sections
        .iter()
        .map(|section| section["name"].as_str().unwrap())
        .collect()
}

#[test]
fn every_change_of_a_section_answers_with_all_sections_in_order() {
    let h = harness(PermissionState::Granted);
    let create = |name: &str| h.shelf("shelf_section_create", json!({ "name": name }));
    let one = create(" Work ").unwrap();
    let work = one[0]["id"].clone();
    assert_eq!(one, json!([{"id": work, "name": "Work"}]));
    create("Home").unwrap();
    assert_eq!(names(&create("Trips").unwrap()), ["Work", "Home", "Trips"]);

    let renamed = h.shelf("shelf_section_rename", json!({"id": work, "name": "Job"}));
    assert_eq!(names(&renamed.unwrap()), ["Job", "Home", "Trips"]);
    let to = |index: i64| h.shelf("shelf_section_move", json!({"id": work, "index": index}));
    assert_eq!(names(&to(1).unwrap()), ["Home", "Job", "Trips"]);
    assert_eq!(names(&to(20).unwrap()), ["Home", "Trips", "Job"]);
    for index in [21, -1] {
        assert_eq!(code(to(index)), "invalid-input", "{index}");
    }
    let deleted = h.shelf("shelf_section_delete", json!({ "id": work }));
    assert_eq!(names(&deleted.unwrap()), ["Home", "Trips"]);
    for (cmd, args) in [
        ("shelf_section_rename", json!({"id": work, "name": "Job"})),
        ("shelf_section_move", json!({"id": work, "index": 0})),
        ("shelf_section_delete", json!({ "id": work })),
    ] {
        assert_eq!(code(h.shelf(cmd, args)), "not-found", "{cmd}");
    }
}

#[test]
fn a_refused_name_of_a_section_says_why_and_changes_nothing() {
    let h = harness(PermissionState::Granted);
    let create = |name: &str| h.shelf("shelf_section_create", json!({ "name": name }));
    let refused = |answer: Result<Value, Value>| {
        let error = answer.unwrap_err();
        assert_eq!(error["code"], json!("invalid-input"));
        error["messageKey"].as_str().unwrap().to_owned()
    };
    let id = create("Work").unwrap()[0]["id"].clone();
    create("Home").unwrap();
    let rename = |name: &str| h.shelf("shelf_section_rename", json!({"id": id, "name": name}));
    let huge = "x".repeat(10_000);
    for (name, key) in [
        ("", "shelf.section.invalid"),
        (huge.as_str(), "shelf.section.invalid"),
        ("HOME", "shelf.section.taken"),
    ] {
        assert_eq!(refused(create(name)), key);
        assert_eq!(refused(rename(name)), key);
    }
    for n in 3..=20 {
        create(&format!("Section {n}")).unwrap();
    }
    assert_eq!(refused(create("One more")), "shelf.section.limit");
    assert_eq!(h.state().store.sections().unwrap().len(), 20);
}

#[test]
fn an_item_is_put_into_a_section_and_taken_out_and_both_are_told() {
    let h = harness(PermissionState::Granted);
    let id = h.add(text("a note"));
    h.add(text("another"));
    let created = h.shelf("shelf_section_create", json!({"name": "Work"}));
    let work = created.unwrap()[0]["id"].clone();
    let put = |id: i64, section: &Value| {
        h.shelf("shelf_set_section", json!({"id": id, "section": section}))
    };
    let kept = || -> Vec<u64> {
        let states = h.history.states();
        states.iter().map(|state| state.counts.kept).collect()
    };
    let section = changed(query("all", ""), "", "section", json!({ "user": work }));

    assert_eq!(put(id, &work), Ok(Value::Null));
    let page = h.items(section.clone()).unwrap();
    assert_eq!(previews(&page), ["a note"]);
    assert_eq!(page["items"][0]["section"], work);
    assert_eq!(put(id, &Value::Null), Ok(Value::Null));
    assert_eq!(h.items(section).unwrap()["total"], json!(0));
    assert_eq!(code(put(UNKNOWN_ID, &work)), "not-found");
    assert_eq!(code(put(id, &json!(UNKNOWN_ID))), "not-found");
    assert_eq!(kept(), [1, 0]);

    put(id, &work).unwrap();
    h.shelf("shelf_section_delete", json!({ "id": work }))
        .unwrap();
    assert_eq!(kept(), [1, 0, 1, 0]);
    assert_eq!(h.total(), 2);
}

#[test]
fn deleting_a_picture_ends_its_read() {
    let h = harness(PermissionState::Granted);
    let steps = read_until_stopped(&h);
    let id = h.state().store.next_unread(None).unwrap().unwrap().0;
    assert_eq!(
        h.shelf("shelf_delete", json!({ "id": id.0 })),
        Ok(Value::Null)
    );
    until("the read ended", || steps.lock().unwrap().len() == 2);
    assert_eq!(*steps.lock().unwrap(), ["started", "stopped"]);
}

#[test]
fn a_history_that_cannot_open_fails_every_command_that_reads_it() {
    let h = harness(PermissionState::Granted);
    h.without_history();
    for (cmd, args) in [
        ("shelf_items", json!({"query": query("all", "")})),
        ("shelf_file_status", json!({"ids": [1]})),
        ("shelf_paste", json!({"id": 1, "plain": false})),
        ("shelf_pin", json!({"id": 1, "pinned": true})),
        ("shelf_delete", json!({"id": 1})),
        ("shelf_reveal", json!({"id": 1})),
        ("shelf_preview", json!({"id": 1})),
        ("shelf_copy_text", json!({"id": 1})),
        ("shelf_edit", json!({"id": 1})),
        ("shelf_section_create", json!({"name": "Work"})),
        ("shelf_section_rename", json!({"id": 1, "name": "Work"})),
        ("shelf_section_delete", json!({"id": 1})),
        ("shelf_section_move", json!({"id": 1, "index": 0})),
        ("shelf_set_section", json!({"id": 1, "section": null})),
        ("shelf_queue_toggle", json!({"id": 1})),
    ] {
        assert_eq!(code(h.shelf(cmd, args)), "history-failed", "{cmd}");
    }
    assert!(h.history.states().is_empty());
}

#[test]
fn the_shelf_is_resized_within_its_monitor_and_only_by_a_real_size() {
    let h = harness(PermissionState::Granted);
    let resize = |size: Value, commit: bool| {
        h.shelf("shelf_resize", json!({"size": size, "commit": commit}))
    };
    assert_eq!(code(resize(json!(300), true)), "invalid-input", "closed");
    h.open_shelf();
    let wrong = [
        json!(f64::NAN),
        json!(0),
        json!(0.9),
        json!(-1),
        json!(4_001),
        json!("300"),
    ];
    for size in wrong {
        assert_eq!(code(resize(size.clone(), false)), "invalid-input", "{size}");
    }
    assert_eq!(h.ui.count(UiMethod::FrameShelf), 0);
    let clamped = json!({"position": "bottom", "size": 52.0, "min": 52.0, "max": 52.0});
    for size in [1, 4_000] {
        assert_eq!(resize(json!(size), false), Ok(clamped.clone()), "{size}");
    }
}

#[test]
fn a_dock_or_a_final_size_chosen_on_the_shelf_reaches_the_open_settings() {
    let h = harness(PermissionState::Granted);
    let changes = h.events("settings:changed");
    h.open_shelf();
    let place = |to: &str| h.shelf("shelf_set_position", json!({ "position": to }));
    assert_eq!(code(place("center")), "invalid-input");
    let left = json!({"position": "left", "size": 100.0, "min": 100.0, "max": 100.0});
    assert_eq!(place("left"), Ok(left.clone()));
    let told = |index: usize, pointer: &str| {
        let changes = changes.lock().unwrap();
        assert_eq!(changes.len(), index + 1);
        changes[index].pointer(pointer).cloned().unwrap()
    };
    let shelf = "/settings/clipboard/shelf";
    assert_eq!(told(0, &format!("{shelf}/position")), json!("left"));

    let resize = |commit: bool| h.shelf("shelf_resize", json!({"size": 100, "commit": commit}));
    assert_eq!(resize(false), Ok(left.clone()));
    assert_eq!(changes.lock().unwrap().len(), 1);
    assert_eq!(resize(true), Ok(left));
    let stored = h.state().settings.get().clipboard.vertical_width;
    assert_eq!(told(1, &format!("{shelf}/verticalWidth")), json!(stored));

    h.ui.set_fail(UiMethod::FrameShelf, true);
    assert_eq!(code(place("top")), "internal");
    assert_eq!(told(2, &format!("{shelf}/position")), json!("top"));
}

#[test]
fn the_shelf_reports_for_its_own_generation_only() {
    let h = harness(PermissionState::Granted);
    assert_eq!(h.shelf("shelf_ready", json!({})), Ok(Value::Null));
    h.add(text("on the first page"));
    h.state().shelf.toggle();
    h.state().shelf.close(ShelfClose::Paste);
    h.app_info.set_frontmost(Ok(Some(app(BELOW))));
    h.state().shelf.toggle();
    let ready = h.shelf("shelf_ready", json!({})).unwrap();
    assert_eq!(ready["generation"], json!(2));
    assert_eq!(previews(&ready["page"]), ["on the first page"]);

    let report = |cmd: &str, generation: u64| {
        let told = h.shelf(cmd, json!({ "generation": generation }));
        assert_eq!(told, Ok(Value::Null), "{cmd} {generation}");
    };
    report("shelf_painted", 1);
    assert_eq!(h.ui.count(UiMethod::RevealShelf), 0);
    report("shelf_painted", 2);
    assert_eq!(h.ui.count(UiMethod::RevealShelf), 1);

    assert_eq!(h.shelf("shelf_close", json!({})), Ok(Value::Null));
    assert_eq!(h.app_info.reactivated(), [BELOW]);
    let hidden_now = || {
        let now = UiCall::HideShelf {
            generation: 2,
            animate: false,
        };
        h.ui.calls().contains(&now)
    };
    report("shelf_hidden", 1);
    assert!(!hidden_now());
    report("shelf_hidden", 2);
    assert!(hidden_now());
}

#[test]
fn the_settings_open_on_the_tab_asked_for_and_the_app_below_stays_behind() {
    for tab in ["clipboard", "shortcuts"] {
        let h = harness(PermissionState::Granted);
        let shown = h.window_events("settings", "settings:show-tab");
        h.open_shelf();
        let opened = h.shelf("shelf_open_settings", json!({ "tab": tab }));
        assert_eq!(opened, Ok(Value::Null));
        assert_eq!(*shown.lock().unwrap(), [json!({ "tab": tab })]);
        assert!(h.state().shelf.current().is_none());
        assert_eq!(h.app_info.reactivated(), [] as [i32; 0]);
    }
}

#[test]
fn the_shelf_opens_no_other_tab_of_the_settings() {
    let h = harness(PermissionState::Granted);
    h.open_shelf();
    for args in [
        json!({}),
        json!({"tab": "general"}),
        json!({"tab": "Shortcuts"}),
        json!({"tab": null}),
        json!({"tab": {"shortcuts": null}}),
    ] {
        let refused = h.shelf("shelf_open_settings", args.clone());
        assert_eq!(code(refused), "invalid-input", "{args}");
    }
    assert!(h.state().shelf.current().is_some());
}

#[test]
fn a_thumbnail_is_served_to_the_shelf_and_to_no_other_window() {
    let h = harness(PermissionState::Granted);
    let words = h.add(text("no picture"));
    let id = h.add(picture());
    let ask = |method: Method, label: &str, path: &str| {
        let request = Request::builder()
            .method(method)
            .uri(format!("glintshot://localhost{path}"))
            .body(Vec::new())
            .unwrap();
        serve(h.app.handle(), label, &request)
    };
    let thumb = format!("/clip/{id}/thumb");
    assert_eq!(ask(Method::GET, "shelf-2", &thumb).status(), StatusCode::OK);
    let served = ask(Method::GET, "shelf", &thumb);
    assert_eq!(served.status(), StatusCode::OK);
    assert_eq!(served.headers()["content-type"], "image/png");
    assert_eq!(served.headers()["cache-control"], "no-store");
    let (_, width, height) = decode_png(served.body()).unwrap();
    assert_eq!((width, height), (4, 3));

    for label in [
        "settings",
        "pin-1",
        "overlay-1",
        "shelf-1",
        "shelf-3",
        "Shelf",
        "shelf ",
        "",
    ] {
        let refused = ask(Method::GET, label, &thumb);
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{label}");
        assert!(refused.body().is_empty(), "{label}");
    }
    for missing in [UNKNOWN_ID, words] {
        let path = format!("/clip/{missing}/thumb");
        let status = ask(Method::GET, "shelf", &path).status();
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    let posted = ask(Method::POST, "shelf", &thumb).status();
    assert_eq!(posted, StatusCode::METHOD_NOT_ALLOWED);

    let broken = harness(PermissionState::Granted);
    broken.without_history();
    let request = Request::builder()
        .uri("glintshot://localhost/clip/1/thumb")
        .body(Vec::new())
        .unwrap();
    let refused = serve(broken.app.handle(), "settings", &request);
    assert_eq!(refused.status(), StatusCode::NOT_FOUND);
    let failed = serve(broken.app.handle(), "shelf", &request);
    assert_eq!(failed.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert!(failed.body().is_empty());
}

#[test]
fn the_whole_picture_is_served_to_the_shelf_and_to_no_other_window() {
    let h = harness(PermissionState::Granted);
    let words = h.add(text("no picture"));
    let id = h.add(picture());
    let gone = h.add(small_picture());
    let stored = h.state().store.image(ItemId(id)).unwrap();
    let ask = |method: Method, label: &str, path: &str| {
        let request = Request::builder()
            .method(method)
            .uri(format!("glintshot://localhost{path}"))
            .body(Vec::new())
            .unwrap();
        serve(h.app.handle(), label, &request)
    };
    let image = format!("/clip/{id}/image");
    let thumb = ask(Method::GET, "shelf", &format!("/clip/{id}/thumb"));
    for label in ["shelf", "shelf-2"] {
        let served = ask(Method::GET, label, &image);
        assert_eq!(served.status(), StatusCode::OK, "{label}");
        assert_eq!(served.headers(), thumb.headers(), "{label}");
        assert_eq!(served.body(), &stored, "{label}");
    }
    for label in LABELS {
        if ["shelf", "shelf-2"].contains(&label) {
            continue;
        }
        let refused = ask(Method::GET, label, &image);
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{label}");
        assert!(refused.body().is_empty(), "{label}");
    }
    let images = h.state().paths.history.join("images");
    let newest = h.state().store.image(ItemId(gone)).unwrap();
    for entry in std::fs::read_dir(images).unwrap() {
        let path = entry.unwrap().path();
        if std::fs::read(&path).unwrap() == newest {
            std::fs::remove_file(path).unwrap();
        }
    }
    for missing in [UNKNOWN_ID, words, gone] {
        let path = format!("/clip/{missing}/image");
        let refused = ask(Method::GET, "shelf", &path);
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
        assert!(refused.body().is_empty(), "{path}");
    }
    let posted = ask(Method::POST, "shelf", &image).status();
    assert_eq!(posted, StatusCode::METHOD_NOT_ALLOWED);
}

#[test]
fn copied_content_is_in_no_error_and_in_no_log_line() {
    let log = &traces().log;
    let h = harness(PermissionState::Granted);
    let file = PathBuf::from(format!("/nowhere/{SENTINEL}/{SENTINEL}.txt"));
    let mut link = text(&format!("https://{SENTINEL}.example/"));
    link.item.kind = ClipboardKind::Link;
    link.item.title = Some(SENTINEL.to_owned());
    let ids = [
        h.add(text(SENTINEL)),
        h.add(secret(
            ClipboardKind::Code,
            &format!("key {SENTINEL}"),
            "3a",
        )),
        h.add(files(&[file])),
        h.add(link),
    ];
    h.open_shelf();
    let mut errors = Vec::new();
    let mut send = |h: &Harness, cmd: &str, args: Value| {
        if let Err(error) = h.shelf(cmd, args) {
            errors.push(error.to_string());
        }
    };
    h.clipboard.set_fail(Some(ClipboardError::WriteRejected));
    for id in ids {
        send(&h, "shelf_paste", json!({"id": id, "plain": true}));
    }
    for id in ids {
        send(&h, "shelf_copy_text", json!({ "id": id }));
    }
    h.clipboard.set_fail(None);
    let shot = h.add(picture());
    let read = PictureText::Text(SENTINEL.to_owned());
    let stored = h
        .state()
        .store
        .set_picture_text(ItemId(shot), h.state().store.resets(), &read);
    assert_eq!(stored, Ok(true));
    for id in ids.into_iter().chain([shot]) {
        send(&h, "shelf_preview", json!({ "id": id }));
        send(&h, "shelf_copy_text", json!({ "id": id }));
        let request = Request::builder()
            .uri(format!("glintshot://localhost/clip/{id}/image"))
            .body(Vec::new())
            .unwrap();
        serve(h.app.handle(), "shelf", &request);
        let found = h.state().store.item_preview(ItemId(id)).unwrap();
        let reading = PictureReading {
            is_on: true,
            can_read: true,
        };
        let printed = format!("{:?}", ShelfPreview::new(found, false, reading));
        assert!(!printed.contains(SENTINEL), "{printed}");
    }
    h.paste.set_fail(Some(PasteError::SecureInput));
    h.permissions
        .set_accessibility(Ok(PermissionState::Granted));
    for id in ids {
        h.state().shelf.close(ShelfClose::Paste);
        h.open_shelf();
        send(&h, "shelf_paste", json!({"id": id, "plain": false}));
        send(&h, "shelf_reveal", json!({ "id": id }));
        send(&h, "shelf_pin", json!({"id": id, "pinned": true}));
    }
    let named = json!({ "name": SENTINEL });
    let created = h.shelf("shelf_section_create", named.clone()).unwrap();
    let section = created[0]["id"].clone();
    send(&h, "shelf_section_create", named);
    for name in [SENTINEL.to_owned(), SENTINEL.repeat(9)] {
        let args = json!({"id": section, "name": name});
        send(&h, "shelf_section_rename", args);
    }
    send(&h, "shelf_section_move", json!({"id": section, "index": 0}));
    send(
        &h,
        "shelf_set_section",
        json!({"id": ids[1], "section": section}),
    );
    h.state().shelf.close(ShelfClose::Paste);
    h.open_shelf();
    let open = h.state().shelf.current().unwrap();
    assert_eq!(open.sections.len(), 1);
    let printed = format!("{open:?} {:?}", ShelfView::new(&open, &[], false));
    assert!(!printed.contains(SENTINEL), "{printed}");
    send(&h, "shelf_section_delete", json!({ "id": section }));
    send(&h, "shelf_file_status", json!({ "ids": ids }));
    send(&h, "shelf_items", json!({"query": query("all", SENTINEL)}));
    send(&h, "shelf_delete", json!({"id": ids[0]}));
    let broken = harness(PermissionState::Granted);
    broken.without_history();
    for (cmd, args) in contract_args() {
        send(&broken, &cmd, args.clone());
        for key in args.as_object().unwrap().keys() {
            let wrong = changed(args.clone(), "", key, json!(SENTINEL));
            send(&h, &cmd, wrong);
        }
    }
    let long = query("all", &SENTINEL.repeat(16));
    send(&h, "shelf_items", json!({ "query": long }));
    assert!(errors.len() > SHELF_COMMANDS.len(), "{errors:?}");
    for error in &errors {
        assert!(!error.contains(SENTINEL), "{error}");
    }
    let logged = || String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    until("the failures are logged", || {
        let text = logged();
        [
            "shelf_paste_failed",
            "shelf_paste_not_sent",
            "shelf_text_not_copied",
            "invalid_command_arg",
            "history_failed",
        ]
        .iter()
        .all(|code| text.contains(code))
    });
    let text = logged();
    let leaked = text.lines().find(|line| line.contains(SENTINEL));
    assert_eq!(leaked, None);
}
