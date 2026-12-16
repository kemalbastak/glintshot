use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{
    HistorySink, HistoryState, ItemId, PictureFailed, PictureLanguages, PictureReader, ShotHistory,
};
use crate::redact::Redacted;
use crate::shots::{Shot, ShotId};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Default)]
pub struct MockShotHistory {
    shots: Mutex<Vec<ShotId>>,
}

impl MockShotHistory {
    pub fn shots(&self) -> Vec<ShotId> {
        lock(&self.shots).clone()
    }
}

impl ShotHistory for MockShotHistory {
    fn record_shot(&self, shot: &Shot) {
        lock(&self.shots).push(shot.id);
    }
}

#[derive(Debug, Default)]
pub struct MockHistorySink {
    states: Mutex<Vec<HistoryState>>,
    texts: Mutex<Vec<ItemId>>,
}

impl MockHistorySink {
    pub fn states(&self) -> Vec<HistoryState> {
        lock(&self.states).clone()
    }

    pub fn texts_read(&self) -> Vec<ItemId> {
        lock(&self.texts).clone()
    }
}

impl HistorySink for MockHistorySink {
    fn changed(&self, state: &HistoryState) {
        lock(&self.states).push(*state);
    }

    fn text_read(&self, id: ItemId) {
        lock(&self.texts).push(id);
    }
}

pub type PictureAnswer = Result<Option<String>, PictureFailed>;
type PictureScript = dyn Fn(&[u8], &dyn Fn() -> bool) -> PictureAnswer + Send + Sync;

pub struct MockPictureReader {
    script: Mutex<Arc<PictureScript>>,
    reads: Mutex<Vec<(Vec<u8>, PictureLanguages)>>,
}

impl Default for MockPictureReader {
    fn default() -> Self {
        Self::answering(|_, _| Err(PictureFailed::Stopped))
    }
}

impl fmt::Debug for MockPictureReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MockPictureReader")
            .field("reads", &lock(&self.reads).len())
            .finish_non_exhaustive()
    }
}

impl MockPictureReader {
    pub fn answering(
        script: impl Fn(&[u8], &dyn Fn() -> bool) -> PictureAnswer + Send + Sync + 'static,
    ) -> Self {
        Self {
            script: Mutex::new(Arc::new(script)),
            reads: Mutex::default(),
        }
    }

    pub fn answer(
        &self,
        script: impl Fn(&[u8], &dyn Fn() -> bool) -> PictureAnswer + Send + Sync + 'static,
    ) {
        *lock(&self.script) = Arc::new(script);
    }

    pub fn reads(&self) -> Vec<Vec<u8>> {
        let reads = lock(&self.reads);
        reads.iter().map(|(png, _)| png.clone()).collect()
    }

    pub fn languages(&self) -> Vec<PictureLanguages> {
        let reads = lock(&self.reads);
        reads
            .iter()
            .map(|(_, languages)| languages.clone())
            .collect()
    }
}

impl PictureReader for MockPictureReader {
    fn read(
        &self,
        png: &[u8],
        languages: &PictureLanguages,
        go_on: &dyn Fn() -> bool,
    ) -> Result<Option<Redacted<String>>, PictureFailed> {
        let script = Arc::clone(&lock(&self.script));
        lock(&self.reads).push((png.to_vec(), languages.clone()));
        Ok(script(png, go_on)?.map(Redacted::new))
    }
}
