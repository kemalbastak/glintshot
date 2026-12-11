use glintshot_core::errors::PlatformError;
use glintshot_core::system::{PermissionProbe, PermissionState};

#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedPermissions;

impl PermissionProbe for UnsupportedPermissions {
    fn screen_recording(&self) -> PermissionState {
        PermissionState::NotGranted
    }

    fn request_screen_recording(&self) -> Result<PermissionState, PlatformError> {
        Err(PlatformError::Unsupported {
            operation: "request_screen_recording",
        })
    }

    fn open_screen_recording_settings(&self) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported {
            operation: "open_screen_recording_settings",
        })
    }

    fn accessibility(&self, _prompt: bool) -> Result<PermissionState, PlatformError> {
        Err(PlatformError::Unsupported {
            operation: "accessibility",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unsupported(operation: &'static str) -> PlatformError {
        PlatformError::Unsupported { operation }
    }

    #[test]
    fn every_fallible_permission_method_is_unsupported() {
        let probe = UnsupportedPermissions;
        assert_eq!(
            probe.request_screen_recording(),
            Err(unsupported("request_screen_recording"))
        );
        assert_eq!(
            probe.open_screen_recording_settings(),
            Err(unsupported("open_screen_recording_settings"))
        );
        assert_eq!(probe.accessibility(true), Err(unsupported("accessibility")));
    }

    #[test]
    fn screen_recording_is_reported_as_not_granted() {
        assert_eq!(
            UnsupportedPermissions.screen_recording(),
            PermissionState::NotGranted
        );
    }
}
