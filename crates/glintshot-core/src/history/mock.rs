use std::sync::{Mutex, PoisonError};

use super::{HistorySink, HistoryState, ShotHistory};
use crate::shots::{Shot, ShotId};

#[derive(Debug, Default)]
pub struct MockShotHistory {
    shots: Mutex<Vec<ShotId>>,
}

impl MockShotHistory {
    pub fn shots(&self) -> Vec<ShotId> {
        self.shots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl ShotHistory for MockShotHistory {
    fn record_shot(&self, shot: &Shot) {
        self.shots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(shot.id);
    }
}

#[derive(Debug, Default)]
pub struct MockHistorySink {
    states: Mutex<Vec<HistoryState>>,
}

impl MockHistorySink {
    pub fn states(&self) -> Vec<HistoryState> {
        self.states
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl HistorySink for MockHistorySink {
    fn changed(&self, state: &HistoryState) {
        self.states
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(*state);
    }
}
