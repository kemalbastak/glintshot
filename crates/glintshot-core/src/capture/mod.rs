pub mod controller;
pub mod direct;
pub mod driver;
pub mod export;
pub mod frame_cache;
pub mod last_area;
pub mod layout_cell;
#[cfg(any(test, feature = "mock"))]
pub mod mock;
pub mod window_list;

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::errors::PlatformError;
use crate::geometry::{
    DesktopSpace, GeometryError, MAX_MONITORS, MonitorId, MonitorInfo, MonitorLayout, PhysSize,
    expected_physical,
};
use crate::image_ops::{MAX_TOTAL_PIXELS, check_pixel_budget};

use window_list::RawWindow;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CaptureId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorProfile {
    Srgb,
    DisplayP3,
    Unknown { wide_gamut: bool },
}

#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    pub monitor: MonitorId,
    pub width: u32,
    pub height: u32,
    pub profile: ColorProfile,
    pixels: Vec<u8>,
}

impl Frame {
    pub fn new(
        monitor: MonitorId,
        width: u32,
        height: u32,
        profile: ColorProfile,
        pixels: Vec<u8>,
    ) -> Result<Self, CaptureError> {
        let pixel_count = u64::from(width) * u64::from(height);
        check_pixel_budget(pixel_count).map_err(|_| CaptureError::TooLarge {
            total_pixels: pixel_count,
            limit: MAX_TOTAL_PIXELS,
        })?;
        if pixel_count == 0 || pixel_count * 4 != pixels.len() as u64 {
            return Err(CaptureError::Backend {
                operation: "frame_new",
                detail: "pixel buffer does not match the frame size".to_owned(),
            });
        }
        Ok(Self {
            monitor,
            width,
            height,
            profile,
            pixels,
        })
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn pixels_mut(&mut self) -> &mut [u8] {
        &mut self.pixels
    }

    pub fn into_pixels(self) -> Vec<u8> {
        self.pixels
    }
}

impl fmt::Debug for Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Frame")
            .field("monitor", &self.monitor)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("profile", &self.profile)
            .field("pixels_len", &self.pixels.len())
            .finish()
    }
}

