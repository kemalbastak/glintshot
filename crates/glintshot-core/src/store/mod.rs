mod files;
mod model;
mod query;
mod schema;

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rusqlite::{Connection, TransactionBehavior};

use crate::clock::Clock;
use crate::fs_port::{FsError, FsPort};
use crate::geometry::PhysSize;
use crate::history::limits::{
    IMAGE_BUDGET_BYTES, IMAGE_MAX_LEN, MAX_ITEMS, PREVIEW_MAX_CHARS, THUMB_MAX_EDGE,
};
use crate::history::{
    Body, ClipImage, ItemId, content_hash, encode_files, fold, match_query, plan_image_room,
};
use crate::image_ops::{ImageOpsError, decode_png};
use crate::redact::Redacted;

use files::{EncodedImage, StagedImage, thumb_of, unlink, write_thumb};
use query::{ImageColumns, IndexedText, ItemFiles, NewRow};

pub use model::{
    Counts, HistoryError, HistoryPaths, ImageSkip, ItemContent, ItemPage, ItemQuery, ItemRow,
    NewItem, Recorded, Section,
};

const MAX_PAGE: u16 = 100;
const CLEAN_BATCH: usize = 200;
const DAY_MS: u64 = 86_400_000;
const THUMB_MAX_LEN: u64 = THUMB_MAX_EDGE as u64 * THUMB_MAX_EDGE as u64 * 8;

pub struct HistoryStore {
    paths: HistoryPaths,
    fs: Arc<dyn FsPort>,
    clock: Arc<dyn Clock>,
    opened: Mutex<Option<Arc<Opened>>>,
    temp_counter: AtomicU64,
}

struct Opened {
    writer: Mutex<Connection>,
    reader: Mutex<Connection>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn image_failed(error: ImageOpsError) -> HistoryError {
    tracing::warn!(code = "history_image_failed", error = %error);
    HistoryError::Fs(FsError::Other {
        kind: ErrorKind::InvalidData,
    })
}

fn missing_file(error: FsError) -> HistoryError {
    match error {
        FsError::NotFound => HistoryError::NotFound,
        other => HistoryError::Fs(other),
    }
}

fn found(changed: bool) -> Result<(), HistoryError> {
    changed.then_some(()).ok_or(HistoryError::NotFound)
}

fn stored_file(dir: &Path, stored: &str) -> Option<PathBuf> {
    Path::new(stored).file_name().map(|name| dir.join(name))
}

fn first_chars(text: &str, max: usize) -> &str {
    text.char_indices()
        .nth(max)
        .map_or(text, |(end, _)| &text[..end])
}

impl HistoryStore {
    pub fn new(paths: HistoryPaths, fs: Arc<dyn FsPort>, clock: Arc<dyn Clock>) -> Self {
        Self {
            paths,
            fs,
            clock,
            opened: Mutex::new(None),
            temp_counter: AtomicU64::new(0),
        }
    }

    pub fn record(&self, item: NewItem) -> Result<Recorded, HistoryError> {
        let NewItem {
            item,
            source,
            sensitive,
        } = item;
        let hash = content_hash(&item.body.primary());
        let mut row = NewRow {
            kind: item.kind,
            now: self.clock.unix_ms(),
            source: source.as_ref(),
            hash: &hash,
            image: None,
            bytes: 0,
            chars: None,
            file_count: None,
            sensitive: sensitive.as_ref(),
            truncated: false,
            title: item.title.as_deref(),
            preview: None,
            text: None,
            html: item.html.as_deref(),
            rtf: item.rtf.as_deref(),
        };
        let text = match item.body {
            Body::Image(image) => return self.record_image(row, image),
            Body::Text(text) => {
                row.truncated = text.full_len > text.text.len();
                text.text
            }
            Body::Files(files) => {
                row.file_count = Some(files.len());
                encode_files(&files)
            }
        };
        let alternates = [row.html, row.rtf].into_iter().flatten().map(<[u8]>::len);
        row.bytes = (text.len() + alternates.sum::<usize>()) as u64;
        row.chars = Some(text.chars().count());
        row.preview = Some(first_chars(&text, PREVIEW_MAX_CHARS));
        row.text = Some(&text);
        self.record_text(&row)
    }

