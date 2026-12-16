mod files;
mod model;
mod query;
mod recover;
mod schema;
mod sections;

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockWriteGuard};
use std::thread;
use std::time::Duration;

use rusqlite::{Connection, TransactionBehavior};

use crate::clock::Clock;
use crate::fs_port::{FsError, FsPort};
use crate::geometry::PhysSize;
use crate::history::limits::{
    IMAGE_BUDGET_BYTES, IMAGE_MAX_LEN, MAX_ITEMS, PREVIEW_MAX_CHARS, THUMB_MAX_EDGE,
};
use crate::history::{
    Body, ClipImage, ItemId, content_hash, encode_files, match_query, plan_image_room,
};
use crate::image_ops::{ImageOpsError, decode_png};
use crate::redact::Redacted;

use files::{EncodedImage, StagedImage, stage_thumb, thumb_of, unlink};
use query::{ImageColumns, IndexedText, ItemFiles, NewRow};

pub use model::{
    Counts, HistoryError, HistoryPaths, ImageSkip, ItemContent, ItemPage, ItemPreview, ItemQuery,
    ItemRow, NewItem, OcrState, PictureText, Recorded, Section, SectionError, SectionId,
    StoreNotice, UserSection,
};

pub const MAX_PAGE: u16 = 100;
const CLEAN_BATCH: usize = 200;
const CLEAN_BATCH_BYTES: u64 = 2 * 1_048_576;
const UNREAD_PER_CALL: usize = 50;
const LOCK_GAP: Duration = Duration::from_millis(1);
const DAY_MS: u64 = 86_400_000;
const THUMB_MAX_LEN: u64 = THUMB_MAX_EDGE as u64 * THUMB_MAX_EDGE as u64 * 8;

pub struct HistoryStore {
    paths: HistoryPaths,
    fs: Arc<dyn FsPort>,
    clock: Arc<dyn Clock>,
    staging: RwLock<()>,
    session: RwLock<Session>,
    repairs: AtomicU64,
    set_asides: AtomicU64,
    old_copy: AtomicBool,
    notices: Mutex<Notices>,
    temp_counter: AtomicU64,
}

enum Session {
    Closed,
    Open(Box<Opened>),
    Newer,
}

struct Opened {
    reader: Mutex<Connection>,
    writer: Mutex<Connection>,
    checked: AtomicBool,
}

impl Opened {
    fn scrub(&self, between_steps: impl Fn()) -> rusqlite::Result<bool> {
        recover::merge_index(&lock(&self.writer), -recover::MERGE_PAGES)?;
        between_steps();
        while recover::merge_index(&lock(&self.writer), recover::MERGE_PAGES)? {
            between_steps();
        }
        let is_truncated = recover::truncate_wal(&lock(&self.writer), &self.reader)?;
        for connection in [&self.writer, &self.reader] {
            lock(connection).release_memory()?;
        }
        Ok(is_truncated)
    }
}

#[derive(Default)]
struct Notices {
    raised: Vec<StoreNotice>,
    taken: usize,
}

impl Notices {
    fn raise(&mut self, notice: StoreNotice) {
        if !self.raised.contains(&notice) {
            self.raised.push(notice);
        }
    }

