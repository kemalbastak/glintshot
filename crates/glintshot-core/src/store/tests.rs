#![cfg(unix)]

use std::sync::RwLockReadGuard;

use rusqlite::trace::{TraceEvent, TraceEventCodes};

use super::test_fs::TestFs;
use super::*;
use crate::clock::{EPOCH, MockClock};
use crate::history::{ClipText, Snapshot, classify};

const NOW: u64 = 1_800_000_000_000;
const MB: u64 = 1_048_576;
const FINDS_NOTHING_MORE: usize = 1;

struct Bed {
    _root: tempfile::TempDir,
    store: HistoryStore,
}

fn bed() -> Bed {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("history");
    let paths = HistoryPaths {
        db: dir.join("history.db"),
        images: dir.join("images"),
        thumbs: dir.join("thumbs"),
        dir,
    };
    let clock = Arc::new(MockClock::new(0, NOW, EPOCH));
    Bed {
        store: HistoryStore::new(paths, Arc::new(TestFs::default()), clock),
        _root: root,
    }
}

fn item(snapshot: Snapshot) -> NewItem {
    NewItem {
        item: classify(snapshot, None).unwrap(),
        source: None,
        sensitive: None,
        scale: None,
    }
}

fn text(text: &str) -> NewItem {
    item(Snapshot {
        text: Some(ClipText {
            text: text.to_owned(),
            full_len: text.len(),
        }),
        ..Snapshot::default()
    })
}

fn picture(shade: u8) -> NewItem {
    item(Snapshot {
        image: Some(ClipImage {
            rgba: [shade, 1, 2, 255].repeat(64),
            width: 8,
            height: 8,
            png: None,
        }),
        ..Snapshot::default()
    })
}

fn inserted(recorded: Result<Recorded, HistoryError>) -> ItemId {
    match recorded {
        Ok(Recorded::Inserted(id)) => id,
        other => panic!("not inserted: {other:?}"),
    }
}

fn opened(session: &Session) -> &Opened {
    match session {
        Session::Open(opened) => opened,
        _ => panic!("not open"),
    }
}

impl Bed {
    fn session(&self) -> RwLockReadGuard<'_, Session> {
        self.store.counts().unwrap();
        self.store.session.read().unwrap()
    }

    fn add_rows(&self, count: u32, used_at: u64, image_bytes: Option<u64>) {
        let session = self.session();
        let opened = opened(&session);
        let mut writer = lock(&opened.writer);
        let tx = writer.transaction().unwrap();
        for n in 0..count {
            let name = image_bytes.map(|_| format!("{used_at}-{n}.png"));
            for dir in [&self.store.paths.images, &self.store.paths.thumbs] {
                if let Some(name) = &name {
                    std::fs::write(dir.join(name), b"x").unwrap();
                }
            }
            tx.execute(
                "INSERT INTO items (kind, created_at, last_used_at, content_hash, image_path,
                    thumb_path, byte_size)
                 VALUES (iif(?3 IS NULL, 'text', 'image'), ?1, ?1, ?1 || '-' || ?2, ?3, ?3, ?4)",
                rusqlite::params![used_at as i64, n, name, image_bytes.unwrap_or(1) as i64],
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }

    fn traced<T>(&self, run: impl FnOnce() -> T) -> (T, Vec<String>) {
        let session = self.session();
        let opened = opened(&session);
        let log = Arc::new(Mutex::new(Vec::new()));
        for connection in [&opened.writer, &opened.reader] {
            let log = Arc::clone(&log);
            lock(connection)
                .trace_v2(
                    TraceEventCodes::SQLITE_TRACE_STMT,
                    Some(move |event: TraceEvent<'_>| {
                        if let TraceEvent::Stmt(_, sql) = event {
                            lock(&log).push(sql.to_owned());
                        }
                    }),
                )
                .unwrap();
        }
        drop(session);
        let result = run();
        let statements = std::mem::take(&mut *lock(&log));
        (result, statements)
    }

    fn statements<T>(&self, run: impl FnOnce() -> T) -> (T, usize, usize) {
        let (result, all) = self.traced(run);
        let commits = all.iter().filter(|sql| *sql == "COMMIT").count();
        let own = all.iter().filter(|sql| {
            !sql.starts_with("--")
                && !sql.contains("'items_fts_")
                && !sql.starts_with("BEGIN")
                && *sql != "COMMIT"
        });
        (result, own.count(), commits)
    }
}

