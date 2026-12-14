use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, ffi};

use crate::fs_port::{FsError, FsPort};
use crate::history::ItemId;

use super::files::unlink;
use super::model::{HistoryError, HistoryPaths};
use super::query;
use super::{lock, schema, stored_file, transact};

const LISTING_ROOM: usize = 10_000;
const WAL_AND_SHM: [&str; 2] = ["-wal", "-shm"];
pub(super) const MERGE_PAGES: i64 = 64;

pub(super) fn sweep(
    fs: &dyn FsPort,
    paths: &HistoryPaths,
    writer: &mut Connection,
) -> Result<(), HistoryError> {
    let stored = query::image_files(writer)?;
    let room = stored.len().saturating_add(LISTING_ROOM);
    let images = listing(fs, &paths.images, room);
    let thumbs = listing(fs, &paths.thumbs, room);
    let lost: HashSet<ItemId> = match &images {
        Some(images) => stored
            .iter()
            .filter(|(_, files)| is_lost(fs, &paths.images, files.image.as_deref(), images))
            .map(|(id, _)| *id)
            .collect(),
        None => HashSet::new(),
    };
    if !lost.is_empty() {
        let ids: Vec<ItemId> = lost.iter().copied().collect();
        transact(writer, |tx| Ok(query::delete_all(tx, &ids)?))?;
        tracing::warn!(code = "history_rows_without_image", rows = ids.len());
    }
    let kept = || stored.iter().filter(|(id, _)| !lost.contains(id));
    let images_of_rows = file_names(kept().map(|(_, files)| files.image.as_deref()));
    let thumbs_of_rows = file_names(kept().map(|(_, files)| files.thumb.as_deref()));
    for (listed, known) in [(images, images_of_rows), (thumbs, thumbs_of_rows)] {
        for path in listed.into_iter().flatten() {
            if path.file_name().is_some_and(|name| !known.contains(name)) {
                unlink(fs, &path);
            }
        }
    }
    Ok(())
}

fn listing(fs: &dyn FsPort, dir: &Path, room: usize) -> Option<HashSet<PathBuf>> {
    match fs.list_files(dir, room) {
        Ok(paths) => Some(paths.into_iter().collect()),
        Err(error) => {
            tracing::warn!(code = "history_sweep_listing_failed", error = %error);
            None
        }
    }
}

fn is_lost(fs: &dyn FsPort, dir: &Path, stored: Option<&str>, listed: &HashSet<PathBuf>) -> bool {
    stored
        .and_then(|stored| stored_file(dir, stored))
        .is_some_and(|path| !listed.contains(&path) && fs.stamp(&path) == Err(FsError::NotFound))
}

fn file_names<'a>(stored: impl Iterator<Item = Option<&'a str>>) -> HashSet<&'a OsStr> {
    stored
        .flatten()
        .filter_map(|path| Path::new(path).file_name())
        .collect()
}

pub(super) fn merge_index(writer: &Connection, pages: i64) -> rusqlite::Result<bool> {
    let before = writer.total_changes();
    writer
        .prepare_cached("INSERT INTO items_fts (items_fts, rank) VALUES ('merge', ?1)")?
        .execute([pages])?;
    Ok(writer.total_changes() - before >= 2)
}

pub(super) fn truncate_wal(
    writer: &Connection,
    reader: &Mutex<Connection>,
) -> rusqlite::Result<bool> {
    let _idle_reader = lock(reader);
    writer.busy_timeout(Duration::ZERO)?;
    let busy = writer.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0));
    writer.busy_timeout(schema::BUSY_TIMEOUT)?;
    busy.map(|busy: bool| !busy)
}

