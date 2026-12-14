use glintshot_core::errors::PlatformError;
use glintshot_core::system::{PermissionProbe, PermissionState};

#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsPermissions;

impl PermissionProbe for WindowsPermissions {
    fn screen_recording(&self) -> PermissionState {
        PermissionState::Granted
    }

    fn request_screen_recording(&self) -> Result<PermissionState, PlatformError> {
        Ok(PermissionState::Granted)
    }

    fn open_screen_recording_settings(&self) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported {
            operation: "open_screen_recording_settings",
        })
    }

    fn accessibility(&self, _prompt: bool) -> Result<PermissionState, PlatformError> {
        Ok(PermissionState::Granted)
    }

    fn open_accessibility_settings(&self) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported {
            operation: "open_accessibility_settings",
        })
    }

    fn open_pasteboard_settings(&self) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported {
            operation: "open_pasteboard_settings",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_asks_for_no_permission() {
        let granted = PermissionState::Granted;
        assert_eq!(WindowsPermissions.screen_recording(), granted);
        assert_eq!(WindowsPermissions.request_screen_recording(), Ok(granted));
        for prompt in [true, false] {
            assert_eq!(WindowsPermissions.accessibility(prompt), Ok(granted));
        }
        for (opened, operation) in [
            (
                WindowsPermissions.open_screen_recording_settings(),
                "open_screen_recording_settings",
            ),
            (
                WindowsPermissions.open_accessibility_settings(),
                "open_accessibility_settings",
            ),
            (
                WindowsPermissions.open_pasteboard_settings(),
                "open_pasteboard_settings",
            ),
        ] {
            assert_eq!(opened, Err(PlatformError::Unsupported { operation }));
        }
    }
}
