use std::fs::{self, DirEntry};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use glintshot_platform::fs::make_file_private;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::{FilterFn, filter_fn};
use tracing_subscriber::fmt::format::FmtSpan;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

const LOG_FILE_PREFIX: &str = "glintshot";
const MAX_LOG_FILES: usize = 7;
const DEFAULT_FILTER: &str = "info";
const CRATES_THAT_LOG_ADDRESSES: [&str; 3] = ["tauri_plugin_updater", "reqwest", "hyper_util"];
const SECONDS_PER_DAY: u64 = 86_400;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LoggingError {
    #[error("log appender failed: {reason}")]
    Appender { reason: &'static str },
    #[error("a tracing subscriber is already installed")]
    AlreadyInitialised,
}

pub fn init(logs_dir: &Path) -> Result<WorkerGuard, LoggingError> {
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(LOG_FILE_PREFIX)
        .filename_suffix("log")
        .max_log_files(MAX_LOG_FILES)
        .build(logs_dir)
        .map_err(|_| LoggingError::Appender {
            reason: "rolling_file",
        })?;
    let (writer, guard) =
        tracing_appender::non_blocking(PrivateDailyLog::new(appender, logs_dir, utc_day));
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_span_events(FmtSpan::CLOSE)
        .with_ansi(false)
        .finish()
        .with(without_addresses())
        .try_init()
        .map_err(|_| LoggingError::AlreadyInitialised)?;
    make_log_files_private(logs_dir);
    Ok(guard)
}

fn without_addresses() -> FilterFn {
    filter_fn(|metadata| {
        let source = metadata.target().split("::").next();
        !source.is_some_and(|name| CRATES_THAT_LOG_ADDRESSES.contains(&name))
    })
}

fn utc_day() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() / SECONDS_PER_DAY)
}

struct PrivateDailyLog<W, D> {
    files: W,
    logs_dir: PathBuf,
    day: D,
    private_since: Option<u64>,
}

impl<W: Write, D: Fn() -> u64> PrivateDailyLog<W, D> {
    fn new(files: W, logs_dir: &Path, day: D) -> Self {
        Self {
            files,
            logs_dir: logs_dir.to_path_buf(),
            day,
            private_since: None,
        }
    }
}

impl<W: Write, D: Fn() -> u64> Write for PrivateDailyLog<W, D> {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        let day_before_write = (self.day)();
        let written = self.files.write(line)?;
        if self.private_since != Some((self.day)()) {
            self.private_since = Some(day_before_write);
            make_log_files_private(&self.logs_dir);
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.files.flush()
    }
}

fn make_log_files_private(logs_dir: &Path) {
    let warn = |error: &io::Error| {
        tracing::warn!(code = "log_file_permissions_failed", kind = ?error.kind());
    };
    let entries = match fs::read_dir(logs_dir) {
        Ok(entries) => entries,
        Err(error) => return warn(&error),
    };
    for entry in entries {
        if let Err(error) = entry.and_then(|entry| make_log_file_private(&entry)) {
            warn(&error);
        }
    }
}

fn make_log_file_private(entry: &DirEntry) -> io::Result<()> {
    let is_log = entry
        .file_name()
        .to_string_lossy()
        .starts_with(LOG_FILE_PREFIX);
    if is_log && entry.file_type()?.is_file() {
        make_file_private(&entry.path())?;
    }
    Ok(())
}

pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let thread = std::thread::current();
        tracing::error!(
            code = "panic",
            location = %location,
            thread = thread.name().unwrap_or("unnamed")
        );
    }));
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use glintshot_core::spans::SPAN_HOTKEY;

    use super::*;

    #[cfg(unix)]
    mod private_files {
        use std::cell::Cell;
        use std::fs::{OpenOptions, Permissions};
        use std::os::unix::fs::PermissionsExt;

        use super::*;

        struct PublicDailyFiles<'a> {
            dir: &'a Path,
            day: &'a Cell<u64>,
            day_after_write: Option<u64>,
        }

        impl Write for PublicDailyFiles<'_> {
            fn write(&mut self, line: &[u8]) -> io::Result<usize> {
                let path = self.dir.join(format!("glintshot.{}.log", self.day.get()));
                if !path.exists() {
                    fs::write(&path, b"")?;
                    fs::set_permissions(&path, Permissions::from_mode(0o644))?;
                }
                let written = OpenOptions::new().append(true).open(&path)?.write(line)?;
                if let Some(day) = self.day_after_write.take() {
                    self.day.set(day);
                }
                Ok(written)
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        fn mode(dir: &Path, day: u64) -> u32 {
            let path = dir.join(format!("glintshot.{day}.log"));
            fs::metadata(path).unwrap().permissions().mode() & 0o777
        }

        #[test]
        fn the_file_of_a_new_day_is_owner_only() {
            let dir = tempfile::tempdir().unwrap();
            let day = Cell::new(1);
            let files = PublicDailyFiles {
                dir: dir.path(),
                day: &day,
                day_after_write: None,
            };
            let mut log = PrivateDailyLog::new(files, dir.path(), || day.get());
            day.set(2);
            log.write_all(b"after midnight").unwrap();
            assert_eq!(mode(dir.path(), 2), 0o600);
        }

        #[test]
        fn the_file_of_a_new_day_is_owner_only_when_midnight_falls_into_a_write() {
            let dir = tempfile::tempdir().unwrap();
            let day = Cell::new(1);
            let files = PublicDailyFiles {
                dir: dir.path(),
                day: &day,
                day_after_write: Some(2),
            };
            let mut log = PrivateDailyLog::new(files, dir.path(), || day.get());
            log.write_all(b"before midnight").unwrap();
            log.write_all(b"after midnight").unwrap();
            assert_eq!(mode(dir.path(), 2), 0o600);
        }
    }

    #[derive(Clone, Default)]
    struct CapturedLog(Arc<Mutex<Vec<u8>>>);

    impl Write for CapturedLog {
        fn write(&mut self, line: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().write(line)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn log_files_that_cannot_be_made_private_are_reported_without_their_path() {
        let dir = tempfile::tempdir().unwrap();
        let captured = CapturedLog::default();
        let writer = captured.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .with_ansi(false)
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            make_log_files_private(&dir.path().join("missing-logs"));
        });
        let log = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
        assert!(
            log.contains("WARN") && log.contains("log_file_permissions_failed"),
            "{log}"
        );
        assert!(!log.contains("missing-logs"), "{log}");
    }

    #[test]
    fn no_directive_turns_on_the_crates_that_log_addresses() {
        let captured = CapturedLog::default();
        let writer = captured.clone();
        let directives = "trace,reqwest::connect=trace,hyper_util=trace,tauri_plugin_updater=trace";
        let subscriber = tracing_subscriber::fmt()
            .with_env_filter(EnvFilter::new(directives))
            .with_writer(move || writer.clone())
            .finish()
            .with(without_addresses());
        tracing::subscriber::with_default(subscriber, || {
            tracing::error!(target: "reqwest::connect", "SENTINEL");
            tracing::error!(target: "hyper_util::client::legacy", "SENTINEL");
            tracing::error!(target: "tauri_plugin_updater::updater", "SENTINEL");
            tracing::trace!("our own line");
        });
        let log = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
        assert!(log.contains("our own line"), "{log}");
        assert!(!log.contains("SENTINEL"), "{log}");
    }

    #[test]
    fn init_writes_span_durations_into_the_logs_dir_once() {
        let dir = tempfile::tempdir().unwrap();
        let guard = init(dir.path()).unwrap();
        tracing::info_span!(SPAN_HOTKEY, capture = 1).in_scope(|| ());
        drop(guard);
        let files: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1);
        let log = std::fs::read_to_string(&files[0]).unwrap();
        let closed = log
            .lines()
            .find(|line| line.contains("hotkey{capture=1}") && line.contains("close"))
            .unwrap_or_else(|| panic!("no closed span in {log}"));
        assert!(closed.contains("time.busy=") && closed.contains("time.idle="));
        assert!(matches!(
            init(dir.path()),
            Err(LoggingError::AlreadyInitialised)
        ));
    }
}
