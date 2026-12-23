#![cfg(unix)]

mod common;
#[path = "history_store/migration.rs"]
mod migration;
#[path = "history_store/pictures.rs"]
mod pictures;
#[path = "history_store/recovery.rs"]
mod recovery;
#[path = "history_store/sections.rs"]
mod sections;

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use glintshot_core::clipboard::ClipboardKind;
use glintshot_core::clock::{Clock, EPOCH, MockClock};
use glintshot_core::fs_port::FsError;
use glintshot_core::history::limits::{
    IMAGE_BUDGET_BYTES, MAX_IMAGE_PIXELS, MAX_SECTIONS, TEXT_MAX_BYTES,
};
use glintshot_core::history::{Body, Classified, ClipImage, ClipText, ItemId, Snapshot, classify};
use glintshot_core::image_probe::probe_image;
use glintshot_core::sensitive::{SensitiveKind, detect};
use glintshot_core::store::{
    Counts, HistoryError, HistoryPaths, HistoryStore, ImageSkip, ItemPage, ItemPreview, ItemQuery,
    NewItem, OcrState, PictureText, Recorded, Section, SectionError, SectionId,
};
use glintshot_core::system::AppIdentity;
use rusqlite::{Connection, params};

use common::capture_trace;
use common::test_fs::TestFs;

const NOW: u64 = 1_800_000_000_000;
const DAY_MS: u64 = 86_400_000;
const MB: u64 = 1_048_576;
const SENTINEL: &str = "SENTINEL-7f3a";
const CARD: &str = "pay with 4111 1111 1111 1111 today";
const WAIT: Duration = Duration::from_secs(10);

struct Bed {
    _root: tempfile::TempDir,
    paths: HistoryPaths,
    clock: Arc<MockClock>,
    store: HistoryStore,
}

#[cfg(test)]
fn paths_in(root: &Path) -> HistoryPaths {
    let dir = root.join("history");
    HistoryPaths {
        db: dir.join("history.db"),
        images: dir.join("images"),
        thumbs: dir.join("thumbs"),
        dir,
    }
}

#[cfg(test)]
fn bed_on(fs: TestFs) -> Bed {
    let root = tempfile::tempdir().unwrap();
    let paths = paths_in(root.path());
    let clock = Arc::new(MockClock::new(0, NOW, EPOCH));
    let store = HistoryStore::new(paths.clone(), Arc::new(fs), clock.clone());
    Bed {
        _root: root,
        paths,
        clock,
        store,
    }
}

#[cfg(test)]
fn bed() -> Bed {
    bed_on(TestFs::default())
}

#[cfg(test)]
fn opened_bed() -> Bed {
    let bed = bed();
    bed.store.counts().unwrap();
    bed
}

#[cfg(test)]
impl Bed {
    fn db(&self) -> Connection {
        Connection::open(&self.paths.db).unwrap()
    }

    fn insert(&self, item: NewItem) -> ItemId {
        self.clock.advance(1);
        match self.store.record(item).unwrap() {
            Recorded::Inserted(id) => id,
            other => panic!("not inserted: {other:?}"),
        }
    }

    fn page(&self, section: Section, text: &str) -> ItemPage {
        self.store.page(&query(section, text, None, 100)).unwrap()
    }

    fn ids(&self, section: Section, text: &str) -> Vec<ItemId> {
        self.page(section, text).rows.iter().map(|r| r.id).collect()
    }

    fn indexed_rows(&self) -> i64 {
        self.db()
            .query_row("SELECT count(*) FROM items_fts_docsize", [], |row| {
                row.get(0)
            })
            .unwrap()
    }

    fn files(&self) -> (usize, usize) {
        (
            names(&self.paths.images).len(),
            names(&self.paths.thumbs).len(),
        )
    }

    fn add_row(&self, name: &str, used_at: u64, pinned: bool, image_bytes: Option<u64>) -> ItemId {
        add_row(&self.db(), &self.paths, name, used_at, pinned, image_bytes)
    }
}

#[cfg(test)]
fn add_row(
    db: &Connection,
    paths: &HistoryPaths,
    name: &str,
    used_at: u64,
    pinned: bool,
    image_bytes: Option<u64>,
) -> ItemId {
    let (kind, file) = match image_bytes {
        Some(_) => ("image", Some(format!("{name}.png"))),
        None => ("text", None),
    };
    if let Some(file) = &file {
        fs::write(paths.images.join(file), b"image").unwrap();
        fs::write(paths.thumbs.join(file), b"thumb").unwrap();
    }
    db.prepare_cached(
        "INSERT INTO items (kind, created_at, last_used_at, content_hash, image_path, thumb_path,
            byte_size, is_pinned, preview, text)
         VALUES (?1, ?2, ?2, ?3, ?4, ?5, ?6, ?7, ?3, ?3)",
    )
    .unwrap()
    .execute(params![
        kind,
        used_at as i64,
        name,
        file.as_ref().map(|f| format!("images/{f}")),
        file.as_ref().map(|f| format!("thumbs/{f}")),
        image_bytes.unwrap_or(1) as i64,
        pinned
    ])
    .unwrap();
    ItemId(db.last_insert_rowid())
}

