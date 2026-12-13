use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use glintshot_core::drag_out::{DragError, DragPreview};

use super::sessions::{EndSink, NativeDrag};

#[derive(Default)]
pub struct MockNativeDrag {
    button_ups: u32,
    is_pressed: bool,
    fail: Option<DragError>,
    panics: bool,
    begun: Mutex<Vec<(PathBuf, EndSink)>>,
}

impl MockNativeDrag {
    pub fn failing(button_ups: u32, error: DragError) -> Self {
        Self {
            fail: Some(error),
            ..Self::pressed(button_ups)
        }
    }

    pub fn panicking(button_ups: u32) -> Self {
        Self {
            panics: true,
            ..Self::pressed(button_ups)
        }
    }

    pub fn pressed(button_ups: u32) -> Self {
        Self {
            button_ups,
            is_pressed: true,
            ..Self::default()
        }
    }

    pub fn begun(&self) -> Vec<(PathBuf, EndSink)> {
        self.begun
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl NativeDrag for MockNativeDrag {
    fn button_ups(&self) -> u32 {
        self.button_ups
    }

    fn is_pressed(&self) -> bool {
        self.is_pressed
    }

    fn begin(&self, file: &Path, _preview: &DragPreview, sink: EndSink) -> Result<(), DragError> {
        self.begun
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((file.to_owned(), sink));
        assert!(!self.panics, "begin failed");
        self.fail.map_or(Ok(()), Err)
    }
}
