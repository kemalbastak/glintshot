use std::fmt;
use std::path::Path;
use std::sync::Arc;

use crate::errors::PlatformError;
use crate::geometry::{LogicalRect, MonitorInfo};

#[cfg(any(test, feature = "mock"))]
pub mod mock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionState {
    Granted,
    NotGranted,
}

pub trait PermissionProbe: Send + Sync {
    fn screen_recording(&self) -> PermissionState;
    fn request_screen_recording(&self) -> Result<PermissionState, PlatformError>;
    fn open_screen_recording_settings(&self) -> Result<(), PlatformError>;
    fn accessibility(&self, prompt: bool) -> Result<PermissionState, PlatformError>;
    fn open_accessibility_settings(&self) -> Result<(), PlatformError>;
    fn open_pasteboard_settings(&self) -> Result<(), PlatformError>;
}

#[derive(Clone, PartialEq, Eq)]
pub struct AppIdentity {
    pub pid: i32,
    pub name: String,
    pub app_id: Option<String>,
}

impl fmt::Debug for AppIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppIdentity")
            .field("pid", &self.pid)
            .field("name_len", &self.name.len())
            .field("has_app_id", &self.app_id.is_some())
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct AppRef {
    pub id: String,
    pub name: String,
}

impl fmt::Debug for AppRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppRef")
            .field("id_len", &self.id.len())
            .field("name_len", &self.name.len())
            .finish()
    }
}

pub trait AppInfoProvider: Send + Sync {
    fn frontmost_app(&self) -> Result<Option<AppIdentity>, PlatformError>;
    fn reactivate(&self, app: &AppIdentity) -> Result<(), PlatformError>;
    fn own_pid(&self) -> i32;
    fn running_apps(&self) -> Result<Vec<AppRef>, PlatformError>;
    fn identify(&self, path: &Path) -> Result<Option<AppRef>, PlatformError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Active,
    Locked,
    ScreenSaver,
    Inactive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemEvent {
    DidWake,
    DisplaysChanged,
    Session(SessionState),
}

pub type SystemEventSink = Arc<dyn Fn(SystemEvent) + Send + Sync>;

pub trait SystemEvents: Send + Sync {
    fn session_state(&self) -> SessionState;
    fn subscribe(&self, sink: SystemEventSink) -> Result<(), PlatformError>;
}

pub trait SoundPlayer: Send + Sync {
    fn play_shutter(&self) -> Result<(), PlatformError>;
    fn play_copy(&self) -> Result<(), PlatformError>;
}

pub trait ShutterEffect: Send + Sync {
    fn reduces_motion(&self) -> bool;
    fn flash(&self, area: LogicalRect, monitor: &MonitorInfo);
    fn stop(&self);
}

pub trait UrlOpener: Send + Sync {
    fn open(&self, url: &str) -> Result<(), PlatformError>;
}

pub fn license_id(manifest: Option<&str>) -> Option<String> {
    manifest.filter(|id| !id.is_empty()).map(str::to_owned)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AutostartError {
    #[error("{operation} failed")]
    Failed { operation: &'static str },
    #[error("autostart is not supported")]
    Unsupported,
}

pub trait Autostart: Send + Sync {
    fn is_enabled(&self) -> Result<bool, AutostartError>;
    fn set_enabled(&self, on: bool) -> Result<(), AutostartError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_prints_lengths_only() {
        let app = AppRef {
            id: "com.example.notes".to_owned(),
            name: "Notes".to_owned(),
        };
        assert_eq!(format!("{app:?}"), "AppRef { id_len: 17, name_len: 5 }");
    }

    #[test]
    fn a_manifest_without_a_license_has_no_license_id() {
        assert_eq!(license_id(None), None);
        assert_eq!(license_id(Some("")), None);
        assert_eq!(license_id(Some("MIT")), Some("MIT".to_owned()));
    }
}
