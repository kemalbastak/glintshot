use std::ops::Range;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, TransactionBehavior};

use crate::fs_port::{FsError, FsPort};

use super::model::{HistoryError, HistoryPaths};

pub(super) const VERSION: usize = 2;
const MIGRATIONS: [&str; VERSION] = [
    include_str!("migrations/001_init.sql"),
    include_str!("migrations/002_v05.sql"),
];
pub(super) const BUSY_TIMEOUT: Duration = Duration::from_secs(2);

pub(super) struct Connections {
    pub(super) writer: Connection,
    pub(super) reader: Connection,
}

pub(super) fn open(paths: &HistoryPaths, fs: &dyn FsPort) -> Result<Connections, HistoryError> {
    fs.ensure_dir(&paths.dir, true).map_err(cannot_open)?;
    match fs.write_new(&paths.db, &[], true) {
        Ok(()) | Err(FsError::AlreadyExists) => {}
        Err(error) => return Err(cannot_open(error)),
    }
    let reader = connect(&paths.db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let version = pending_from(&reader)?;
    for dir in [&paths.images, &paths.thumbs] {
        fs.ensure_dir(dir, true).map_err(cannot_open)?;
    }
    let mut writer = connect(&paths.db, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let journal: String =
        writer.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
    if journal != "wal" {
        return Err(HistoryError::Open);
    }
    writer.execute_batch(
        "PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON;",
    )?;
    migrate(&mut writer, version..VERSION)?;
    Ok(Connections { writer, reader })
}

pub(super) fn cannot_open(error: FsError) -> HistoryError {
    tracing::warn!(code = "history_open_failed", error = %error);
    match error {
        FsError::NoSpace => HistoryError::Full,
        _ => HistoryError::Open,
    }
}

pub(super) fn connect(db: &Path, access: OpenFlags) -> Result<Connection, HistoryError> {
    let flags = access | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(db, flags)?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    connection.execute_batch("PRAGMA cache_size = -2000; PRAGMA temp_store = MEMORY;")?;
    Ok(connection)
}

pub(super) fn pending_from(connection: &Connection) -> Result<usize, HistoryError> {
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let version = usize::try_from(version).map_err(|_| HistoryError::Corrupt)?;
    if version > VERSION {
        return Err(HistoryError::Newer);
    }
    Ok(version)
}

pub(super) fn migrate(writer: &mut Connection, versions: Range<usize>) -> Result<(), HistoryError> {
    let steps = MIGRATIONS.iter().enumerate();
    for (index, sql) in steps.take(versions.end).skip(versions.start) {
        let tx = writer.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", index as i64 + 1)?;
        tx.commit()?;
    }
    Ok(())
}
