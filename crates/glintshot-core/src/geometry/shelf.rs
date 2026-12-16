use super::{LogicalRect, MonitorInfo};
use crate::settings::ShelfPosition;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SizeRange {
    pub min: f64,
    pub max: f64,
}

struct Dock {
    margin: f64,
    min_size: f64,
    max_share: f64,
}

const HORIZONTAL: Dock = Dock {
    margin: 24.0,
    min_size: 220.0,
    max_share: 0.6,
};
const VERTICAL: Dock = Dock {
    margin: 16.0,
    min_size: 300.0,
    max_share: 0.5,
};
const SMALLEST_SIDE: f64 = 1.0;
const MIN_PREVIEW_GROWTH: f64 = 320.0;

impl Dock {
    fn range(&self, monitor_side: f64, work_side: f64) -> SizeRange {
        let max = (monitor_side * self.max_share).min(self.room(work_side));
        let max = max.max(SMALLEST_SIDE);
        SizeRange {
            min: self.min_size.min(max),
            max,
        }
    }

    fn room(&self, work_side: f64) -> f64 {
        (work_side - 2.0 * self.margin).max(SMALLEST_SIDE)
    }

    fn growth(&self, work_side: f64, size: f64) -> f64 {
        let left = (self.room(work_side) - size).max(0.0);
        (work_side / 2.0).max(MIN_PREVIEW_GROWTH).min(left)
    }

    fn inset(&self, work_side: f64, size: f64) -> f64 {
        ((work_side - size) / 2.0).clamp(0.0, self.margin)
    }
}

pub fn shelf_range(position: ShelfPosition, monitor: &MonitorInfo) -> SizeRange {
    let screen = monitor.logical;
    let area = monitor.work_area.unwrap_or(screen);
    match position {
        ShelfPosition::Bottom | ShelfPosition::Top => HORIZONTAL.range(screen.height, area.height),
        ShelfPosition::Left | ShelfPosition::Right => VERTICAL.range(screen.width, area.width),
    }
}

pub fn shelf_frame(position: ShelfPosition, size: f64, monitor: &MonitorInfo) -> LogicalRect {
    let area = monitor.work_area.unwrap_or(monitor.logical);
    let SizeRange { min, max } = shelf_range(position, monitor);
    let size = size.max(min).min(max);
    let (dock, width, height) = match position {
        ShelfPosition::Bottom | ShelfPosition::Top => {
            (&HORIZONTAL, HORIZONTAL.room(area.width), size)
        }
        ShelfPosition::Left | ShelfPosition::Right => (&VERTICAL, size, VERTICAL.room(area.height)),
    };
    let left = dock.inset(area.width, width);
    let top = dock.inset(area.height, height);
    LogicalRect {
        x: match position {
            ShelfPosition::Right => area.x + area.width - width - left,
            _ => area.x + left,
        },
        y: match position {
            ShelfPosition::Bottom => area.y + area.height - height - top,
            _ => area.y + top,
        },
        width,
        height,
    }
}

