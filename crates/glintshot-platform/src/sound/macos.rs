use std::cell::RefCell;
use std::sync::Arc;

use glintshot_core::errors::PlatformError;
use glintshot_core::system::SoundPlayer;
use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2_app_kit::NSSound;
use objc2_foundation::NSString;

use super::{FALLBACK_SOUND_NAME, SHUTTER_SOUND_PATH};
use crate::main_thread::{MainThreadRunner, on_main};

thread_local! {
    static SHUTTER: RefCell<Option<Retained<NSSound>>> = const { RefCell::new(None) };
}

fn load_shutter() -> Option<Retained<NSSound>> {
    NSSound::initWithContentsOfFile_byReference(
        NSSound::alloc(),
        &NSString::from_str(SHUTTER_SOUND_PATH),
        true,
    )
    .or_else(|| {
        tracing::warn!("shutter_sound_missing");
        NSSound::soundNamed(&NSString::from_str(FALLBACK_SOUND_NAME))
    })
}

fn play_on_main() -> bool {
    SHUTTER.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = load_shutter();
        }
        slot.as_ref().is_some_and(|sound| {
            sound.stop();
            sound.play()
        })
    })
}

pub struct NsSoundPlayer {
    runner: Arc<dyn MainThreadRunner>,
}

impl NsSoundPlayer {
    pub fn new(runner: Arc<dyn MainThreadRunner>) -> Self {
        Self { runner }
    }
}

impl SoundPlayer for NsSoundPlayer {
    fn play_shutter(&self) -> Result<(), PlatformError> {
        if on_main(self.runner.as_ref(), "play_shutter", play_on_main)? {
            Ok(())
        } else {
            Err(PlatformError::Unavailable {
                operation: "play_shutter",
            })
        }
    }
}
