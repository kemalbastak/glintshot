use glintshot_core::errors::PlatformError;
use glintshot_core::system::{PermissionProbe, PermissionState};
use objc2_app_kit::NSWorkspace;
use objc2_application_services::{AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFRetained, CFString};
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_foundation::{NSString, NSURL};

use super::{
    ACCESSIBILITY_SETTINGS_URL, PASTEBOARD_SETTINGS_URL, PRIVACY_SETTINGS_URL,
    SCREEN_RECORDING_SETTINGS_URL,
};

fn state(granted: bool) -> PermissionState {
    if granted {
        PermissionState::Granted
    } else {
        PermissionState::NotGranted
    }
}

fn open_address(address: &str) -> bool {
    NSURL::URLWithString(&NSString::from_str(address))
        .is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url))
}

fn open_pane(
    operation: &'static str,
    addresses: &[&str],
    open: impl Fn(&str) -> bool,
) -> Result<(), PlatformError> {
    if addresses.iter().any(|address| open(address)) {
        Ok(())
    } else {
        Err(PlatformError::Unavailable { operation })
    }
}

fn trust_options(prompt: bool) -> Option<CFRetained<CFDictionary<CFString, CFBoolean>>> {
    prompt.then(|| {
        CFDictionary::from_slices(
            &[unsafe { kAXTrustedCheckOptionPrompt }],
            &[CFBoolean::new(true)],
        )
    })
}

pub(crate) fn is_trusted(prompt: bool) -> bool {
    let options = trust_options(prompt);
    unsafe { AXIsProcessTrustedWithOptions(options.as_deref().map(CFDictionary::as_opaque)) }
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
        open_pane(
            "open_screen_recording_settings",
            &[SCREEN_RECORDING_SETTINGS_URL],
            open_address,
        )
    }

    fn accessibility(&self, prompt: bool) -> Result<PermissionState, PlatformError> {
        Ok(state(is_trusted(prompt)))
    }

    fn open_accessibility_settings(&self) -> Result<(), PlatformError> {
        open_pane(
            "open_accessibility_settings",
            &[ACCESSIBILITY_SETTINGS_URL],
            open_address,
        )
    }

    fn open_pasteboard_settings(&self) -> Result<(), PlatformError> {
        open_pane(
            "open_pasteboard_settings",
            &[PASTEBOARD_SETTINGS_URL, PRIVACY_SETTINGS_URL],
            open_address,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const PANE: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_Pasteboard";
    const PRIVACY: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy";

    #[test]
    fn a_settings_pane_opens_once_and_falls_back_when_refused() {
        let refused = Err(PlatformError::Unavailable { operation: "pane" });
        for (accepted, asked, expected) in [
            (vec![PANE, PRIVACY], vec![PANE], Ok(())),
            (vec![PRIVACY], vec![PANE, PRIVACY], Ok(())),
            (vec![], vec![PANE, PRIVACY], refused),
        ] {
            let seen = RefCell::new(Vec::new());
            let result = open_pane(
                "pane",
                &[PASTEBOARD_SETTINGS_URL, PRIVACY_SETTINGS_URL],
                |address| {
                    seen.borrow_mut().push(address.to_owned());
                    accepted.contains(&address)
                },
            );
            assert_eq!(result, expected);
            assert_eq!(seen.into_inner(), asked);
        }
    }

    #[test]
    fn only_a_prompt_puts_the_prompt_option_in_the_dictionary() {
        assert!(trust_options(false).is_none());
        let options = trust_options(true).unwrap();
        let asks = options.get(unsafe { kAXTrustedCheckOptionPrompt }).unwrap();
        assert_eq!((options.len(), asks.as_bool()), (1, true));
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
