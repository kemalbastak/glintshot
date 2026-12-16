mod desktop;
mod monitor;
mod placement;
mod shelf;
mod topology;

use serde::{Deserialize, Serialize};

pub use desktop::{
    DesktopRect, DesktopSpace, SignedPxRect, from_desktop, monitor_at_desktop, monitor_of_window,
    to_desktop, to_monitor_px,
};
pub use monitor::{MAX_MONITORS, MonitorInfo, MonitorLayout, apply_work_areas, expected_physical};
pub use placement::{overlay_window_frame, place_quick_card};
pub use shelf::{SizeRange, preview_rect, shelf_frame, shelf_range};
pub use topology::{TopologyDiff, topology_diff};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MonitorId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub struct ScaleFactor(f64);

const MIN_SCALE: f64 = 0.5;
const MAX_SCALE: f64 = 8.0;

impl ScaleFactor {
    pub fn new(v: f64) -> Result<Self, GeometryError> {
        if (MIN_SCALE..=MAX_SCALE).contains(&v) {
            Ok(Self(v))
        } else {
            Err(GeometryError::InvalidScale)
        }
    }

    pub fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for ScaleFactor {
    type Error = GeometryError;

    fn try_from(v: f64) -> Result<Self, Self::Error> {
        Self::new(v)
    }
}

impl From<ScaleFactor> for f64 {
    fn from(s: ScaleFactor) -> Self {
        s.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhysSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhysPoint {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhysRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LogicalPoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LogicalSize {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LogicalRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorRect {
    pub monitor: MonitorId,
    pub rect: PhysRect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GeometryError {
    #[error("scale factor must be finite and within 0.5..=8.0")]
    InvalidScale,
    #[error("monitor layout is empty")]
    EmptyLayout,
    #[error("monitor layout has {count} monitors")]
    TooManyMonitors { count: usize },
    #[error("monitor {id} appears twice")]
    DuplicateMonitor { id: u32 },
    #[error("monitor {id} has a zero size")]
    ZeroSize { id: u32 },
    #[error("monitor {id} is not in the layout")]
    UnknownMonitor { id: u32 },
}

fn scaled(v: f64, s: ScaleFactor) -> i64 {
    (v * s.0).round() as i64
}

fn saturate_i32(v: i64) -> i32 {
    v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

fn span_len(start: i64, end: i64) -> u32 {
    (end - start).clamp(0, i64::from(u32::MAX)) as u32
}

pub fn to_physical_point(p: LogicalPoint, s: ScaleFactor) -> PhysPoint {
    PhysPoint {
        x: saturate_i32(scaled(p.x, s)),
        y: saturate_i32(scaled(p.y, s)),
    }
}

pub fn to_logical_point(p: PhysPoint, s: ScaleFactor) -> LogicalPoint {
    LogicalPoint {
        x: f64::from(p.x) / s.0,
        y: f64::from(p.y) / s.0,
    }
}

pub fn to_physical_rect(r: LogicalRect, s: ScaleFactor) -> PhysRect {
    let x0 = scaled(r.x, s);
    let y0 = scaled(r.y, s);
    PhysRect {
        x: saturate_i32(x0),
        y: saturate_i32(y0),
        width: span_len(x0, scaled(r.x + r.width, s)),
        height: span_len(y0, scaled(r.y + r.height, s)),
    }
}

pub fn to_logical_rect(r: PhysRect, s: ScaleFactor) -> LogicalRect {
    LogicalRect {
        x: f64::from(r.x) / s.0,
        y: f64::from(r.y) / s.0,
        width: f64::from(r.width) / s.0,
        height: f64::from(r.height) / s.0,
    }
}

pub fn clamp_rect(r: PhysRect, bounds: PhysSize) -> PhysRect {
    let clamp_axis = |start: i32, len: u32, limit: u32| {
        let limit = i64::from(limit);
        let lo = i64::from(start).clamp(0, limit);
        let hi = (i64::from(start) + i64::from(len)).clamp(0, limit);
        (lo, span_len(lo, hi))
    };
    let (x, width) = clamp_axis(r.x, r.width, bounds.width);
    let (y, height) = clamp_axis(r.y, r.height, bounds.height);
    PhysRect {
        x: saturate_i32(x),
        y: saturate_i32(y),
        width,
        height,
    }
}

pub fn lies_within(r: PhysRect, bounds: PhysSize) -> bool {
    r.width > 0 && r.height > 0 && clamp_rect(r, bounds) == r
}

pub fn logical_side(pixels: u32, s: ScaleFactor) -> u32 {
    ((f64::from(pixels) / s.0).round() as u32).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scale(v: f64) -> ScaleFactor {
        ScaleFactor::new(v).unwrap()
    }

    #[test]
    fn scale_factor_bounds() {
        for ok in [MIN_SCALE, 1.0, 1.5, MAX_SCALE] {
            assert_eq!(ScaleFactor::new(ok).map(ScaleFactor::get), Ok(ok));
        }
        for bad in [0.499_999, 8.000_001, 0.0, -2.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                ScaleFactor::new(bad),
                Err(GeometryError::InvalidScale),
                "{bad}"
            );
        }
        assert!(serde_json::from_str::<ScaleFactor>("9.0").is_err());
    }

    #[test]
    fn point_conversion_rounds_to_nearest_pixel() {
        assert_eq!(
            to_physical_point(LogicalPoint { x: 10.3, y: -4.8 }, scale(1.5)),
            PhysPoint { x: 15, y: -7 }
        );
        assert_eq!(
            to_logical_point(PhysPoint { x: 15, y: -7 }, scale(2.0)),
            LogicalPoint { x: 7.5, y: -3.5 }
        );
    }

    #[test]
    fn rect_conversion_rounds_edges_not_sizes() {
        let logical = LogicalRect {
            x: 0.4,
            y: 1.0,
            width: 1.2,
            height: 2.0,
        };
        assert_eq!(
            to_physical_rect(logical, scale(1.5)),
            PhysRect {
                x: 1,
                y: 2,
                width: 1,
                height: 3,
            }
        );
        assert_eq!(
            to_logical_rect(
                PhysRect {
                    x: -3,
                    y: 6,
                    width: 3,
                    height: 9,
                },
                scale(1.5)
            ),
            LogicalRect {
                x: -2.0,
                y: 4.0,
                width: 2.0,
                height: 6.0,
            }
        );
    }

    #[test]
    fn clamp_rect_intersects_with_bounds() {
        let bounds = PhysSize {
            width: 100,
            height: 50,
        };
        let cases = [
            (
                PhysRect {
                    x: -10,
                    y: 40,
                    width: 30,
                    height: 30,
                },
                PhysRect {
                    x: 0,
                    y: 40,
                    width: 20,
                    height: 10,
                },
            ),
            (
                PhysRect {
                    x: 90,
                    y: 0,
                    width: 10,
                    height: 50,
                },
                PhysRect {
                    x: 90,
                    y: 0,
                    width: 10,
                    height: 50,
                },
            ),
            (
                PhysRect {
                    x: 200,
                    y: -80,
                    width: 5,
                    height: 5,
                },
                PhysRect {
                    x: 100,
                    y: 0,
                    width: 0,
                    height: 0,
                },
            ),
            (
                PhysRect {
                    x: i32::MAX,
                    y: 0,
                    width: u32::MAX,
                    height: 1,
                },
                PhysRect {
                    x: 100,
                    y: 0,
                    width: 0,
                    height: 1,
                },
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(clamp_rect(input, bounds), expected, "{input:?}");
        }
    }
}
