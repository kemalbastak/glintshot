use std::sync::{Mutex, MutexGuard, PoisonError};

use super::{
    AppIdentity, AppInfoProvider, Autostart, AutostartError, PermissionProbe, PermissionState,
    SessionState, SoundPlayer, SystemEvent, SystemEventSink, SystemEvents, UrlOpener,
};
use crate::errors::PlatformError;
use crate::spans::timed_main_thread;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug)]
struct PermissionsState {
    screen_recording: PermissionState,
    accessibility: Result<PermissionState, PlatformError>,
    requests: u32,
    settings_opened: u32,
}

#[derive(Debug)]
pub struct MockPermissions {
    state: Mutex<PermissionsState>,
}

impl MockPermissions {
    pub fn new(screen_recording: PermissionState) -> Self {
        Self {
            state: Mutex::new(PermissionsState {
                screen_recording,
                accessibility: Err(PlatformError::NotImplemented {
                    operation: "accessibility",
                    milestone: "v0.4",
                }),
                requests: 0,
                settings_opened: 0,
            }),
        }
    }

    pub fn set_screen_recording(&self, state: PermissionState) {
        lock(&self.state).screen_recording = state;
    }

    pub fn set_accessibility(&self, result: Result<PermissionState, PlatformError>) {
        lock(&self.state).accessibility = result;
    }

    pub fn requests(&self) -> u32 {
        lock(&self.state).requests
    }

    pub fn settings_opened(&self) -> u32 {
        lock(&self.state).settings_opened
    }
}

impl PermissionProbe for MockPermissions {
    fn screen_recording(&self) -> PermissionState {
        lock(&self.state).screen_recording
    }

    fn request_screen_recording(&self) -> Result<PermissionState, PlatformError> {
        let mut state = lock(&self.state);
        state.requests += 1;
        Ok(state.screen_recording)
    }

    fn open_screen_recording_settings(&self) -> Result<(), PlatformError> {
        lock(&self.state).settings_opened += 1;
        Ok(())
    }

    fn accessibility(&self, _prompt: bool) -> Result<PermissionState, PlatformError> {
        lock(&self.state).accessibility
    }
}

#[derive(Debug)]
pub struct MockAppInfo {
    own_pid: i32,
    frontmost: Mutex<Result<Option<AppIdentity>, PlatformError>>,
    reactivated: Mutex<Vec<i32>>,
}

impl MockAppInfo {
    pub fn new(own_pid: i32) -> Self {
        Self {
            own_pid,
            frontmost: Mutex::new(Ok(None)),
            reactivated: Mutex::new(Vec::new()),
        }
    }

    pub fn set_frontmost(&self, app: Result<Option<AppIdentity>, PlatformError>) {
        *lock(&self.frontmost) = app;
    }

    pub fn reactivated(&self) -> Vec<i32> {
        lock(&self.reactivated).clone()
    }
}

impl AppInfoProvider for MockAppInfo {
    fn frontmost_app(&self) -> Result<Option<AppIdentity>, PlatformError> {
        lock(&self.frontmost).clone()
    }

    fn reactivate(&self, app: &AppIdentity) -> Result<(), PlatformError> {
        timed_main_thread("reactivate", || {
            lock(&self.reactivated).push(app.pid);
            Ok(())
        })
    }

    fn own_pid(&self) -> i32 {
        self.own_pid
    }
}

pub struct MockSystemEvents {
    session: Mutex<SessionState>,
    sinks: Mutex<Vec<SystemEventSink>>,
}

impl std::fmt::Debug for MockSystemEvents {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockSystemEvents")
            .field("session", &*lock(&self.session))
            .field("sinks", &lock(&self.sinks).len())
            .finish()
    }
}

impl Default for MockSystemEvents {
    fn default() -> Self {
        Self {
            session: Mutex::new(SessionState::Active),
            sinks: Mutex::new(Vec::new()),
        }
    }
}

impl MockSystemEvents {
    pub fn set_session(&self, state: SessionState) {
        *lock(&self.session) = state;
    }

    pub fn emit(&self, event: SystemEvent) {
        let sinks = lock(&self.sinks).clone();
        for sink in sinks {
            sink(event);
        }
    }
}

impl SystemEvents for MockSystemEvents {
    fn session_state(&self) -> SessionState {
        *lock(&self.session)
    }