#[cfg(test)]
fn query(section: Section, text: &str, after: Option<(u64, ItemId)>, limit: u16) -> ItemQuery {
    ItemQuery {
        section,
        text: text.to_owned(),
        after,
        limit,
    }
}

#[cfg(test)]
fn names(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

#[cfg(test)]
fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[cfg(test)]
fn app(name: &str) -> Option<AppIdentity> {
    Some(AppIdentity {
        pid: 7,
        name: name.to_owned(),
        app_id: Some(format!("com.example.{name}")),
    })
}

#[cfg(test)]
fn new_item(snapshot: Snapshot) -> NewItem {
    let sensitive = snapshot.text.as_ref().and_then(|text| detect(&text.text));
    NewItem {
        item: classify(snapshot, None).unwrap(),
        source: None,
        sensitive,
        scale: None,
    }
}

#[cfg(test)]
fn text(text: &str) -> NewItem {
    new_item(Snapshot {
        text: Some(ClipText {
            text: text.to_owned(),
            full_len: text.len(),
        }),
        ..Snapshot::default()
    })
}

#[cfg(test)]
fn picture(shade: u8, width: u32, height: u32) -> NewItem {
    new_item(Snapshot {
        image: Some(ClipImage {
            rgba: [shade, 90, 40, 255].repeat((width * height) as usize),
            width,
            height,
            png: None,
        }),
        ..Snapshot::default()
    })
}

#[cfg(test)]
fn files(paths: &[&str]) -> NewItem {
    new_item(Snapshot {
        files: paths.iter().map(PathBuf::from).collect(),
        ..Snapshot::default()
    })
}

#[test]
fn migrate_from_empty() {
    for empty_file in [false, true] {
        let bed = bed();
        if empty_file {
            fs::create_dir_all(&bed.paths.dir).unwrap();
            fs::write(&bed.paths.db, b"").unwrap();
        }
        assert_eq!(
            bed.store.counts(),
            Ok(Counts {
                total: 0,
                pinned: 0,
                kept: 0,
                old_copy: false
            })
        );
        let schema = || {
            let db = bed.db();
            let pragma = |name: &str| -> String {
                db.pragma_query_value(None, name, |row| {
                    row.get_ref(0).map(|value| match value.as_i64() {
                        Ok(number) => number.to_string(),
                        Err(_) => value.as_str().unwrap().to_owned(),
                    })
                })
                .unwrap()
            };
            let objects: BTreeSet<(String, String)> = db
                .prepare("SELECT type, name FROM sqlite_schema WHERE sql IS NOT NULL")
                .unwrap()
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            (
                pragma("user_version"),
                pragma("journal_mode"),
                pragma("schema_version"),
                objects,
            )
        };
        let first = schema();
        assert_eq!((first.0.as_str(), first.1.as_str()), ("2", "wal"));
        let count = |kind: &str| first.3.iter().filter(|(of, _)| of == kind).count();
        assert_eq!((count("index"), count("trigger")), (6, 1), "{:?}", first.3);
        for table in ["items", "sections", "items_fts"] {
            assert!(first.3.contains(&("table".to_owned(), table.to_owned())));
        }

        let kept = bed.insert(text("kept"));
        let again = HistoryStore::new(
            bed.paths.clone(),
            Arc::new(TestFs::default()),
            bed.clock.clone(),
        );
        let page = again.page(&query(Section::All, "", None, 10)).unwrap();
        assert_eq!(page.rows[0].id, kept);
        assert_eq!(schema(), first);
    }
}

#[test]
fn modes() {
    let bed = bed();
    bed.insert(picture(1, 8, 8));
    let HistoryPaths {
        dir,
        db,
        images,
        thumbs,
    } = &bed.paths;
    for folder in [dir, images, thumbs] {
        assert_eq!(mode(folder), 0o700, "{folder:?}");
    }
    let mut private: Vec<PathBuf> = vec![db.clone(), dir.join("history.db-wal")];
    private.push(dir.join("history.db-shm"));
    for folder in [images, thumbs] {
        private.extend(names(folder).iter().map(|name| folder.join(name)));
    }
    assert_eq!(private.len(), 5);
    for file in private {
        assert_eq!(mode(&file), 0o600, "{file:?}");
    }
}

#[test]
fn dedup_bumps() {
    let bed = bed();
    let a = bed.insert(text("A"));
    let b = bed.insert(text("B"));
    bed.clock.advance(1_000);
    assert_eq!(bed.store.record(text("A")), Ok(Recorded::Bumped(a)));
    let page = bed.page(Section::All, "");
    assert_eq!(page.total, 2);
    assert_eq!(page.rows.iter().map(|r| r.id).collect::<Vec<_>>(), [a, b]);
    assert_eq!(page.rows[0].used_at, bed.clock.unix_ms());
    let created: i64 = bed
        .db()
        .query_row("SELECT created_at FROM items WHERE id = ?1", [a.0], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(created as u64, NOW + 1);
}

#[test]
fn two_threads_with_one_image_make_one_row() {
    let staging = (Mutex::new(0), Condvar::new());
    let bed = bed_on(TestFs::gated(move |op, path| {
        if op == "write_new" && path.parent().is_some_and(|dir| dir.ends_with("images")) {
            let (arrived, changed) = &staging;
            let mut arrived = arrived.lock().unwrap();
            *arrived += 1;
            changed.notify_all();
            let waited = changed.wait_timeout_while(arrived, WAIT, |count| *count < 2);
            assert!(!waited.unwrap().1.timed_out(), "both threads stage at once");
        }
        Ok(())
    }));
    // Opened first: a thread that finds the store closed waits for the session's write lock,
    // which the other thread holds off with its read lock while it waits at the gate.
    bed.store.counts().unwrap();
    let results: Vec<Recorded> = std::thread::scope(|scope| {
        let record = || bed.store.record(picture(1, 8, 8)).unwrap();
        let threads = [scope.spawn(record), scope.spawn(record)];
        threads.map(|thread| thread.join().unwrap()).to_vec()
    });
    let inserted = |r: &&Recorded| matches!(r, Recorded::Inserted(_));
    assert_eq!(results.iter().filter(inserted).count(), 1, "{results:?}");
    let page = bed.page(Section::All, "");
    assert_eq!(page.total, 1);
    assert_eq!(bed.files(), (1, 1));
    assert!(bed.store.content(page.rows[0].id).unwrap().png.is_some());
}

#[test]
fn limits_flags() {
    let bed = bed();
    let long = bed.insert(text(&"a".repeat(TEXT_MAX_BYTES + 1)));
    let exact = bed.insert(text(&"b".repeat(TEXT_MAX_BYTES)));
    for (id, truncated) in [(long, true), (exact, false)] {
        let content = bed.store.content(id).unwrap();
        assert_eq!(content.text.unwrap().len(), TEXT_MAX_BYTES);
        assert_eq!(content.truncated, truncated);
    }
    let rows = bed.page(Section::All, "").rows;
    assert_eq!((rows[0].truncated, rows[1].truncated), (false, true));
    assert_eq!(rows[1].preview.as_ref().map(String::len), Some(1_000));
    assert_eq!(rows[1].chars, Some(TEXT_MAX_BYTES as u32));
    assert_eq!(rows[1].bytes, TEXT_MAX_BYTES as u64);

    let three = ["/tmp/a b.txt", "/tmp/ç.png", "/tmp/dir"];
    let listed = bed.insert(files(&three));
    let row = bed.page(Section::All, "").rows.remove(0);
    assert_eq!((row.id, row.file_count), (listed, Some(3)));
    assert_eq!(row.bytes, three.join("\n").len() as u64);
    assert_eq!(bed.files(), (0, 0));
    let expected = three.map(PathBuf::from).to_vec();
    assert_eq!(bed.store.content(listed).unwrap().files, expected);
    assert_eq!(
        bed.store.file_paths(&[listed, long, ItemId(i64::MAX)]),
        Ok(vec![(listed, expected)])
    );
}

#[test]
fn images_above_50_megapixels_are_reduced() {
    let bed = bed();
    let small = bed.insert(picture(1, 700, 300));
    let big = bed.insert(picture(2, 7_500, 6_800));
    let rows = bed.page(Section::All, "").rows;
    for (row, id, reduced) in [(&rows[0], big, true), (&rows[1], small, false)] {
        let png = bed.store.content(id).unwrap().png.unwrap();
        let (_, size) = probe_image(&png).unwrap();
        assert_eq!(
            (row.width, row.height),
            (Some(size.width), Some(size.height))
        );
        assert!(u64::from(size.width) * u64::from(size.height) <= MAX_IMAGE_PIXELS);
        assert_eq!((row.id, row.reduced, row.plain), (id, reduced, false));
        let thumb = bed.store.thumb(id).unwrap();
        assert_eq!(row.bytes, (png.len() + thumb.len()) as u64);
        let (_, thumb_size) = probe_image(&thumb).unwrap();
        assert_eq!(thumb_size.width, 560);
    }
    assert_eq!((rows[1].width, rows[1].height), (Some(700), Some(300)));
    let ratio = f64::from(rows[0].width.unwrap()) / f64::from(rows[0].height.unwrap());
    assert!((ratio - 7_500.0 / 6_800.0).abs() < 0.001, "{ratio}");
}

#[test]
fn a_supplied_png_is_stored_as_it_is() {
    let bed = bed();
    let mut item = picture(1, 8, 8);
    let supplied = b"already encoded".to_vec();
    let Classified {
        body: Body::Image(image),
        ..
    } = &mut item.item
    else {
        panic!("an image");
    };
    image.png = Some(supplied.clone());
    item.item.kind = ClipboardKind::Screenshot;
    let id = bed.insert(item);
    let content = bed.store.content(id).unwrap();
    assert_eq!(content.png, Some(supplied));
    assert_eq!(content.kind, ClipboardKind::Screenshot);
    assert_eq!(bed.ids(Section::Screenshots, ""), [id]);
}

#[test]
fn sensitive_not_indexed() {
    let bed = bed();
    let mut card = text(CARD);
    card.source = app("Wallet");
    let id = bed.insert(card);
    for typed in ["4111", "1111", "today", "Wallet"] {
        assert_eq!(bed.page(Section::All, typed).total, 0, "{typed}");
    }
    assert_eq!(bed.indexed_rows(), 0);
    let row = bed.page(Section::All, "").rows.remove(0);
    assert_eq!(row.sensitive, Some(SensitiveKind::Card));
    assert_eq!(row.tail.as_deref(), Some("1111"));
    assert_eq!(bed.store.content(id).unwrap().text.as_deref(), Some(CARD));
    assert_eq!(bed.store.reveal(id).unwrap().expose(), CARD);
    assert_eq!(bed.store.delete(id), Ok(()));
}

#[test]
fn a_copy_that_is_found_sensitive_later_is_masked_and_leaves_the_index() {
    let bed = bed();
    let mut unseen = text(CARD);
    unseen.sensitive = None;
    let id = bed.insert(unseen.clone());
    assert_eq!(bed.ids(Section::All, "today"), [id]);

    assert_eq!(bed.store.record(text(CARD)), Ok(Recorded::Bumped(id)));
    let masked = |bed: &Bed| {
        let row = bed.page(Section::All, "").rows.remove(0);
        assert_eq!(row.sensitive, Some(SensitiveKind::Card));
        assert_eq!(row.tail.as_deref(), Some("1111"));
        assert_eq!(bed.page(Section::All, "today").total, 0);
        assert_eq!(bed.indexed_rows(), 0);
    };
    masked(&bed);
    assert_eq!(bed.store.record(unseen), Ok(Recorded::Bumped(id)));
    masked(&bed);
}

#[test]
fn reveal_is_cut_at_1000_characters() {
    let bed = bed();
    let id = bed.insert(text(&"ğ".repeat(1_001)));
    assert_eq!(*bed.store.reveal(id).unwrap().expose(), "ğ".repeat(1_000));
    let shot = bed.insert(picture(1, 8, 8));
    assert!(matches!(
        bed.store.reveal(shot),
        Err(HistoryError::NotFound)
    ));
}

#[cfg(test)]
const SHOWN_COLUMNS: [&str; 5] = [
    "text",
    "preview",
    "title",
    "source_app_name",
    "sensitive_tail",
];

#[test]
fn a_bad_byte_in_a_row_is_shown_replaced_and_hides_nothing() {
    let bed = bed();
    let older = bed.insert(text("older"));
    let note = bed.insert(text("note"));
    let list = bed.insert(files(&["/tmp/a.txt"]));
    let newer = bed.insert(text("newer"));
    for column in SHOWN_COLUMNS {
        let sql = format!("UPDATE items SET {column} = CAST(?1 AS TEXT) WHERE id IN (?2, ?3)");
        let damaged = params![b"/bad\xff".as_slice(), note.0, list.0];
        assert_eq!(bed.db().execute(&sql, damaged), Ok(2), "{column}");
    }

    let shown = Some("/bad\u{fffd}");
    assert_eq!(bed.ids(Section::All, ""), [newer, list, note, older]);
    for row in &bed.page(Section::All, "").rows[1..3] {
        assert_eq!(row.preview.as_deref(), shown);
        assert_eq!(row.title.as_deref(), shown);
        assert_eq!(row.app.as_deref(), shown);
        assert_eq!(row.tail.as_deref(), shown);
    }
    assert_eq!(bed.store.content(note).unwrap().text.as_deref(), shown);
    assert_eq!(
        Some(bed.store.reveal(note).unwrap().expose().as_str()),
        shown
    );
    let paths = vec![PathBuf::from("/bad\u{fffd}")];
    assert_eq!(bed.store.content(list).unwrap().files, paths);
    assert_eq!(bed.store.file_paths(&[list]), Ok(vec![(list, paths)]));
}

#[test]
fn columns_without_a_value_stay_none() {
    let bed = bed();
    let id = bed.insert(text("note"));
    for column in SHOWN_COLUMNS {
        let sql = format!("UPDATE items SET {column} = NULL WHERE id = ?1");
        assert_eq!(bed.db().execute(&sql, [id.0]), Ok(1), "{column}");
    }
    let row = bed.page(Section::All, "").rows.remove(0);
    assert_eq!(
        (row.preview, row.title, row.app, row.tail),
        (None, None, None, None)
    );
    assert_eq!(bed.store.content(id).unwrap().text, None);
    assert!(matches!(bed.store.reveal(id), Err(HistoryError::NotFound)));
}

#[test]
fn search_turkish() {
    let bed = bed();
    let cities = ["İstanbul", "istanbul", "ISTANBUL x"].map(|t| bed.insert(text(t)));
    let others = ["ısparta", "Isparta", "ISPARTA"].map(|t| bed.insert(text(t)));
    let mut from_app = text("nothing in common");
    from_app.source = app("ISPARTA Editör");
    let from_app = bed.insert(from_app);
    let mut image = picture(1, 8, 8);
    image.source = app("Preview");
    let image = bed.insert(image);

    let newest_first = |ids: &[ItemId]| ids.iter().rev().copied().collect::<Vec<_>>();
    for typed in ["İstanbul", "istanbul", "ıstan"] {
        assert_eq!(
            bed.ids(Section::All, typed),
            newest_first(&cities),
            "{typed}"
        );
    }
    let spartans = newest_first(&[&others[..], &[from_app]].concat());
    for typed in ["ısparta", "Isparta", "ISPARTA"] {
        let page = bed.page(Section::All, typed);
        let ids: Vec<ItemId> = page.rows.iter().map(|r| r.id).collect();
        assert_eq!((ids, page.total), (spartans.clone(), 4), "{typed}");
    }
    assert_eq!(bed.ids(Section::All, "preview"), [image]);
    assert_eq!(bed.ids(Section::All, "editor common"), [from_app]);
    assert_eq!(bed.page(Section::All, " \n ").total, 8);
    assert_eq!(bed.page(Section::All, "\"*(").total, 0);

    bed.store.set_pinned(others[0], true).unwrap();
    assert_eq!(bed.ids(Section::Pinned, "isparta"), [others[0]]);
    bed.store.delete(others[1]).unwrap();
    assert_eq!(bed.page(Section::All, "isparta").total, 3);
    assert_eq!(bed.indexed_rows(), 7);
}

#[test]
fn page_keyset() {
    let bed = opened_bed();
    let db = bed.db();
    let mut expected: Vec<(u64, ItemId)> = (0..250)
        .map(|n| {
            let used_at = NOW + n / 7;
            let id = add_row(
                &db,
                &bed.paths,
                &format!("row{n}"),
                used_at,
                n % 50 == 0,
                None,
            );
            (used_at, id)
        })
        .collect();
    expected.sort_by(|a, b| b.cmp(a));

    let mut seen = Vec::new();
    let mut sizes = Vec::new();
    let mut after = None;
    loop {
        let page = bed
            .store
            .page(&query(Section::All, "", after, 100))
            .unwrap();
        assert_eq!(page.total, 250);
        sizes.push(page.rows.len());
        seen.extend(page.rows.iter().map(|r| (r.used_at, r.id)));
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(sizes, [100, 100, 50]);
    assert_eq!(seen, expected);

    let first = bed.store.page(&query(Section::All, "", None, 100)).unwrap();
    let bumped = first.rows[3].id;
    bed.clock.advance(DAY_MS);
    bed.store.touch(bumped).unwrap();
    let second = bed
        .store
        .page(&query(Section::All, "", first.next, 100))
        .unwrap();
    assert_eq!(second.rows[0].id, expected[100].1);
    assert_eq!(bed.ids(Section::All, "")[0], bumped);

    for (limit, rows) in [(0, 1), (1, 1), (100, 100), (101, 100)] {
        let page = bed.store.page(&query(Section::All, "", None, limit));
        assert_eq!(page.unwrap().rows.len(), rows, "limit {limit}");
    }
}

#[test]
fn sections_have_their_own_rows_and_totals() {
    let bed = bed();
    let link = bed.insert(text("https://example.com/a"));
    let code = bed.insert(text("fn main() {\n    let a = 1;\n}\n"));
    let plain = bed.insert(text("just words"));
    let image = bed.insert(picture(1, 8, 8));
    bed.store.set_pinned(plain, true).unwrap();
    bed.store.set_pinned(link, true).unwrap();
    for (section, ids) in [
        (Section::All, vec![image, plain, code, link]),
        (Section::Pinned, vec![plain, link]),
        (Section::Screenshots, vec![]),
        (Section::Links, vec![link]),
        (Section::Code, vec![code]),
    ] {
        let page = bed.page(section, "");
        assert_eq!(page.total, ids.len() as u64, "{section:?}");
        assert_eq!(bed.ids(section, ""), ids, "{section:?}");
    }
    assert_eq!(bed.store.counts().unwrap().pinned, 2);
    bed.store.set_pinned(plain, false).unwrap();
    assert_eq!(bed.ids(Section::Pinned, ""), [link]);
}

#[test]
fn retention_options() {
    for days in [1, 7, 30, 90] {
        let bed = opened_bed();
        let limit = NOW - u64::from(days) * DAY_MS;
        let at_limit = bed.add_row("at", limit, false, Some(10));
        let pinned = bed.add_row("pinned", limit - 1, true, Some(10));
        bed.add_row("older", limit - 1, false, Some(10));
        bed.add_row("older text", limit - 1, false, None);
        assert_eq!(bed.store.clean(None), Ok(0), "{days}");
        assert_eq!(bed.store.clean(Some(days)), Ok(2), "{days}");
        assert_eq!(bed.ids(Section::All, ""), [at_limit, pinned], "{days}");
        let left: BTreeSet<String> = names(&bed.paths.images).into_iter().collect();
        assert_eq!(left, BTreeSet::from(["at.png".into(), "pinned.png".into()]));
        assert_eq!(bed.files(), (2, 2));
    }

    let bed = opened_bed();
    let db = bed.db();
    for n in 0..450 {
        add_row(&db, &bed.paths, &n.to_string(), n, false, None);
    }
    assert_eq!(bed.store.clean(Some(90)), Ok(450));
    assert_eq!(bed.store.counts().unwrap().total, 0);
}

#[cfg(test)]
fn fill(bed: &Bed, pinned: bool) {
    let mut db = bed.db();
    let tx = db.transaction().unwrap();
    for n in 1..5_000 {
        add_row(&tx, &bed.paths, &n.to_string(), n, pinned, None);
    }
    tx.commit().unwrap();
}

#[test]
fn item_cap() {
    let bed = opened_bed();
    let pinned = bed.add_row("pinned", 0, true, None);
    let oldest = bed.add_row("oldest", 0, false, Some(10));
    fill(&bed, false);
    bed.db()
        .execute("DELETE FROM items WHERE content_hash = '4999'", [])
        .unwrap();
    assert_eq!(bed.store.counts().unwrap().total, 5_000);

    let new = bed.insert(text("one more"));
    assert_eq!(bed.store.counts().unwrap().total, 5_000);
    assert_eq!(bed.ids(Section::All, "")[0], new);
    assert!(bed.store.content(pinned).is_ok());
    assert_eq!(bed.store.content(oldest), Err(HistoryError::NotFound));
    assert_eq!(bed.files(), (0, 0));
}

#[test]
fn item_cap_never_drops_pinned_rows_or_the_new_one() {
    let bed = opened_bed();
    bed.add_row("first", 0, true, None);
    fill(&bed, true);
    let first = bed.insert(text("new"));
    assert_eq!(bed.store.counts().unwrap().total, 5_001);
    let second = bed.insert(text("newer"));
    let counts = bed.store.counts().unwrap();
    assert_eq!((counts.total, counts.pinned), (5_001, 5_000));
    assert_eq!(bed.store.content(first), Err(HistoryError::NotFound));
    assert!(bed.store.content(second).is_ok());
}

#[test]
fn an_image_evicted_for_room_counts_for_the_item_cap() {
    let bed = opened_bed();
    let evicted = bed.add_row("image", 5_000, false, Some(IMAGE_BUDGET_BYTES));
    fill(&bed, false);
    let new = bed.insert(picture(1, 8, 8));
    assert_eq!(bed.ids(Section::All, "")[0], new);
    assert_eq!(bed.store.content(evicted), Err(HistoryError::NotFound));
    assert_eq!(bed.store.counts().unwrap().total, 5_000);
    assert_eq!(bed.files(), (1, 1));
}

#[cfg(test)]
fn with_png(mut item: NewItem, len: u64) -> NewItem {
    if let Body::Image(image) = &mut item.item.body {
        image.png = Some(vec![7; len as usize]);
    }
    item
}

#[cfg(test)]
fn image_bytes(bed: &Bed) -> u64 {
    bed.db()
        .query_row(
            "SELECT sum(byte_size) FROM items WHERE image_path IS NOT NULL",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap() as u64
}

#[test]
fn image_budget() {
    let bed = opened_bed();
    let note = bed.add_row("text", 0, false, None);
    let pinned = bed.add_row("pinned", 1, true, Some(100 * MB));
    let oldest = bed.add_row("oldest", 2, false, Some(60 * MB));
    let next = bed.add_row("next", 3, false, Some(1_740 * MB));
    let new = bed.insert(with_png(picture(1, 8, 8), 200 * MB));
    assert_eq!(bed.ids(Section::All, ""), [new, next, pinned, note]);
    assert_eq!(bed.store.content(oldest), Err(HistoryError::NotFound));
    assert!(image_bytes(&bed) <= IMAGE_BUDGET_BYTES);
    assert_eq!(bed.files(), (3, 3));
}

#[test]
fn kept_images_that_fill_the_budget_skip_new_ones_before_any_write() {
    let bed = bed_on(TestFs::gated(|op, path| {
        let image = op == "write_new" && path.extension().is_some_and(|end| end == "tmp");
        if image { Err(FsError::NoSpace) } else { Ok(()) }
    }));
    bed.store.counts().unwrap();
    let half = Some(IMAGE_BUDGET_BYTES / 2);
    bed.add_row("pinned", 1, true, half);
    let in_section = bed.add_row("in section", 1, false, half);
    let section = bed.store.create_section("Work").unwrap().id;
    let put = bed.store.set_item_section(in_section, Some(section));
    assert_eq!(put, Ok(()));
    let small = bed.add_row("small", 2, false, Some(1));
    let skipped = Ok(Recorded::ImageSkipped(ImageSkip::PinnedFull));
    assert_eq!(bed.store.record(picture(1, 8, 8)), skipped);
    assert_eq!(bed.store.counts().unwrap().total, 3);
    assert!(bed.store.touch(small).is_ok());
    assert_eq!(bed.files(), (3, 3));
}

#[test]
fn disk_full() {
    for (op, folder) in [
        ("write_new", "images"),
        ("write_new", "thumbs"),
        ("rename", "images"),
        ("rename", "thumbs"),
    ] {
        for (error, expected) in [
            (
                FsError::NoSpace,
                Ok(Recorded::ImageSkipped(ImageSkip::LowDisk)),
            ),
            (
                FsError::PermissionDenied,
                Err(HistoryError::Fs(FsError::PermissionDenied)),
            ),
        ] {
            let bed = bed_on(TestFs::gated(move |at, path| {
                let hit = at == op && path.parent().is_some_and(|dir| dir.ends_with(folder));
                if hit { Err(error) } else { Ok(()) }
            }));
            let result = bed.store.record(picture(1, 8, 8));
            assert_eq!(result, expected, "{op} {folder}");
            assert_eq!(bed.files(), (0, 0), "{op} {folder}");
            let note = bed.insert(text("still stored"));
            assert_eq!(bed.ids(Section::All, ""), [note]);
        }
    }
}

#[test]
fn a_failed_insert_keeps_the_evicted_image_and_no_new_file() {
    let bed = opened_bed();
    let old = bed.add_row("old", 2, false, Some(IMAGE_BUDGET_BYTES));
    bed.db()
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON items
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    let result = bed.store.record(picture(1, 8, 8));
    assert!(matches!(result, Err(HistoryError::Db { .. })), "{result:?}");
    assert_eq!(bed.ids(Section::All, ""), [old]);
    assert_eq!(names(&bed.paths.images), ["old.png"]);
    assert_eq!(names(&bed.paths.thumbs), ["old.png"]);
}

#[test]
fn delete_and_missing() {
    let bed = bed();
    let id = bed.insert(picture(1, 8, 8));
    assert_eq!(bed.files(), (1, 1));
    assert_eq!(bed.store.delete(id), Ok(()));
    assert_eq!(bed.files(), (0, 0));
    assert_eq!(bed.page(Section::All, "").total, 0);

    let gone = HistoryError::NotFound;
    assert_eq!(bed.store.delete(id), Err(gone));
    assert_eq!(bed.store.touch(id), Err(gone));
    assert_eq!(bed.store.set_pinned(id, true), Err(gone));
    assert_eq!(bed.store.content(id), Err(gone));
    assert_eq!(bed.store.reveal(id), Err(gone));
    assert_eq!(bed.store.thumb(id), Err(gone));
    assert_eq!(bed.store.file_paths(&[id]), Err(gone));
    assert_eq!(bed.store.file_paths(&[]), Ok(vec![]));
}

#[test]
fn the_id_of_a_deleted_item_is_not_given_again() {
    let bed = bed();
    let deleted = bed.insert(text("deleted"));
    bed.store.delete(deleted).unwrap();
    bed.insert(text("next copy"));
    assert_eq!(bed.store.content(deleted), Err(HistoryError::NotFound));
}

#[test]
fn the_id_of_a_deleted_section_is_not_given_again() {
    let bed = opened_bed();
    let db = bed.db();
    let add = |name: &str| -> i64 {
        db.query_row(
            "INSERT INTO sections (name, created_at) VALUES (?1, 0) RETURNING id",
            [name],
            |row| row.get(0),
        )
        .unwrap()
    };
    let deleted = add("deleted");
    db.execute("DELETE FROM sections", []).unwrap();
    assert!(add("next") > deleted);
}

#[test]
fn a_file_that_cannot_be_removed_is_only_logged() {
    let bed = bed_on(TestFs::gated(|op, _| match op {
        "remove_file" => Err(FsError::PermissionDenied),
        _ => Ok(()),
    }));
    let id = bed.insert(picture(1, 8, 8));
    let (result, trace) = capture_trace(|| bed.store.delete(id));
    assert_eq!(result, Ok(()));
    assert_eq!(bed.store.content(id), Err(HistoryError::NotFound));
    assert_eq!(trace.text.matches("history_unlink_failed").count(), 2);
    assert!(trace.text.contains("WARN"), "{}", trace.text);
}

#[test]
fn an_image_whose_file_is_gone_is_not_found_and_a_missing_thumb_is_made_again() {
    let bed = bed();
    let id = bed.insert(picture(1, 1_120, 560));
    let thumb = bed.store.thumb(id).unwrap();
    let file = bed.paths.thumbs.join(&names(&bed.paths.thumbs)[0]);
    fs::remove_file(&file).unwrap();
    assert_eq!(bed.store.thumb(id), Ok(thumb.clone()));
    assert_eq!(fs::read(&file).unwrap(), thumb);
    assert_eq!(mode(&file), 0o600);

    fs::remove_file(&file).unwrap();
    fs::remove_file(bed.paths.images.join(&names(&bed.paths.images)[0])).unwrap();
    assert_eq!(bed.store.thumb(id), Err(HistoryError::NotFound));
    assert_eq!(bed.store.content(id), Err(HistoryError::NotFound));
    let note = bed.insert(text("no image"));
    assert_eq!(bed.store.thumb(note), Err(HistoryError::NotFound));
}

#[cfg(test)]
fn stop_at(op: &'static str, folder: &'static str) -> (TestFs, Receiver<()>, Sender<()>) {
    let (reached, at_stop) = channel();
    let (go, wait) = channel::<()>();
    let wait = Mutex::new(wait);
    let fs = TestFs::gated(move |at, path| {
        if at == op && path.parent().is_some_and(|dir| dir.ends_with(folder)) {
            reached.send(()).unwrap();
            wait.lock().unwrap().recv_timeout(WAIT).unwrap();
        }
        Ok(())
    });
    (fs, at_stop, go)
}

#[test]
fn writer_not_blocked() {
    let (fs, at_stop, go) = stop_at("write_new", "images");
    let bed = bed_on(fs);
    let [a, b] = ["a", "b"].map(|t| bed.insert(text(t)));
    std::thread::scope(|scope| {
        let image = scope.spawn(|| bed.store.record(picture(1, 8, 8)));
        at_stop.recv_timeout(WAIT).unwrap();
        let (done, finished) = channel();
        let store = &bed.store;
        scope.spawn(move || {
            done.send((
                store.touch(a),
                store.set_pinned(a, true),
                store.delete(b),
                store.counts().unwrap().total,
            ))
            .unwrap();
        });
        let while_blocked = finished.recv_timeout(WAIT / 4);
        go.send(()).unwrap();
        assert_eq!(while_blocked, Ok((Ok(()), Ok(()), Ok(()), 1)));
        assert!(matches!(image.join().unwrap(), Ok(Recorded::Inserted(_))));
    });
}

#[test]
fn an_image_copied_again_while_it_is_deleted_keeps_its_file() {
    let (fs, at_stop, go) = stop_at("remove_file", "images");
    let bed = bed_on(fs);
    let id = bed.insert(picture(1, 8, 8));
    std::thread::scope(|scope| {
        let delete = scope.spawn(|| bed.store.delete(id));
        at_stop.recv_timeout(WAIT).unwrap();
        let (done, finished) = channel();
        let store = &bed.store;
        scope.spawn(move || done.send(store.record(picture(1, 8, 8))).unwrap());
        let early = finished.recv_timeout(Duration::from_millis(300));
        go.send(()).unwrap();
        assert_eq!(delete.join().unwrap(), Ok(()));
        let recorded = early.or_else(|_| finished.recv_timeout(WAIT)).unwrap();
        let Ok(Recorded::Inserted(new)) = recorded else {
            panic!("not inserted: {recorded:?}");
        };
        assert!(bed.store.content(new).unwrap().png.is_some());
    });
    assert_eq!(bed.files(), (1, 1));
}

#[test]
fn a_thumb_made_again_for_an_item_deleted_meanwhile_leaves_no_file() {
    let (fs, at_stop, go) = stop_at("write_new", "thumbs");
    let bed = bed_on(fs);
    go.send(()).unwrap();
    let id = bed.insert(picture(1, 8, 8));
    at_stop.recv_timeout(WAIT).unwrap();
    for name in names(&bed.paths.thumbs) {
        fs::remove_file(bed.paths.thumbs.join(name)).unwrap();
    }
    std::thread::scope(|scope| {
        let thumb = scope.spawn(|| bed.store.thumb(id));
        at_stop.recv_timeout(WAIT).unwrap();
        assert_eq!(bed.store.delete(id), Ok(()));
        go.send(()).unwrap();
        assert!(thumb.join().unwrap().is_ok());
    });
    assert_eq!(bed.files(), (0, 0));
}

#[test]
fn errors_hold_no_content() {
    let bed = opened_bed();
    let item = |shade| {
        let mut item = picture(shade, 8, 8);
        item.source = app(SENTINEL);
        item
    };
    let mut note = text(&format!("{SENTINEL} {CARD}"));
    note.source = app(SENTINEL);
    let id = bed.insert(note.clone());
    let refused = HistoryStore::new(
        bed.paths.clone(),
        Arc::new(TestFs::gated(|op, _| match op {
            "write_new" => Err(FsError::PermissionDenied),
            _ => Ok(()),
        })),
        bed.clock.clone(),
    );
    let (printed, trace) = capture_trace(|| {
        let shown = bed.page(Section::All, "");
        let content = bed.store.content(id).unwrap();
        let asked = query(Section::All, SENTINEL, None, 1);
        let mut printed = format!("{note:?} {shown:?} {content:?} {asked:?}");
        printed += &format!("{:?}", refused.record(item(1)));
        bed.db()
            .execute_batch(&format!(
                "CREATE TRIGGER refuse BEFORE INSERT ON items
                 BEGIN SELECT RAISE(ABORT, '{SENTINEL}'); END;
                 DROP TABLE items_fts;"
            ))
            .unwrap();
        for error in [
            bed.store.record(item(2)).unwrap_err(),
            bed.store.record(text(SENTINEL)).unwrap_err(),
            bed.store.page(&asked).unwrap_err(),
            bed.store.delete(id).unwrap_err(),
        ] {
            assert!(matches!(error, HistoryError::Db { .. }), "{error:?}");
            printed += &format!("{error} {error:?}");
        }
        printed
    });
    for hidden in [SENTINEL, "4111"] {
        assert!(!printed.contains(hidden), "{printed}");
        assert!(!trace.text.contains(hidden), "{}", trace.text);
    }
}

#[test]
fn rich_copies_keep_their_alternates() {
    let bed = bed();
    let html = b"<b>bold</b>\xff".to_vec();
    let id = bed.insert(new_item(Snapshot {
        text: Some(ClipText {
            text: "bold".to_owned(),
            full_len: 4,
        }),
        html: Some(html.clone()),
        rtf: Some(b"{\\rtf1}".to_vec()),
        ..Snapshot::default()
    }));
    let content = bed.store.content(id).unwrap();
    assert_eq!(content.html, Some(html.clone()));
    assert_eq!(content.rtf.as_deref(), Some(b"{\\rtf1}".as_slice()));
    let row = bed.page(Section::All, "bold").rows.remove(0);
    assert_eq!(row.kind, ClipboardKind::RichText);
    assert!(row.plain);
    assert_eq!(row.bytes, 4 + html.len() as u64 + 7);
}