pub(super) fn check(paths: &HistoryPaths) -> Result<(), HistoryError> {
    let reader = schema::connect(paths, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    require_ok(&reader, "PRAGMA quick_check(1)")
}

pub(super) fn rebuild_index(writer: &mut Connection) -> Result<(), HistoryError> {
    require_ok(writer, "PRAGMA quick_check(items)")?;
    transact(writer, |tx| Ok(query::rebuild_index(tx)?)).inspect_err(|error| {
        tracing::warn!(code = "history_index_rebuild_failed", error = %error);
    })?;
    tracing::warn!(code = "history_index_rebuilt");
    Ok(())
}

fn require_ok(db: &Connection, check: &str) -> Result<(), HistoryError> {
    let first: String = db.query_row(check, [], |row| row.get(0))?;
    (first == "ok").then_some(()).ok_or(HistoryError::Corrupt)
}

pub(super) fn set_aside(
    fs: &dyn FsPort,
    paths: &HistoryPaths,
    now: u64,
) -> Result<(), HistoryError> {
    let ends = WAL_AND_SHM.into_iter().chain([""]);
    let mut stamp = now;
    let aside = loop {
        let aside = beside(&paths.db, &format!(".corrupt-{stamp}"));
        let mut taken = false;
        for end in ends.clone() {
            taken |= fs
                .exists(&beside(&aside, end))
                .map_err(schema::cannot_open)?;
        }
        if !taken {
            break aside;
        }
        stamp += 1;
    };
    for end in ends {
        match fs.rename(&beside(&paths.db, end), &beside(&aside, end)) {
            Err(FsError::NotFound) if !end.is_empty() => {}
            moved => moved.map_err(schema::cannot_open)?,
        }
    }
    tracing::warn!(code = "history_set_aside", unix_ms = stamp);
    Ok(())
}

fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(end);
    PathBuf::from(name)
}

pub(super) fn has_old_copy(fs: &dyn FsPort, paths: &HistoryPaths) -> Result<bool, FsError> {
    let listed = fs.list_files(&paths.dir, LISTING_ROOM)?;
    Ok(listed.iter().any(|path| is_old_copy(paths, path)))
}

fn is_old_copy(paths: &HistoryPaths, path: &Path) -> bool {
    let prefix = beside(&paths.db, ".corrupt-");
    match (path.file_name(), prefix.file_name()) {
        (Some(name), Some(prefix)) => name
            .as_encoded_bytes()
            .starts_with(prefix.as_encoded_bytes()),
        _ => false,
    }
}

pub(super) fn clear(
    fs: &dyn FsPort,
    paths: &HistoryPaths,
    writer: &mut Connection,
    reader: &Mutex<Connection>,
    keep_pinned: bool,
) -> Result<(), HistoryError> {
    transact(writer, |tx| Ok(query::delete_for_clear(tx, keep_pinned)?))?;
    if keep_pinned {
        writer.execute("INSERT INTO items_fts (items_fts) VALUES ('optimize')", [])?;
    }
    let stored = query::image_files(writer)?;
    let images = file_names(stored.iter().map(|(_, files)| files.image.as_deref()));
    let thumbs = file_names(stored.iter().map(|(_, files)| files.thumb.as_deref()));
    let without_row = |known: &HashSet<&OsStr>, path: &Path| {
        path.file_name().is_some_and(|name| !known.contains(name))
    };
    let room = stored.len().saturating_add(LISTING_ROOM);
    let removed = [
        remove_all(fs, &paths.images, room, |path| without_row(&images, path)),
        remove_all(fs, &paths.thumbs, room, |path| without_row(&thumbs, path)),
        remove_all(fs, &paths.dir, room, |path| is_old_copy(paths, path)),
    ];
    writer.execute_batch("VACUUM")?;
    if !truncate_wal(writer, reader)? {
        return Err(HistoryError::Db {
            code: ffi::SQLITE_BUSY,
        });
    }
    Ok(removed.into_iter().collect::<Result<(), FsError>>()?)
}

pub(super) fn wipe(fs: &dyn FsPort, paths: &HistoryPaths) -> Result<(), FsError> {
    let images = remove_all(fs, &paths.images, LISTING_ROOM, |_| true);
    let thumbs = remove_all(fs, &paths.thumbs, LISTING_ROOM, |_| true);
    for end in WAL_AND_SHM {
        match fs.remove_file(&beside(&paths.db, end)) {
            Ok(()) | Err(FsError::NotFound) => {}
            Err(error) => return Err(error),
        }
    }
    remove_all(fs, &paths.dir, LISTING_ROOM, |_| true)?;
    images.and(thumbs)
}

fn remove_all(
    fs: &dyn FsPort,
    dir: &Path,
    room: usize,
    unwanted: impl Fn(&Path) -> bool,
) -> Result<(), FsError> {
    loop {
        let mut listed = match fs.list_files(dir, room) {
            Err(FsError::NotFound) => return Ok(()),
            listed => listed?,
        };
        listed.retain(|path| unwanted(path));
        let failures: Vec<FsError> = listed
            .iter()
            .filter_map(|path| fs.remove_file(path).err())
            .collect();
        match failures.first() {
            Some(error) if failures.len() == listed.len() => return Err(*error),
            _ if listed.is_empty() => return Ok(()),
            _ => {}
        }
    }
}
