use glintshot_core::capture::window_list::RawWindow;
use glintshot_core::capture::{CaptureError, Capturer, Frame};
use glintshot_core::errors::PlatformError;
use glintshot_core::geometry::{DesktopSpace, MonitorId, MonitorLayout};

#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedCapturer;

impl Capturer for UnsupportedCapturer {
    fn monitors(&self) -> Result<MonitorLayout, CaptureError> {
        Err(PlatformError::Unsupported {
            operation: "monitors",
        }
        .into())
    }

    fn capture_all(&self, _layout: &MonitorLayout) -> Result<Vec<Frame>, CaptureError> {
        Err(PlatformError::Unsupported {
            operation: "capture_all",
        }
        .into())
    }

    fn capture_monitor(
        &self,
        _layout: &MonitorLayout,
        _id: MonitorId,
    ) -> Result<Frame, CaptureError> {
        Err(PlatformError::Unsupported {
            operation: "capture_monitor",
        }
        .into())
    }

    fn windows(&self, _layout: &MonitorLayout) -> Result<Vec<RawWindow>, CaptureError> {
        Err(PlatformError::Unsupported {
            operation: "windows",
        }
        .into())
    }

    fn desktop_space(&self) -> DesktopSpace {
        DesktopSpace::Pixels
    }
}

#[cfg(test)]
mod tests {
    use glintshot_core::capture::mock::{layout_of, monitor};

    use super::*;

    #[test]
    fn every_capturer_method_is_unsupported() {
        let layout = layout_of(vec![monitor(1, 0.0, 100.0, 100.0, 1.0)]);
        assert_eq!(
            UnsupportedCapturer.monitors(),
            Err(CaptureError::Platform(PlatformError::Unsupported {
                operation: "monitors"
            }))
        );
        assert_eq!(
            UnsupportedCapturer.capture_all(&layout),
            Err(CaptureError::Platform(PlatformError::Unsupported {
                operation: "capture_all"
            }))
        );
        assert_eq!(
            UnsupportedCapturer.capture_monitor(&layout, MonitorId(1)),
            Err(CaptureError::Platform(PlatformError::Unsupported {
                operation: "capture_monitor"
            }))
        );
        assert_eq!(
            UnsupportedCapturer.windows(&layout),
            Err(CaptureError::Platform(PlatformError::Unsupported {
                operation: "windows"
            }))
        );
        assert_eq!(UnsupportedCapturer.desktop_space(), DesktopSpace::Pixels);
    }
}
