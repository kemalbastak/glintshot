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
    Ok(windows_stub_services(Arc::new(
        crate::capture::WindowsCapturer::new(),
    )))
}

#[cfg(any(target_os = "windows", test))]
pub fn windows_stub_services(capturer: Arc<dyn Capturer>) -> PlatformServices {
    PlatformServices {
        capturer,
        clipboard: Arc::new(crate::clipboard::UnsupportedClipboard),
        permissions: Arc::new(crate::permissions::UnsupportedPermissions),
        app_info: Arc::new(crate::app_info::UnsupportedAppInfo),
        system_events: Arc::new(crate::system_events::UnsupportedSystemEvents),
        sound: Arc::new(crate::sound::UnsupportedSound),
        clock: Arc::new(crate::clock::SystemClock::with_local(
            crate::clock::windows::local_now,
        )),
        fs: Arc::new(crate::fs::StdFs),
    }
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
    use glintshot_core::capture::mock::{MockCapturer, layout_of, monitor};
    use glintshot_core::system::{PermissionState, SessionState};

    use super::*;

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
        let layout = layout_of(vec![monitor(1, 0.0, 4.0, 3.0, 1.0)]);
        let services = windows_stub_services(Arc::new(MockCapturer::new(layout)));
        assert!(services.clipboard.change_token().is_err());
        assert_eq!(
            services.permissions.screen_recording(),
            PermissionState::NotGranted
        );
        assert!(services.app_info.frontmost_app().is_err());
        assert_eq!(services.system_events.session_state(), SessionState::Active);
        assert!(services.sound.play_shutter().is_err());
        assert!(services.clock.local_now().is_err());
        assert!(services.clock.unix_ms() > 0);
    }
}
