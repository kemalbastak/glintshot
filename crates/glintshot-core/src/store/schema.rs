use std::time::Duration;

use rusqlite::{Connection, OpenFlags, TransactionBehavior};

use crate::fs_port::{FsError, FsPort};

use super::model::{HistoryError, HistoryPaths};

const MIGRATIONS: [&str; 1] = [include_str!("migrations/001_init.sql")];
const BUSY_TIMEOUT: Duration = Duration::from_secs(2);

pub(super) struct Connections {
    pub(super) writer: Connection,
    pub(super) reader: Connection,
}

pub(super) fn open(paths: &HistoryPaths, fs: &dyn FsPort) -> Result<Connections, HistoryError> {
    for dir in [&paths.dir, &paths.images, &paths.thumbs] {
        fs.ensure_dir(dir, true)?;
    }
    match fs.write_new(&paths.db, &[], true) {
        Ok(()) | Err(FsError::AlreadyExists) => {}
        Err(error) => return Err(error.into()),
    }
    let reader = connect(paths, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let version = pending_from(&reader)?;
    let mut writer = connect(paths, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let journal: String =
        writer.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
    if journal != "wal" {
        return Err(HistoryError::Open);
    }
    writer.execute_batch(
        "PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON;",
    )?;
    migrate(&mut writer, version)?;
    Ok(Connections { writer, reader })
}

fn connect(paths: &HistoryPaths, access: OpenFlags) -> Result<Connection, HistoryError> {
    let flags = access | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(&paths.db, flags)?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    connection.execute_batch("PRAGMA cache_size = -2000;")?;
    Ok(connection)
}

fn pending_from(connection: &Connection) -> Result<usize, HistoryError> {
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let version = usize::try_from(version).map_err(|_| HistoryError::Corrupt)?;
    if version > MIGRATIONS.len() {
        return Err(HistoryError::Newer);
    }
    Ok(version)
}

pub(super) fn migrate(writer: &mut Connection, from: usize) -> Result<(), HistoryError> {
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(from) {
        let tx = writer.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", index as i64 + 1)?;
        tx.commit()?;
    }
    Ok(())
}