    fn record_text(&self, row: &NewRow<'_>) -> Result<Recorded, HistoryError> {
        let words = indexed_text(row);
        let opened = self.opened()?;
        let mut writer = lock(&opened.writer);
        let (recorded, evicted) = transact(&mut writer, |tx| {
            if let Some(id) = query::bump(tx, row.hash, row.now)? {
                return Ok((Recorded::Bumped(id), Vec::new()));
            }
            insert_row(tx, row, words.as_ref(), &[])
        })?;
        self.unlink_all(&evicted);
        Ok(recorded)
    }

    fn record_image(
        &self,
        mut row: NewRow<'_>,
        image: ClipImage,
    ) -> Result<Recorded, HistoryError> {
        let opened = self.opened()?;
        let (known, pinned_bytes) = query::known_and_pinned_bytes(&lock(&opened.reader), row.hash)?;
        if known {
            let mut writer = lock(&opened.writer);
            if let Some(id) = transact(&mut writer, |tx| Ok(query::bump(tx, row.hash, row.now)?))? {
                return Ok(Recorded::Bumped(id));
            }
        }
        let encoded = EncodedImage::from_clip(image).map_err(image_failed)?;
        row.bytes = encoded.byte_len();
        if plan_image_room(pinned_bytes, row.bytes, IMAGE_BUDGET_BYTES, &[]).is_none() {
            return Ok(Recorded::ImageSkipped(ImageSkip::PinnedFull));
        }
        let name = format!("{}.png", row.hash);
        row.image = Some(ImageColumns {
            files: ItemFiles {
                image: Some(format!("images/{name}")),
                thumb: Some(format!("thumbs/{name}")),
            },
            size: encoded.size,
            reduced: encoded.reduced,
        });
        let fs = self.fs.as_ref();
        match StagedImage::write(fs, &self.paths, &name, &self.temp_tag(), &encoded) {
            Ok(staged) => self.insert_image(&opened, &row, staged),
            Err(error) => Err(error.into()),
        }
        .or_else(|error| match error {
            HistoryError::Fs(FsError::NoSpace) | HistoryError::Full => {
                Ok(Recorded::ImageSkipped(ImageSkip::LowDisk))
            }
            other => Err(other),
        })
    }

    fn insert_image(
        &self,
        opened: &Opened,
        row: &NewRow<'_>,
        mut staged: StagedImage,
    ) -> Result<Recorded, HistoryError> {
        let fs = self.fs.as_ref();
        let words = indexed_text(row);
        let mut writer = lock(&opened.writer);
        let result = transact(&mut writer, |tx| {
            if let Some(id) = query::bump(tx, row.hash, row.now)? {
                return Ok((Recorded::Bumped(id), Vec::new()));
            }
            let Some(planned) = room_for(tx, row.bytes)? else {
                let skipped = Recorded::ImageSkipped(ImageSkip::PinnedFull);
                return Ok((skipped, Vec::new()));
            };
            staged.publish(fs)?;
            insert_row(tx, row, words.as_ref(), &planned)
        });
        match &result {
            Ok((Recorded::Inserted(_), evicted)) => self.unlink_all(evicted),
            _ => staged.discard(fs),
        }
        result.map(|(recorded, _)| recorded)
    }

