use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{
    ChangeToken, ClipSample, ClipSubscription, ClipTick, ClipboardBackend, ClipboardError,
    ClipboardEvents, ClipboardFormat, ClipboardRead, ClipboardWrite, PasteError, PasteInjector,
    PasteMode, PrivacyMarkers,
};
use crate::errors::PlatformError;
use crate::spans::timed_main_thread;
use crate::system::AppIdentity;
use crate::system::mock::{CallHook, Calls};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, PartialEq, Eq)]
pub struct ClipboardRecord {
    pub entries: Vec<(ClipboardFormat, Vec<u8>)>,
    pub markers: PrivacyMarkers,
}

impl fmt::Debug for ClipboardRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let entries: Vec<(&ClipboardFormat, usize)> = self
            .entries
            .iter()
            .map(|(format, bytes)| (format, bytes.len()))
            .collect();
        f.debug_struct("ClipboardRecord")
            .field("entries", &entries)
            .field("markers", &self.markers)
            .finish()
    }
}

#[derive(Default)]
struct ClipboardState {
    token: i64,
    content: Vec<(ClipboardFormat, Vec<u8>)>,
    writes: Vec<ClipboardRecord>,
    fail: Option<ClipboardError>,
    read_fail: Option<ClipboardError>,
}

#[derive(Default)]
pub struct MockClipboard {
    state: Mutex<ClipboardState>,
    calls: Calls,
}

impl fmt::Debug for MockClipboard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = lock(&self.state);
        f.debug_struct("MockClipboard")
            .field("token", &state.token)
            .field("writes", &state.writes.len())
            .finish()
    }
}

impl MockClipboard {
    pub fn set_hook(&self, hook: CallHook) {
        self.calls.set_hook(hook);
    }

    pub fn set_fail(&self, error: Option<ClipboardError>) {
        lock(&self.state).fail = error;
    }

    pub fn set_read_fail(&self, error: Option<ClipboardError>) {
        lock(&self.state).read_fail = error;
    }

    pub fn copy(&self, entries: Vec<(ClipboardFormat, Vec<u8>)>) -> ChangeToken {
        let mut state = lock(&self.state);
        state.token += 1;
        state.content = entries;
        ChangeToken(state.token)
    }

    pub fn add_format(&self, name: &str) {
        let format = ClipboardFormat::Custom(name.to_owned());
        lock(&self.state).content.push((format, Vec::new()));
    }

    pub fn writes(&self) -> Vec<ClipboardRecord> {
        lock(&self.state).writes.clone()
    }
}

impl ClipboardBackend for MockClipboard {
    fn change_token(&self) -> Result<ChangeToken, ClipboardError> {
        Ok(ChangeToken(lock(&self.state).token))
    }

    fn available_formats(&self) -> Result<Vec<ClipboardFormat>, ClipboardError> {
        Ok(lock(&self.state)
            .content
            .iter()
            .map(|(format, _)| format.clone())
            .collect())
    }

    fn read(
        &self,
        format: &ClipboardFormat,
        max_len: usize,
    ) -> Result<Option<ClipboardRead>, ClipboardError> {
        let state = lock(&self.state);
        if let Some(error) = state.read_fail.clone() {
            return Err(error);
        }
        Ok(state
            .content
            .iter()
            .find(|(offered, _)| offered == format)
            .map(|(_, bytes)| ClipboardRead::limited(format, bytes, max_len)))
    }

    fn write(&self, data: &ClipboardWrite<'_>) -> Result<ChangeToken, ClipboardError> {
        self.calls.tell("clipboard_write");
        timed_main_thread("clipboard_write", || {
            let mut state = lock(&self.state);
            if let Some(error) = state.fail.clone() {
                return Err(error);
            }
            state.token += 1;
            state.content = data
                .entries
                .iter()
                .map(|(format, bytes)| (format.clone(), bytes.to_vec()))
                .collect();
            let record = ClipboardRecord {
                entries: state.content.clone(),
                markers: data.markers,
            };
            state.writes.push(record);
            Ok(ChangeToken(state.token))
        })
    }
}

