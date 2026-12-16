use std::path::PathBuf;

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, ToSql, named_params, params};

use crate::clipboard::ClipboardKind;
use crate::geometry::PhysSize;
use crate::history::limits::{ITEM_PREVIEW_MAX_CHARS, PICTURE_TEXT_MAX_BYTES};
use crate::history::{ItemId, decode_files, fold};
use crate::sensitive::{Finding, SensitiveKind};
use crate::system::AppIdentity;

use super::first_chars;
use super::model::{
    Counts, ItemContent, ItemPreview, ItemRow, OcrState, PictureText, Section, SectionId,
};

pub(super) type Sql<T> = rusqlite::Result<T>;

const ROW_COLUMNS: &str = "items.id, items.kind, items.is_sensitive, items.sensitive_kind, \
    items.sensitive_tail, items.preview, items.title, items.source_app_name, items.last_used_at, \
    items.is_pinned, items.truncated, items.downscaled, items.width, items.height, \
    items.char_count, items.byte_size, items.file_count, items.section_id";

const KEPT: &str = "(items.is_pinned = 1 OR items.section_id IS NOT NULL)";

pub(super) const UNREAD: &str = "SELECT id, image_path FROM items WHERE ocr_status = 'pending'
     ORDER BY last_used_at DESC, id DESC LIMIT ?1";

pub(super) struct NewRow<'a> {
    pub(super) kind: ClipboardKind,
    pub(super) now: u64,
    pub(super) source: Option<&'a AppIdentity>,
    pub(super) hash: &'a str,
    pub(super) image: Option<ImageColumns>,
    pub(super) bytes: u64,
    pub(super) chars: Option<usize>,
    pub(super) file_count: Option<usize>,
    pub(super) sensitive: Option<&'a Finding>,
    pub(super) truncated: bool,
    pub(super) title: Option<&'a str>,
    pub(super) preview: Option<&'a str>,
    pub(super) text: Option<&'a str>,
    pub(super) html: Option<&'a [u8]>,
    pub(super) rtf: Option<&'a [u8]>,
}

pub(super) struct ImageColumns {
    pub(super) files: ItemFiles,
    pub(super) size: PhysSize,
    pub(super) reduced: bool,
    pub(super) scale: Option<f64>,
}

pub(super) struct ItemFiles {
    pub(super) image: Option<String>,
    pub(super) thumb: Option<String>,
}

pub(super) struct IndexedText {
    pub(super) search: Option<String>,
    pub(super) ocr: Option<String>,
    pub(super) app: Option<String>,
}

impl IndexedText {
    pub(super) fn of(
        sensitive: bool,
        text: Option<&str>,
        ocr: Option<&str>,
        app: Option<&str>,
    ) -> Option<Self> {
        (!sensitive).then(|| Self {
            search: text.map(fold),
            ocr: ocr.map(fold),
            app: app.map(fold),
        })
    }
}

pub(super) struct StoredImage {
    pub(super) id: ItemId,
    pub(super) kept: bool,
    pub(super) bytes: u64,
}

pub(super) fn to_db(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn from_db(row: &Row<'_>, index: usize) -> Sql<u64> {
    let value: i64 = row.get(index)?;
    u64::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(index, value))
}

pub(super) fn lossy(row: &Row<'_>, index: usize) -> Sql<Option<String>> {
    let stored = row.get_ref(index)?.as_bytes_or_null()?;
    Ok(stored.map(|bytes| String::from_utf8_lossy(bytes).into_owned()))
}

fn lossy_start(row: &Row<'_>, index: usize) -> Sql<Option<(String, bool)>> {
    let stored = row.get_ref(index)?.as_bytes_or_null()?;
    Ok(stored.map(|bytes| {
        let text = String::from_utf8_lossy(bytes);
        let start = first_chars(&text, ITEM_PREVIEW_MAX_CHARS);
        (start.to_owned(), start.len() < text.len())
    }))
}

fn ocr_state(row: &Row<'_>, status: usize, text: usize) -> Sql<OcrState> {
    let name: String = row.get(status)?;
    Ok(match name.as_str() {
        "none" => OcrState::None,
        "pending" => OcrState::Pending,
        "done" => OcrState::Done(lossy_start(row, text)?.map(|(text, _)| text)),
        "failed" => OcrState::Failed,
        "skipped" => OcrState::Skipped,
        _ => {
            let column = "ocr_status".to_owned();
            return Err(rusqlite::Error::InvalidColumnType(
                status,
                column,
                Type::Text,
            ));
        }
    })
}

