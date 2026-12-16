use std::sync::Arc;

use glintshot_core::capture::Capturer;
use glintshot_core::clipboard::{ClipboardBackend, ClipboardEvents, PasteInjector};
use glintshot_core::clock::Clock;
use glintshot_core::errors::PlatformError;
use glintshot_core::fs_port::FsPort;
use glintshot_core::ocr::OcrEngine;
use glintshot_core::settings::Platform;
use glintshot_core::system::{
    AppInfoProvider, PermissionProbe, ShutterEffect, SoundPlayer, SystemEvents, UrlOpener,
};

use crate::main_thread::MainThreadRunner;

pub struct PlatformServices {
    pub capturer: Arc<dyn Capturer>,
    pub clipboard: Arc<dyn ClipboardBackend>,
    pub clipboard_events: Arc<dyn ClipboardEvents>,
    pub paste: Arc<dyn PasteInjector>,
    pub permissions: Arc<dyn PermissionProbe>,
    pub app_info: Arc<dyn AppInfoProvider>,
    pub system_events: Arc<dyn SystemEvents>,
    pub sound: Arc<dyn SoundPlayer>,
    pub shutter: Arc<dyn ShutterEffect>,
    pub clock: Arc<dyn Clock>,
    pub fs: Arc<dyn FsPort>,
    pub ocr: Arc<dyn OcrEngine>,
    pub opener: Arc<dyn UrlOpener>,
}

#[cfg(target_os = "macos")]
pub fn services(runner: Arc<dyn MainThreadRunner>) -> Result<PlatformServices, PlatformError> {
    let clock: Arc<dyn Clock> = Arc::new(crate::clock::SystemClock::new());
    Ok(PlatformServices {
        capturer: Arc::new(crate::capture::XcapCapturer::new()),
        clipboard: Arc::new(crate::clipboard::PasteboardBackend::new(Arc::clone(
            &runner,
        ))),
        clipboard_events: Arc::new(crate::clipboard::PasteboardEvents::new(Arc::clone(&runner))),
        paste: Arc::new(crate::paste::MacPaste::new(Arc::clone(&runner))),
        permissions: Arc::new(crate::permissions::CgPermissionProbe),
        app_info: Arc::new(crate::app_info::WorkspaceAppInfo::new(Arc::clone(&runner))),
        system_events: Arc::new(crate::system_events::MacSystemEvents::new()),
        sound: Arc::new(crate::sound::NsSoundPlayer::new(Arc::clone(&runner))),
        shutter: Arc::new(crate::shutter::MacShutter::new(
            Arc::clone(&runner),
            Arc::clone(&clock),
        )),
        clock,
        fs: Arc::new(crate::fs::StdFs),
        ocr: Arc::new(crate::ocr::VisionOcr),
        opener: Arc::new(crate::opener::WorkspaceOpener::new(runner)),
    })
}

#[cfg(target_os = "windows")]
pub fn services(_runner: Arc<dyn MainThreadRunner>) -> Result<PlatformServices, PlatformError> {
    Ok(PlatformServices {
        capturer: Arc::new(crate::capture::WindowsCapturer::new()),
        clipboard: Arc::new(crate::clipboard::WindowsClipboard),
        clipboard_events: Arc::new(crate::clipboard::WindowsClipboardEvents),
        paste: Arc::new(crate::paste::WindowsPaste),
        permissions: Arc::new(crate::permissions::WindowsPermissions),
        app_info: Arc::new(crate::app_info::ForegroundAppInfo),
        system_events: Arc::new(crate::system_events::WindowsSystemEvents::new()),
        sound: Arc::new(crate::sound::AliasSoundPlayer),
        shutter: Arc::new(crate::shutter::LayeredShutter::new()),
        clock: Arc::new(crate::clock::SystemClock::new()),
        fs: Arc::new(crate::fs::StdFs),
        ocr: Arc::new(crate::ocr::WinRtOcr),
        opener: Arc::new(crate::opener::ShellOpener),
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
    use glintshot_core::ocr::OCR_TILE_SIDE;

    use super::*;
    use crate::main_thread::QueuedRunner;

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
    fn the_services_have_an_engine_that_reads_text() {
        let runner = QueuedRunner::new(Arc::new(|_| Ok(())), Arc::new(|| true));
        let services = services(Arc::new(runner)).unwrap();
        let side = services.ocr.max_side().unwrap();
        assert!((1..=OCR_TILE_SIDE).contains(&side));
    }
}