struct EventsState {
    ticks: Vec<(u64, ClipTick)>,
    subscribed: u64,
    sample: Result<ClipSample, PlatformError>,
}

pub struct MockClipboardEvents {
    max_gap_ms: Option<u64>,
    state: Arc<Mutex<EventsState>>,
}

impl fmt::Debug for MockClipboardEvents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MockClipboardEvents")
            .field("max_gap_ms", &self.max_gap_ms)
            .field("subscribed", &self.is_subscribed())
            .finish()
    }
}

impl MockClipboardEvents {
    pub fn new(max_gap_ms: Option<u64>) -> Self {
        Self {
            max_gap_ms,
            state: Arc::new(Mutex::new(EventsState {
                ticks: Vec::new(),
                subscribed: 0,
                sample: Ok(ClipSample {
                    token: ChangeToken(0),
                    apps: Vec::new(),
                }),
            })),
        }
    }

    pub fn tick(&self) {
        let ticks: Vec<ClipTick> = lock(&self.state)
            .ticks
            .iter()
            .map(|(_, tick)| Arc::clone(tick))
            .collect();
        for tick in ticks {
            tick();
        }
    }

    pub fn set_sample(&self, sample: Result<ClipSample, PlatformError>) {
        lock(&self.state).sample = sample;
    }

    pub fn is_subscribed(&self) -> bool {
        !lock(&self.state).ticks.is_empty()
    }
}

struct MockTicks {
    id: u64,
    state: Arc<Mutex<EventsState>>,
}

impl Drop for MockTicks {
    fn drop(&mut self) {
        lock(&self.state).ticks.retain(|(id, _)| *id != self.id);
    }
}

impl ClipboardEvents for MockClipboardEvents {
    fn subscribe(&self, tick: ClipTick) -> Result<ClipSubscription, PlatformError> {
        let mut state = lock(&self.state);
        state.subscribed += 1;
        let id = state.subscribed;
        state.ticks.push((id, tick));
        Ok(ClipSubscription {
            max_gap_ms: self.max_gap_ms,
            guard: Box::new(MockTicks {
                id,
                state: Arc::clone(&self.state),
            }),
        })
    }

    fn sample(&self) -> Result<ClipSample, PlatformError> {
        lock(&self.state).sample.clone()
    }
}

#[derive(Debug)]
struct PasteState {
    available: bool,
    fail: Option<PasteError>,
    pastes: Vec<(i32, PasteMode)>,
}

#[derive(Debug)]
pub struct MockPasteInjector {
    state: Mutex<PasteState>,
    calls: Calls,
}

impl MockPasteInjector {
    pub fn new(available: bool) -> Self {
        Self {
            state: Mutex::new(PasteState {
                available,
                fail: None,
                pastes: Vec::new(),
            }),
            calls: Calls::default(),
        }
    }

    pub fn set_hook(&self, hook: CallHook) {
        self.calls.set_hook(hook);
    }

    pub fn set_fail(&self, error: Option<PasteError>) {
        lock(&self.state).fail = error;
    }

    pub fn pastes(&self) -> Vec<(i32, PasteMode)> {
        lock(&self.state).pastes.clone()
    }
}

impl PasteInjector for MockPasteInjector {
    fn is_available(&self) -> Result<bool, PasteError> {
        Ok(lock(&self.state).available)
    }

