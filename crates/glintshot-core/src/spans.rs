use std::time::Duration;

pub const SPAN_HOTKEY: &str = "hotkey";
pub const SPAN_CAPTURE: &str = "capture";
pub const SPAN_WINDOW_LIST: &str = "window_list";
pub const SPAN_OVERLAY_SHOW: &str = "overlay_show";
pub const SPAN_EXPORT: &str = "export";
pub const SPAN_OCR: &str = "ocr";
pub const SPAN_CLIPBOARD_WRITE: &str = "clipboard_write";
pub const SPAN_SAVE: &str = "save";
pub const SPAN_EDITOR_OPEN: &str = "editor_open";
pub const SPAN_CLIP_RECORD: &str = "clip_record";
pub const SPAN_SHELF_OPEN: &str = "shelf_open";
pub const SPAN_MAIN_THREAD: &str = "main_thread";
pub const MAIN_THREAD_BUDGET_MS: u64 = 16;

pub fn record_main_thread(op: &'static str, elapsed_ms: u64) {
    let span = tracing::info_span!(SPAN_MAIN_THREAD, op, main_thread_ms = elapsed_ms);
    let _entered = span.enter();
    warn_over_budget(op, elapsed_ms);
}

pub fn record_main_thread_poll(op: &'static str, elapsed_ms: u64) {
    let span = tracing::debug_span!(SPAN_MAIN_THREAD, op, main_thread_ms = elapsed_ms);
    let _entered = span.enter();
    warn_over_budget(op, elapsed_ms);
}

fn warn_over_budget(op: &'static str, elapsed_ms: u64) {
    if elapsed_ms > MAIN_THREAD_BUDGET_MS {
        tracing::warn!(op, main_thread_ms = elapsed_ms, "main_thread_over_budget");
    }
}

#[cfg(any(test, feature = "mock"))]
pub(crate) fn timed_main_thread<R>(op: &'static str, body: impl FnOnce() -> R) -> R {
    let started = std::time::Instant::now();
    let result = body();
    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    record_main_thread(op, elapsed_ms);
    result
}

pub fn record_export(export_ms: u32) {
    let span = tracing::info_span!(SPAN_EXPORT, export_ms);
    let _entered = span.enter();
}

pub fn record_editor_open(editor_open_ms: u64) {
    let span = tracing::info_span!(SPAN_EDITOR_OPEN, editor_open_ms);
    let _entered = span.enter();
}

pub fn record_clip(record_ms: u64) {
    let span = tracing::info_span!(SPAN_CLIP_RECORD, record_ms);
    let _entered = span.enter();
}

pub fn record_shelf_open(generation: u64, rows: usize, elapsed: Duration) {
    let shelf_open_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
    let span = tracing::info_span!(SPAN_SHELF_OPEN, generation, rows, shelf_open_ms);
    let _entered = span.enter();
}

#[cfg(test)]
pub(crate) mod trace_capture {
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex, Once, PoisonError};

    use tracing_subscriber::fmt::MakeWriter;
    use tracing_subscriber::fmt::format::FmtSpan;

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for Buffer {
        type Writer = Buffer;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    static UNTRACED_THREADS_SINK: Once = Once::new();

    fn route_untraced_threads_to_a_discarding_registry() {
        UNTRACED_THREADS_SINK.call_once(|| {
            let installed = tracing::subscriber::set_global_default(tracing_subscriber::registry());
            assert!(
                installed.is_ok(),
                "a global tracing subscriber was already installed"
            );
        });
    }

    pub(crate) fn capture_trace<R>(run: impl FnOnce() -> R) -> (R, String) {
        capture_trace_at(tracing::Level::TRACE, run)
    }

    pub(crate) fn capture_trace_at<R>(
        level: tracing::Level,
        run: impl FnOnce() -> R,
    ) -> (R, String) {
        route_untraced_threads_to_a_discarding_registry();
        let buffer = Buffer::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(buffer.clone())
            .with_ansi(false)
            .with_span_events(FmtSpan::CLOSE)
            .with_max_level(level)
            .finish();
        let result = tracing::subscriber::with_default(subscriber, run);
        let bytes = buffer.0.lock().unwrap().clone();
        (result, String::from_utf8(bytes).unwrap())
    }
}

#[cfg(test)]
mod tests {
    use tracing::Level;

    use super::trace_capture::{capture_trace, capture_trace_at};
    use super::*;

    #[test]
    fn main_thread_over_budget_warns() {
        let ((), at_budget) = capture_trace(|| record_main_thread("reactivate", 16));
        assert!(
            at_budget.contains("main_thread{op=\"reactivate\" main_thread_ms=16}"),
            "{at_budget}"
        );
        assert!(
            !at_budget.contains("main_thread_over_budget"),
            "{at_budget}"
        );

        let ((), over) = capture_trace(|| record_main_thread("reactivate", 17));
        let warning = over
            .lines()
            .find(|line| line.contains("main_thread_over_budget"))
            .unwrap_or_else(|| panic!("no warning in {over}"));
        assert!(warning.contains("WARN"), "{warning}");
        assert!(warning.contains("main_thread_ms=17"), "{warning}");
    }

    #[test]
    fn a_poll_is_a_debug_span_and_still_warns_over_budget() {
        let ((), debug) = capture_trace_at(Level::DEBUG, || record_main_thread_poll("poll", 16));
        assert!(
            debug.contains("main_thread{op=\"poll\" main_thread_ms=16}"),
            "{debug}"
        );

        let ((), quiet) = capture_trace_at(Level::INFO, || record_main_thread_poll("poll", 16));
        assert_eq!(quiet, "");

        let ((), over) = capture_trace_at(Level::INFO, || record_main_thread_poll("poll", 17));
        assert!(!over.contains("main_thread{"), "{over}");
        assert!(
            over.contains("WARN") && over.contains("main_thread_over_budget"),
            "{over}"
        );
        assert!(over.contains("main_thread_ms=17"), "{over}");
    }

    #[test]
    fn editor_open_span_carries_duration() {
        let ((), trace) = capture_trace(|| record_editor_open(120));
        assert!(trace.contains("editor_open{editor_open_ms=120}"), "{trace}");
    }

    #[test]
    fn export_span_carries_duration() {
        let ((), trace) = capture_trace(|| record_export(42));
        assert!(trace.contains("export{export_ms=42}"), "{trace}");
    }
}