#[test]
fn statement_budgets() {
    let bed = bed();
    bed.add_rows(1, 1, Some(IMAGE_BUDGET_BYTES));
    let query = |text: &str| ItemQuery {
        section: Section::All,
        text: text.to_owned(),
        after: None,
        limit: 100,
    };

    let (recorded, statements, commits) = bed.statements(|| bed.store.record(text("a note")));
    assert_eq!((statements, commits), (4, 1), "record text");
    let id = inserted(recorded);
    let (recorded, statements, commits) = bed.statements(|| bed.store.record(picture(1)));
    inserted(recorded);
    assert_eq!((statements, commits), (6, 1), "record image");
    assert_eq!(bed.store.counts().unwrap().total, 2);

    for typed in ["", "note"] {
        let (page, statements, _) = bed.statements(|| bed.store.page(&query(typed)));
        assert!(page.unwrap().total > 0);
        assert_eq!(statements, 2, "page {typed:?}");
    }
    let work = bed.store.create_section("Work").unwrap();
    let (opening, statements, _) = bed.statements(|| bed.store.page_and_sections(&query("")));
    let (page, sections) = opening.unwrap();
    assert_eq!((page.total, sections), (2, vec![work]));
    assert_eq!(statements, 3, "page and sections");
    let (pinned, statements, commits) = bed.statements(|| bed.store.set_pinned(id, true));
    assert_eq!((pinned, statements, commits), (Ok(()), 1, 1), "pin");
    let (deleted, statements, commits) = bed.statements(|| bed.store.delete(id));
    assert_eq!((deleted, statements, commits), (Ok(()), 1, 1), "delete");
}

