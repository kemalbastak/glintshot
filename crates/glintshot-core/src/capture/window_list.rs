use std::fmt;

use crate::geometry::{
    DesktopRect, DesktopSpace, MonitorId, MonitorInfo, MonitorLayout, PhysRect, SignedPxRect,
    to_desktop, to_monitor_px,
};

pub const MAX_WINDOWS: usize = 256;

#[derive(Clone, PartialEq)]
pub struct RawWindow {
    pub id: u32,
    pub pid: u32,
    pub title: Option<String>,
    pub app_name: Option<String>,
    pub bounds: DesktopRect,
    pub minimized: bool,
    pub on_screen: bool,
    pub overlay_layer: bool,
}

impl fmt::Debug for RawWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RawWindow")
            .field("id", &self.id)
            .field("pid", &self.pid)
            .field("bounds", &self.bounds)
            .field("minimized", &self.minimized)
            .field("on_screen", &self.on_screen)
            .field("overlay_layer", &self.overlay_layer)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowTarget {
    pub id: u32,
    pub monitor: MonitorId,
    pub rect: PhysRect,
}

pub fn window_targets(
    raw: &[RawWindow],
    layout: &MonitorLayout,
    space: DesktopSpace,
    own_pid: u32,
) -> Vec<WindowTarget> {
    raw.iter()
        .filter(|window| {
            window.pid != own_pid && window.on_screen && !window.minimized && !window.overlay_layer
        })
        .filter_map(|window| {
            let monitor = monitor_with_most_area(layout, window.bounds, space)?;
            let rect = clip_to_monitor(to_monitor_px(monitor, window.bounds, space), monitor)?;
            Some(WindowTarget {
                id: window.id,
                monitor: monitor.id,
                rect,
            })
        })
        .take(MAX_WINDOWS)
        .collect()
}

fn monitor_with_most_area(
    layout: &MonitorLayout,
    bounds: DesktopRect,
    space: DesktopSpace,
) -> Option<&MonitorInfo> {
    let mut best = None;
    let mut best_area = 0.0;
    for monitor in layout.monitors() {
        let area = shared_area(to_desktop(monitor, monitor.logical, space), bounds);
        if area > best_area {
            best = Some(monitor);
            best_area = area;
        }
    }
    best
}

fn shared_area(a: DesktopRect, b: DesktopRect) -> f64 {
    let width = a.right().min(b.right()) - a.x.max(b.x);
    let height = a.bottom().min(b.bottom()) - a.y.max(b.y);
    width.max(0.0) * height.max(0.0)
}