    fn take(&mut self) -> Option<StoreNotice> {
        let next = self.raised.get(self.taken).copied()?;
        self.taken += 1;
        Some(next)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn image_failed(error: ImageOpsError) -> HistoryError {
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

fn page_of(reader: &Connection, query: &ItemQuery) -> rusqlite::Result<ItemPage> {
    let words = match_query(&query.text);
    let words = words.as_deref();
    if words.is_none() && !query.text.trim().is_empty() {
        return Ok(ItemPage {
            rows: Vec::new(),
            total: 0,
            next: None,
        });
    }
    let limit = usize::from(query.limit.clamp(1, MAX_PAGE));
    let mut rows = query::rows(reader, query.section, words, query.after, limit + 1)?;
    let total = query::total(reader, query.section, words)?;
    let has_more = rows.len() > limit;
    rows.truncate(limit);
    let next = rows
        .last()
        .filter(|_| has_more)
        .map(|row| (row.used_at, row.id));
    Ok(ItemPage { rows, total, next })
}

impl HistoryStore {
    pub fn new(paths: HistoryPaths, fs: Arc<dyn FsPort>, clock: Arc<dyn Clock>) -> Self {
        Self {
            paths,
            fs,
            clock,
            staging: RwLock::new(()),
            session: RwLock::new(Session::Closed),
            repairs: AtomicU64::new(0),
            set_asides: AtomicU64::new(0),
            old_copy: AtomicBool::new(false),
            notices: Mutex::default(),
            temp_counter: AtomicU64::new(0),
        }
    }

    pub fn record(&self, item: NewItem) -> Result<Recorded, HistoryError> {
        let NewItem {
            item,
            source,
            sensitive,
            scale,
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
            Body::Image(image) => return self.record_image(row, image, scale),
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
        self.run(|opened| {
            let mut writer = lock(&opened.writer);
            let (recorded, evicted) = transact(&mut writer, |tx| {
                if let Some(id) = query::bump(tx, row)? {
                    return Ok((Recorded::Bumped(id), Vec::new()));
                }
                insert_row(tx, row, words.as_ref(), &[])
            })?;
            self.unlink_all(&evicted);
            Ok(recorded)
        })
    }

    fn record_image(
        &self,
        mut row: NewRow<'_>,
        image: ClipImage,
        scale: Option<f64>,
    ) -> Result<Recorded, HistoryError> {
        let (known, kept_bytes) =
            self.read(|reader| query::known_and_kept_bytes(reader, row.hash))?;
        if known && let Some(id) = self.write(|tx| query::bump(tx, &row))? {
            return Ok(Recorded::Bumped(id));
        }
        let encoded = EncodedImage::from_clip(image).map_err(image_failed)?;
        row.bytes = encoded.byte_len();
        if plan_image_room(kept_bytes, row.bytes, IMAGE_BUDGET_BYTES, &[]).is_none() {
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
            scale: scale.filter(|scale| scale.is_finite() && *scale > 0.0),
        });
        let fs = self.fs.as_ref();
        let _staging = self.staging.read().unwrap_or_else(PoisonError::into_inner);
        self.run(|opened| {
            let staged = StagedImage::write(fs, &self.paths, &name, &self.temp_tag(), &encoded)?;
            self.insert_image(opened, &row, staged)
        })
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
            if let Some(id) = query::bump(tx, row)? {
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
        self.read(|reader| page_of(reader, query))
    }

    pub fn page_and_sections(
        &self,
        query: &ItemQuery,
    ) -> Result<(ItemPage, Vec<UserSection>), HistoryError> {
        self.read(|reader| Ok((page_of(reader, query)?, sections::all(reader)?)))
    }

    pub fn content(&self, id: ItemId) -> Result<ItemContent, HistoryError> {
        let found = self.read(|reader| query::content(reader, id))?;
        let (mut content, image) = found.ok_or(HistoryError::NotFound)?;
        if let Some(image) = image {
            content.png = Some(self.read_image(&image)?);
        }
        Ok(content)
    }

    pub fn next_unread(
        &self,
        first: Option<ItemId>,
    ) -> Result<Option<(ItemId, Vec<u8>)>, HistoryError> {
        let unread = self.read(|reader| query::unread(reader, first, UNREAD_PER_CALL))?;
        let mut next = None;
        let mut refused = None;
        let mut lost = Vec::new();
        for (id, image) in unread {
            match image.map_or(Err(HistoryError::NotFound), |image| self.read_image(&image)) {
                Ok(png) => {
                    next = Some((id, png));
                    break;
                }
                Err(HistoryError::NotFound) => lost.push(id),
                Err(error) => {
                    tracing::warn!(code = "history_picture_unreadable", id = id.0, error = %error);
                    refused.get_or_insert(error);
                }
            }
        }
        if !lost.is_empty() {
            self.write(|tx| query::fail_unread(tx, &lost))?;
            tracing::warn!(code = "history_pictures_without_file", rows = lost.len());
        }
        match (next, refused) {
            (None, Some(error)) => Err(error),
            (next, _) => Ok(next),
        }
    }

    /// `resets` is the count from before the picture was taken: a history that started over gives
    /// the same ids to other items.
    pub fn set_picture_text(
        &self,
        id: ItemId,
        resets: u64,
        text: &PictureText,
    ) -> Result<bool, HistoryError> {
        self.write(|tx| {
            if self.resets() != resets {
                return Ok(false);
            }
            query::set_picture_text(tx, id, text)
        })
    }

    pub fn contains(&self, id: ItemId) -> Result<bool, HistoryError> {
        self.read(|reader| query::contains(reader, id))
    }

    pub fn resets(&self) -> u64 {
        self.set_asides.load(Ordering::Relaxed)
    }

    pub fn picture_text(&self, id: ItemId) -> Result<Option<String>, HistoryError> {
        self.read(|reader| query::picture_text(reader, id))?
            .ok_or(HistoryError::NotFound)
    }

    pub fn item_preview(&self, id: ItemId) -> Result<ItemPreview, HistoryError> {
        self.read(|reader| query::item_preview(reader, id))?
            .ok_or(HistoryError::NotFound)
    }

    pub fn image(&self, id: ItemId) -> Result<Vec<u8>, HistoryError> {
        let found = self.read(|reader| query::files(reader, id))?;
        let image = found.and_then(|files| files.image);
        self.read_image(&image.ok_or(HistoryError::NotFound)?)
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
            Err(FsError::NotFound) => self.rebuild_thumb(id, &image, &thumb),
            read => Ok(read?),
        }
    }

    fn rebuild_thumb(&self, id: ItemId, image: &str, thumb: &str) -> Result<Vec<u8>, HistoryError> {
        let png = self.read_image(image)?;
        let (rgba, width, height) = decode_png(&png).map_err(image_failed)?;
        let bytes = thumb_of(&rgba, PhysSize { width, height }).map_err(image_failed)?;
        if let Err(error) = self.store_thumb(id, thumb, &bytes) {
            tracing::warn!(code = "history_thumb_not_stored", error = %error);
        }
        Ok(bytes)
    }

    fn store_thumb(&self, id: ItemId, thumb: &str, bytes: &[u8]) -> Result<(), HistoryError> {
        let name = thumb.rsplit('/').next().unwrap_or(thumb);
        let fs = self.fs.as_ref();
        let _staging = self.staging.read().unwrap_or_else(PoisonError::into_inner);
        self.run(|opened| {
            let mut staged = stage_thumb(fs, &self.paths, name, &self.temp_tag(), bytes)?;
            let writer = lock(&opened.writer);
            let stored = match query::files(&writer, id) {
                Ok(Some(_)) => staged.publish(fs).map_err(HistoryError::from),
                Ok(None) => Err(HistoryError::NotFound),
                Err(error) => Err(error.into()),
            };
            if stored.is_err() {
                staged.discard(fs);
            }
            stored
        })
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
        match self.read(query::counts) {
            Ok(counts) => Ok(Counts {
                old_copy: self.old_copy.load(Ordering::Relaxed),
                ..counts
            }),
            Err(HistoryError::Newer) => Ok(Counts {
                total: 0,
                pinned: 0,
                kept: 0,
                old_copy: true,
            }),
            Err(error) => Err(error),
        }
    }

    pub fn clean(&self, retention_days: Option<u32>) -> Result<u32, HistoryError> {
        self.check_once()?;
        let Some(days) = retention_days else {
            return Ok(0);
        };
        let kept_ms = u64::from(days) * DAY_MS;
        let cutoff = self.clock.unix_ms().saturating_sub(kept_ms);
        let mut total = 0_u32;
        loop {
            let removed = self.remove(|tx| {
                query::delete_unused_before(tx, cutoff, CLEAN_BATCH, CLEAN_BATCH_BYTES)
            })?;
            if removed == 0 {
                return Ok(total);
            }
            total = total.saturating_add(removed as u32);
            thread::sleep(LOCK_GAP);
        }
    }

    pub fn clear(&self, keep_pinned: bool) -> Result<(), HistoryError> {
        let set_asides = self.set_asides.load(Ordering::Relaxed);
        let _nothing_staged = self.staging.write().unwrap_or_else(PoisonError::into_inner);
        let pins_set_aside =
            || keep_pinned && self.set_asides.load(Ordering::Relaxed) != set_asides;
        let cleared = self.run(|opened| {
            if pins_set_aside() {
                return Ok(());
            }
            self.clear_opened(opened, keep_pinned)
        });
        match cleared {
            _ if pins_set_aside() => Err(HistoryError::Corrupt),
            Err(HistoryError::Newer) if !keep_pinned => self.clear_newer(),
            cleared => cleared,
        }
    }

    fn clear_opened(&self, opened: &Opened, keep_pinned: bool) -> Result<(), HistoryError> {
        let fs = self.fs.as_ref();
        let mut writer = lock(&opened.writer);
        let cleared = recover::clear(fs, &self.paths, &mut writer, &opened.reader, keep_pinned);
        self.look_for_old_copy();
        cleared
    }

    fn clear_newer(&self) -> Result<(), HistoryError> {
        let mut session = self.exclusive();
        *session = Session::Closed;
        recover::wipe(self.fs.as_ref(), &self.paths)?;
        self.ensure_open(&mut session)
    }

    pub fn scrub(&self) -> Result<bool, HistoryError> {
        self.run(|opened| Ok(opened.scrub(|| thread::sleep(LOCK_GAP))?))
    }

    pub fn take_notice(&self) -> Option<StoreNotice> {
        lock(&self.notices).take()
    }

    fn check_once(&self) -> Result<(), HistoryError> {
        self.run(|opened| {
            if opened.checked.load(Ordering::Relaxed) {
                return Ok(());
            }
            unless_corrupt(recover::check(&self.paths), "history_check_failed")?;
            opened.checked.store(true, Ordering::Relaxed);
            Ok(())
        })
    }

    fn run<T>(&self, work: impl Fn(&Opened) -> Result<T, HistoryError>) -> Result<T, HistoryError> {
        for repair in [Self::rebuild_index, Self::replace_file] {
            let (repairs, result) = self.attempt(&work)?;
            if !matches!(result, Err(HistoryError::Corrupt)) {
                return result;
            }
            let mut session = self.exclusive();
            if self.repairs.load(Ordering::Relaxed) == repairs {
                repair(self, &mut session)?;
            }
        }
        self.attempt(&work)?.1
    }

    fn attempt<T>(
        &self,
        work: impl Fn(&Opened) -> Result<T, HistoryError>,
    ) -> Result<(u64, Result<T, HistoryError>), HistoryError> {
        loop {
            let session = self.session.read().unwrap_or_else(PoisonError::into_inner);
            match &*session {
                Session::Open(opened) => {
                    return Ok((self.repairs.load(Ordering::Relaxed), work(opened)));
                }
                Session::Newer => return Err(HistoryError::Newer),
                Session::Closed => {}
            }
            drop(session);
            self.ensure_open(&mut self.exclusive())?;
        }
    }

    fn exclusive(&self) -> RwLockWriteGuard<'_, Session> {
        self.session.write().unwrap_or_else(PoisonError::into_inner)
    }

    fn ensure_open(&self, session: &mut Session) -> Result<(), HistoryError> {
        if !matches!(session, Session::Closed) {
            return Ok(());
        }
        let opened = match self.open() {
            Err(HistoryError::Corrupt) => {
                self.salvage_or_set_aside(session)?;
                self.open()
            }
            opened => opened,
        };
        *session = match opened {
            Ok(opened) => Session::Open(Box::new(opened)),
            Err(HistoryError::Newer) => {
                lock(&self.notices).raise(StoreNotice::Newer);
                Session::Newer
            }
            Err(error) => return Err(error),
        };
        Ok(())
    }

    fn open(&self) -> Result<Opened, HistoryError> {
        recover::finish_salvage(self.fs.as_ref(), &self.paths)?;
        let connections = schema::open(&self.paths, self.fs.as_ref())?;
        let opened = Opened {
            reader: Mutex::new(connections.reader),
            writer: Mutex::new(connections.writer),
            checked: AtomicBool::new(false),
        };
        if let Err(error) = self.settle(&opened) {
            tracing::warn!(code = "history_damaged_at_open", error = %error);
            recover::rebuild_index(&mut lock(&opened.writer))?;
            self.settle(&opened)?;
        }
        self.look_for_old_copy();
        Ok(opened)
    }

    fn settle(&self, opened: &Opened) -> Result<(), HistoryError> {
        let swept = recover::sweep(self.fs.as_ref(), &self.paths, &mut lock(&opened.writer));
        unless_corrupt(swept, "history_sweep_failed")?;
        let scrubbed = opened.scrub(|| {}).map(drop);
        unless_corrupt(scrubbed.map_err(HistoryError::from), "history_scrub_failed")
    }

    fn rebuild_index(&self, session: &mut Session) -> Result<(), HistoryError> {
        let Session::Open(opened) = session else {
            return self.ensure_open(session);
        };
        let rebuilt = recover::rebuild_index(&mut lock(&opened.writer));
        match rebuilt {
            Err(HistoryError::Corrupt) => self.replace_file(session),
            rebuilt => {
                rebuilt?;
                self.repairs.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
        }
    }

    fn replace_file(&self, session: &mut Session) -> Result<(), HistoryError> {
        if matches!(session, Session::Open(_)) {
            self.salvage_or_set_aside(session)?;
            self.repairs.fetch_add(1, Ordering::Relaxed);
        }
        self.ensure_open(session)
    }

    fn salvage_or_set_aside(&self, session: &mut Session) -> Result<(), HistoryError> {
        let salvaged = recover::salvage(self.fs.as_ref(), &self.paths, self.clock.as_ref());
        match salvaged {
            Ok(()) => *session = Session::Closed,
            Err(HistoryError::Corrupt) => {
                *session = Session::Closed;
                self.set_aside()?;
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }

    fn set_aside(&self) -> Result<(), HistoryError> {
        recover::set_aside(self.fs.as_ref(), &self.paths, self.clock.unix_ms())?;
        self.set_asides.fetch_add(1, Ordering::Relaxed);
        self.old_copy.store(true, Ordering::Relaxed);
        lock(&self.notices).raise(StoreNotice::Reset);
        Ok(())
    }

    fn look_for_old_copy(&self) {
        match recover::has_old_copy(self.fs.as_ref(), &self.paths) {
            Ok(found) => self.old_copy.store(found, Ordering::Relaxed),
            Err(error) => tracing::warn!(code = "history_old_copy_unknown", error = %error),
        }
    }

    fn read<T>(
        &self,
        work: impl Fn(&Connection) -> rusqlite::Result<T>,
    ) -> Result<T, HistoryError> {
        self.run(|opened| Ok(work(&lock(&opened.reader))?))
    }

    fn write<T>(
        &self,
        work: impl Fn(&Connection) -> rusqlite::Result<T>,
    ) -> Result<T, HistoryError> {
        self.run(|opened| transact(&mut lock(&opened.writer), |tx| Ok(work(tx)?)))
    }

    fn remove(
        &self,
        work: impl Fn(&Connection) -> rusqlite::Result<Vec<ItemFiles>>,
    ) -> Result<usize, HistoryError> {
        self.run(|opened| {
            let mut writer = lock(&opened.writer);
            let removed = transact(&mut writer, |tx| Ok(work(tx)?))?;
            self.unlink_all(&removed);
            Ok(removed.len())
        })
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

fn unless_corrupt(
    result: Result<(), HistoryError>,
    code: &'static str,
) -> Result<(), HistoryError> {
    match result {
        Err(HistoryError::Corrupt) => Err(HistoryError::Corrupt),
        Err(error) => {
            tracing::warn!(code, error = %error);
            Ok(())
        }
        Ok(()) => Ok(()),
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
    let app = row.source.map(|app| app.name.as_str());
    IndexedText::of(row.sensitive.is_some(), row.text, None, app)
}

fn room_for(tx: &Connection, incoming: u64) -> Result<Option<Vec<ItemId>>, HistoryError> {
    let images = query::images_oldest_first(tx)?;
    let total = images
        .iter()
        .fold(0_u64, |sum, image| sum.saturating_add(image.bytes));
    let removable: Vec<(ItemId, u64)> = images
        .iter()
        .filter(|image| !image.kept)
        .map(|image| (image.id, image.bytes))
        .collect();
    Ok(plan_image_room(
        total,
        incoming,
        IMAGE_BUDGET_BYTES,
        &removable,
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

#[cfg(all(test, unix))]
#[allow(dead_code)]
#[path = "../../tests/common/test_fs.rs"]
pub(crate) mod test_fs;
#[cfg(test)]
mod tests;
