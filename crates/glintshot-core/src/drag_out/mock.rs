use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::{CardTimer, DragEnd, DragError, DragPreview, DragSource};
use crate::shots::ShotId;

type OnEnd = Box<dyn FnOnce(DragEnd) + Send>;
type Hook = Box<dyn FnOnce() + Send>;

#[derive(Debug, Clone, PartialEq)]
pub struct BegunDrag {
    pub file: PathBuf,
    pub preview: DragPreview,
}

#[derive(Default)]
struct State {
    is_active: bool,
    fail: Option<DragError>,
    end_at_once: Option<DragEnd>,
    begun: Vec<BegunDrag>,
    callbacks: Vec<Option<OnEnd>>,
    on_begin: Option<Hook>,
}

#[derive(Default)]
pub struct MockDragSource {
    state: Mutex<State>,
}

impl MockDragSource {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_fail(&self, error: Option<DragError>) {
        self.lock().fail = error;
    }

    pub fn end_next_at_once(&self, end: DragEnd) {
        self.lock().end_at_once = Some(end);
    }

    pub fn on_next_begin(&self, hook: impl FnOnce() + Send + 'static) {
        self.lock().on_begin = Some(Box::new(hook));
    }

    pub fn begun(&self) -> Vec<BegunDrag> {
        self.lock().begun.clone()
    }

    pub fn release_button(&self) {
        self.lock().is_active = false;
    }

    pub fn end(&self, drag: usize, end: DragEnd) -> bool {
        let on_end = {
            let mut state = self.lock();
            if drag + 1 == state.callbacks.len() {
                state.is_active = false;
            }
            state.callbacks.get_mut(drag).and_then(Option::take)
        };
        let is_open = on_end.is_some();
        if let Some(on_end) = on_end {
            on_end(end);
        }
        is_open
    }
}

impl DragSource for MockDragSource {
    fn is_active(&self) -> bool {
        self.lock().is_active
    }

    fn begin(&self, file: &Path, preview: &DragPreview, on_end: OnEnd) -> Result<(), DragError> {
        let hook = self.lock().on_begin.take();
        if let Some(hook) = hook {
            hook();
        }
        let (drag, end) = {
            let mut state = self.lock();
            if let Some(error) = state.fail {
                return Err(error);
            }
            state.begun.push(BegunDrag {
                file: file.to_owned(),
                preview: preview.clone(),
            });
            state.callbacks.push(Some(on_end));
            state.is_active = true;
            (state.callbacks.len() - 1, state.end_at_once.take())
        };
        if let Some(end) = end {
            self.end(drag, end);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardTimerCall {
    Started(ShotId),
    Ended(ShotId),
}

#[derive(Debug, Default)]
pub struct MockCardTimer {
    calls: Mutex<Vec<CardTimerCall>>,
}

impl MockCardTimer {
    pub fn calls(&self) -> Vec<CardTimerCall> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn record(&self, call: CardTimerCall) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }
}

impl CardTimer for MockCardTimer {
    fn drag_started(&self, shot: ShotId) {
        self.record(CardTimerCall::Started(shot));
    }

    fn drag_ended(&self, shot: ShotId) {
        self.record(CardTimerCall::Ended(shot));
    }
}