    pub fn page(&self, query: &ItemQuery) -> Result<ItemPage, HistoryError> {
        let words = match_query(&query.text);
        let opened = self.opened()?;
        if words.is_none() && !query.text.trim().is_empty() {
            return Ok(ItemPage {
                rows: Vec::new(),
                total: 0,
                next: None,
            });
        }
        let limit = usize::from(query.limit.clamp(1, MAX_PAGE));
        let reader = lock(&opened.reader);
        let words = words.as_deref();
        let mut rows = query::rows(&reader, query.section, words, query.after, limit + 1)?;
        let total = query::total(&reader, query.section, words)?;
        let has_more = rows.len() > limit;
        rows.truncate(limit);
        let next = rows
            .last()
            .filter(|_| has_more)
            .map(|row| (row.used_at, row.id));
        Ok(ItemPage { rows, total, next })
    }

    pub fn content(&self, id: ItemId) -> Result<ItemContent, HistoryError> {
        let found = self.read(|reader| query::content(reader, id))?;
        let (mut content, image) = found.ok_or(HistoryError::NotFound)?;
        if let Some(image) = image {
            content.png = Some(self.read_image(&image)?);
        }
        Ok(content)
    }

    pub fn reveal(&self, id: ItemId) -> Result<Redacted<String>, HistoryError> {
        self.read(|reader| query::preview(reader, id))?
            .map(Redacted::new)
            .ok_or(HistoryError::NotFound)
    }

    pub fn file_paths(&self, ids: &[ItemId]) -> Result<Vec<(ItemId, Vec<PathBuf>)>, HistoryError> {
        let found = self.read(|reader| query::file_paths(reader, ids))?;
        if found.is_empty() && !ids.is_empty() {
            return Err(HistoryError::NotFound);
        }
        Ok(found)
    }

    pub fn thumb(&self, id: ItemId) -> Result<Vec<u8>, HistoryError> {
        let found = self.read(|reader| query::files(reader, id))?;
        let Some(ItemFiles {
            image: Some(image),
            thumb: Some(thumb),
        }) = found
        else {
            return Err(HistoryError::NotFound);
        };
        let path = stored_file(&self.paths.thumbs, &thumb).ok_or(HistoryError::NotFound)?;
        match self.fs.read(&path, THUMB_MAX_LEN) {
            Err(FsError::NotFound) => self.rebuild_thumb(&image, &thumb),
            read => Ok(read?),
        }
    }

    fn rebuild_thumb(&self, image: &str, thumb: &str) -> Result<Vec<u8>, HistoryError> {
        let png = self.read_image(image)?;
        let (rgba, width, height) = decode_png(&png).map_err(image_failed)?;
        let bytes = thumb_of(&rgba, PhysSize { width, height }).map_err(image_failed)?;
        let name = thumb.rsplit('/').next().unwrap_or(thumb);
        let fs = self.fs.as_ref();
        if let Err(error) = write_thumb(fs, &self.paths, name, &self.temp_tag(), &bytes) {
            tracing::warn!(code = "history_thumb_not_stored", error = %error);
        }
        Ok(bytes)
    }

    pub fn touch(&self, id: ItemId) -> Result<(), HistoryError> {
        let now = self.clock.unix_ms();
        found(self.write(|tx| query::touch(tx, id, now))?)
    }

    pub fn delete(&self, id: ItemId) -> Result<(), HistoryError> {
        self.remove(|tx| Ok(query::delete(tx, id)?.into_iter().collect()))
            .and_then(|removed| found(removed > 0))
    }

    pub fn set_pinned(&self, id: ItemId, on: bool) -> Result<(), HistoryError> {
        found(self.write(|tx| query::set_pinned(tx, id, on))?)
    }

    pub fn counts(&self) -> Result<Counts, HistoryError> {
        self.read(query::counts)
    }

    pub fn clean(&self, retention_days: Option<u32>) -> Result<u32, HistoryError> {
        let Some(days) = retention_days else {
            return Ok(0);
        };
        let kept_ms = u64::from(days) * DAY_MS;
        let cutoff = self.clock.unix_ms().saturating_sub(kept_ms);
        let mut total = 0_u32;
        loop {
            let removed = self.remove(|tx| query::delete_unused_before(tx, cutoff, CLEAN_BATCH))?;
            total = total.saturating_add(removed as u32);
            if removed < CLEAN_BATCH {
                return Ok(total);
            }
        }
    }

