use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::clipboard::{
    ChangeToken, ClipboardBackend, ClipboardError, ClipboardFormat, ClipboardRead, ClipboardWrite,
};

const KEPT_TOKENS: usize = 8;

pub struct TrackedClipboard {
    inner: Arc<dyn ClipboardBackend>,
    own: Mutex<VecDeque<ChangeToken>>,
}

impl fmt::Debug for TrackedClipboard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TrackedClipboard")
            .field("own", &self.own().len())
            .finish_non_exhaustive()
    }
}

impl TrackedClipboard {
    pub fn new(inner: Arc<dyn ClipboardBackend>) -> Self {
        Self {
            inner,
            own: Mutex::new(VecDeque::with_capacity(KEPT_TOKENS)),
        }
    }

    pub fn is_own(&self, token: ChangeToken) -> bool {
        self.own().contains(&token)
    }

    fn own(&self) -> MutexGuard<'_, VecDeque<ChangeToken>> {
        self.own.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ClipboardBackend for TrackedClipboard {
    fn change_token(&self) -> Result<ChangeToken, ClipboardError> {
        self.inner.change_token()
    }

    fn available_formats(&self) -> Result<Vec<ClipboardFormat>, ClipboardError> {
        self.inner.available_formats()
    }

    fn read(
        &self,
        format: &ClipboardFormat,
        max_len: usize,
    ) -> Result<Option<ClipboardRead>, ClipboardError> {
        self.inner.read(format, max_len)
    }

    fn write(&self, data: &ClipboardWrite<'_>) -> Result<ChangeToken, ClipboardError> {
        let mut own = self.own();
        let token = self.inner.write(data)?;
        if own.len() == KEPT_TOKENS {
            own.pop_front();
        }
        own.push_back(token);
        Ok(token)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::thread;

    use super::*;
    use crate::clipboard::PrivacyMarkers;
    use crate::clipboard::mock::MockClipboard;

    const RACE_ROUNDS: usize = 200;

    fn text(bytes: &[u8]) -> ClipboardWrite<'_> {
        ClipboardWrite {
            entries: vec![(ClipboardFormat::PlainText, bytes)],
            markers: PrivacyMarkers::default(),
        }
    }

    fn tracked() -> (Arc<MockClipboard>, TrackedClipboard) {
        let mock = Arc::new(MockClipboard::default());
        let tracked = TrackedClipboard::new(mock.clone());
        (mock, tracked)
    }

    #[test]
    fn own_write_is_known_and_a_copy_of_another_app_is_not() {
        let (mock, tracked) = tracked();
        let before = mock.copy(vec![(ClipboardFormat::PlainText, b"theirs".to_vec())]);
        let own = tracked.write(&text(b"ours")).unwrap();
        let after = mock.copy(vec![(ClipboardFormat::PlainText, b"ours".to_vec())]);

        assert!(tracked.is_own(own));
        assert!(!tracked.is_own(before));
        assert!(!tracked.is_own(after));
        assert_eq!(tracked.change_token(), Ok(after));
        assert_eq!(
            tracked.available_formats(),
            Ok(vec![ClipboardFormat::PlainText])
        );
        let read = tracked
            .read(&ClipboardFormat::PlainText, 2)
            .unwrap()
            .unwrap();
        assert_eq!((read.bytes.as_slice(), read.full_len), (&b"ou"[..], 4));
    }

    #[test]
    fn failed_write_keeps_no_token() {
        let (mock, tracked) = tracked();
        let theirs = mock.copy(vec![(ClipboardFormat::PlainText, b"theirs".to_vec())]);
        mock.set_fail(Some(ClipboardError::WriteRejected));
        assert_eq!(
            tracked.write(&text(b"ours")),
            Err(ClipboardError::WriteRejected)
        );
        assert!(!tracked.is_own(theirs));
        assert!(!tracked.is_own(ChangeToken(theirs.0 + 1)));

        mock.set_fail(None);
        let own = tracked.write(&text(b"ours")).unwrap();
        assert!(tracked.is_own(own));
    }

    #[test]
    fn last_eight_own_writes_are_known() {
        let (_mock, tracked) = tracked();
        let tokens: Vec<ChangeToken> = (0..9)
            .map(|_| tracked.write(&text(b"ours")).unwrap())
            .collect();
        assert!(!tracked.is_own(tokens[0]));
        for token in &tokens[1..] {
            assert!(tracked.is_own(*token), "{token:?}");
        }
    }

    struct WriteInFlight {
        token: AtomicI64,
        visible: Barrier,
    }

    impl ClipboardBackend for WriteInFlight {
        fn change_token(&self) -> Result<ChangeToken, ClipboardError> {
            Ok(ChangeToken(self.token.load(Ordering::SeqCst)))
        }

        fn available_formats(&self) -> Result<Vec<ClipboardFormat>, ClipboardError> {
            Ok(Vec::new())
        }

        fn read(
            &self,
            _format: &ClipboardFormat,
            _max_len: usize,
        ) -> Result<Option<ClipboardRead>, ClipboardError> {
            Ok(None)
        }

        fn write(&self, _data: &ClipboardWrite<'_>) -> Result<ChangeToken, ClipboardError> {
            let token = self.token.fetch_add(1, Ordering::SeqCst) + 1;
            self.visible.wait();
            for _ in 0..100 {
                thread::yield_now();
            }
            Ok(ChangeToken(token))
        }
    }

    #[test]
    fn a_reader_never_sees_an_own_token_as_foreign_while_the_write_runs() {
        for round in 0..RACE_ROUNDS {
            let inner = Arc::new(WriteInFlight {
                token: AtomicI64::new(0),
                visible: Barrier::new(2),
            });
            let tracked = Arc::new(TrackedClipboard::new(inner.clone()));
            let writer = {
                let tracked = Arc::clone(&tracked);
                thread::spawn(move || tracked.write(&text(b"ours")).unwrap())
            };
            inner.visible.wait();
            let seen = tracked.change_token().unwrap();
            assert!(tracked.is_own(seen), "round {round}");
            assert_eq!(writer.join().unwrap(), seen);
        }
    }
}
