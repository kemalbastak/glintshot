use std::sync::Arc;

use glintshot_core::clipboard::{PasteError, PasteInjector, PasteMode};
use glintshot_core::errors::PlatformError;
use glintshot_core::system::AppIdentity;
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation, CGKeyCode,
};

use crate::main_thread::{MainThreadRunner, on_main};
use crate::permissions::is_trusted;

const PASTE: &str = "paste";
const V_KEY: CGKeyCode = 9;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KeyStroke {
    key: CGKeyCode,
    down: bool,
    flags: CGEventFlags,
}

const PASTE_KEYS: [KeyStroke; 2] = [
    KeyStroke {
        key: V_KEY,
        down: true,
        flags: CGEventFlags::MaskCommand,
    },
    KeyStroke {
        key: V_KEY,
        down: false,
        flags: CGEventFlags::MaskCommand,
    },
];

trait PasteHost {
    fn has_secure_input(&self) -> bool;
    fn is_trusted(&self) -> bool;
    fn is_running(&self, pid: i32) -> bool;
    fn front_pid(&self) -> Option<i32>;
    fn post(&self, keys: &[KeyStroke]) -> Result<(), PlatformError>;
}

fn press_paste(host: &impl PasteHost, pid: i32) -> Result<(), PasteError> {
    if host.has_secure_input() {
        return Err(PasteError::SecureInput);
    }
    if !host.is_trusted() {
        return Err(PasteError::AccessibilityDenied);
    }
    if !host.is_running(pid) || host.front_pid() != Some(pid) {
        return Err(PasteError::TargetGone);
    }
    Ok(host.post(&PASTE_KEYS)?)
}

fn key_events(keys: &[KeyStroke]) -> Option<Vec<CFRetained<CGEvent>>> {
    let source = CGEventSource::new(CGEventSourceStateID::Private)?;
    keys.iter()
        .map(|stroke| {
            let event = CGEvent::new_keyboard_event(Some(&source), stroke.key, stroke.down)?;
            CGEvent::set_flags(Some(&event), stroke.flags);
            Some(event)
        })
        .collect()
}

struct System;

impl PasteHost for System {
    fn has_secure_input(&self) -> bool {
        unsafe { IsSecureEventInputEnabled() != 0 }
    }

    fn is_trusted(&self) -> bool {
        is_trusted(false)
    }

    fn is_running(&self, pid: i32) -> bool {
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .is_some_and(|app| !app.isTerminated())
    }

    fn front_pid(&self) -> Option<i32> {
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .map(|app| app.processIdentifier())
    }

    fn post(&self, keys: &[KeyStroke]) -> Result<(), PlatformError> {
        let events = key_events(keys).ok_or(PlatformError::Unavailable { operation: PASTE })?;
        for event in &events {
            CGEvent::post(CGEventTapLocation::HIDEventTap, Some(event));
        }
        Ok(())
    }
}

pub struct MacPaste {
    runner: Arc<dyn MainThreadRunner>,
}

impl MacPaste {
    pub fn new(runner: Arc<dyn MainThreadRunner>) -> Self {
        Self { runner }
    }
}

impl PasteInjector for MacPaste {
    fn is_available(&self) -> Result<bool, PasteError> {
        Ok(is_trusted(false))
    }

    fn paste(&self, target: &AppIdentity, _mode: PasteMode) -> Result<(), PasteError> {
        let pid = target.pid;
        on_main(self.runner.as_ref(), PASTE, move || {
            press_paste(&System, pid)
        })?
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use objc2_core_graphics::{CGEventField, CGEventType};

    use super::*;

    const PID: i32 = 412;

    struct Recorder {
        secure: bool,
        trusted: bool,
        running: bool,
        front: Option<i32>,
        posted: RefCell<Vec<KeyStroke>>,
    }

    impl PasteHost for Recorder {
        fn has_secure_input(&self) -> bool {
            self.secure
        }

        fn is_trusted(&self) -> bool {
            self.trusted
        }

        fn is_running(&self, pid: i32) -> bool {
            self.running && pid == PID
        }

        fn front_pid(&self) -> Option<i32> {
            self.front
        }

        fn post(&self, keys: &[KeyStroke]) -> Result<(), PlatformError> {
            self.posted.borrow_mut().extend_from_slice(keys);
            Ok(())
        }
    }

    fn ready() -> Recorder {
        Recorder {
            secure: false,
            trusted: true,
            running: true,
            front: Some(PID),
            posted: RefCell::default(),
        }
    }

    #[test]
    fn a_paste_is_the_v_key_with_command_as_the_only_modifier() {
        let host = ready();
        assert_eq!(press_paste(&host, PID), Ok(()));
        let events: Vec<_> = key_events(&host.posted.into_inner())
            .unwrap()
            .iter()
            .map(|event| {
                let event = Some(event.as_ref());
                (
                    CGEvent::r#type(event),
                    CGEvent::integer_value_field(event, CGEventField::KeyboardEventKeycode),
                    CGEvent::flags(event),
                )
            })
            .collect();
        assert_eq!(
            events,
            [
                (CGEventType::KeyDown, 9, CGEventFlags::MaskCommand),
                (CGEventType::KeyUp, 9, CGEventFlags::MaskCommand),
            ]
        );
    }

    #[test]
    fn a_refused_paste_posts_nothing() {
        for (host, reason) in [
            (
                Recorder {
                    secure: true,
                    ..ready()
                },
                PasteError::SecureInput,
            ),
            (
                Recorder {
                    trusted: false,
                    ..ready()
                },
                PasteError::AccessibilityDenied,
            ),
            (
                Recorder {
                    running: false,
                    ..ready()
                },
                PasteError::TargetGone,
            ),
            (
                Recorder {
                    front: Some(PID + 1),
                    ..ready()
                },
                PasteError::TargetGone,
            ),
            (
                Recorder {
                    front: None,
                    ..ready()
                },
                PasteError::TargetGone,
            ),
        ] {
            assert_eq!(press_paste(&host, PID), Err(reason));
            assert_eq!(host.posted.into_inner(), []);
        }
    }

    #[test]
    fn a_process_that_does_not_exist_is_not_running() {
        assert!(!System.is_running(i32::MAX));
    }
}
