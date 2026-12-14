use std::collections::BTreeMap;
use std::io::{Seek, SeekFrom, Write};
use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use glintshot_core::store::StoreNotice;
use rusqlite::types::Value;

use super::*;

const WORD: &str = "qzxvquasar";
const PIN_LIMIT: Duration = Duration::from_millis(50);

#[cfg(test)]
impl Bed {
    fn restart(&mut self, fs: TestFs) {
        self.store = HistoryStore::new(self.paths.clone(), Arc::new(fs), self.clock.clone());
    }

    fn total(&self) -> u64 {
        self.store.counts().unwrap().total
    }

    fn old_copy(&self) -> bool {
        self.store.counts().unwrap().old_copy
    }

    fn lose(&self, name: &str) {
        fs::remove_file(self.paths.images.join(format!("{name}.png"))).unwrap();
    }

    fn history_files(&self) -> BTreeSet<String> {
        let names = names(&self.paths.dir).into_iter();
        names.filter(|name| name.starts_with("history")).collect()
    }

    fn old_files(&self) -> Vec<String> {
        let mut names = names(&self.paths.dir);
        names.retain(|name| name.contains(".corrupt-"));
        names.sort();
        names
    }

    fn old_databases(&self) -> usize {
        let side_file = |name: &&String| name.ends_with("-wal") || name.ends_with("-shm");
        let names = self.old_files();
        names.iter().filter(|name| !side_file(name)).count()
    }

    fn hits(&self, word: &str) -> usize {
        self.history_files()
            .iter()
            .map(|name| fs::read(self.paths.dir.join(name)).unwrap())
            .map(|bytes| {
                let windows = bytes.windows(word.len());
                windows.filter(|part| *part == word.as_bytes()).count()
            })
            .sum()
    }

    fn assert_rows_have_their_files(&self, step: &str) {
        let db = self.db();
        for (column, dir) in [
            ("image_path", &self.paths.images),
            ("thumb_path", &self.paths.thumbs),
        ] {
            let stored: BTreeSet<String> = db
                .prepare(&format!(
                    "SELECT {column} FROM items WHERE {column} IS NOT NULL"
                ))
                .unwrap()
                .query_map([], |row| row.get::<_, String>(0))
                .unwrap()
                .map(|path| path.unwrap().rsplit('/').next().unwrap().to_owned())
                .collect();
            let files: BTreeSet<String> = names(dir).into_iter().collect();
            assert_eq!(files, stored, "{step} {column}");
        }
    }
}

#[cfg(test)]
fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(tree(&path));
        } else if !path.to_string_lossy().ends_with("-shm") {
            let bytes = fs::read(&path).unwrap();
            files.insert(path, bytes);
        }
    }
    files
}

#[cfg(test)]
fn overwrite_page(bed: &Bed, page: impl FnOnce(&Connection) -> i64) {
    let db = bed.db();
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
    let page = page(&db) as u64;
    let page_size: i64 = db
        .pragma_query_value(None, "page_size", |row| row.get(0))
        .unwrap();
    let mut file = fs::OpenOptions::new()
        .write(true)
        .open(&bed.paths.db)
        .unwrap();
    file.seek(SeekFrom::Start((page - 1) * page_size as u64))
        .unwrap();
    file.write_all(&vec![0xAA; page_size as usize]).unwrap();
    db.execute_batch("PRAGMA user_version = 1").unwrap();
}

#[cfg(test)]
fn damage_root(bed: &Bed, table: &str) {
    overwrite_page(bed, |db| {
        let sql = "SELECT rootpage FROM sqlite_schema WHERE name = ?1";
        db.query_row(sql, [table], |row| row.get(0)).unwrap()
    });
}

#[cfg(test)]
fn damage_freelist(bed: &Bed) {
    bed.db()
        .execute_batch(
            "CREATE TABLE filler (x); INSERT INTO filler VALUES (zeroblob(100000));
             DROP TABLE filler;",
        )
        .unwrap();
    overwrite_page(bed, |_| {
        let header = fs::read(&bed.paths.db).unwrap();
        let first_free = u32::from_be_bytes(header[32..36].try_into().unwrap());
        assert!(first_free > 0);
        i64::from(first_free)
    });
}

#[cfg(test)]
fn damage_items(bed: &Bed) {
    damage_root(bed, "items");
}

#[cfg(test)]
fn damage_index(bed: &Bed) {
    let changed = bed
        .db()
        .execute(
            "UPDATE items_fts_data SET block = x'ffffffffffffffff' WHERE id > 10",
            [],
        )
        .unwrap();
    assert!(changed > 0);
}

#[derive(Clone, Copy, Debug)]
enum Fault {
    File(&'static str, &'static str),
    Sql(&'static str, &'static str),
}