    fn subscribe(&self, sink: SystemEventSink) -> Result<(), PlatformError> {
        lock(&self.sinks).push(sink);
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct MockSound {
    plays: Mutex<u32>,
    fail: Mutex<bool>,
}

impl MockSound {
    pub fn set_fail(&self, fail: bool) {
        *lock(&self.fail) = fail;
    }

    pub fn plays(&self) -> u32 {
        *lock(&self.plays)
    }
}

impl SoundPlayer for MockSound {
    fn play_shutter(&self) -> Result<(), PlatformError> {
        timed_main_thread("play_shutter", || {
            if *lock(&self.fail) {
                return Err(PlatformError::Unavailable {
                    operation: "play_shutter",
                });
            }
            *lock(&self.plays) += 1;
            Ok(())
        })
    }
}

#[derive(Debug, Default)]
pub struct MockOpener {
    opened: Mutex<Vec<String>>,
    failure: Mutex<Option<PlatformError>>,
}

impl MockOpener {
    pub fn fail_with(&self, error: PlatformError) {
        *lock(&self.failure) = Some(error);
    }

    pub fn opened(&self) -> Vec<String> {
        lock(&self.opened).clone()
    }
}

impl UrlOpener for MockOpener {
    fn open(&self, url: &str) -> Result<(), PlatformError> {
        if let Some(error) = *lock(&self.failure) {
            return Err(error);
        }
        lock(&self.opened).push(url.to_owned());
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct MockAutostart {
    enabled: Mutex<bool>,
    fail: Mutex<bool>,
}

impl MockAutostart {
    pub fn set_fail(&self, fail: bool) {
        *lock(&self.fail) = fail;
    }
}

impl Autostart for MockAutostart {
    fn is_enabled(&self) -> Result<bool, AutostartError> {
        if *lock(&self.fail) {
            return Err(AutostartError::Failed {
                operation: "is_enabled",
            });
        }
        Ok(*lock(&self.enabled))
    }

    fn set_enabled(&self, on: bool) -> Result<(), AutostartError> {
        if *lock(&self.fail) {
            return Err(AutostartError::Failed {
                operation: "set_enabled",
            });
        }
        *lock(&self.enabled) = on;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::spans::trace_capture::capture_trace;

    fn finder() -> AppIdentity {
        AppIdentity {
            pid: 412,
            name: "Finder".to_owned(),
            bundle_id: Some("com.apple.finder".to_owned()),
        }
    }

    #[test]
    fn mock_permissions_switchable() {
        let mock = MockPermissions::new(PermissionState::NotGranted);
        let probe: &dyn PermissionProbe = &mock;
        assert_eq!(probe.screen_recording(), PermissionState::NotGranted);
        mock.set_screen_recording(PermissionState::Granted);
        assert_eq!(
            probe.request_screen_recording(),
            Ok(PermissionState::Granted)
        );
        assert_eq!(probe.open_screen_recording_settings(), Ok(()));
        assert_eq!((mock.requests(), mock.settings_opened()), (1, 1));
        assert_eq!(
            probe.accessibility(false),
            Err(PlatformError::NotImplemented {
                operation: "accessibility",
                milestone: "v0.4"
            })
        );
    }

    #[test]
    fn mock_app_info_reactivate_records_main_thread() {
        let mock = MockAppInfo::new(77);
        mock.set_frontmost(Ok(Some(finder())));
        let provider: &dyn AppInfoProvider = &mock;
        let front = provider.frontmost_app().unwrap().unwrap();
        assert_eq!(provider.own_pid(), 77);
        let (result, trace) = capture_trace(|| provider.reactivate(&front));
        assert_eq!(result, Ok(()));
        assert_eq!(mock.reactivated(), [412]);
        assert!(trace.contains("main_thread{op=\"reactivate\""), "{trace}");
        assert!(!format!("{front:?}").contains("Finder"));
    }

    #[test]
    fn mock_sound_records_main_thread_and_fails_on_switch() {
        let sound = MockSound::default();
        let (result, trace) = capture_trace(|| sound.play_shutter());
        assert_eq!(result, Ok(()));
        assert_eq!(sound.plays(), 1);
        assert!(trace.contains("main_thread{op=\"play_shutter\""), "{trace}");
        sound.set_fail(true);
        assert!(sound.play_shutter().is_err());
        assert_eq!(sound.plays(), 1);
    }

    #[test]
    fn mock_system_events_emit_reaches_subscribers() {
        let events = MockSystemEvents::default();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink_seen = Arc::clone(&seen);
        events
            .subscribe(Arc::new(move |event| lock(&sink_seen).push(event)))
            .unwrap();
        events.emit(SystemEvent::DisplaysChanged);
        events.set_session(SessionState::Locked);
        events.emit(SystemEvent::Session(events.session_state()));
        assert_eq!(
            *lock(&seen),
            [
                SystemEvent::DisplaysChanged,
                SystemEvent::Session(SessionState::Locked)
            ]
        );
    }

    #[test]
    fn mock_autostart_fail_switch() {
        let autostart = MockAutostart::default();
        autostart.set_enabled(true).unwrap();
        assert_eq!(autostart.is_enabled(), Ok(true));
        autostart.set_fail(true);
        assert_eq!(
            autostart.set_enabled(false),
            Err(AutostartError::Failed {
                operation: "set_enabled"
            })
        );
    }
}