#[test]
fn a_section_change_takes_at_most_two_statements() {
    let bed = bed();
    let item = inserted(bed.store.record(text("a note")));
    let (created, statements, commits) = bed.statements(|| bed.store.create_section("Work"));
    let work = created.unwrap().id;
    assert_eq!((statements, commits), (2, 1), "create");
    type Change<'a> = &'a dyn Fn() -> Result<(), SectionError>;
    let store = &bed.store;
    let changes: [(&str, usize, Change<'_>); 4] = [
        ("rename", 2, &|| store.rename_section(work, "Home")),
        ("move", 2, &|| store.move_section(work, 5)),
        ("set", 1, &|| store.set_item_section(item, Some(work))),
        ("delete and take the items out", 2, &|| {
            store.delete_section(work)
        }),
    ];
    for (name, expected, change) in changes {
        let (changed, statements, commits) = bed.statements(change);
        assert_eq!(
            (changed, statements, commits),
            (Ok(()), expected, 1),
            "{name}"
        );
    }
}

#[test]
fn clean_takes_the_lock_once_per_200_rows() {
    let bed = bed();
    bed.add_rows(450, 1, Some(10));
    let (removed, _, commits) = bed.statements(|| bed.store.clean(Some(30)));
    assert_eq!((removed, commits), (Ok(450), 3 + FINDS_NOTHING_MORE));
}

#[test]
fn clean_takes_at_most_2_mb_per_lock_and_at_least_one_row() {
    for (rows, bytes, batches) in [
        (4, MB, 2),
        (4, MB + 1, 4),
        (2, 2 * MB, 2),
        (2, 2 * MB + 1, 2),
    ] {
        let bed = bed();
        bed.add_rows(rows, 1, Some(bytes));
        let (removed, _, commits) = bed.statements(|| bed.store.clean(Some(30)));
        let expected = (Ok(rows), batches + FINDS_NOTHING_MORE);
        assert_eq!((removed, commits), expected, "{rows} rows of {bytes}");
    }
}

#[test]
fn a_statement_that_cannot_be_prepared_keeps_the_code_of_sqlite() {
    let db = Connection::open_in_memory().unwrap();
    let error = db.prepare("SELECT missing").unwrap_err();
    assert_eq!(
        HistoryError::from(error),
        HistoryError::Db {
            code: rusqlite::ffi::SQLITE_ERROR
        }
    );
}

#[test]
fn pages_read_their_index_in_order() {
    let bed = bed();
    let session = bed.session();
    let opened = opened(&session);
    let reader = lock(&opened.reader);
    for (section, index) in [
        (Section::All, "idx_items_last_used"),
        (Section::Pinned, "idx_items_pinned"),
        (Section::Screenshots, "idx_items_kind"),
        (Section::Links, "idx_items_kind"),
        (Section::Code, "idx_items_kind"),
        (Section::User(SectionId(1)), "idx_items_section"),
    ] {
        let plan: Vec<String> = reader
            .prepare(&format!(
                "EXPLAIN QUERY PLAN {}",
                query::rows_sql(section, false)
            ))
            .unwrap()
            .raw_query()
            .mapped(|row| row.get(3))
            .map(Result::unwrap)
            .collect();
        assert_eq!(plan.len(), 1, "{section:?} {plan:?}");
        assert!(plan[0].contains(index), "{section:?} {plan:?}");
    }
}

#[test]
fn unread_pictures_are_read_from_their_index() {
    let bed = bed();
    let session = bed.session();
    let reader = lock(&opened(&session).reader);
    let plan: Vec<String> = reader
        .prepare(&format!("EXPLAIN QUERY PLAN {}", query::UNREAD))
        .unwrap()
        .query_map([1], |row| row.get(3))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(plan.len(), 1, "{plan:?}");
    assert!(plan[0].contains("idx_items_unread"), "{plan:?}");
}

#[test]
fn connections_are_set_up() {
    const IN_MEMORY: i64 = 2;
    let bed = bed();
    let session = bed.session();
    let opened = opened(&session);
    let value = |connection: &Mutex<Connection>, name: &str| -> i64 {
        lock(connection)
            .pragma_query_value(None, name, |row| row.get(0))
            .unwrap()
    };
    for (name, expected) in [
        ("synchronous", 1),
        ("foreign_keys", 1),
        ("secure_delete", 1),
        ("busy_timeout", 2_000),
        ("cache_size", -2_000),
        ("temp_store", IN_MEMORY),
    ] {
        assert_eq!(value(&opened.writer, name), expected, "{name}");
    }
    assert_eq!(value(&opened.reader, "temp_store"), IN_MEMORY);
    assert_eq!(value(&opened.reader, "busy_timeout"), 2_000);
    assert_eq!(value(&opened.reader, "cache_size"), -2_000);
    assert!(lock(&opened.reader).is_readonly("main").unwrap());
}

#[test]
fn a_full_database_is_full_for_text_and_low_disk_for_images() {
    let bed = bed();
    let kept = inserted(bed.store.record(text("kept")));
    {
        let session = bed.session();
        let opened = opened(&session);
        let writer = lock(&opened.writer);
        writer.execute_batch("PRAGMA max_page_count = 1;").unwrap();
    }
    let long = "word ".repeat(20_000);
    assert_eq!(bed.store.record(text(&long)), Err(HistoryError::Full));
    let mut image = picture(1);
    image.item.title = Some(long);
    assert_eq!(
        bed.store.record(image),
        Ok(Recorded::ImageSkipped(ImageSkip::LowDisk))
    );
    for dir in [&bed.store.paths.images, &bed.store.paths.thumbs] {
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 0);
    }
    assert_eq!(bed.store.counts().unwrap().total, 1);
    assert!(bed.store.content(kept).is_ok());
}

#[test]
fn a_healthy_history_stays_when_its_index_cannot_be_rebuilt_on_a_full_disk() {
    let bed = bed();
    for n in 0..200 {
        let words: Vec<String> = (0..200).map(|w| format!("w{}", n * 200 + w)).collect();
        inserted(bed.store.record(text(&words.join(" "))));
    }
    let image = inserted(bed.store.record(picture(1)));
    bed.store.set_pinned(image, true).unwrap();
    {
        let session = bed.session();
        let writer = lock(&opened(&session).writer);
        writer
            .execute_batch(
                "UPDATE items_fts_data SET block = x'ffffffffffffffff' WHERE id > 10;
                 VACUUM; PRAGMA max_page_count = 1;",
            )
            .unwrap();
    }
    let query = ItemQuery {
        section: Section::All,
        text: "w7".to_owned(),
        after: None,
        limit: 10,
    };
    assert_eq!(bed.store.page(&query), Err(HistoryError::Full));
    assert_eq!(bed.store.take_notice(), None);
    let counts = bed.store.counts().unwrap();
    assert_eq!((counts.total, counts.pinned), (201, 1));
    assert!(!counts.old_copy);
    assert!(bed.store.content(image).is_ok());
    {
        let session = bed.session();
        let writer = lock(&opened(&session).writer);
        writer
            .execute_batch("PRAGMA max_page_count = 1000000;")
            .unwrap();
    }
    assert!(bed.store.page(&query).unwrap().total > 0);
}