fn kind_of(row: &Row<'_>, index: usize) -> Sql<ClipboardKind> {
    let name: String = row.get(index)?;
    ClipboardKind::from_name(&name)
        .ok_or_else(|| rusqlite::Error::InvalidColumnType(index, "kind".to_owned(), Type::Text))
}

fn id_list(ids: &[ItemId]) -> String {
    json_list(ids.iter().map(|id| id.0))
}

pub(super) fn json_list(ids: impl IntoIterator<Item = i64>) -> String {
    let ids: Vec<String> = ids.into_iter().map(|id| id.to_string()).collect();
    format!("[{}]", ids.join(","))
}

fn files_of(row: &Row<'_>) -> Sql<ItemFiles> {
    Ok(ItemFiles {
        image: row.get(0)?,
        thumb: row.get(1)?,
    })
}

fn section_filter(section: Section) -> &'static str {
    match section {
        Section::All => "TRUE",
        Section::Pinned => "items.is_pinned = 1",
        Section::Screenshots => "items.kind = 'screenshot'",
        Section::Links => "items.kind = 'link'",
        Section::Code => "items.kind = 'code'",
        Section::User(_) => "items.section_id = :section",
    }
}

fn source_and_filter(section: Section, searching: bool) -> String {
    let filter = section_filter(section);
    if searching {
        format!(
            "items_fts JOIN items ON items.id = items_fts.rowid \
             WHERE items_fts MATCH :words AND {filter}"
        )
    } else {
        format!("items WHERE {filter}")
    }
}

pub(super) fn rows_sql(section: Section, searching: bool) -> String {
    format!(
        "SELECT {ROW_COLUMNS} FROM {} AND (items.last_used_at, items.id) < (:used_at, :id) \
         ORDER BY items.last_used_at DESC, items.id DESC LIMIT :limit",
        source_and_filter(section, searching)
    )
}

pub(super) fn total_sql(section: Section, searching: bool) -> String {
    format!(
        "SELECT count(*) FROM {}",
        source_and_filter(section, searching)
    )
}