#[test]
fn fault_each_step() {
    let abort = "BEGIN SELECT RAISE(ABORT, 'refused'); END;";
    let insert = format!("CREATE TRIGGER refuse BEFORE INSERT ON items {abort}");
    let index = format!("CREATE TRIGGER refuse BEFORE INSERT ON items_fts_docsize {abort}");
    let commit = "CREATE TABLE parent (id INTEGER PRIMARY KEY);
        CREATE TABLE child (id INTEGER REFERENCES parent DEFERRABLE INITIALLY DEFERRED);
        CREATE TRIGGER refuse AFTER INSERT ON items BEGIN INSERT INTO child VALUES (1); END;";
    let refusals = [
        ("insert", insert),
        ("index", index),
        ("commit", commit.to_owned()),
    ];
    let mut faults = vec![
        Fault::File("write_new", "images"),
        Fault::File("write_new", "thumbs"),
        Fault::File("rename", "images"),
        Fault::File("rename", "thumbs"),
        Fault::File("remove_file", "images"),
        Fault::File("remove_file", "thumbs"),
    ];
    faults.extend(["insert", "index", "commit"].map(|step| Fault::Sql(step, "remove_file")));

    for fault in faults {
        let dead = AtomicBool::new(false);
        let (Fault::File(op, folder) | Fault::Sql(folder, op)) = fault;
        let by_sql = matches!(fault, Fault::Sql(..));
        let mut bed = bed_on(TestFs::gated(move |at, path| {
            let parent = path.parent().unwrap();
            let in_items = parent.ends_with("images") || parent.ends_with("thumbs");
            let hit = at == op && in_items && (by_sql || parent.ends_with(folder));
            if hit {
                dead.store(true, Ordering::Relaxed);
            }
            if in_items && dead.load(Ordering::Relaxed) {
                return Err(FsError::PermissionDenied);
            }
            Ok(())
        }));
        bed.store.counts().unwrap();
        let pinned = bed.add_row("pinned", 1, true, Some(10));
        let note = bed.add_row("note", 1, false, None);
        let evicted = bed.add_row("evicted", 2, false, Some(IMAGE_BUDGET_BYTES - 10));
        for (_, sql) in refusals
            .iter()
            .filter(|(step, _)| by_sql && *step == folder)
        {
            bed.db().execute_batch(sql).unwrap();
        }

        let recorded = bed.store.record(picture(1, 8, 8));
        let committed = op == "remove_file" && !by_sql;
        assert_eq!(recorded.is_ok(), committed, "{fault:?} {recorded:?}");
        if by_sql {
            bed.db().execute_batch("DROP TRIGGER refuse").unwrap();
        }
        bed.restart(TestFs::default());
        assert_eq!(bed.total(), 3, "{fault:?}");
        bed.assert_rows_have_their_files(&format!("{fault:?}"));
        for id in [pinned, note] {
            assert!(bed.store.content(id).is_ok(), "{fault:?}");
        }
        assert_eq!(bed.store.content(evicted).is_ok(), !committed, "{fault:?}");
        assert_eq!(bed.store.take_notice(), None, "{fault:?}");
    }
}

#[test]
fn sweep_orphan_file() {
    let mut bed = opened_bed();
    bed.add_row("kept", 1, false, Some(1));
    for dir in [&bed.paths.images, &bed.paths.thumbs] {
        for orphan in ["gone.png", "kept.png.12-3.tmp"] {
            fs::write(dir.join(orphan), b"orphan").unwrap();
        }
    }
    bed.restart(TestFs::default());
    assert_eq!(bed.total(), 1);
    assert_eq!(names(&bed.paths.images), ["kept.png"]);
    assert_eq!(names(&bed.paths.thumbs), ["kept.png"]);
}

#[test]
fn sweep_lost_file() {
    let mut bed = opened_bed();
    let kept = bed.add_row("kept", 1, false, Some(1));
    bed.add_row("lost", 2, false, Some(1));
    bed.add_row("lost and pinned", 3, true, Some(1));
    bed.lose("lost");
    bed.lose("lost and pinned");
    bed.restart(TestFs::default());
    assert_eq!(bed.ids(Section::All, ""), [kept]);
    assert_eq!(names(&bed.paths.thumbs), ["kept.png"]);
}

#[test]
fn sweep_drops_no_row_without_proof_that_its_image_is_gone() {
    let denied = |refused: &'static str| {
        TestFs::gated(move |op, path| {
            let images = path.ancestors().any(|dir| dir.ends_with("images"));
            if op == refused && images {
                return Err(FsError::PermissionDenied);
            }
            Ok(())
        })
    };
    for (case, fs, lost) in [
        (
            "more files than the listing",
            TestFs::default().listing_at_most(2),
            false,
        ),
        ("listing fails", denied("list_files"), true),
        ("stamp fails", denied("stamp"), true),
    ] {
        let mut bed = opened_bed();
        for n in 0..5 {
            bed.add_row(&format!("row{n}"), n, false, Some(1));
        }
        if lost {
            bed.lose("row0");
        }
        bed.restart(fs);
        let (total, trace) = capture_trace(|| bed.total());
        assert_eq!(total, 5, "{case}");
        assert_eq!(bed.files(), (5 - usize::from(lost), 5), "{case}");
        let warned = trace.text.contains("WARN") && trace.text.contains("history_sweep");
        assert_eq!(warned, case == "listing fails", "{case} {}", trace.text);
    }
}

#[test]
fn corrupt_file() {
    let mut bed = bed();
    fs::create_dir_all(&bed.paths.images).unwrap();
    fs::write(bed.paths.images.join("of-the-old-file.png"), b"x").unwrap();
    let garbage = b"not a database ".repeat(1_000);
    for name in ["history.db", "history.db-wal", "history.db-shm"] {
        fs::write(bed.paths.dir.join(name), &garbage).unwrap();
    }
    let id = bed.insert(text("after the reset"));
    assert_eq!(bed.ids(Section::All, "reset"), [id]);
    assert_eq!(bed.files(), (0, 0));
    let moved = format!("history.db.corrupt-{}", NOW + 1);
    let expected = ["", "-shm", "-wal"].map(|end| format!("{moved}{end}"));
    assert_eq!(bed.old_files(), expected);
    assert_eq!(fs::read(bed.paths.dir.join(&moved)).unwrap(), garbage);
    assert!(bed.old_copy());
    assert_eq!(bed.store.take_notice(), Some(StoreNotice::Reset));
    assert_eq!(bed.store.take_notice(), None);

    bed.restart(TestFs::default());
    assert!(bed.old_copy());
    assert_eq!(bed.total(), 1);
    assert_eq!(bed.store.take_notice(), None);
}

