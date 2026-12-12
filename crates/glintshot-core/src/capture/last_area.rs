use crate::app_state::{AppStateStore, LastArea};
use crate::geometry::{
    MonitorId, MonitorLayout, PhysRect, ScaleFactor, clamp_rect, to_logical_rect, to_physical_rect,
};

pub trait LastAreaSource: Send + Sync {
    fn last_area(&self) -> Option<LastArea>;
}

impl LastAreaSource for AppStateStore {
    fn last_area(&self) -> Option<LastArea> {
        self.snapshot().last_area
    }
}

const MIN_SIDE: u32 = 2;

pub fn resolve_last_area(layout: &MonitorLayout, last: &LastArea) -> Option<(MonitorId, PhysRect)> {
    let monitor = layout.get(last.monitor_id).or_else(|| {
        layout
            .monitors()
            .iter()
            .find(|m| m.name == last.monitor_name && m.physical == last.monitor_size)
    })?;
    let stored_scale = ScaleFactor::new(last.scale).ok()?;
    let rect = if stored_scale == monitor.scale {
        last.rect
    } else {
        to_physical_rect(to_logical_rect(last.rect, stored_scale), monitor.scale)
    };
    let rect = clamp_rect(rect, monitor.physical);
    (rect.width >= MIN_SIDE && rect.height >= MIN_SIDE).then_some((monitor.id, rect))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::*;
    use crate::capture::mock::{layout_of, monitor};
    use crate::clock::{LocalDateTime, MockClock};
    use crate::fs_port::mock::MockFs;
    use crate::geometry::PhysSize;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> PhysRect {
        PhysRect {
            x,
            y,
            width,
            height,
        }
    }

    fn area(monitor_id: u32, rect: PhysRect, scale: f64) -> LastArea {
        LastArea {
            monitor_id: MonitorId(monitor_id),
            monitor_name: "Mock 1".to_owned(),
            monitor_size: PhysSize {
                width: 3456,
                height: 2234,
            },
            rect,
            scale,
        }
    }

    fn built_in(id: u32, width: f64, height: f64, scale: f64) -> MonitorLayout {
        let mut info = monitor(id, 0.0, width, height, scale);
        info.name = "Mock 1".to_owned();
        layout_of(vec![info, monitor(9, width, 1920.0, 1080.0, 1.0)])
    }

    #[test]
    fn resolve_last_area_table() {
        let stored = rect(400, 210, 1120, 680);
        let cases = [
            (
                "same monitor, same scale",
                built_in(1, 1728.0, 1117.0, 2.0),
                area(1, stored, 2.0),
                Some((1, stored)),
            ),
            (
                "new id, same name and size",
                built_in(5, 1728.0, 1117.0, 2.0),
                area(1, stored, 2.0),
                Some((5, stored)),
            ),
            (
                "new id, same name, other size",
                built_in(5, 1512.0, 982.0, 2.0),
                area(1, stored, 2.0),
                None,
            ),
            (
                "monitor is gone",
                layout_of(vec![monitor(9, 0.0, 1920.0, 1080.0, 1.0)]),
                area(1, stored, 2.0),
                None,
            ),
            (
                "scale 2 to 1.5",
                built_in(1, 2304.0, 1490.0, 1.5),
                area(1, stored, 2.0),
                Some((1, rect(300, 158, 840, 510))),
            ),
            (
                "scale 1 to 2 is clamped to the monitor",
                built_in(1, 1000.0, 600.0, 2.0),
                area(1, rect(900, 500, 400, 300), 1.0),
                Some((1, rect(1800, 1000, 200, 200))),
            ),
            (
                "lower resolution at the same scale",
                built_in(1, 600.0, 400.0, 2.0),
                area(1, stored, 2.0),
                Some((1, rect(400, 210, 800, 590))),
            ),
            (
                "outside the lower resolution",
                built_in(1, 600.0, 400.0, 2.0),
                area(1, rect(1300, 900, 400, 300), 2.0),
                None,
            ),
            (
                "one pixel wide after the clamp",
                built_in(1, 600.0, 400.0, 2.0),
                area(1, rect(1199, 0, 400, 300), 2.0),
                None,
            ),
            (
                "one pixel high after the clamp",
                built_in(1, 600.0, 400.0, 2.0),
                area(1, rect(0, 799, 400, 300), 2.0),
                None,
            ),
            (
                "two pixels are enough",
                built_in(1, 600.0, 400.0, 2.0),
                area(1, rect(1198, 798, 400, 300), 2.0),
                Some((1, rect(1198, 798, 2, 2))),
            ),
            (
                "stored scale is unusable",
                built_in(1, 1728.0, 1117.0, 2.0),
                area(1, stored, 0.0),
                None,
            ),
            (
                "no monitors",
                MonitorLayout::empty(),
                area(1, stored, 2.0),
                None,
            ),
        ];
        for (name, layout, last, expected) in cases {
            assert_eq!(
                resolve_last_area(&layout, &last),
                expected.map(|(id, rect)| (MonitorId(id), rect)),
                "{name}"
            );
        }
    }

    #[test]
    fn the_state_store_is_the_source_of_the_last_area() {
        let clock = MockClock::new(
            0,
            0,
            LocalDateTime {
                year: 2026,
                month: 1,
                day: 1,
                hour: 0,
                minute: 0,
                second: 0,
            },
        );
        let (store, _) = AppStateStore::load(
            PathBuf::from("/data/state.json"),
            Arc::new(MockFs::new()),
            Arc::new(clock),
        )
        .unwrap();
        let source: &dyn LastAreaSource = &store;
        assert_eq!(source.last_area(), None);
        let stored = area(1, rect(400, 210, 1120, 680), 2.0);
        store
            .update(|state| state.last_area = Some(stored.clone()))
            .unwrap();
        assert_eq!(source.last_area(), Some(stored));
    }
}