fn source_params<'a>(
    section: &'a Section,
    words: &'a Option<&str>,
) -> Vec<(&'static str, &'a dyn ToSql)> {
    let mut params: Vec<(&'static str, &dyn ToSql)> = Vec::new();
    if let Section::User(SectionId(id)) = section {
        params.push((":section", id));
    }
    if let Some(words) = words {
        params.push((":words", words));
    }
    params
}

pub(super) fn rows(
    db: &Connection,
    section: Section,
    words: Option<&str>,
    after: Option<(u64, ItemId)>,
    limit: usize,
) -> Sql<Vec<ItemRow>> {
    let (used_at, id) = after.map_or((i64::MAX, i64::MAX), |(at, id)| (to_db(at), id.0));
    let limit = to_db(limit as u64);
    let mut statement = db.prepare_cached(&rows_sql(section, words.is_some()))?;
    let mut params = source_params(&section, &words);
    params.extend(named_params! { ":used_at": used_at, ":id": id, ":limit": limit });
    statement.query_map(params.as_slice(), item_row)?.collect()
}

pub(super) fn total(db: &Connection, section: Section, words: Option<&str>) -> Sql<u64> {
    db.prepare_cached(&total_sql(section, words.is_some()))?
        .query_row(source_params(&section, &words).as_slice(), |row| {
            from_db(row, 0)
        })
}

fn item_row(row: &Row<'_>) -> Sql<ItemRow> {
    let kind = kind_of(row, 1)?;
    let is_sensitive: bool = row.get(2)?;
    let sensitive_kind = lossy(row, 3)?;
    let sensitive = is_sensitive.then(|| {
        sensitive_kind
            .as_deref()
            .and_then(SensitiveKind::from_name)
            .unwrap_or(SensitiveKind::Secret)
    });
    Ok(ItemRow {
        id: ItemId(row.get(0)?),
        kind,
        sensitive,
        tail: lossy(row, 4)?,
        preview: lossy(row, 5)?,
        title: lossy(row, 6)?,
        app: lossy(row, 7)?,
        used_at: from_db(row, 8)?,
        pinned: row.get(9)?,
        truncated: row.get(10)?,
        reduced: row.get(11)?,
        width: row.get(12)?,
        height: row.get(13)?,
        chars: row.get(14)?,
        bytes: from_db(row, 15)?,
        file_count: row.get(16)?,
        plain: !matches!(kind, ClipboardKind::Image | ClipboardKind::Screenshot),
        section: row.get::<_, Option<i64>>(17)?.map(SectionId),
    })
}

pub(super) fn content(db: &Connection, id: ItemId) -> Sql<Option<(ItemContent, Option<String>)>> {
    db.prepare_cached(
        "SELECT kind, text, html, rtf, truncated, image_path FROM items WHERE id = ?1",
    )?
    .query_row([id.0], |row| {
        let kind = kind_of(row, 0)?;
        let text = lossy(row, 1)?;
        let files = match &text {
            Some(list) if kind == ClipboardKind::File => decode_files(list),
            _ => Vec::new(),
        };
        let content = ItemContent {
            kind,
            text,
            html: row.get(2)?,
            rtf: row.get(3)?,
            png: None,
            files,
            truncated: row.get(4)?,
        };
        Ok((content, row.get(5)?))
    })
    .optional()
}

pub(super) fn item_preview(db: &Connection, id: ItemId) -> Sql<Option<ItemPreview>> {
    db.prepare_cached(&format!(
        "SELECT {ROW_COLUMNS}, items.created_at, items.text, items.ocr_status, items.ocr_text,
            items.scale
         FROM items WHERE items.id = ?1"
    ))?
    .query_row([id.0], |row| {
        let (text, text_cut) = lossy_start(row, 19)?.unzip();
        Ok(ItemPreview {
            row: item_row(row)?,
            created_at: from_db(row, 18)?,
            text,
            text_cut: text_cut.unwrap_or(false),
            ocr: ocr_state(row, 20, 21)?,
            scale: row.get(22)?,
        })
    })
    .optional()
}

pub(super) fn unread(
    db: &Connection,
    first: Option<ItemId>,
    limit: usize,
) -> Sql<Vec<(ItemId, Option<String>)>> {
    let picture = |row: &Row<'_>| Ok((ItemId(row.get(0)?), row.get(1)?));
    let mut found = Vec::new();
    if let Some(id) = first {
        found.extend(
            db.prepare_cached(
                "SELECT id, image_path FROM items WHERE id = ?1 AND ocr_status = 'pending'",
            )?
            .query_row([id.0], picture)
            .optional()?,
        );
    }
    let mut newest = db.prepare_cached(UNREAD)?;
    for listed in newest.query_map([to_db(limit as u64)], picture)? {
        let listed = listed?;
        if found.len() < limit && Some(listed.0) != first {
            found.push(listed);
        }
    }
    Ok(found)
}

pub(super) fn fail_unread(tx: &Connection, ids: &[ItemId]) -> Sql<()> {
    tx.prepare_cached(
        "UPDATE items SET ocr_status = 'failed'
         WHERE ocr_status = 'pending' AND id IN (SELECT value FROM json_each(?1))",
    )?
    .execute([id_list(ids)])?;
    Ok(())
}

pub(super) fn picture_text(db: &Connection, id: ItemId) -> Sql<Option<Option<String>>> {
    db.prepare_cached("SELECT ocr_text FROM items WHERE id = ?1")?
        .query_row([id.0], |row| lossy(row, 0))
        .optional()
}

pub(super) fn set_picture_text(tx: &Connection, id: ItemId, read: &PictureText) -> Sql<bool> {
    let (status, text) = match read {
        PictureText::Text(text) => {
            let end = text.floor_char_boundary(PICTURE_TEXT_MAX_BYTES);
            ("done", Some(&text[..end]))
        }
        PictureText::Empty => ("done", None),
        PictureText::Hidden => ("skipped", None),
        PictureText::Failed => ("failed", None),
    };
    let words = tx
        .prepare_cached(
            "UPDATE items SET ocr_status = iif(is_sensitive, 'skipped', ?2),
                ocr_text = iif(is_sensitive, NULL, ?3)
             WHERE id = ?1 RETURNING is_sensitive, text, source_app_name",
        )?
        .query_row(params![id.0, status, text], |row| {
            let (own, app) = (lossy(row, 1)?, lossy(row, 2)?);
            Ok(IndexedText::of(
                row.get(0)?,
                own.as_deref(),
                text,
                app.as_deref(),
            ))
        })
        .optional()?;
    if let Some(Some(words)) = &words {
        unindex(tx, id)?;
        index(tx, id, words)?;
    }
    Ok(words.is_some())
}

pub(super) fn preview(db: &Connection, id: ItemId) -> Sql<Option<String>> {
    let preview = db
        .prepare_cached("SELECT preview FROM items WHERE id = ?1 AND kind <> 'file'")?
        .query_row([id.0], |row| lossy(row, 0))
        .optional()?;
    Ok(preview.flatten())
}

pub(super) fn file_paths(db: &Connection, ids: &[ItemId]) -> Sql<Vec<(ItemId, Vec<PathBuf>)>> {
    db.prepare_cached(
        "SELECT id, text FROM items
         WHERE kind = 'file' AND text IS NOT NULL AND id IN (SELECT value FROM json_each(?1))",
    )?
    .query_map([id_list(ids)], |row| {
        let list = lossy(row, 1)?.unwrap_or_default();
        Ok((ItemId(row.get(0)?), decode_files(&list)))
    })?
    .collect()
}

pub(super) fn contains(db: &Connection, id: ItemId) -> Sql<bool> {
    db.prepare_cached("SELECT EXISTS (SELECT 1 FROM items WHERE id = ?1)")?
        .query_row([id.0], |row| row.get(0))
}

pub(super) fn files(db: &Connection, id: ItemId) -> Sql<Option<ItemFiles>> {
    db.prepare_cached("SELECT image_path, thumb_path FROM items WHERE id = ?1")?
        .query_row([id.0], files_of)
        .optional()
}

pub(super) fn counts(db: &Connection) -> Sql<Counts> {
    db.prepare_cached(&format!(
        "SELECT (SELECT count(*) FROM items), (SELECT count(*) FROM items WHERE is_pinned = 1),
            (SELECT count(*) FROM items WHERE {KEPT})"
    ))?
    .query_row([], |row| {
        Ok(Counts {
            total: from_db(row, 0)?,
            pinned: from_db(row, 1)?,
            kept: from_db(row, 2)?,
            old_copy: false,
        })
    })
}

pub(super) fn known_and_kept_bytes(db: &Connection, hash: &str) -> Sql<(bool, u64)> {
    db.prepare_cached(&format!(
        "SELECT EXISTS (SELECT 1 FROM items WHERE content_hash = ?1),
            (SELECT coalesce(sum(byte_size), 0) FROM items
             WHERE {KEPT} AND image_path IS NOT NULL)"
    ))?
    .query_row([hash], |row| Ok((row.get(0)?, from_db(row, 1)?)))
}

pub(super) fn bump(tx: &Connection, row: &NewRow<'_>) -> Sql<Option<ItemId>> {
    let found = tx
        .prepare_cached("UPDATE items SET last_used_at = ?2 WHERE content_hash = ?1 RETURNING id")?
        .query_row(params![row.hash, to_db(row.now)], |row| {
            row.get(0).map(ItemId)
        })
        .optional()?;
    if let (Some(id), Some(finding)) = (found, row.sensitive) {
        tx.prepare_cached(
            "UPDATE items SET is_sensitive = 1, sensitive_kind = ?2, sensitive_tail = ?3
             WHERE id = ?1",
        )?
        .execute(params![id.0, finding.kind.as_str(), finding.tail])?;
        unindex(tx, id)?;
    }
    Ok(found)
}

pub(super) fn touch(tx: &Connection, id: ItemId, now: u64) -> Sql<bool> {
    let changed = tx
        .prepare_cached("UPDATE items SET last_used_at = ?2 WHERE id = ?1")?
        .execute(params![id.0, to_db(now)])?;
    Ok(changed > 0)
}

pub(super) fn set_pinned(tx: &Connection, id: ItemId, on: bool) -> Sql<bool> {
    let changed = tx
        .prepare_cached("UPDATE items SET is_pinned = ?2 WHERE id = ?1")?
        .execute(params![id.0, on])?;
    Ok(changed > 0)
}

pub(super) fn images_oldest_first(tx: &Connection) -> Sql<Vec<StoredImage>> {
    tx.prepare_cached(&format!(
        "SELECT id, {KEPT}, byte_size FROM items WHERE image_path IS NOT NULL
         ORDER BY last_used_at"
    ))?
    .query_map([], |row| {
        Ok(StoredImage {
            id: ItemId(row.get(0)?),
            kept: row.get(1)?,
            bytes: from_db(row, 2)?,
        })
    })?
    .collect()
}

pub(super) fn insert(tx: &Connection, row: &NewRow<'_>) -> Sql<ItemId> {
    let image = row.image.as_ref();
    tx.prepare_cached(
        "INSERT INTO items (kind, created_at, last_used_at, source_app_id, source_app_name,
            content_hash, image_path, thumb_path, width, height, byte_size, char_count, file_count,
            downscaled, scale, ocr_status, is_sensitive, sensitive_kind, sensitive_tail, truncated,
            title, preview, text, html, rtf)
         VALUES (:kind, :now, :now, :app_id, :app_name, :hash, :image, :thumb, :width, :height,
            :bytes, :chars, :file_count, :reduced, :scale,
            iif(:image IS NULL, 'none', 'pending'), :is_sensitive, :sensitive_kind, :tail,
            :truncated, :title, :preview, :text, :html, :rtf)",
    )?
    .execute(named_params! {
        ":kind": row.kind.as_str(),
        ":now": to_db(row.now),
        ":app_id": row.source.and_then(|app| app.app_id.as_deref()),
        ":app_name": row.source.map(|app| app.name.as_str()),
        ":hash": row.hash,
        ":image": image.and_then(|image| image.files.image.as_deref()),
        ":thumb": image.and_then(|image| image.files.thumb.as_deref()),
        ":width": image.map(|image| image.size.width),
        ":height": image.map(|image| image.size.height),
        ":bytes": to_db(row.bytes),
        ":chars": row.chars.map(|count| to_db(count as u64)),
        ":file_count": row.file_count.map(|count| to_db(count as u64)),
        ":reduced": image.is_some_and(|image| image.reduced),
        ":scale": image.and_then(|image| image.scale),
        ":is_sensitive": row.sensitive.is_some(),
        ":sensitive_kind": row.sensitive.map(|finding| finding.kind.as_str()),
        ":tail": row.sensitive.map(|finding| finding.tail.as_str()),
        ":truncated": row.truncated,
        ":title": row.title,
        ":preview": row.preview,
        ":text": row.text,
        ":html": row.html,
        ":rtf": row.rtf,
    })?;
    Ok(ItemId(tx.last_insert_rowid()))
}