fn clip_to_monitor(px: SignedPxRect, monitor: &MonitorInfo) -> Option<PhysRect> {
    let clip_axis = |start: i64, len: i64, limit: u32| {
        let limit = i64::from(limit);
        let lo = start.clamp(0, limit);
        let hi = start.saturating_add(len).clamp(0, limit);
        let len = u32::try_from(hi - lo).ok().filter(|len| *len > 0)?;
        Some((i32::try_from(lo).ok()?, len))
    };
    let (x, width) = clip_axis(px.x, px.width, monitor.physical.width)?;
    let (y, height) = clip_axis(px.y, px.height, monitor.physical.height)?;
    Some(PhysRect {
        x,
        y,
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;
    use crate::capture::mock::{layout_of, monitor};

    const MACOS: &str = include_str!("../../tests/fixtures/windows/macos_mixed.json");
    const WINDOWS: &str = include_str!("../../tests/fixtures/windows/windows_borders.json");

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Fixture {
        space: String,
        own_pid: u32,
        monitors: MonitorLayout,
        windows: Vec<Entry>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Entry {
        case: String,
        id: u32,
        pid: u32,
        title: Option<String>,
        app_name: Option<String>,
        bounds: [f64; 4],
        #[serde(default)]
        minimized: bool,
        #[serde(default = "visible")]
        on_screen: bool,
        #[serde(default)]
        overlay_layer: bool,
        target: Option<ExpectedTarget>,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct ExpectedTarget {
        monitor: MonitorId,
        rect: PhysRect,
    }

    fn visible() -> bool {
        true
    }

    fn fixture(text: &str) -> (Fixture, DesktopSpace) {
        let fixture: Fixture = serde_json::from_str(text).unwrap();
        let space = match fixture.space.as_str() {
            "points" => DesktopSpace::Points,
            "pixels" => DesktopSpace::Pixels,
            other => panic!("unknown space {other}"),
        };
        (fixture, space)
    }

    fn raw(entry: &Entry) -> RawWindow {
        let [x, y, width, height] = entry.bounds;
        RawWindow {
            id: entry.id,
            pid: entry.pid,
            title: entry.title.clone(),
            app_name: entry.app_name.clone(),
            bounds: DesktopRect {
                x,
                y,
                width,
                height,
            },
            minimized: entry.minimized,
            on_screen: entry.on_screen,
            overlay_layer: entry.overlay_layer,
        }
    }

    #[test]
    fn each_fixture_window_is_dropped_or_clipped_to_its_monitor() {
        for text in [MACOS, WINDOWS] {
            let (fixture, space) = fixture(text);
            for entry in &fixture.windows {
                let expected: Vec<WindowTarget> = entry
                    .target
                    .iter()
                    .map(|target| WindowTarget {
                        id: entry.id,
                        monitor: target.monitor,
                        rect: target.rect,
                    })
                    .collect();
                assert_eq!(
                    window_targets(&[raw(entry)], &fixture.monitors, space, fixture.own_pid),
                    expected,
                    "{}",
                    entry.case
                );
            }
        }
    }

    #[test]
    fn the_front_to_back_order_is_kept() {
        for (text, expected) in [
            (MACOS, vec![103, 109, 110, 111, 112, 113]),
            (WINDOWS, vec![201, 202, 208]),
        ] {
            let (fixture, space) = fixture(text);
            let windows: Vec<RawWindow> = fixture.windows.iter().map(raw).collect();
            let ids: Vec<u32> = window_targets(&windows, &fixture.monitors, space, fixture.own_pid)
                .into_iter()
                .map(|target| target.id)
                .collect();
            assert_eq!(ids, expected);
        }
    }

    fn window(id: u32, pid: u32) -> RawWindow {
        RawWindow {
            id,
            pid,
            title: Some("SENTINEL-title".to_owned()),
            app_name: Some("SENTINEL-app".to_owned()),
            bounds: DesktopRect {
                x: 1.0,
                y: 1.0,
                width: 2.0,
                height: 2.0,
            },
            minimized: false,
            on_screen: true,
            overlay_layer: false,
        }
    }

    #[test]
    fn the_list_keeps_the_256_front_windows_that_count() {
        let layout = layout_of(vec![monitor(1, 0.0, 10.0, 10.0, 1.0)]);
        let own = (0..40).map(|id| window(id, 7));
        let others = (100..400).map(|id| window(id, 8));
        let windows: Vec<RawWindow> = own.chain(others).collect();
        let targets = window_targets(&windows, &layout, DesktopSpace::Points, 7);
        assert_eq!(targets.len(), MAX_WINDOWS);
        assert_eq!(targets.first().map(|t| t.id), Some(100));
        assert_eq!(targets.last().map(|t| t.id), Some(355));
    }

    #[test]
    fn no_windows_are_found_without_monitors() {
        let targets = window_targets(
            &[window(1, 8)],
            &MonitorLayout::empty(),
            DesktopSpace::Points,
            7,
        );
        assert_eq!(targets, []);
    }

    #[test]
    fn debug_output_hides_the_title_and_the_app_name() {
        let text = format!("{:?}", window(1, 8));
        assert!(!text.contains("SENTINEL"), "{text}");
        assert!(text.contains("pid: 8"), "{text}");
    }
}
