use super::{LogicalPoint, LogicalRect, MonitorId, MonitorInfo, MonitorLayout};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopSpace {
    Points,
    Pixels,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DesktopRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignedPxRect {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

impl DesktopRect {
    pub(crate) fn right(&self) -> f64 {
        self.x + self.width
    }

    pub(crate) fn bottom(&self) -> f64 {
        self.y + self.height
    }
}

pub fn to_monitor_px(m: &MonitorInfo, r: DesktopRect, s: DesktopSpace) -> SignedPxRect {
    let origin = to_desktop(m, m.logical, s);
    let scale = match s {
        DesktopSpace::Points => m.scale.get(),
        DesktopSpace::Pixels => 1.0,
    };
    let px = |v: f64, start: f64| ((v - start) * scale).round() as i64;
    let (x, y) = (px(r.x, origin.x), px(r.y, origin.y));
    SignedPxRect {
        x,
        y,
        width: px(r.right(), origin.x).saturating_sub(x),
        height: px(r.bottom(), origin.y).saturating_sub(y),
    }
}

pub fn to_desktop(m: &MonitorInfo, r: LogicalRect, s: DesktopSpace) -> DesktopRect {
    let edge = |v: f64| match s {
        DesktopSpace::Points => v,
        DesktopSpace::Pixels => (v * m.scale.get()).round(),
    };
    let (x, y) = (edge(r.x), edge(r.y));
    DesktopRect {
        x,
        y,
        width: edge(r.x + r.width) - x,
        height: edge(r.y + r.height) - y,
    }
}

pub fn monitor_at_desktop(l: &MonitorLayout, x: f64, y: f64, s: DesktopSpace) -> Option<MonitorId> {
    l.monitors()
        .iter()
        .find(|m| {
            let frame = to_desktop(m, m.logical, s);
            x >= frame.x && x < frame.right() && y >= frame.y && y < frame.bottom()
        })
        .map(|m| m.id)
}

pub fn from_desktop(m: &MonitorInfo, x: f64, y: f64, s: DesktopSpace) -> LogicalPoint {
    let points = |v: f64| match s {
        DesktopSpace::Points => v,
        DesktopSpace::Pixels => v / m.scale.get(),
    };
    LogicalPoint {
        x: points(x),
        y: points(y),
    }
}

fn shared_area(a: DesktopRect, b: DesktopRect) -> f64 {
    let width = a.right().min(b.right()) - a.x.max(b.x);
    let height = a.bottom().min(b.bottom()) - a.y.max(b.y);
    width.max(0.0) * height.max(0.0)
}

pub fn monitor_of_window(
    l: &MonitorLayout,
    window: DesktopRect,
    s: DesktopSpace,
) -> Option<&MonitorInfo> {
    l.monitors()
        .iter()
        .map(|m| (m, shared_area(window, to_desktop(m, m.logical, s))))
        .filter(|(_, area)| *area > 0.0)
        .reduce(|best, next| if next.1 > best.1 { next } else { best })
        .map(|(m, _)| m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::mock::{layout_of, monitor};

    fn rect(x: f64, y: f64, width: f64, height: f64) -> DesktopRect {
        DesktopRect {
            x,
            y,
            width,
            height,
        }
    }

    fn px(x: i64, y: i64, width: i64, height: i64) -> SignedPxRect {
        SignedPxRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn points_are_moved_to_the_monitor_origin_and_scaled() {
        let retina = monitor(1, 0.0, 1728.0, 1117.0, 2.0);
        let left = monitor(2, -1920.0, 1920.0, 1080.0, 1.0);
        let mut above_left = monitor(3, -1512.0, 1512.0, 982.0, 2.0);
        above_left.logical.y = -982.0;
        let cases = [
            (
                &retina,
                rect(10.5, 20.25, 300.5, 200.5),
                px(21, 41, 601, 401),
            ),
            (
                &retina,
                rect(-200.0, 900.0, 800.0, 600.0),
                px(-400, 1800, 1600, 1200),
            ),
            (&left, rect(-1900.0, 5.0, 100.0, 50.0), px(20, 5, 100, 50)),
            (&left, rect(0.0, 0.0, 10.0, 10.0), px(1920, 0, 10, 10)),
            (
                &above_left,
                rect(-1500.0, -972.0, 100.0, 50.0),
                px(24, 20, 200, 100),
            ),
        ];
        for (monitor, bounds, expected) in cases {
            assert_eq!(
                to_monitor_px(monitor, bounds, DesktopSpace::Points),
                expected,
                "{bounds:?}"
            );
        }
    }

    #[test]
    fn pixels_are_only_moved_to_the_monitor_origin() {
        let right = monitor(3, 3072.0, 1536.0, 864.0, 1.25);
        assert_eq!(
            to_monitor_px(
                &right,
                rect(3833.0, 0.0, 974.0, 1087.0),
                DesktopSpace::Pixels
            ),
            px(-7, 0, 974, 1087)
        );
    }

    #[test]
    fn unusable_bounds_have_no_area_and_do_not_overflow() {
        let m = monitor(1, 0.0, 100.0, 100.0, 2.0);
        let nan = to_monitor_px(
            &m,
            rect(f64::NAN, 0.0, f64::NAN, 10.0),
            DesktopSpace::Points,
        );
        assert_eq!(nan.width, 0);
        let huge = to_monitor_px(
            &m,
            rect(f64::MIN, 0.0, f64::MAX, 10.0),
            DesktopSpace::Points,
        );
        assert!(huge.width > 0);
    }

    #[test]
    fn logical_rects_become_desktop_rects_of_the_space() {
        let right = monitor(3, 3072.0, 1536.0, 864.0, 1.25);
        assert_eq!(
            to_desktop(&right, right.logical, DesktopSpace::Points),
            rect(3072.0, 0.0, 1536.0, 864.0)
        );
        assert_eq!(
            to_desktop(&right, right.logical, DesktopSpace::Pixels),
            rect(3840.0, 0.0, 1920.0, 1080.0)
        );
    }

    #[test]
    fn a_desktop_position_becomes_a_logical_one_of_its_monitor() {
        let right = monitor(3, 3072.0, 1536.0, 864.0, 1.25);
        for (space, x, y, expected) in [
            (DesktopSpace::Pixels, 3840.0, -10.0, (3072.0, -8.0)),
            (DesktopSpace::Points, 3840.0, -10.5, (3840.0, -10.5)),
        ] {
            let LogicalPoint { x, y } = from_desktop(&right, x, y, space);
            assert_eq!((x, y), expected, "{space:?}");
        }
    }

    #[test]
    fn a_window_belongs_to_the_monitor_that_shows_most_of_it() {
        let layout = mixed_layout();
        for (space, window, expected) in [
            (
                DesktopSpace::Pixels,
                rect(3700.0, 0.0, 300.0, 100.0),
                Some(3),
            ),
            (
                DesktopSpace::Pixels,
                rect(3680.0, 0.0, 300.0, 100.0),
                Some(1),
            ),
            (
                DesktopSpace::Pixels,
                rect(3100.0, 0.0, 300.0, 100.0),
                Some(1),
            ),
            (
                DesktopSpace::Points,
                rect(3100.0, 0.0, 300.0, 100.0),
                Some(3),
            ),
            (
                DesktopSpace::Pixels,
                rect(-200.0, 500.0, 201.0, 100.0),
                Some(2),
            ),
            (
                DesktopSpace::Pixels,
                rect(100.0, 2160.0, 300.0, 100.0),
                None,
            ),
            (DesktopSpace::Points, rect(2560.0, 0.0, 512.0, 100.0), None),
        ] {
            assert_eq!(
                monitor_of_window(&layout, window, space).map(|m| m.id.0),
                expected,
                "{space:?} {window:?}"
            );
        }
    }

    fn mixed_layout() -> MonitorLayout {
        layout_of(vec![
            monitor(1, 0.0, 2560.0, 1440.0, 1.5),
            monitor(2, -1920.0, 1920.0, 1080.0, 1.0),
            monitor(3, 3072.0, 1536.0, 864.0, 1.25),
        ])
    }

    #[test]
    fn the_monitor_under_a_desktop_position_depends_on_the_space() {
        let layout = mixed_layout();
        let cases = [
            (DesktopSpace::Pixels, 3839.0, 2159.0, Some(1)),
            (DesktopSpace::Pixels, 3840.0, 0.0, Some(3)),
            (DesktopSpace::Pixels, -1.0, 1079.0, Some(2)),
            (DesktopSpace::Pixels, -1.0, 1080.0, None),
            (DesktopSpace::Pixels, 5760.0, 0.0, None),
            (DesktopSpace::Points, 2559.0, 1439.0, Some(1)),
            (DesktopSpace::Points, 3840.0, 0.0, Some(3)),
            (DesktopSpace::Points, 2800.0, 0.0, None),
        ];
        for (space, x, y, expected) in cases {
            assert_eq!(
                monitor_at_desktop(&layout, x, y, space),
                expected.map(MonitorId),
                "{space:?} {x} {y}"
            );
        }
    }
}