fn unindex(tx: &Connection, id: ItemId) -> Sql<()> {
    tx.prepare_cached("DELETE FROM items_fts WHERE rowid = ?1")?
        .execute([id.0])?;
    Ok(())
}

pub(super) fn index(tx: &Connection, id: ItemId, words: &IndexedText) -> Sql<()> {
    tx.prepare_cached(
        "INSERT INTO items_fts (rowid, search_text, ocr_text, source_app_name)
         VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute(params![id.0, words.search, words.ocr, words.app])?;
    Ok(())
}

pub(super) fn rebuild_index(tx: &Connection) -> Sql<()> {
    let create: String = tx.query_row(
        "SELECT sql FROM sqlite_schema WHERE name = 'items_fts'",
        [],
        |row| row.get(0),
    )?;
    tx.execute_batch("DROP TABLE items_fts")?;
    tx.execute_batch(&create)?;
    index_all(tx)
}

fn index_all(tx: &Connection) -> Sql<()> {
    let mut statement =
        tx.prepare("SELECT id, is_sensitive, text, ocr_text, source_app_name FROM items")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let words = IndexedText::of(
            row.get(1)?,
            lossy(row, 2)?.as_deref(),
            lossy(row, 3)?.as_deref(),
            lossy(row, 4)?.as_deref(),
        );
        if let Some(words) = words {
            index(tx, ItemId(row.get(0)?), &words)?;
        }
    }
    Ok(())
}

