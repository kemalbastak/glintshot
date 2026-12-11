use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::{
    ChangeToken, ClipboardBackend, ClipboardError, ClipboardFormat, ClipboardWrite, PasteError,
    PasteInjector, PasteMode, PrivacyMarkers,
};
use crate::spans::timed_main_thread;
use crate::system::AppIdentity;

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
    writes: Vec<ClipboardRecord>,
    fail: Option<ClipboardError>,
}

#[derive(Default)]
pub struct MockClipboard {
    state: Mutex<ClipboardState>,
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
    pub fn set_fail(&self, error: Option<ClipboardError>) {
        lock(&self.state).fail = error;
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
            .writes
            .last()
            .map(|record| record.entries.iter().map(|(f, _)| f.clone()).collect())
            .unwrap_or_default())
    }

    fn read(
        &self,
        format: &ClipboardFormat,
        max_len: usize,
    ) -> Result<Option<Vec<u8>>, ClipboardError> {
        let state = lock(&self.state);
        let Some(bytes) = state.writes.last().and_then(|record| {
            record
                .entries
                .iter()
                .find(|(f, _)| f == format)
                .map(|(_, bytes)| bytes)
        }) else {
            return Ok(None);
        };
        if bytes.len() > max_len {
            return Err(ClipboardError::TooLarge { len: bytes.len() });
        }
        Ok(Some(bytes.clone()))
    }

    fn write(&self, data: &ClipboardWrite<'_>) -> Result<ChangeToken, ClipboardError> {
        timed_main_thread("clipboard_write", || {
            let mut state = lock(&self.state);
            if let Some(error) = state.fail.clone() {
                return Err(error);
            }
            state.token += 1;
            state.writes.push(ClipboardRecord {
                entries: data
                    .entries
                    .iter()
                    .map(|(format, bytes)| (format.clone(), bytes.to_vec()))
                    .collect(),
                markers: data.markers,
            });
            Ok(ChangeToken(state.token))
        })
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
}

impl MockPasteInjector {
    pub fn new(available: bool) -> Self {
        Self {
            state: Mutex::new(PasteState {
                available,
                fail: None,
                pastes: Vec::new(),
            }),
        }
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
            Ok(Some(png.clone()))
        );
        assert_eq!(
            clipboard.read(&ClipboardFormat::Png, png.len() - 1),
            Err(ClipboardError::TooLarge { len: png.len() })
        );
        assert_eq!(clipboard.read(&ClipboardFormat::PlainText, 64), Ok(None));

        mock.set_fail(Some(ClipboardError::WriteRejected));
        assert_eq!(clipboard.write(&write), Err(ClipboardError::WriteRejected));
        assert_eq!(clipboard.change_token(), Ok(ChangeToken(1)));
        assert_eq!(mock.writes().len(), 1);
    }

    #[test]
    fn mock_paste_injector_records_target_and_mode() {
        let mock = MockPasteInjector::new(true);
        let injector: &dyn PasteInjector = &mock;
        let target = AppIdentity {
            pid: 501,
            name: "TextEdit".to_owned(),
            bundle_id: None,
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