#[test]
fn a_second_damaged_file_does_not_replace_the_first() {
    let mut bed = bed();
    fs::create_dir_all(&bed.paths.dir).unwrap();
    for content in ["first", "second"] {
        fs::write(&bed.paths.db, content.repeat(1_000)).unwrap();
        for side in ["history.db-wal", "history.db-shm"] {
            fs::write(bed.paths.dir.join(side), content).unwrap();
        }
        bed.restart(TestFs::default());
        assert_eq!(bed.total(), 0);
        bed.restart(TestFs::default());
    }
    let dir = &bed.paths.dir;
    let first = fs::read(dir.join(format!("history.db.corrupt-{NOW}"))).unwrap();
    assert!(first.starts_with(b"first"));
    assert_eq!(bed.old_files().len(), 6);
}

#[test]
fn corrupt_during_op() {
    type Op = fn(&Bed) -> Result<u64, HistoryError>;
    let ops: [(&str, Op); 5] = [
        ("page", |bed| {
            let page = bed.store.page(&query(Section::All, "", None, 10))?;
            Ok(page.total)
        }),
        ("text", |bed| {
            bed.store.record(text("new"))?;
            Ok(bed.total() - 1)
        }),
        ("image", |bed| {
            bed.store.record(picture(9, 8, 8))?;
            bed.assert_rows_have_their_files("image");
            Ok(bed.total() - 1)
        }),
        ("clean", |bed| bed.store.clean(None).map(u64::from)),
        ("clear", |bed| {
            bed.store.clear(false)?;
            assert_eq!(bed.old_files(), [""; 0]);
            Ok(bed.total())
        }),
    ];
    for (name, op) in ops {
        let bed = bed();
        bed.insert(text("old"));
        bed.insert(picture(1, 8, 8));
        damage_items(&bed);
        assert_eq!(op(&bed), Ok(0), "{name}");
        assert_eq!(bed.old_copy(), name != "clear", "{name}");
        assert_eq!(bed.store.take_notice(), Some(StoreNotice::Reset), "{name}");
        assert_eq!(bed.store.take_notice(), None, "{name}");
    }
}

