use glintshot_core::store::StoreNotice;
use rusqlite::types::Value;

use super::recovery::{damage_freelist, make_twins};
use super::*;

const VERSION_1: &str = include_str!("../../src/store/migrations/001_init.sql");
const SQL_ERROR: i32 = 1;

#[cfg(test)]
fn version_1_file(bed: &Bed) -> [ItemId; 4] {
    for dir in [&bed.paths.images, &bed.paths.thumbs] {
        fs::create_dir_all(dir).unwrap();
    }
    let db = bed.db();
    db.execute_batch(VERSION_1).unwrap();
    db.pragma_update(None, "user_version", 1).unwrap();
    let add = |name, used_at, pinned, bytes| add_row(&db, &bed.paths, name, used_at, pinned, bytes);
    let ids = [
        add("ısparta note", NOW + 3, true, None),
        add("picture", NOW + 1, true, Some(5)),
        add("shot", NOW + 4, false, Some(5)),
        add("https://example.com/isparta", NOW + 2, false, None),
    ];
    db.execute_batch(
        "INSERT INTO sections (name, created_at) VALUES ('work', 5);
         UPDATE items SET section_id = 1 WHERE id = 4;
         UPDATE items SET kind = 'screenshot', source_app_name = 'Safari' WHERE id = 3;
         UPDATE items SET kind = 'link', html = 'h', rtf = x'00ff' WHERE id = 4;
         INSERT INTO items_fts (rowid, search_text, source_app_name)
         VALUES (1, 'isparta note', NULL), (2, NULL, NULL), (3, NULL, 'safari'),
                (4, 'https://example.com/isparta', NULL);",
    )
    .unwrap();
    ids
}

#[cfg(test)]
fn rows(bed: &Bed, columns: &str) -> Vec<Vec<Value>> {
    rows_of(&bed.db(), columns)
}

#[cfg(test)]
fn rows_of(db: &Connection, columns: &str) -> Vec<Vec<Value>> {
    let mut select = db
        .prepare(&format!("SELECT {columns} FROM items ORDER BY id"))
        .unwrap();
    let width = select.column_count();
    select
        .query_map([], |row| (0..width).map(|at| row.get(at)).collect())
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[cfg(test)]
fn untouched_columns(bed: &Bed) -> String {
    let names: Vec<String> = bed
        .db()
        .prepare("SELECT name FROM pragma_table_info('items') WHERE name <> 'ocr_status'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    names.join(", ")
}

#[cfg(test)]
fn version(bed: &Bed, pragma: &str) -> i64 {
    bed.db()
        .pragma_query_value(None, pragma, |row| row.get(0))
        .unwrap()
}

#[cfg(test)]
fn reopened(bed: &Bed) -> HistoryStore {
    HistoryStore::new(
        bed.paths.clone(),
        Arc::new(TestFs::default()),
        bed.clock.clone(),
    )
}

#[test]
fn migrate_version_1() {
    let bed = bed();
    let [note, picture, shot, link] = version_1_file(&bed);
    let columns = untouched_columns(&bed);
    let before = rows(&bed, &columns);

    assert_eq!(bed.ids(Section::All, ""), [shot, note, link, picture]);
    assert_eq!(version(&bed, "user_version"), 2);
    assert_eq!(rows(&bed, &columns), before);
    let state = |status: &str| vec![Value::Text(status.to_owned()), Value::Null];
    let states = ["none", "pending", "pending", "none"].map(state);
    assert_eq!(rows(&bed, "ocr_status, scale"), states);
    assert_eq!(bed.ids(Section::Pinned, ""), [note, picture]);
    assert_eq!(bed.ids(Section::All, "Isparta"), [note, link]);
    assert_eq!(bed.ids(Section::All, "safari"), [shot]);
    assert_eq!(bed.store.take_notice(), None);

    let migrated = (rows(&bed, "*"), version(&bed, "schema_version"));
    assert_eq!(reopened(&bed).counts().unwrap().total, 4);
    let after = (rows(&bed, "*"), version(&bed, "schema_version"));
    assert_eq!(after, migrated);
}

#[test]
fn a_migration_that_fails_leaves_version_1_as_it_was() {
    let bed = bed();
    version_1_file(&bed);
    let before = rows(&bed, "*");
    let last_step_fails = "CREATE INDEX idx_items_unread ON items(id)";
    bed.db().execute_batch(last_step_fails).unwrap();

    let refused = HistoryError::Db { code: SQL_ERROR };
    assert_eq!(bed.store.counts(), Err(refused));
    assert_eq!(version(&bed, "user_version"), 1);
    assert_eq!(rows(&bed, "*"), before);
    let section_index = "SELECT count(*) FROM sqlite_schema WHERE name = 'idx_items_section'";
    let section_index: i64 = bed
        .db()
        .query_row(section_index, [], |row| row.get(0))
        .unwrap();
    assert_eq!(section_index, 0);

    bed.db()
        .execute_batch("DROP INDEX idx_items_unread")
        .unwrap();
    assert_eq!(bed.store.counts().unwrap().total, 4);
    assert_eq!(version(&bed, "user_version"), 2);
}

#[test]
fn damage_that_stops_the_migration_is_salvaged() {
    let bed = bed();
    let [note, picture, shot, link] = version_1_file(&bed);
    let columns = untouched_columns(&bed);
    let before = rows(&bed, &columns);
    damage_freelist(&bed);

    assert_eq!(bed.ids(Section::All, ""), [shot, note, link, picture]);
    assert_eq!(version(&bed, "user_version"), 2);
    assert_eq!(rows(&bed, &columns), before);
    let state = |status: &str| vec![Value::Text(status.to_owned()), Value::Null];
    let states = ["none", "pending", "pending", "none"].map(state);
    assert_eq!(rows(&bed, "ocr_status, scale"), states);
    assert_eq!(bed.ids(Section::Pinned, ""), [note, picture]);
    assert_eq!(bed.ids(Section::All, "Isparta"), [note, link]);
    assert_eq!(bed.ids(Section::All, "safari"), [shot]);
    assert_eq!(bed.files(), (2, 2));
    assert_eq!(bed.store.take_notice(), None);
    assert!(!bed.store.counts().unwrap().old_copy);
}

#[cfg(test)]
fn assert_set_aside(bed: &Bed) -> Connection {
    let counts = bed.store.counts().unwrap();
    assert_eq!((counts.total, counts.old_copy), (0, true));
    assert_eq!(bed.store.take_notice(), Some(StoreNotice::Reset));
    assert_eq!(version(bed, "user_version"), 2);
    let aside = format!("history.db.corrupt-{}", bed.clock.unix_ms());
    Connection::open(bed.paths.dir.join(aside)).unwrap()
}

#[test]
fn a_version_1_file_that_cannot_be_salvaged_keeps_every_row_in_the_old_copy() {
    let bed = bed();
    version_1_file(&bed);
    make_twins(&bed);
    let before = rows(&bed, "*");
    damage_freelist(&bed);

    let old = assert_set_aside(&bed);
    let old_version: i64 = old
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(old_version, 1);
    assert_eq!(rows_of(&old, "*"), before);
}

#[test]
fn a_damaged_file_without_tables_is_set_aside() {
    let bed = bed();
    fs::create_dir_all(&bed.paths.dir).unwrap();
    damage_freelist(&bed);

    assert_set_aside(&bed);
}
