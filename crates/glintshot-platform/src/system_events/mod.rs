use std::sync::{Mutex, PoisonError};

use glintshot_core::errors::PlatformError;
use glintshot_core::system::{SessionState, SystemEvent, SystemEventSink};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::MacSystemEvents;
#[cfg(any(target_os = "windows", test))]
pub use windows::UnsupportedSystemEvents;

pub const SCREEN_LOCKED: &str = "com.apple.screenIsLocked";
pub const SCREEN_UNLOCKED: &str = "com.apple.screenIsUnlocked";
pub const SCREENSAVER_STARTED: &str = "com.apple.screensaver.didstart";
pub const SCREENSAVER_STOPPED: &str = "com.apple.screensaver.didstop";
pub const SESSION_NOTIFICATIONS: [&str; 4] = [
    SCREEN_LOCKED,
    SCREEN_UNLOCKED,
    SCREENSAVER_STARTED,
    SCREENSAVER_STOPPED,
];
pub const MAX_SINKS: usize = 8;

pub fn session_event_for(name: &str) -> Option<SessionState> {
    match name {
        SCREEN_LOCKED => Some(SessionState::Locked),
        SCREENSAVER_STARTED => Some(SessionState::ScreenSaver),
        SCREEN_UNLOCKED | SCREENSAVER_STOPPED => Some(SessionState::Active),
        _ => None,
    }
}

pub fn session_from(
    on_console: Option<bool>,
    screen_locked: Option<bool>,
    notified: SessionState,
) -> SessionState {
    match (on_console, screen_locked, notified) {
        (Some(false), _, _) => SessionState::Inactive,
        (_, Some(true), _) => SessionState::Locked,
        (_, Some(false), SessionState::Locked) => SessionState::Active,
        (_, _, notified) => notified,
    }
}

pub fn session_code(state: SessionState) -> u8 {
    match state {
        SessionState::Active => 0,
        SessionState::Locked => 1,
        SessionState::ScreenSaver => 2,
        SessionState::Inactive => 3,
    }
}

pub fn session_from_code(code: u8) -> SessionState {
    match code {
        1 => SessionState::Locked,
        2 => SessionState::ScreenSaver,
        3 => SessionState::Inactive,
        _ => SessionState::Active,
    }
}

#[derive(Default)]
pub struct SinkList {
    sinks: Mutex<Vec<SystemEventSink>>,
}

impl SinkList {
    pub fn add(&self, sink: SystemEventSink) -> Result<(), PlatformError> {
        let mut sinks = self.sinks.lock().unwrap_or_else(PoisonError::into_inner);
        if sinks.len() >= MAX_SINKS {
            return Err(PlatformError::Unavailable {
                operation: "system_events_subscribe",
            });
        }
        sinks.push(sink);
        Ok(())
    }

    pub fn broadcast(&self, event: SystemEvent) {
        let sinks = self
            .sinks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        for sink in sinks {
            sink(event);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn session_notifications_map_to_states() {
        assert_eq!(session_event_for(SCREEN_LOCKED), Some(SessionState::Locked));
        assert_eq!(
            session_event_for(SCREEN_UNLOCKED),
            Some(SessionState::Active)
        );
        assert_eq!(
            session_event_for(SCREENSAVER_STARTED),
            Some(SessionState::ScreenSaver)
        );
        assert_eq!(
            session_event_for(SCREENSAVER_STOPPED),
            Some(SessionState::Active)
        );
        assert_eq!(session_event_for("com.apple.other"), None);
    }

    #[test]
    fn session_dictionary_overrides_notifications() {
        assert_eq!(
            session_from(Some(false), Some(false), SessionState::Active),
            SessionState::Inactive
        );
        assert_eq!(
            session_from(Some(true), Some(true), SessionState::Active),
            SessionState::Locked
        );
        assert_eq!(
            session_from(Some(true), Some(false), SessionState::Locked),
            SessionState::Active
        );
        assert_eq!(
            session_from(Some(true), Some(false), SessionState::ScreenSaver),
            SessionState::ScreenSaver
        );
        assert_eq!(
            session_from(None, None, SessionState::Locked),
            SessionState::Locked
        );
    }

    #[test]
    fn session_codes_round_trip() {
        for state in [
            SessionState::Active,
            SessionState::Locked,
            SessionState::ScreenSaver,
            SessionState::Inactive,
        ] {
            assert_eq!(session_from_code(session_code(state)), state);
        }
        assert_eq!(session_from_code(200), SessionState::Active);
    }

    #[test]
    fn sinks_receive_broadcasts_and_are_bounded() {
        let list = SinkList::default();
        let received = Arc::new(Mutex::new(Vec::new()));
        for _ in 0..MAX_SINKS {
            let log = Arc::clone(&received);
            list.add(Arc::new(move |event| log.lock().unwrap().push(event)))
                .unwrap();
        }
        assert_eq!(
            list.add(Arc::new(|_| {})),
            Err(PlatformError::Unavailable {
                operation: "system_events_subscribe"
            })
        );
        list.broadcast(SystemEvent::DidWake);
        assert_eq!(received.lock().unwrap().len(), MAX_SINKS);
    }
}