    fn opened(&self) -> Result<Arc<Opened>, HistoryError> {
        let mut opened = lock(&self.opened);
        if let Some(opened) = opened.as_ref() {
            return Ok(Arc::clone(opened));
        }
        let connections = schema::open(&self.paths, self.fs.as_ref())?;
        let fresh = Arc::new(Opened {
            writer: Mutex::new(connections.writer),
            reader: Mutex::new(connections.reader),
        });
        *opened = Some(Arc::clone(&fresh));
        Ok(fresh)
    }

    fn read<T>(
        &self,
        work: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Result<T, HistoryError> {
        let opened = self.opened()?;
        let reader = lock(&opened.reader);
        Ok(work(&reader)?)
    }

    fn write<T>(
        &self,
        work: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Result<T, HistoryError> {
        let opened = self.opened()?;
        let mut writer = lock(&opened.writer);
        transact(&mut writer, |tx| Ok(work(tx)?))
    }

    fn remove(
        &self,
        work: impl FnOnce(&Connection) -> rusqlite::Result<Vec<ItemFiles>>,
    ) -> Result<usize, HistoryError> {
        let opened = self.opened()?;
        let mut writer = lock(&opened.writer);
        let removed = transact(&mut writer, |tx| Ok(work(tx)?))?;
        self.unlink_all(&removed);
        Ok(removed.len())
    }

    fn unlink_all(&self, removed: &[ItemFiles]) {
        for files in removed {
            for (dir, stored) in [
                (&self.paths.images, &files.image),
                (&self.paths.thumbs, &files.thumb),
            ] {
                if let Some(path) = stored.as_deref().and_then(|name| stored_file(dir, name)) {
                    unlink(self.fs.as_ref(), &path);
                }
            }
        }
    }

    fn read_image(&self, stored: &str) -> Result<Vec<u8>, HistoryError> {
        let path = stored_file(&self.paths.images, stored).ok_or(HistoryError::NotFound)?;
        self.fs
            .read(&path, IMAGE_MAX_LEN as u64)
            .map_err(missing_file)
    }

    fn temp_tag(&self) -> String {
        let number = self.temp_counter.fetch_add(1, Ordering::Relaxed);
        format!("{}-{number}", std::process::id())
    }
}

fn transact<T>(
    writer: &mut Connection,
    work: impl FnOnce(&Connection) -> Result<T, HistoryError>,
) -> Result<T, HistoryError> {
    let tx = writer.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let done = work(&tx)?;
    tx.commit()?;
    Ok(done)
}

fn indexed_text(row: &NewRow<'_>) -> Option<IndexedText> {
    row.sensitive.is_none().then(|| IndexedText {
        search: row.text.map(fold),
        app: row.source.map(|app| fold(&app.name)),
    })
}

fn room_for(tx: &Connection, incoming: u64) -> Result<Option<Vec<ItemId>>, HistoryError> {
    let images = query::images_oldest_first(tx)?;
    let total = images
        .iter()
        .fold(0_u64, |sum, image| sum.saturating_add(image.bytes));
    let unpinned: Vec<(ItemId, u64)> = images
        .iter()
        .filter(|image| !image.pinned)
        .map(|image| (image.id, image.bytes))
        .collect();
    Ok(plan_image_room(
        total,
        incoming,
        IMAGE_BUDGET_BYTES,
        &unpinned,
    ))
}

fn insert_row(
    tx: &Connection,
    row: &NewRow<'_>,
    words: Option<&IndexedText>,
    planned: &[ItemId],
) -> Result<(Recorded, Vec<ItemFiles>), HistoryError> {
    let id = query::insert(tx, row)?;
    if let Some(words) = words {
        query::index(tx, id, words)?;
    }
    let evicted = query::evict(tx, planned, id, MAX_ITEMS)?;
    Ok((Recorded::Inserted(id), evicted))
}

#[cfg(test)]
mod tests;
