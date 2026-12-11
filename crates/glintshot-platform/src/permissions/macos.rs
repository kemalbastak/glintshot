use glintshot_core::errors::PlatformError;
use glintshot_core::system::{PermissionProbe, PermissionState};
use objc2_app_kit::NSWorkspace;
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_foundation::{NSString, NSURL};

use super::SCREEN_RECORDING_SETTINGS_URL;

fn state(granted: bool) -> PermissionState {
    if granted {
        PermissionState::Granted
    } else {
        PermissionState::NotGranted
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct CgPermissionProbe;

impl PermissionProbe for CgPermissionProbe {
    fn screen_recording(&self) -> PermissionState {
        state(CGPreflightScreenCaptureAccess())
    }

    fn request_screen_recording(&self) -> Result<PermissionState, PlatformError> {
        Ok(state(CGRequestScreenCaptureAccess()))
    }

    fn open_screen_recording_settings(&self) -> Result<(), PlatformError> {
        let unavailable = PlatformError::Unavailable {
            operation: "open_screen_recording_settings",
        };
        let url = NSURL::URLWithString(&NSString::from_str(SCREEN_RECORDING_SETTINGS_URL))
            .ok_or(unavailable)?;
        if NSWorkspace::sharedWorkspace().openURL(&url) {
            Ok(())
        } else {
            Err(unavailable)
        }
    }

    fn accessibility(&self, _prompt: bool) -> Result<PermissionState, PlatformError> {
        Err(PlatformError::NotImplemented {
            operation: "accessibility",
            milestone: "v0.4",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accessibility_is_not_implemented_before_v0_4() {
        assert_eq!(
            CgPermissionProbe.accessibility(false),
            Err(PlatformError::NotImplemented {
                operation: "accessibility",
                milestone: "v0.4"
            })
        );
    }

    #[test]
    fn preflight_answer_maps_to_permission_state() {
        assert_eq!(state(true), PermissionState::Granted);
        assert_eq!(state(false), PermissionState::NotGranted);
        assert_eq!(
            CgPermissionProbe.screen_recording() == PermissionState::Granted,
            CGPreflightScreenCaptureAccess()
        );
    }
}