    fn paste(&self, target: &AppIdentity, mode: PasteMode) -> Result<(), PasteError> {
        self.calls.tell("paste");
        let mut state = lock(&self.state);
        if !state.available {
            return Err(PasteError::AccessibilityDenied);
        }
        if let Some(error) = state.fail {
            return Err(error);
        }
        state.pastes.push((target.pid, mode));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spans::trace_capture::capture_trace;

    #[test]
    fn mock_clipboard_write_read_and_main_thread() {
        let mock = MockClipboard::default();
        let clipboard: &dyn ClipboardBackend = &mock;
        let png = b"\x89PNG-SENTINEL".to_vec();
        let write = ClipboardWrite {
            entries: vec![
                (ClipboardFormat::Png, png.as_slice()),
                (ClipboardFormat::Tiff, &b"II*\0"[..]),
            ],
            markers: PrivacyMarkers::default(),
        };
        assert!(!format!("{write:?}").contains("SENTINEL"));

        let (token, trace) = capture_trace(|| clipboard.write(&write));
        assert_eq!(token, Ok(ChangeToken(1)));
        assert_eq!(clipboard.change_token(), Ok(ChangeToken(1)));
        assert!(
            trace.contains("main_thread{op=\"clipboard_write\""),
            "{trace}"
        );
        assert!(!trace.contains("SENTINEL"), "{trace}");

        assert_eq!(
            clipboard.available_formats(),
            Ok(vec![ClipboardFormat::Png, ClipboardFormat::Tiff])
        );
        assert_eq!(
            clipboard.read(&ClipboardFormat::Png, 64),
            Ok(Some(ClipboardRead {
                bytes: png.clone(),
                full_len: png.len(),
            }))
        );
        assert_eq!(clipboard.read(&ClipboardFormat::PlainText, 64), Ok(None));

        mock.set_fail(Some(ClipboardError::WriteRejected));
        assert_eq!(clipboard.write(&write), Err(ClipboardError::WriteRejected));
        assert_eq!(clipboard.change_token(), Ok(ChangeToken(1)));
        assert_eq!(mock.writes().len(), 1);
    }

    #[test]
    fn a_copy_of_another_app_replaces_the_content_and_is_no_write() {
        let mock = MockClipboard::default();
        mock.write(&ClipboardWrite {
            entries: vec![(ClipboardFormat::Png, &b"png"[..])],
            markers: PrivacyMarkers::default(),
        })
        .unwrap();
        let token = mock.copy(vec![(ClipboardFormat::PlainText, b"text".to_vec())]);
        assert_eq!(token, ChangeToken(2));
        assert_eq!(mock.change_token(), Ok(token));
        assert_eq!(
            mock.available_formats(),
            Ok(vec![ClipboardFormat::PlainText])
        );
        assert_eq!(mock.writes().len(), 1);

        mock.set_read_fail(Some(ClipboardError::Denied));
        assert_eq!(
            mock.read(&ClipboardFormat::PlainText, 9),
            Err(ClipboardError::Denied)
        );
        mock.set_read_fail(None);
        let read = mock.read(&ClipboardFormat::PlainText, 9).unwrap().unwrap();
        assert_eq!(read.bytes, b"text");
    }

    #[test]
    fn mock_events_tick_until_the_guard_is_dropped() {
        let mock = MockClipboardEvents::new(Some(1000));
        let seen = Arc::new(Mutex::new(0));
        let count = Arc::clone(&seen);
        let subscription = mock
            .subscribe(Arc::new(move || *lock(&count) += 1))
            .unwrap();
        assert_eq!(subscription.max_gap_ms, Some(1000));
        assert!(mock.is_subscribed());
        mock.tick();
        assert_eq!(*lock(&seen), 1);

        drop(subscription);
        assert!(!mock.is_subscribed());
        mock.tick();
        assert_eq!(*lock(&seen), 1);

        let unavailable = PlatformError::Unavailable {
            operation: "clipboard_sample",
        };
        mock.set_sample(Err(unavailable));
        assert_eq!(mock.sample(), Err(unavailable));
    }

    #[test]
    fn mock_paste_injector_records_target_and_mode() {
        let mock = MockPasteInjector::new(true);
        let injector: &dyn PasteInjector = &mock;
        let target = AppIdentity {
            pid: 501,
            name: "TextEdit".to_owned(),
            app_id: None,
        };
        assert_eq!(injector.is_available(), Ok(true));
        assert_eq!(injector.paste(&target, PasteMode::PlainText), Ok(()));
        mock.set_fail(Some(PasteError::SecureInput));
        assert_eq!(
            injector.paste(&target, PasteMode::Normal),
            Err(PasteError::SecureInput)
        );
        assert_eq!(mock.pastes(), [(501, PasteMode::PlainText)]);

        let denied = MockPasteInjector::new(false);
        assert_eq!(
            denied.paste(&target, PasteMode::Normal),
            Err(PasteError::AccessibilityDenied)
        );
    }
}
