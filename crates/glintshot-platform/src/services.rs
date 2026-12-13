use std::sync::Arc;

use glintshot_core::capture::Capturer;
use glintshot_core::clipboard::ClipboardBackend;
use glintshot_core::clock::Clock;
use glintshot_core::errors::PlatformError;
use glintshot_core::fs_port::FsPort;
use glintshot_core::settings::Platform;
use glintshot_core::system::{AppInfoProvider, PermissionProbe, SoundPlayer, SystemEvents};

use crate::main_thread::MainThreadRunner;

pub struct PlatformServices {
    pub capturer: Arc<dyn Capturer>,
    pub clipboard: Arc<dyn ClipboardBackend>,
    pub permissions: Arc<dyn PermissionProbe>,
    pub app_info: Arc<dyn AppInfoProvider>,
    pub system_events: Arc<dyn SystemEvents>,
    pub sound: Arc<dyn SoundPlayer>,
    pub clock: Arc<dyn Clock>,
    pub fs: Arc<dyn FsPort>,
}

#[cfg(target_os = "macos")]
pub fn services(runner: Arc<dyn MainThreadRunner>) -> Result<PlatformServices, PlatformError> {
    Ok(PlatformServices {
        capturer: Arc::new(crate::capture::XcapCapturer::new()),
        clipboard: Arc::new(crate::clipboard::PasteboardBackend::new(Arc::clone(
            &runner,
        ))),
        permissions: Arc::new(crate::permissions::CgPermissionProbe),
        app_info: Arc::new(crate::app_info::WorkspaceAppInfo::new(Arc::clone(&runner))),
        system_events: Arc::new(crate::system_events::MacSystemEvents::new()),
        sound: Arc::new(crate::sound::NsSoundPlayer::new(runner)),
        clock: Arc::new(crate::clock::SystemClock::new()),
        fs: Arc::new(crate::fs::StdFs),
    })
}

#[cfg(target_os = "windows")]
pub fn services(_runner: Arc<dyn MainThreadRunner>) -> Result<PlatformServices, PlatformError> {
    Ok(PlatformServices {
        capturer: Arc::new(crate::capture::WindowsCapturer::new()),
        clipboard: Arc::new(crate::clipboard::UnsupportedClipboard),
        permissions: Arc::new(crate::permissions::UnsupportedPermissions),
        app_info: Arc::new(crate::app_info::UnsupportedAppInfo),
        system_events: Arc::new(crate::system_events::WindowsSystemEvents::new()),
        sound: Arc::new(crate::sound::UnsupportedSound),
        clock: Arc::new(crate::clock::SystemClock::new()),
        fs: Arc::new(crate::fs::StdFs),
    })
}

#[cfg(target_os = "macos")]
pub fn current_platform() -> Platform {
    Platform::MacOs
}

#[cfg(target_os = "windows")]
pub fn current_platform() -> Platform {
    Platform::Windows
}

#[cfg(test)]
mod tests {
    use glintshot_core::clipboard::PasteInjector;
    use glintshot_core::ocr::OcrEngine;

    use super::*;
    use crate::clipboard::UnsupportedClipboard;
    use crate::ocr::UnsupportedOcr;
    use crate::paste::UnsupportedPaste;

    #[test]
    fn current_platform_matches_target() {
        let expected = if cfg!(target_os = "macos") {
            Platform::MacOs
        } else {
            Platform::Windows
        };
        assert_eq!(current_platform(), expected);
    }

    #[test]
    fn windows_stub_services_report_unsupported() {
        assert!(UnsupportedClipboard.change_token().is_err());
        assert!(UnsupportedOcr.supported_languages().is_err());
        assert!(UnsupportedPaste.is_available().is_err());
    }
}