pub fn preview_rect(position: ShelfPosition, size: f64, monitor: &MonitorInfo) -> LogicalRect {
    let area = monitor.work_area.unwrap_or(monitor.logical);
    let shelf = shelf_frame(position, size, monitor);
    match position {
        ShelfPosition::Bottom | ShelfPosition::Top => {
            let growth = HORIZONTAL.growth(area.height, shelf.height);
            LogicalRect {
                y: match position {
                    ShelfPosition::Bottom => shelf.y - growth,
                    _ => shelf.y,
                },
                height: shelf.height + growth,
                ..shelf
            }
        }
        ShelfPosition::Left | ShelfPosition::Right => {
            let growth = VERTICAL.growth(area.width, shelf.width);
            LogicalRect {
                x: match position {
                    ShelfPosition::Right => shelf.x - growth,
                    _ => shelf.x,
                },
                width: shelf.width + growth,
                ..shelf
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::capture::mock::monitor;
    use ShelfPosition::{Bottom, Left, Right, Top};

    const ALL: [ShelfPosition; 4] = [Bottom, Top, Left, Right];

    fn rect(x: f64, y: f64, width: f64, height: f64) -> LogicalRect {
        LogicalRect {
            x,
            y,
            width,
            height,
        }
    }

    fn screen(logical: LogicalRect, work_area: Option<LogicalRect>) -> MonitorInfo {
        MonitorInfo {
            logical,
            work_area,
            ..monitor(1, 0.0, 100.0, 100.0, 2.0)
        }
    }

    fn laptop() -> MonitorInfo {
        screen(
            rect(0.0, 0.0, 1440.0, 900.0),
            Some(rect(0.0, 25.0, 1440.0, 800.0)),
        )
    }

    fn is_inside(inner: LogicalRect, outer: LogicalRect) -> bool {
        inner.x >= outer.x
            && inner.y >= outer.y
            && inner.x + inner.width <= outer.x + outer.width
            && inner.y + inner.height <= outer.y + outer.height
    }

    #[test]
    fn frame_four_docks() {
        let primary = rect(0.0, 0.0, 1440.0, 900.0);
        let dock_left = screen(primary, Some(rect(70.0, 25.0, 1370.0, 875.0)));
        let dock_right = screen(primary, Some(rect(0.0, 25.0, 1370.0, 875.0)));
        let second = screen(
            rect(-1920.0, -180.0, 1920.0, 1080.0),
            Some(rect(-1920.0, -155.0, 1920.0, 1055.0)),
        );
        for (name, monitor, expected) in [
            (
                "Dock at the bottom",
                laptop(),
                [
                    rect(24.0, 501.0, 1392.0, 300.0),
                    rect(24.0, 49.0, 1392.0, 300.0),
                    rect(16.0, 41.0, 300.0, 768.0),
                    rect(1124.0, 41.0, 300.0, 768.0),
                ],
            ),
            (
                "Dock on the left",
                dock_left,
                [
                    rect(94.0, 576.0, 1322.0, 300.0),
                    rect(94.0, 49.0, 1322.0, 300.0),
                    rect(86.0, 41.0, 300.0, 843.0),
                    rect(1124.0, 41.0, 300.0, 843.0),
                ],
            ),
            (
                "Dock on the right",
                dock_right,
                [
                    rect(24.0, 576.0, 1322.0, 300.0),
                    rect(24.0, 49.0, 1322.0, 300.0),
                    rect(16.0, 41.0, 300.0, 843.0),
                    rect(1054.0, 41.0, 300.0, 843.0),
                ],
            ),
            (
                "second monitor at negative coordinates",
                second,
                [
                    rect(-1896.0, 576.0, 1872.0, 300.0),
                    rect(-1896.0, -131.0, 1872.0, 300.0),
                    rect(-1904.0, -139.0, 300.0, 1023.0),
                    rect(-316.0, -139.0, 300.0, 1023.0),
                ],
            ),
        ] {
            let frames = ALL.map(|position| shelf_frame(position, 300.0, &monitor));
            assert_eq!(frames, expected, "{name}");
        }
    }

    #[test]
    fn frame_clamps() {
        let bottom = |size| shelf_frame(Bottom, size, &laptop()).height;
        assert_eq!(bottom(900.0), 540.0);
        assert_eq!(bottom(540.0), 540.0);
        assert_eq!(bottom(220.0), 220.0);
        assert_eq!(bottom(120.0), 220.0);
        assert_eq!(bottom(f64::INFINITY), 540.0);
        assert_eq!(bottom(f64::NAN), 220.0);
        let left = |size| shelf_frame(Left, size, &laptop()).width;
        assert_eq!(left(1200.0), 720.0);
        assert_eq!(left(240.0), 300.0);

        let no_work_area = screen(rect(0.0, 0.0, 1440.0, 900.0), None);
        assert_eq!(
            shelf_frame(Bottom, 300.0, &no_work_area),
            rect(24.0, 576.0, 1392.0, 300.0)
        );
    }

    #[test]
    fn frame_on_a_tiny_monitor_keeps_a_positive_size_inside_it() {
        for side in [1.0, 10.0, 33.0, 49.0] {
            let area = rect(5.0, -5.0, side, side);
            let tiny = screen(area, None);
            for position in ALL {
                let frame = shelf_frame(position, 300.0, &tiny);
                assert!(frame.width >= 1.0 && frame.height >= 1.0, "{frame:?}");
                assert!(is_inside(frame, area), "{position:?} {side} {frame:?}");
            }
        }
    }

    #[test]
    fn the_preview_grows_inward_by_half_the_work_area_and_at_least_320() {
        let small = screen(rect(0.0, 0.0, 800.0, 620.0), None);
        let negative = screen(
            rect(-1920.0, -180.0, 1920.0, 1080.0),
            Some(rect(-1920.0, -155.0, 1920.0, 1055.0)),
        );
        for (name, monitor, size, expected) in [
            (
                "half of the side",
                laptop(),
                300.0,
                [
                    rect(24.0, 101.0, 1392.0, 700.0),
                    rect(24.0, 49.0, 1392.0, 700.0),
                    rect(16.0, 41.0, 1020.0, 768.0),
                    rect(404.0, 41.0, 1020.0, 768.0),
                ],
            ),
            (
                "at least 320, half is 310",
                small,
                220.0,
                [
                    rect(24.0, 56.0, 752.0, 540.0),
                    rect(24.0, 24.0, 752.0, 540.0),
                    rect(16.0, 16.0, 700.0, 588.0),
                    rect(84.0, 16.0, 700.0, 588.0),
                ],
            ),
            (
                "no more than the room that is left",
                laptop(),
                720.0,
                [
                    rect(24.0, 49.0, 1392.0, 752.0),
                    rect(24.0, 49.0, 1392.0, 752.0),
                    rect(16.0, 41.0, 1408.0, 768.0),
                    rect(16.0, 41.0, 1408.0, 768.0),
                ],
            ),
            (
                "negative origin",
                negative,
                300.0,
                [
                    rect(-1896.0, 48.5, 1872.0, 827.5),
                    rect(-1896.0, -131.0, 1872.0, 827.5),
                    rect(-1904.0, -139.0, 1260.0, 1023.0),
                    rect(-1276.0, -139.0, 1260.0, 1023.0),
                ],
            ),
        ] {
            let rects = ALL.map(|position| preview_rect(position, size, &monitor));
            assert_eq!(rects, expected, "{name}");
        }
    }

    #[test]
    fn range_limits() {
        let range = |position, monitor: &MonitorInfo| {
            let SizeRange { min, max } = shelf_range(position, monitor);
            (min, max)
        };
        for position in [Bottom, Top] {
            assert_eq!(range(position, &laptop()), (220.0, 540.0));
        }
        for position in [Left, Right] {
            assert_eq!(range(position, &laptop()), (300.0, 720.0));
        }

        let narrow = screen(rect(0.0, 0.0, 500.0, 900.0), None);
        assert_eq!(range(Left, &narrow), (250.0, 250.0));

        let small_work_area = screen(
            rect(0.0, 0.0, 1440.0, 900.0),
            Some(rect(0.0, 0.0, 600.0, 400.0)),
        );
        assert_eq!(range(Bottom, &small_work_area), (220.0, 352.0));
        assert_eq!(range(Right, &small_work_area), (300.0, 568.0));
    }

    proptest! {
        #[test]
        fn every_frame_keeps_its_range_its_margins_and_the_work_area(
            x in -4000.0..4000.0_f64,
            y in -4000.0..4000.0_f64,
            width in 50.0..8000.0_f64,
            height in 50.0..8000.0_f64,
            work_share in 0.5..1.0_f64,
            size in -100.0..9000.0_f64,
            index in 0..4_usize,
        ) {
            let position = ALL[index];
            let area = rect(x, y, width, (height * work_share).max(50.0));
            let monitor = screen(rect(x, y, width, height), Some(area));
            let SizeRange { min, max } = shelf_range(position, &monitor);
            prop_assert!(1.0 <= min && min <= max);

            let frame = shelf_frame(position, size, &monitor);
            let (thickness, margin) = match position {
                Bottom | Top => (frame.height, 24.0),
                Left | Right => (frame.width, 16.0),
            };
            prop_assert!((min..=max).contains(&thickness));
            const ROUNDING: f64 = 1e-6;
            let kept = margin - ROUNDING;
            prop_assert!(frame.x - area.x >= kept, "{frame:?}");
            prop_assert!(frame.y - area.y >= kept, "{frame:?}");
            prop_assert!(area.x + area.width - frame.x - frame.width >= kept, "{frame:?}");
            prop_assert!(area.y + area.height - frame.y - frame.height >= kept, "{frame:?}");
        }

        #[test]
        fn every_preview_covers_the_shelf_and_stays_in_the_work_area(
            x in -4000.0..4000.0_f64,
            y in -4000.0..4000.0_f64,
            width in 1.0..8000.0_f64,
            height in 1.0..8000.0_f64,
            work_share in 0.5..1.0_f64,
            size in -100.0..9000.0_f64,
            index in 0..4_usize,
        ) {
            const ROUNDING: f64 = 1e-6;
            let wider = |LogicalRect { x, y, width, height }| LogicalRect {
                x: x - ROUNDING,
                y: y - ROUNDING,
                width: width + 2.0 * ROUNDING,
                height: height + 2.0 * ROUNDING,
            };
            let position = ALL[index];
            let area = rect(x, y, width, (height * work_share).max(1.0));
            let monitor = screen(rect(x, y, width, height), Some(area));
            let shelf = shelf_frame(position, size, &monitor);
            let preview = preview_rect(position, size, &monitor);
            prop_assert!(is_inside(preview, wider(area)), "{preview:?}");
            prop_assert!(is_inside(shelf, wider(preview)), "{preview:?} {shelf:?}");
            let docked = |frame: LogicalRect| match position {
                Bottom => frame.y + frame.height,
                Top => frame.y,
                Left => frame.x,
                Right => frame.x + frame.width,
            };
            prop_assert!((docked(preview) - docked(shelf)).abs() < ROUNDING);
        }
    }
}
