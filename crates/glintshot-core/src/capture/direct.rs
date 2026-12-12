use std::fmt;

use super::CaptureId;
use crate::geometry::{MonitorInfo, PhysRect, PhysSize};
use crate::image_ops::ImageOpsError;
use crate::shots::ShotSource;
use crate::system::AppIdentity;

#[derive(Clone, PartialEq)]
pub struct DirectCapture {
    pub capture: CaptureId,
    pub monitor: MonitorInfo,
    pub rect: PhysRect,
    pub source: ShotSource,
    pub source_app: Option<AppIdentity>,
    pub frame_size: PhysSize,
    pub rgba: Vec<u8>,
}

impl fmt::Debug for DirectCapture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DirectCapture")
            .field("capture", &self.capture)
            .field("monitor", &self.monitor.id)
            .field("rect", &self.rect)
            .field("source", &self.source)
            .field("source_app", &self.source_app)
            .field("frame_size", &self.frame_size)
            .field("rgba_len", &self.rgba.len())
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DirectError {
    #[error("the frame of the capture is missing")]
    FrameMissing,
    #[error(transparent)]
    Image(ImageOpsError),
}

pub trait DirectSink: Send + Sync {
    fn deliver(&self, direct: DirectCapture) -> Result<(), DirectError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::mock::monitor;

    #[test]
    fn debug_output_hides_pixels_monitor_name_and_app() {
        let mut info = monitor(1, 0.0, 1.0, 1.0, 1.0);
        info.name = "SENTINEL-monitor".to_owned();
        let direct = DirectCapture {
            capture: CaptureId(1),
            monitor: info,
            rect: PhysRect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            source: ShotSource::Full,
            source_app: Some(AppIdentity {
                pid: 412,
                name: "SENTINEL-app".to_owned(),
                bundle_id: None,
            }),
            frame_size: PhysSize {
                width: 1,
                height: 1,
            },
            rgba: vec![201, 202, 203, 204],
        };
        let text = format!("{direct:?}");
        assert!(!text.contains("SENTINEL"), "{text}");
        assert!(!text.contains("201"), "{text}");
        assert!(text.contains("rgba_len: 4"), "{text}");
    }
}