#[test]
fn index_only_damage() {
    type Op = fn(&Bed);
    let ops: [(&str, Op); 4] = [
        ("search", |_| {}),
        ("restart", |bed| {
            let again = HistoryStore::new(
                bed.paths.clone(),
                Arc::new(TestFs::default()),
                bed.clock.clone(),
            );
            assert_eq!(again.counts().unwrap().total, 4);
            assert_eq!(again.take_notice(), None);
        }),
        ("first clean", |bed| {
            assert_eq!(bed.store.clean(None), Ok(0));
        }),
        ("scrub", |bed| assert_eq!(bed.store.scrub(), Ok(true))),
    ];
    for (name, op) in ops {
        let bed = bed();
        let city = bed.insert(text("ISPARTA gülü"));
        let listed = bed.insert(files(&["/tmp/Isparta.txt"]));
        let mut image = picture(1, 8, 8);
        image.source = app("Isparta Viewer");
        let image = bed.insert(image);
        let card = bed.insert(text(CARD));
        bed.store.set_pinned(city, true).unwrap();
        damage_index(&bed);

        op(&bed);
        if name != "search" {
            let healthy: i64 = bed
                .db()
                .query_row("SELECT count(*) FROM items_fts('isparta')", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(healthy, 3, "{name}");
        }
        assert_eq!(
            bed.ids(Section::All, "ısparta"),
            [image, listed, city],
            "{name}"
        );
        assert_eq!(bed.ids(Section::Pinned, ""), [city], "{name}");
        assert_eq!(bed.page(Section::All, "today").total, 0, "{name}");
        assert_eq!(bed.indexed_rows(), 3, "{name}");
        assert!(bed.store.content(card).is_ok(), "{name}");
        assert_eq!(bed.store.take_notice(), None, "{name}");
        assert!(!bed.old_copy(), "{name}");
        assert_eq!(bed.store.delete(city), Ok(()), "{name}");
        assert_eq!(bed.indexed_rows(), 2, "{name}");
    }
}

const LIVE_FILES: [&str; 3] = ["history.db", "history.db-shm", "history.db-wal"];

#[cfg(test)]
impl Bed {
    fn dump(&self) -> Vec<Vec<Value>> {
        let db = self.db();
        let mut rows = Vec::new();
        for table in ["sections", "items"] {
            let mut select = db
                .prepare(&format!("SELECT * FROM {table} ORDER BY id"))
                .unwrap();
            let columns = select.column_count();
            let found = select
                .query_map([], |row| (0..columns).map(|at| row.get(at)).collect())
                .unwrap();
            rows.extend(found.map(Result::unwrap));
        }
        rows
    }

    fn fill_for_salvage(&self, texts: u32) -> ItemId {
        for n in 0..texts {
            self.insert(text(&format!("note {n}")));
        }
        self.insert(text(CARD));
        let image = self.insert(picture(1, 8, 8));
        self.store.set_pinned(image, true).unwrap();
        self.db()
            .execute_batch(
                "INSERT INTO sections (name, created_at) VALUES ('work', 5);
                 UPDATE items SET section_id = 1, html = 'h', rtf = x'00ff' WHERE id = 1;",
            )
            .unwrap();
        let deleted = self.insert(text("deleted"));
        self.store.delete(deleted).unwrap();
        deleted
    }

    fn assert_salvaged(&self, before: &[Vec<Value>], case: &str) {
        assert!(self.dump() == before, "{case}");
        self.assert_rows_have_their_files(case);
        assert_eq!(self.files(), (1, 1), "{case}");
        assert_eq!(self.ids(Section::All, "note 0").len(), 1, "{case}");
        assert_eq!(self.page(Section::All, "today").total, 0, "{case}");
        let sections_and_card = 2;
        assert_eq!(
            self.indexed_rows(),
            before.len() as i64 - sections_and_card,
            "{case}"
        );
        assert_eq!(self.store.take_notice(), None, "{case}");
        assert!(!self.old_copy(), "{case}");
        let files: Vec<String> = self.history_files().into_iter().collect();
        assert_eq!(files, LIVE_FILES, "{case}");
        assert_eq!(mode(&self.paths.db), 0o600, "{case}");
    }

    fn assert_salvaged_after_open(&self, before: &[Vec<Value>], case: &str) {
        assert_eq!(self.total(), before.len() as u64 - 1, "{case}");
        self.assert_salvaged(before, case);
    }

    fn assert_set_aside(&self, case: &str) {
        let files = self.history_files();
        let side_file = |name: &str| name.ends_with("-wal") || name.ends_with("-shm");
        let main_files: Vec<&String> = files.iter().filter(|name| !side_file(name)).collect();
        let aside = format!("history.db.corrupt-{}", self.clock.unix_ms());
        assert_eq!(main_files, ["history.db", &aside], "{case}");
        assert!(self.old_copy(), "{case}");
        let notice = self.store.take_notice();
        assert_eq!(notice, Some(StoreNotice::Reset), "{case}");
        assert_eq!(self.store.take_notice(), None, "{case}");
    }
}

#[test]
fn index_page_damage() {
    type Damage = fn(&Bed);
    let damages: [(&str, Damage); 4] = [
        ("data", |bed| damage_root(bed, "items_fts_data")),
        ("idx", |bed| damage_root(bed, "items_fts_idx")),
        ("config", |bed| damage_root(bed, "items_fts_config")),
        ("freelist", damage_freelist),
    ];
    for (name, damage) in damages {
        for found_at in ["op", "open"] {
            let case = format!("{name} {found_at}");
            let mut bed = bed();
            let deleted = bed.fill_for_salvage(299);
            let before = bed.dump();
            assert_eq!(before.len(), 1 + 301);
            damage(&bed);
            if found_at == "open" {
                bed.restart(TestFs::default());
            }
            assert_eq!(bed.store.clean(None), Ok(0), "{case}");
            bed.assert_salvaged(&before, &case);
            assert_eq!(bed.store.scrub(), Ok(true), "{case}");
            assert!(bed.insert(text("after")) > deleted, "{case}");
        }
    }
}

#[cfg(test)]
impl Bed {
    fn stored_bytes(&self) -> Vec<Vec<Value>> {
        self.db()
            .prepare("SELECT id, CAST(text AS BLOB), CAST(ocr_text AS BLOB) FROM items ORDER BY id")
            .unwrap()
            .query_map([], |row| (0..3).map(|at| row.get(at)).collect())
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }
}

#[test]
fn index_fill_bad_text_byte() {
    type Damage = fn(&Bed);
    let damages: [(&str, Damage); 2] = [
        ("rebuild", damage_index),
        ("salvage", |bed| damage_root(bed, "items_fts_data")),
    ];
    for (name, damage) in damages {
        for found_at in ["op", "open"] {
            let case = format!("{name} {found_at}");
            let mut bed = bed();
            let ids: Vec<ItemId> = (0..22)
                .map(|n| bed.insert(text(&format!("note {n}"))))
                .collect();
            for (column, id, bytes) in [
                ("text", ids[3], b"kestrel\xff".as_slice()),
                ("ocr_text", ids[7], b"lantern\xff".as_slice()),
            ] {
                let sql = format!("UPDATE items SET {column} = CAST(?1 AS TEXT) WHERE id = ?2");
                assert_eq!(bed.db().execute(&sql, params![bytes, id.0]), Ok(1));
            }
            let before = bed.stored_bytes();
            damage(&bed);
            if found_at == "open" {
                bed.restart(TestFs::default());
            }

            assert_eq!(bed.store.clean(None), Ok(0), "{case}");
            assert_eq!(bed.stored_bytes(), before, "{case}");
            bed.insert(text("after"));
            for run in ["same run", "next run"] {
                let case = format!("{case} {run}");
                assert_eq!(bed.total(), 23, "{case}");
                assert_eq!(bed.ids(Section::All, "kestrel"), [ids[3]], "{case}");
                assert_eq!(bed.ids(Section::All, "lantern"), [ids[7]], "{case}");
                assert_eq!(bed.store.take_notice(), None, "{case}");
                assert!(!bed.old_copy(), "{case}");
                let files: Vec<String> = bed.history_files().into_iter().collect();
                assert_eq!(files, LIVE_FILES, "{case}");
                bed.restart(TestFs::default());
            }
            assert_eq!(bed.store.clear(false), Ok(()), "{case}");
            assert_eq!(bed.total(), 0, "{case}");
        }
    }
}

#[cfg(test)]
fn refusing(op: &'static str, name: &'static str, error: FsError) -> (TestFs, Arc<AtomicBool>) {
    let refused = Arc::new(AtomicBool::new(true));
    let on = Arc::clone(&refused);
    let fs = TestFs::gated(move |at, path| {
        if at == op && path.ends_with(name) && on.load(Ordering::Relaxed) {
            return Err(error);
        }
        Ok(())
    });
    (fs, refused)
}

#[test]
fn salvage_no_room() {
    for step in ["write_new", "rename"] {
        for found_at in ["op", "open"] {
            let case = format!("{step} {found_at}");
            let (fs, full) = refusing(step, "history.db.salvage-part", FsError::NoSpace);
            let mut bed = bed();
            bed.restart(fs);
            bed.fill_for_salvage(5);
            let before = bed.dump();
            damage_root(&bed, "items_fts_data");
            if found_at == "open" {
                let (fs, again) = refusing(step, "history.db.salvage-part", FsError::NoSpace);
                bed.restart(fs);
                full.store(false, Ordering::Relaxed);
                assert_eq!(bed.store.counts(), Err(HistoryError::Full), "{case}");
                assert_no_room_changed_nothing(&bed, &before, &case);
                again.store(false, Ordering::Relaxed);
            } else {
                assert_eq!(bed.store.clean(None), Err(HistoryError::Full), "{case}");
                assert_no_room_changed_nothing(&bed, &before, &case);
                assert_eq!(bed.total(), 7, "{case}");
                full.store(false, Ordering::Relaxed);
            }
            assert_eq!(bed.store.clean(None), Ok(0), "{case}");
            bed.assert_salvaged(&before, &case);
        }
    }
}

#[cfg(test)]
fn assert_no_room_changed_nothing(bed: &Bed, before: &[Vec<Value>], case: &str) {
    assert!(bed.dump() == before, "{case}");
    assert_eq!(bed.files(), (1, 1), "{case}");
    assert_eq!(bed.store.take_notice(), None, "{case}");
    let extra = bed.history_files();
    let extra = extra.iter().find(|name| !LIVE_FILES.contains(&&***name));
    assert_eq!(extra, None, "{case}");
}

#[test]
fn salvage_left_over_part_is_removed() {
    for damaged in [false, true] {
        let mut bed = bed();
        bed.fill_for_salvage(5);
        let before = bed.dump();
        if damaged {
            damage_root(&bed, "items_fts_data");
        }
        bed.restart(TestFs::default());
        for end in ["", "-journal"] {
            let part = format!("history.db.salvage-part{end}");
            fs::write(bed.paths.dir.join(part), b"half a copy").unwrap();
        }
        bed.assert_salvaged_after_open(&before, &format!("damaged {damaged}"));
    }
}

#[test]
fn salvage_left_over_ready_file_replaces_the_damaged_one() {
    for old_wal in [false, true] {
        let mut bed = bed();
        bed.fill_for_salvage(5);
        let before = bed.dump();
        bed.store.scrub().unwrap();
        let ready = fs::read(&bed.paths.db).unwrap();
        damage_items(&bed);
        bed.db()
            .execute_batch("CREATE TABLE only_in_the_old_file (x)")
            .unwrap();
        let sides = ["history.db-wal", "history.db-shm"].map(|name| bed.paths.dir.join(name));
        let kept = sides.clone().map(|side| fs::read(side).unwrap());
        assert!(!kept[0].is_empty());
        bed.restart(TestFs::default());
        for (side, bytes) in sides.iter().zip(kept).filter(|_| old_wal) {
            fs::write(side, bytes).unwrap();
        }
        let path = bed.paths.dir.join("history.db.salvage");
        fs::write(&path, ready).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();

        let case = format!("old wal {old_wal}");
        bed.assert_salvaged_after_open(&before, &case);
        let from_old = "SELECT count(*) FROM sqlite_schema WHERE name = 'only_in_the_old_file'";
        let from_old: i64 = bed.db().query_row(from_old, [], |row| row.get(0)).unwrap();
        assert_eq!(from_old, 0, "{case}");
    }
}

#[test]
fn salvage_that_cannot_replace_the_file_never_opens_the_damaged_one() {
    let (fs, refused) = refusing("rename", "history.db.salvage", FsError::PermissionDenied);
    let bed = bed_on(fs);
    bed.fill_for_salvage(5);
    let before = bed.dump();
    damage_root(&bed, "items_fts_data");
    assert_eq!(bed.store.clean(None), Err(HistoryError::Open));
    assert_eq!(bed.store.record(text("new")), Err(HistoryError::Open));
    refused.store(false, Ordering::Relaxed);
    bed.assert_salvaged_after_open(&before, "swap");
}

#[cfg(test)]
fn make_twins(bed: &Bed) {
    let [one, two] = ["twin-hash-a", "twin-hash-b"];
    for name in [one, two] {
        bed.add_row(name, 1, false, None);
    }
    overwrite_bytes(bed, two.as_bytes(), one.as_bytes());
}

#[cfg(test)]
fn overwrite_bytes(bed: &Bed, from: &[u8], to: &[u8]) {
    let db = bed.db();
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
    let mut bytes = fs::read(&bed.paths.db).unwrap();
    for at in 0..bytes.len() - from.len() {
        if bytes[at..].starts_with(from) {
            bytes[at..at + to.len()].copy_from_slice(to);
        }
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .open(&bed.paths.db)
        .unwrap();
    file.write_all(&bytes).unwrap();
    db.execute_batch("PRAGMA user_version = 1").unwrap();
}

#[test]
fn salvage_copy_damaged() {
    type Damage = fn(&Bed);
    let damages: [(&str, Damage); 2] = [
        ("unreadable", |bed| damage_root(bed, "sqlite_sequence")),
        ("same hash twice", make_twins),
    ];
    for (name, damage) in damages {
        let bed = bed();
        bed.fill_for_salvage(5);
        damage(&bed);
        damage_root(&bed, "items_fts_data");
        assert_eq!(bed.store.clean(None), Ok(0), "{name}");
        bed.assert_set_aside(name);
        assert_eq!(bed.total(), 0, "{name}");
    }
}

#[test]
fn damage_that_a_new_index_does_not_cure_is_set_aside() {
    type Op = fn(&Bed) -> u64;
    let ops: [(&str, Op); 2] = [
        ("record", |bed| {
            let recorded = bed.store.record(text("after"));
            assert!(
                matches!(recorded, Ok(Recorded::Inserted(_))),
                "{recorded:?}"
            );
            1
        }),
        ("clean", |bed| {
            assert_eq!(bed.store.clean(None), Ok(0));
            0
        }),
    ];
    for (name, op) in ops {
        let mut bed = bed();
        bed.fill_for_salvage(5);
        damage_root(&bed, "sqlite_sequence");
        let rows = op(&bed);
        bed.assert_set_aside(name);
        bed.restart(TestFs::default());
        assert_eq!(bed.total(), rows, "{name}");
        assert_eq!(bed.store.take_notice(), None, "{name}");
    }
}

#[test]
fn clear_reports_a_salvage_file_that_cannot_be_deleted() {
    let (fs, stuck) = refusing(
        "remove_file",
        "history.db.salvage-part",
        FsError::PermissionDenied,
    );
    let bed = bed_on(fs);
    fs::create_dir_all(&bed.paths.dir).unwrap();
    fs::write(bed.paths.dir.join("history.db.salvage-part"), WORD).unwrap();
    bed.insert(text("kept"));
    let denied = HistoryError::Fs(FsError::PermissionDenied);
    assert_eq!(bed.store.clear(false), Err(denied));
    stuck.store(false, Ordering::Relaxed);
    assert_eq!(bed.store.clear(false), Ok(()));
    assert_eq!(bed.hits(WORD), 0);
}

#[cfg(test)]
fn newer_bed(fs: TestFs) -> Bed {
    let bed = bed_on(fs);
    for dir in [&bed.paths.images, &bed.paths.thumbs] {
        fs::create_dir_all(dir).unwrap();
        for n in 0..10 {
            fs::write(dir.join(format!("{n}.png")), b"of the newer version").unwrap();
        }
    }
    bed.db()
        .execute_batch(
            "PRAGMA journal_mode = WAL; CREATE TABLE future (x); PRAGMA user_version = 2;",
        )
        .unwrap();
    bed
}

#[test]
fn newer_untouched() {
    let mut bed = newer_bed(TestFs::default());
    let before = tree(&bed.paths.dir);
    let newer = HistoryError::Newer;
    assert_eq!(bed.store.record(text("a")), Err(newer));
    assert_eq!(bed.store.record(picture(1, 8, 8)), Err(newer));
    assert_eq!(bed.store.clean(Some(1)), Err(newer));
    assert_eq!(bed.store.delete(ItemId(1)), Err(newer));
    assert_eq!(bed.store.scrub(), Err(newer));
    assert_eq!(bed.store.clear(true), Err(newer));
    let page = bed.store.page(&query(Section::All, "", None, 1));
    assert_eq!(page, Err(newer));
    let counts = Counts {
        total: 0,
        pinned: 0,
        old_copy: true,
    };
    assert_eq!(bed.store.counts(), Ok(counts));
    assert_eq!(bed.store.take_notice(), Some(StoreNotice::Newer));
    assert_eq!(bed.store.take_notice(), None);
    bed.restart(TestFs::default());
    let mut after = tree(&bed.paths.dir);
    after.retain(|path, bytes| before.contains_key(path) || !bytes.is_empty());
    assert_eq!(after, before);
}

#[test]
fn newer_clear() {
    let bed = newer_bed(TestFs::default().listing_at_most(3));
    fs::write(bed.paths.dir.join("history.db.corrupt-1"), b"older").unwrap();
    assert_eq!(bed.store.clear(false), Ok(()));
    assert_eq!(bed.files(), (0, 0));
    assert_eq!(bed.old_files(), [""; 0]);
    assert!(!bed.old_copy());
    let id = bed.insert(picture(1, 8, 8));
    assert_eq!(bed.ids(Section::All, ""), [id]);
}

#[test]
fn clear_of_a_newer_file_ends_when_a_file_cannot_be_deleted() {
    let bed = newer_bed(TestFs::gated(|op, path| {
        if op == "remove_file" && path.ends_with("images/7.png") {
            return Err(FsError::PermissionDenied);
        }
        Ok(())
    }));
    let denied = HistoryError::Fs(FsError::PermissionDenied);
    assert_eq!(bed.store.clear(false), Err(denied));
    assert_eq!(names(&bed.paths.images), ["7.png"]);
}

#[test]
fn scrub_removes_words() {
    type Removal = fn(&Bed, ItemId);
    let removals: [(&str, Removal); 4] = [
        ("delete", |bed, id| bed.store.delete(id).unwrap()),
        ("clean", |bed, _| {
            bed.clock.advance(2 * DAY_MS);
            assert_eq!(bed.store.clean(Some(1)), Ok(2));
        }),
        ("evict", |bed, _| {
            fill(bed, false);
            bed.db()
                .execute(
                    "UPDATE items SET last_used_at = last_used_at + ?1",
                    [NOW as i64],
                )
                .unwrap();
            bed.db()
                .execute(
                    "UPDATE items SET last_used_at = 0 WHERE preview LIKE ?1",
                    [WORD],
                )
                .unwrap();
            bed.insert(text("one more"));
        }),
        ("found sensitive", |bed, id| {
            let mut copied = text(WORD);
            copied.sensitive = detect(CARD);
            assert_eq!(bed.store.record(copied), Ok(Recorded::Bumped(id)));
            bed.db()
                .execute("UPDATE items SET text = NULL, preview = NULL", [])
                .unwrap();
        }),
    ];
    for (name, remove) in removals {
        for one_segment in [false, true] {
            let bed = bed();
            bed.insert(text("other words"));
            let id = bed.insert(text(WORD));
            if one_segment {
                assert_eq!(bed.store.scrub(), Ok(true));
            }
            assert!(bed.hits(WORD) > 0, "{name} {one_segment}");
            remove(&bed, id);
            assert_eq!(bed.store.scrub(), Ok(true), "{name} {one_segment}");
            assert_eq!(bed.hits(WORD), 0, "{name} {one_segment}");
        }
    }
}

#[test]
fn an_open_scrubs_what_the_last_run_left() {
    let mut bed = bed();
    let id = bed.insert(text(WORD));
    bed.store.delete(id).unwrap();
    assert!(bed.hits(WORD) > 0);
    bed.restart(TestFs::default());
    assert_eq!(bed.total(), 0);
    assert_eq!(bed.hits(WORD), 0);
}

#[test]
fn scrub_reader_busy() {
    let bed = bed();
    let id = bed.insert(text(WORD));
    let other = bed.db();
    other.execute_batch("BEGIN").unwrap();
    let seen: i64 = other
        .query_row("SELECT count(*) FROM items", [], |row| row.get(0))
        .unwrap();
    assert_eq!(seen, 1);
    bed.store.delete(id).unwrap();
    let started = Instant::now();
    assert_eq!(bed.store.scrub(), Ok(false));
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "waits for no reader"
    );
    other.execute_batch("COMMIT").unwrap();
    assert_eq!(bed.store.scrub(), Ok(true));
    assert_eq!(bed.hits(WORD), 0);
}

#[cfg(test)]
fn pin_waits(bed: &Bed, work: impl FnOnce()) -> Vec<Duration> {
    let id = bed.insert(text("pinned meanwhile"));
    let start = Barrier::new(2);
    let finished = AtomicBool::new(false);
    let mut waits = std::thread::scope(|scope| {
        let pins = scope.spawn(|| {
            let mut waits = Vec::new();
            start.wait();
            while !finished.load(Ordering::Acquire) {
                let asked = Instant::now();
                bed.store.set_pinned(id, waits.len() % 2 == 0).unwrap();
                waits.push(asked.elapsed());
                std::thread::sleep(Duration::from_millis(1));
            }
            waits
        });
        start.wait();
        work();
        finished.store(true, Ordering::Release);
        pins.join().unwrap()
    });
    waits.sort();
    waits
}

#[test]
fn scrub_releases_lock() {
    let bed = opened_bed();
    {
        let mut db = bed.db();
        let tx = db.transaction().unwrap();
        for n in 0..5_000_u64 {
            let id = add_row(&tx, &bed.paths, &n.to_string(), n, false, None);
            let words: Vec<String> = (0..320)
                .map(|w| format!("w{:x}", (n * 320 + w).wrapping_mul(2_654_435_761) % 90_000))
                .collect();
            tx.prepare_cached("INSERT INTO items_fts (rowid, search_text) VALUES (?1, ?2)")
                .unwrap()
                .execute(params![id.0, words.join(" ")])
                .unwrap();
            if n % 2 == 0 {
                tx.execute("DELETE FROM items WHERE id = ?1", [id.0])
                    .unwrap();
            }
        }
        tx.commit().unwrap();
    }
    let waits = pin_waits(&bed, || assert_eq!(bed.store.scrub(), Ok(true)));
    assert!(waits.len() >= 10, "{waits:?}");
    assert!(waits[waits.len() - 1] <= PIN_LIMIT, "{waits:?}");
}

#[test]
fn clean_of_long_texts_releases_lock() {
    let bed = opened_bed();
    {
        let mut db = bed.db();
        let tx = db.transaction().unwrap();
        for n in 0..80_u64 {
            let id = add_row(&tx, &bed.paths, &n.to_string(), n, false, None);
            tx.execute(
                "UPDATE items SET text = ?2, byte_size = ?3 WHERE id = ?1",
                params![id.0, "x".repeat(MB as usize), MB as i64],
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }
    let waits = pin_waits(&bed, || assert_eq!(bed.store.clean(Some(1)), Ok(80)));
    assert!(waits.len() >= 5, "{waits:?}");
    assert!(waits[waits.len() - 1] <= PIN_LIMIT, "{waits:?}");
}

#[test]
fn clear_all_modes() {
    for keep_pinned in [false, true] {
        let mut bed = bed();
        let before = bed.insert(text(&format!("{WORD} {}", "filler ".repeat(100_000))));
        bed.insert(picture(1, 8, 8));
        let pins = [bed.insert(text("İstanbul")), bed.insert(picture(2, 8, 8))];
        for id in pins {
            bed.store.set_pinned(id, true).unwrap();
        }
        let last = bed.insert(text(&format!("{WORD} last")));
        assert!(before < last);
        for end in ["", "-wal", "-shm"] {
            let old = bed.paths.dir.join(format!("history.db.corrupt-5{end}"));
            fs::write(old, WORD).unwrap();
        }
        bed.restart(TestFs::default());
        assert!(bed.old_copy());
        let size = fs::metadata(&bed.paths.db).unwrap().len();

        assert_eq!(bed.store.clear(keep_pinned), Ok(()));
        let kept = if keep_pinned { &pins[..] } else { &[] };
        let newest_first: Vec<ItemId> = kept.iter().rev().copied().collect();
        assert_eq!(bed.ids(Section::All, ""), newest_first);
        assert_eq!(bed.ids(Section::All, "istan"), kept[..kept.len() / 2]);
        assert_eq!(bed.files(), (kept.len() / 2, kept.len() / 2));
        bed.assert_rows_have_their_files("clear");
        assert_eq!(bed.old_files(), [""; 0]);
        assert!(!bed.old_copy());
        assert_eq!(bed.hits(WORD), 0);
        assert!(fs::metadata(&bed.paths.db).unwrap().len() < size / 2);
        assert!(bed.insert(text("after")) > last);
    }
}

#[test]
fn clear_that_keeps_pins_keeps_the_only_copy_of_a_damaged_file() {
    for damaged_at in ["clear", "open"] {
        let mut bed = bed();
        let pin = bed.insert(text("pinned"));
        bed.store.set_pinned(pin, true).unwrap();
        damage_items(&bed);
        if damaged_at == "open" {
            bed.restart(TestFs::default());
        }

        let cleared = bed.store.clear(true);
        assert_eq!(cleared, Err(HistoryError::Corrupt), "{damaged_at}");
        assert_eq!(bed.old_databases(), 1, "{damaged_at}");
        assert!(bed.old_copy(), "{damaged_at}");
        let notice = bed.store.take_notice();
        assert_eq!(notice, Some(StoreNotice::Reset), "{damaged_at}");

        assert_eq!(bed.store.clear(true), Ok(()), "{damaged_at}");
        assert_eq!(bed.old_files(), [""; 0], "{damaged_at}");
        assert!(!bed.old_copy(), "{damaged_at}");
    }
}

#[test]
fn clear_that_keeps_pins_repairs_a_damaged_index() {
    let damages: [fn(&Bed); 2] = [damage_index, |bed| damage_root(bed, "items_fts_data")];
    for (case, damage) in damages.into_iter().enumerate() {
        let bed = bed();
        let pin = bed.insert(text("pinned"));
        bed.store.set_pinned(pin, true).unwrap();
        bed.insert(text("other"));
        damage(&bed);
        assert_eq!(bed.store.clear(true), Ok(()), "{case}");
        assert_eq!(bed.ids(Section::All, ""), [pin], "{case}");
        assert_eq!(bed.ids(Section::All, "pinned"), [pin], "{case}");
        assert_eq!(bed.store.take_notice(), None, "{case}");
    }
}

#[test]
fn reads_do_not_wait_for_a_clear() {
    let (fs, at_stop, go) = stop_at("remove_file", "images");
    let bed = bed_on(fs);
    bed.insert(picture(1, 8, 8));
    let kept = bed.insert(text("kept"));
    bed.store.set_pinned(kept, true).unwrap();
    std::thread::scope(|scope| {
        let clear = scope.spawn(|| bed.store.clear(true));
        at_stop.recv_timeout(WAIT).unwrap();
        let (done, finished) = channel();
        let store = &bed.store;
        scope.spawn(move || done.send(store.content(kept).map(|_| ())).unwrap());
        let read = finished.recv_timeout(Duration::from_secs(2));
        go.send(()).unwrap();
        assert_eq!(read, Ok(Ok(())));
        assert_eq!(clear.join().unwrap(), Ok(()));
    });
}

#[test]
fn a_clear_waits_for_an_image_that_is_being_written() {
    let (fs, at_stop, go) = stop_at("write_new", "thumbs");
    let bed = bed_on(fs);
    bed.store.counts().unwrap();
    std::thread::scope(|scope| {
        let image = scope.spawn(|| bed.store.record(picture(1, 8, 8)));
        at_stop.recv_timeout(WAIT).unwrap();
        let (done, cleared) = channel();
        let store = &bed.store;
        scope.spawn(move || done.send(store.clear(false)).unwrap());
        let early = cleared.recv_timeout(Duration::from_millis(200));
        go.send(()).unwrap();
        assert!(early.is_err());
        assert!(matches!(image.join().unwrap(), Ok(Recorded::Inserted(_))));
        assert_eq!(cleared.recv_timeout(WAIT).unwrap(), Ok(()));
    });
    assert_eq!((bed.total(), bed.files()), (0, (0, 0)));
}

#[test]
fn clear_waits_on_image_write_that_finds_damage() {
    let (fs, at_stop, go) = stop_at("write_new", "images");
    let bed = bed_on(fs);
    let pin = bed.insert(text("pinned"));
    bed.store.set_pinned(pin, true).unwrap();
    std::thread::scope(|scope| {
        let image = scope.spawn(|| bed.store.record(picture(1, 8, 8)));
        at_stop.recv_timeout(WAIT).unwrap();
        damage_items(&bed);
        let (calling, called) = channel();
        let (done, cleared) = channel();
        let store = &bed.store;
        scope.spawn(move || {
            calling.send(()).unwrap();
            done.send(store.clear(true)).unwrap();
        });
        called.recv_timeout(WAIT).unwrap();
        let early = cleared.recv_timeout(Duration::from_millis(200));
        for _write_and_retry in 0..2 {
            go.send(()).unwrap();
        }
        assert!(early.is_err());
        assert!(matches!(image.join().unwrap(), Ok(Recorded::Inserted(_))));
        let cleared = cleared.recv_timeout(WAIT).unwrap();
        assert_eq!(cleared, Err(HistoryError::Corrupt));
    });
    assert_eq!(bed.old_databases(), 1);
    assert!(bed.old_copy());
    assert_eq!(bed.store.take_notice(), Some(StoreNotice::Reset));

    assert_eq!(bed.store.clear(true), Ok(()));
    assert_eq!(bed.old_files(), [""; 0]);
}

#[test]
fn clear_reports_a_file_that_cannot_be_deleted() {
    for stuck in ["images", "thumbs", "history"] {
        let bed = bed_on(TestFs::gated(move |op, path| {
            if op == "remove_file" && path.parent().unwrap().ends_with(stuck) {
                return Err(FsError::PermissionDenied);
            }
            Ok(())
        }));
        bed.insert(picture(1, 8, 8));
        fs::write(bed.paths.dir.join("history.db.corrupt-5"), b"old").unwrap();
        let denied = HistoryError::Fs(FsError::PermissionDenied);
        assert_eq!(bed.store.clear(false), Err(denied), "{stuck}");
        assert_eq!(bed.total(), 0, "{stuck}");
        assert_eq!(bed.old_copy(), stuck == "history", "{stuck}");
    }
}

#[test]
fn clear_reports_a_reader_that_keeps_the_words() {
    let bed = bed();
    bed.insert(text(WORD));
    let other = bed.db();
    other.execute_batch("BEGIN").unwrap();
    other
        .query_row("SELECT count(*) FROM items", [], |_| Ok(()))
        .unwrap();
    let busy = HistoryError::Db {
        code: rusqlite::ffi::SQLITE_BUSY,
    };
    assert_eq!(bed.store.clear(false), Err(busy));
    other.execute_batch("COMMIT").unwrap();
    assert_eq!(bed.store.clear(false), Ok(()));
    assert_eq!(bed.hits(WORD), 0);
}

#[test]
fn cannot_open() {
    let bed = bed();
    let parent = bed.paths.dir.parent().unwrap();
    let set = |mode| fs::set_permissions(parent, fs::Permissions::from_mode(mode)).unwrap();
    set(0o500);
    assert_eq!(bed.store.counts(), Err(HistoryError::Open));
    assert_eq!(bed.store.record(text("a")), Err(HistoryError::Open));
    set(0o700);
    bed.insert(text("a"));
    assert_eq!(bed.total(), 1);
    assert_eq!(bed.store.take_notice(), None);
}
