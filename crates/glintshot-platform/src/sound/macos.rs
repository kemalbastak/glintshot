use std::cell::RefCell;
use std::sync::Arc;
use std::thread;

use glintshot_core::errors::PlatformError;
use glintshot_core::system::SoundPlayer;
use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2_app_kit::NSSound;
use objc2_foundation::NSString;

use super::{FALLBACK_SOUND_NAME, SHUTTER_SOUND_PATH};
use crate::main_thread::{MainThreadRunner, on_main};

const SOUND_THREAD: &str = "glintshot-sound";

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

fn play(runner: &dyn MainThreadRunner) {
    let played = on_main(runner, "play_shutter", play_on_main).and_then(|played| {
        played.then_some(()).ok_or(PlatformError::Unavailable {
            operation: "play_shutter",
        })
    });
    if let Err(error) = played {
        tracing::warn!(code = "sound_failed", error = %error);
    }
}

impl SoundPlayer for NsSoundPlayer {
    fn play_shutter(&self) -> Result<(), PlatformError> {
        if self.runner.is_main_thread() {
            play(self.runner.as_ref());
            return Ok(());
        }
        let runner = Arc::clone(&self.runner);
        thread::Builder::new()
            .name(SOUND_THREAD.to_owned())
            .spawn(move || play(runner.as_ref()))
            .map(|_playing| ())
            .map_err(|_| PlatformError::Unavailable {
                operation: "sound_thread",
            })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    use super::*;
    use crate::main_thread::MainJob;

    const LIMIT: Duration = Duration::from_secs(5);

    struct BusyMain {
        release: Mutex<Receiver<()>>,
    }

    impl MainThreadRunner for BusyMain {
        fn is_main_thread(&self) -> bool {
            false
        }

        fn run_sync(&self, _job: MainJob) -> Result<(), PlatformError> {
            self.release.lock().unwrap().recv_timeout(LIMIT).unwrap();
            Err(PlatformError::Unavailable {
                operation: "main_thread",
            })
        }

        fn post(&self, _job: MainJob) -> Result<(), PlatformError> {
            Err(PlatformError::Unavailable {
                operation: "main_thread",
            })
        }
    }

    #[test]
    fn the_sound_does_not_wait_for_a_busy_main_thread() {
        let (release, released) = channel();
        let player = Arc::new(NsSoundPlayer::new(Arc::new(BusyMain {
            release: Mutex::new(released),
        })));
        let (answer, answered) = channel();
        let caller = thread::spawn(move || answer.send(player.play_shutter()).unwrap());
        let played = answered.recv_timeout(LIMIT / 5);
        release.send(()).unwrap();
        caller.join().unwrap();
        assert_eq!(played, Ok(Ok(())));
    }
}
