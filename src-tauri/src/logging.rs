use std::path::Path;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::format::FmtSpan;

const MAX_LOG_FILES: usize = 7;
const DEFAULT_FILTER: &str = "info";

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
        .filename_prefix("glintshot")
        .filename_suffix("log")
        .max_log_files(MAX_LOG_FILES)
        .build(logs_dir)
        .map_err(|_| LoggingError::Appender {
            reason: "rolling_file",
        })?;
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_span_events(FmtSpan::CLOSE)
        .with_ansi(false)
        .try_init()
        .map_err(|_| LoggingError::AlreadyInitialised)?;
    Ok(guard)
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
    use glintshot_core::spans::SPAN_HOTKEY;

    use super::*;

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