pub trait Capturer: Send + Sync {
    fn monitors(&self) -> Result<MonitorLayout, CaptureError>;
    fn capture_all(&self, layout: &MonitorLayout) -> Result<Vec<Frame>, CaptureError>;
    fn capture_monitor(&self, layout: &MonitorLayout, id: MonitorId)
    -> Result<Frame, CaptureError>;
    fn windows(&self, layout: &MonitorLayout) -> Result<Vec<RawWindow>, CaptureError>;
    fn desktop_space(&self) -> DesktopSpace;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CaptureError {
    #[error("screen recording permission is not granted")]
    PermissionDenied,
    #[error("no monitors to capture")]
    NoMonitors,
    #[error("monitor {monitor} is gone")]
    MonitorGone { monitor: u32 },
    #[error("monitor {monitor} frame is {actual:?}, expected {expected:?}")]
    SizeMismatch {
        monitor: u32,
        expected: PhysSize,
        actual: PhysSize,
    },
    #[error("capture has {total_pixels} pixels, above the limit of {limit}")]
    TooLarge { total_pixels: u64, limit: u64 },
    #[error("{operation} failed: {detail}")]
    Backend {
        operation: &'static str,
        detail: String,
    },
    #[error(transparent)]
    Geometry(#[from] GeometryError),
    #[error(transparent)]
    Platform(#[from] PlatformError),
}

pub fn validate_frames(layout: &MonitorLayout, frames: &[Frame]) -> Result<(), CaptureError> {
    let monitors = layout.monitors();
    let mut seen = [false; MAX_MONITORS];
    for frame in frames {
        let index = monitors
            .binary_search_by_key(&frame.monitor, |m| m.id)
            .map_err(|_| CaptureError::MonitorGone {
                monitor: frame.monitor.0,
            })?;
        let slot = seen.get_mut(index).ok_or(CaptureError::MonitorGone {
            monitor: frame.monitor.0,
        })?;
        if std::mem::replace(slot, true) {
            return Err(CaptureError::Backend {
                operation: "validate_frames",
                detail: "duplicate frame for a monitor".to_owned(),
            });
        }
        validate_frame(&monitors[index], frame)?;
    }
    match monitors.iter().zip(seen).find(|(_, seen)| !seen) {
        Some((missing, _)) => Err(CaptureError::MonitorGone {
            monitor: missing.id.0,
        }),
        None => Ok(()),
    }
}

pub fn validate_frame(monitor: &MonitorInfo, frame: &Frame) -> Result<(), CaptureError> {
    if frame.monitor != monitor.id {
        return Err(CaptureError::MonitorGone {
            monitor: monitor.id.0,
        });
    }
    let expected = expected_physical(monitor);
    let actual = PhysSize {
        width: frame.width,
        height: frame.height,
    };
    if actual != expected {
        return Err(CaptureError::SizeMismatch {
            monitor: monitor.id.0,
            expected,
            actual,
        });
    }
    Ok(())
}

pub fn check_capture_budget(layout: &MonitorLayout) -> Result<u64, CaptureError> {
    check_pixels(layout.total_physical_pixels())
}

pub fn check_monitor_budget(monitor: &MonitorInfo) -> Result<u64, CaptureError> {
    check_pixels(u64::from(monitor.physical.width) * u64::from(monitor.physical.height))
}

fn check_pixels(total_pixels: u64) -> Result<u64, CaptureError> {
    check_pixel_budget(total_pixels).map_err(|_| CaptureError::TooLarge {
        total_pixels,
        limit: MAX_TOTAL_PIXELS,
    })?;
    Ok(total_pixels)
}

#[cfg(test)]
mod tests {
    use super::mock::{MockCapturer, layout_of, monitor};
    use super::*;

    fn frame(id: u32, width: u32, height: u32) -> Frame {
        let len = width as usize * height as usize * 4;
        Frame::new(
            MonitorId(id),
            width,
            height,
            ColorProfile::Srgb,
            vec![0; len],
        )
        .unwrap()
    }

    #[test]
    fn frame_new_rejects_wrong_buffer_length() {
        let short = Frame::new(MonitorId(1), 2, 2, ColorProfile::Srgb, vec![0; 15]);
        assert!(matches!(
            short,
            Err(CaptureError::Backend {
                operation: "frame_new",
                ..
            })
        ));
        let long = Frame::new(MonitorId(1), 2, 2, ColorProfile::Srgb, vec![0; 20]);
        assert!(matches!(long, Err(CaptureError::Backend { .. })));
        let empty = Frame::new(MonitorId(1), 0, 2, ColorProfile::Srgb, Vec::new());
        assert!(matches!(empty, Err(CaptureError::Backend { .. })));
        let oversized = Frame::new(MonitorId(1), 20_000, 10_001, ColorProfile::Srgb, Vec::new());
        assert_eq!(
            oversized,
            Err(CaptureError::TooLarge {
                total_pixels: 200_020_000,
                limit: MAX_TOTAL_PIXELS
            })
        );
        assert!(Frame::new(MonitorId(1), 2, 2, ColorProfile::DisplayP3, vec![0; 16]).is_ok());
    }

    #[test]
    fn frame_debug_holds_no_pixels() {
        let mut frame = frame(3, 1, 1);
        frame.pixels_mut().copy_from_slice(&[201, 202, 203, 204]);
        let text = format!("{frame:?}");
        assert!(text.contains("pixels_len: 4"), "{text}");
        assert!(!text.contains("201"), "{text}");
        assert_eq!(frame.pixels(), [201, 202, 203, 204]);
        assert_eq!(frame.into_pixels(), [201, 202, 203, 204]);
    }

    #[test]
    fn validate_frames_maps_monitor_ids_to_expected_physical_sizes() {
        let layout = layout_of(vec![
            monitor(1, 0.0, 4.0, 3.0, 2.0),
            monitor(2, 4.0, 5.0, 3.0, 1.0),
        ]);
        assert_eq!(
            validate_frames(&layout, &[frame(2, 5, 3), frame(1, 8, 6)]),
            Ok(())
        );
        assert_eq!(
            validate_frames(&layout, &[frame(1, 4, 3), frame(2, 5, 3)]),
            Err(CaptureError::SizeMismatch {
                monitor: 1,
                expected: PhysSize {
                    width: 8,
                    height: 6
                },
                actual: PhysSize {
                    width: 4,
                    height: 3
                },
            })
        );
        assert!(matches!(
            validate_frames(&layout, &[frame(1, 8, 5), frame(2, 5, 3)]),
            Err(CaptureError::SizeMismatch { monitor: 1, .. })
        ));
        assert!(matches!(
            validate_frames(&layout, &[frame(1, 8, 6), frame(2, 4, 3)]),
            Err(CaptureError::SizeMismatch { monitor: 2, .. })
        ));
    }

    #[test]
    fn validate_frames_rejects_missing_unknown_and_duplicate_monitors() {
        let layout = layout_of(vec![
            monitor(1, 0.0, 4.0, 3.0, 2.0),
            monitor(2, 4.0, 5.0, 3.0, 1.0),
        ]);
        assert_eq!(
            validate_frames(&layout, &[frame(1, 8, 6)]),
            Err(CaptureError::MonitorGone { monitor: 2 })
        );
        assert_eq!(
            validate_frames(&layout, &[frame(1, 8, 6), frame(2, 5, 3), frame(9, 1, 1)]),
            Err(CaptureError::MonitorGone { monitor: 9 })
        );
        assert!(matches!(
            validate_frames(&layout, &[frame(1, 8, 6), frame(1, 8, 6)]),
            Err(CaptureError::Backend {
                operation: "validate_frames",
                ..
            })
        ));
    }

    #[test]
    fn capture_budget_refuses_above_200_megapixels() {
        let at_limit = layout_of(vec![
            monitor(1, 0.0, 10_000.0, 10_000.0, 1.0),
            monitor(2, 10_000.0, 10_000.0, 10_000.0, 1.0),
        ]);
        assert_eq!(check_capture_budget(&at_limit), Ok(MAX_TOTAL_PIXELS));
        let over = layout_of(vec![
            monitor(1, 0.0, 10_000.0, 10_000.0, 1.0),
            monitor(2, 10_000.0, 10_000.0, 10_001.0, 1.0),
        ]);
        assert_eq!(
            check_capture_budget(&over),
            Err(CaptureError::TooLarge {
                total_pixels: 200_010_000,
                limit: MAX_TOTAL_PIXELS
            })
        );
    }

    #[test]
    fn mock_capturer_frames_satisfy_the_capture_contract() {
        let layout = layout_of(vec![
            monitor(1, 0.0, 4.0, 3.0, 2.0),
            monitor(2, 4.0, 5.0, 3.0, 1.0),
        ]);
        let mock = MockCapturer::new(layout.clone());
        let capturer: &dyn Capturer = &mock;
        assert_eq!(capturer.monitors(), Ok(layout.clone()));
        let frames = capturer.capture_all(&layout).unwrap();
        assert_eq!(validate_frames(&layout, &frames), Ok(()));
        assert_eq!((mock.monitors_calls(), mock.capture_calls()), (1, 1));

        let second = layout.get(MonitorId(2)).unwrap();
        let frame = capturer.capture_monitor(&layout, second.id).unwrap();
        assert_eq!(validate_frame(second, &frame), Ok(()));
        assert_eq!(
            capturer.capture_monitor(&layout, MonitorId(9)),
            Err(CaptureError::MonitorGone { monitor: 9 })
        );
        assert_eq!(mock.captured_monitors(), [MonitorId(2), MonitorId(9)]);
        assert_eq!(mock.capture_calls(), 3);
    }

    #[test]
    fn validate_frame_checks_the_monitor_and_its_size() {
        let retina = monitor(1, 0.0, 4.0, 3.0, 2.0);
        assert_eq!(validate_frame(&retina, &frame(1, 8, 6)), Ok(()));
        assert!(matches!(
            validate_frame(&retina, &frame(1, 4, 3)),
            Err(CaptureError::SizeMismatch { monitor: 1, .. })
        ));
        assert_eq!(
            validate_frame(&retina, &frame(2, 8, 6)),
            Err(CaptureError::MonitorGone { monitor: 1 })
        );
    }

    #[test]
    fn monitor_budget_counts_one_monitor() {
        let at_limit = monitor(1, 0.0, 20_000.0, 10_000.0, 1.0);
        assert_eq!(check_monitor_budget(&at_limit), Ok(MAX_TOTAL_PIXELS));
        let over = monitor(1, 0.0, 10_000.0, 5_001.0, 2.0);
        assert_eq!(
            check_monitor_budget(&over),
            Err(CaptureError::TooLarge {
                total_pixels: 200_040_000,
                limit: MAX_TOTAL_PIXELS
            })
        );
    }
}