pub(super) fn copy_all(old: &Connection, tx: &Connection) -> Sql<()> {
    copy_table(old, tx, "sections")?;
    copy_table(old, tx, "items")?;
    tx.execute("DELETE FROM sqlite_sequence", [])?;
    copy_table(old, tx, "sqlite_sequence")?;
    index_all(tx)
}

fn copy_table(old: &Connection, tx: &Connection, table: &str) -> Sql<()> {
    let mut select = old.prepare(&format!("SELECT * FROM {table}"))?;
    let columns = select.column_count();
    let names = select.column_names().collect::<Vec<_>>().join(", ");
    let places = vec!["?"; columns].join(", ");
    let mut insert = tx.prepare(&format!("INSERT INTO {table} ({names}) VALUES ({places})"))?;
    let mut rows = select.query([])?;
    while let Some(row) = rows.next()? {
        for column in 0..columns {
            insert.raw_bind_parameter(column + 1, row.get_ref(column)?)?;
        }
        insert.raw_execute()?;
    }
    Ok(())
}

pub(super) fn row_counts(db: &Connection) -> Sql<(i64, i64)> {
    db.query_row(
        "SELECT (SELECT count(*) FROM items), (SELECT count(*) FROM sections)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
}

pub(super) fn image_files(db: &Connection) -> Sql<Vec<(ItemId, ItemFiles)>> {
    db.prepare_cached("SELECT image_path, thumb_path, id FROM items WHERE image_path IS NOT NULL")?
        .query_map([], |row| Ok((ItemId(row.get(2)?), files_of(row)?)))?
        .collect()
}

pub(super) fn delete_all(tx: &Connection, ids: &[ItemId]) -> Sql<()> {
    tx.execute(
        "DELETE FROM items WHERE id IN (SELECT value FROM json_each(?1))",
        [id_list(ids)],
    )?;
    Ok(())
}

pub(super) fn delete_for_clear(tx: &Connection, keep_pinned: bool) -> Sql<()> {
    tx.execute(
        &format!("DELETE FROM items WHERE NOT (?1 AND {KEPT})"),
        [keep_pinned],
    )?;
    if !keep_pinned {
        tx.execute(
            "INSERT INTO items_fts (items_fts) VALUES ('delete-all')",
            [],
        )?;
    }
    Ok(())
}

pub(super) fn delete(tx: &Connection, id: ItemId) -> Sql<Option<ItemFiles>> {
    tx.prepare_cached("DELETE FROM items WHERE id = ?1 RETURNING image_path, thumb_path")?
        .query_row([id.0], files_of)
        .optional()
}

pub(super) fn evict(
    tx: &Connection,
    planned: &[ItemId],
    newest: ItemId,
    max_items: u32,
) -> Sql<Vec<ItemFiles>> {
    tx.prepare_cached(&format!(
        "DELETE FROM items
         WHERE id IN (SELECT value FROM json_each(?1))
            OR id IN (
                SELECT id FROM items
                WHERE NOT {KEPT} AND id <> ?2 AND id NOT IN (SELECT value FROM json_each(?1))
                ORDER BY last_used_at, id
                LIMIT max(0, (SELECT count(*) FROM items) - json_array_length(?1) - ?3))
         RETURNING image_path, thumb_path"
    ))?
    .query_map(params![id_list(planned), newest.0, max_items], files_of)?
    .collect()
}

pub(super) fn delete_unused_before(
    tx: &Connection,
    cutoff: u64,
    max_rows: usize,
    max_bytes: u64,
) -> Sql<Vec<ItemFiles>> {
    tx.prepare_cached(&format!(
        "WITH oldest AS (
            SELECT id, last_used_at, byte_size FROM items
            WHERE NOT {KEPT} AND last_used_at < ?1
            ORDER BY last_used_at, id LIMIT ?2),
         summed AS (
            SELECT id, row_number() OVER by_age AS place, sum(byte_size) OVER by_age AS bytes
            FROM oldest WINDOW by_age AS (ORDER BY last_used_at, id))
         DELETE FROM items
         WHERE id IN (SELECT id FROM summed WHERE place = 1 OR bytes <= ?3)
         RETURNING image_path, thumb_path"
    ))?
    .query_map(
        params![to_db(cutoff), to_db(max_rows as u64), to_db(max_bytes)],
        files_of,
    )?
    .collect()
}
