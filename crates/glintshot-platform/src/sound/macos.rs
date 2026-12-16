use std::cell::RefCell;
use std::sync::Arc;
use std::thread::{self, LocalKey};

use glintshot_core::errors::PlatformError;
use glintshot_core::system::SoundPlayer;
use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2_app_kit::NSSound;
use objc2_foundation::NSString;

use super::{COPY_SOUND_NAME, FALLBACK_SOUND_NAME, SHUTTER_SOUND_PATH};
use crate::main_thread::{MainThreadRunner, on_main};

const SOUND_THREAD: &str = "glintshot-sound";

type Kept = RefCell<Option<Retained<NSSound>>>;

thread_local! {
    static KEPT_SHUTTER: Kept = const { RefCell::new(None) };
    static KEPT_COPY: Kept = const { RefCell::new(None) };
}

struct SystemSound {
    operation: &'static str,
    kept: &'static LocalKey<Kept>,
    load: fn() -> Option<Retained<NSSound>>,
}

static SHUTTER: SystemSound = SystemSound {
    operation: "play_shutter",
    kept: &KEPT_SHUTTER,
    load: load_shutter,
};

static COPY: SystemSound = SystemSound {
    operation: "play_copy",
    kept: &KEPT_COPY,
    load: load_copy,
};

fn named(name: &str) -> Option<Retained<NSSound>> {
    NSSound::soundNamed(&NSString::from_str(name))
}

fn load_shutter() -> Option<Retained<NSSound>> {
    NSSound::initWithContentsOfFile_byReference(
        NSSound::alloc(),
        &NSString::from_str(SHUTTER_SOUND_PATH),
        true,
    )
    .or_else(|| {
        tracing::warn!("shutter_sound_missing");
        named(FALLBACK_SOUND_NAME)
    })
}

fn load_copy() -> Option<Retained<NSSound>> {
    named(COPY_SOUND_NAME)
}

fn play_on_main(sound: &SystemSound) -> bool {
    sound.kept.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = (sound.load)();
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

    fn start(&self, sound: &'static SystemSound) -> Result<(), PlatformError> {
        if self.runner.is_main_thread() {
            play_or_warn(self.runner.as_ref(), sound);
            return Ok(());
        }
        let runner = Arc::clone(&self.runner);
        thread::Builder::new()
            .name(SOUND_THREAD.to_owned())
            .spawn(move || play_or_warn(runner.as_ref(), sound))
            .map(|_playing| ())
            .map_err(|_| PlatformError::Unavailable {
                operation: "sound_thread",
            })
    }
}

fn play(runner: &dyn MainThreadRunner, sound: &'static SystemSound) -> Result<(), PlatformError> {
    let operation = sound.operation;
    on_main(runner, operation, || play_on_main(sound))?
        .then_some(())
        .ok_or(PlatformError::Unavailable { operation })
}

fn play_or_warn(runner: &dyn MainThreadRunner, sound: &'static SystemSound) {
    if let Err(error) = play(runner, sound) {
        tracing::warn!(code = "sound_failed", error = %error);
    }
}

impl SoundPlayer for NsSoundPlayer {
    fn play_shutter(&self) -> Result<(), PlatformError> {
        self.start(&SHUTTER)
    }

    fn play_copy(&self) -> Result<(), PlatformError> {
        self.start(&COPY)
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

    struct FreeMain;

    impl MainThreadRunner for FreeMain {
        fn is_main_thread(&self) -> bool {
            true
        }

        fn run_sync(&self, job: MainJob) -> Result<(), PlatformError> {
            job();
            Ok(())
        }

        fn post(&self, job: MainJob) -> Result<(), PlatformError> {
            job();
            Ok(())
        }
    }

    #[test]
    fn no_sound_waits_for_a_busy_main_thread() {
        type Play = fn(&NsSoundPlayer) -> Result<(), PlatformError>;
        let sounds: [(&str, Play); 2] = [
            ("shutter", NsSoundPlayer::play_shutter),
            ("copy", NsSoundPlayer::play_copy),
        ];
        for (name, play) in sounds {
            let (release, released) = channel();
            let player = NsSoundPlayer::new(Arc::new(BusyMain {
                release: Mutex::new(released),
            }));
            let (answer, answered) = channel();
            let caller = thread::spawn(move || answer.send(play(&player)).unwrap());
            let played = answered.recv_timeout(LIMIT / 5);
            release.send(()).unwrap();
            caller.join().unwrap();
            assert_eq!(played, Ok(Ok(())), "{name}");
        }
    }

    #[test]
    fn the_copy_sound_is_the_system_sound_pop() {
        let name = (COPY.load)().and_then(|sound| sound.name());
        assert_eq!(name.map(|name| name.to_string()).as_deref(), Some("Pop"));
    }

    #[test]
    fn a_sound_the_system_does_not_have_is_an_error() {
        thread_local! {
            static KEPT: Kept = const { RefCell::new(None) };
        }
        static MISSING: SystemSound = SystemSound {
            operation: "play_copy",
            kept: &KEPT,
            load: || named("Glintshot has no such sound"),
        };
        assert_eq!(
            play(&FreeMain, &MISSING),
            Err(PlatformError::Unavailable {
                operation: "play_copy"
            })
        );
    }
}
