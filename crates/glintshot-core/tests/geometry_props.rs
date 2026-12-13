use std::collections::BTreeMap;

use glintshot_core::geometry::{
    DesktopSpace, LogicalPoint, LogicalRect, LogicalSize, MonitorId, MonitorInfo, MonitorLayout,
    PhysPoint, PhysRect, ScaleFactor, TopologyDiff, clamp_rect, expected_physical,
    monitor_at_desktop, overlay_window_frame, place_quick_card, to_logical_point,
    to_physical_point, topology_diff,
};
use proptest::prelude::*;
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    layouts: BTreeMap<String, FixtureLayout>,
}

#[derive(Deserialize)]
struct FixtureLayout {
    monitors: MonitorLayout,
    lookups: Vec<Lookup>,
}

#[derive(Deserialize)]
struct Lookup {
    point: LogicalPoint,
    monitor: Option<MonitorId>,
}

#[cfg(test)]
fn fixture() -> Fixture {
    serde_json::from_str(include_str!("fixtures/geometry/layouts.json")).unwrap()
}

#[cfg(test)]
fn layout(name: &str) -> MonitorLayout {
    fixture().layouts.remove(name).unwrap().monitors
}

#[test]
fn layouts_fixture_a_to_e() {
    let fixture = fixture();
    let names: Vec<&str> = fixture.layouts.keys().map(String::as_str).collect();
    assert_eq!(names, ["a", "b", "c", "d", "e"]);
    for (name, entry) in &fixture.layouts {
        let monitors = entry.monitors.monitors();
        assert_eq!(
            monitors.iter().filter(|m| m.is_primary).count(),
            1,
            "{name}"
        );
        for m in monitors {
            assert_eq!(expected_physical(m), m.physical, "{name} {:?}", m.id);
        }
    }
    assert_eq!(
        fixture.layouts["e"].monitors.total_physical_pixels(),
        3 * 3840 * 2160
    );
}

fn monitor_at(layout: &MonitorLayout, p: LogicalPoint) -> Option<MonitorId> {
    monitor_at_desktop(layout, p.x, p.y, DesktopSpace::Points)
}

#[test]
fn monitor_at_desktop_shared_edges_and_gaps() {
    for (name, entry) in fixture().layouts {
        for lookup in &entry.lookups {
            assert_eq!(
                monitor_at(&entry.monitors, lookup.point),
                lookup.monitor,
                "layout {name} point {:?}",
                lookup.point
            );
        }
    }
}

fn check_roundtrip(layout: &MonitorLayout, index: usize, fx: f64, fy: f64) {
    let monitors = layout.monitors();
    let m = &monitors[index % monitors.len()];
    let global = LogicalPoint {
        x: m.logical.x + fx * m.logical.width,
        y: m.logical.y + fy * m.logical.height,
    };
    let local = LogicalPoint {
        x: global.x - m.logical.x,
        y: global.y - m.logical.y,
    };
    let back = to_logical_point(to_physical_point(local, m.scale), m.scale);
    assert!((back.x - local.x).abs() <= 0.5, "{local:?} -> {back:?}");
    assert!((back.y - local.y).abs() <= 0.5, "{local:?} -> {back:?}");

    let phys = PhysPoint {
        x: (fx * f64::from(m.physical.width)).floor() as i32,
        y: (fy * f64::from(m.physical.height)).floor() as i32,
    };
    let logical = to_logical_point(phys, m.scale);
    let again = to_physical_point(logical, m.scale);
    assert!((again.x - phys.x).abs() <= 1, "{phys:?} -> {again:?}");
    assert!((again.y - phys.y).abs() <= 1, "{phys:?} -> {again:?}");

    let on_desktop = LogicalPoint {
        x: logical.x + m.logical.x,
        y: logical.y + m.logical.y,
    };
    assert_eq!(monitor_at(layout, on_desktop), Some(m.id), "{phys:?}");
}

macro_rules! roundtrip_prop {
    ($name:ident, $layout:literal) => {
        proptest! {
            #![proptest_config(ProptestConfig::with_cases(1_000))]
            #[test]
            fn $name(index in 0usize..16, fx in 0.0f64..1.0, fy in 0.0f64..1.0) {
                check_roundtrip(&layout($layout), index, fx, fy);
            }
        }
    };
}

roundtrip_prop!(prop_logical_physical_roundtrip_a, "a");
roundtrip_prop!(prop_logical_physical_roundtrip_b, "b");
roundtrip_prop!(prop_logical_physical_roundtrip_c, "c");
roundtrip_prop!(prop_logical_physical_roundtrip_d, "d");
roundtrip_prop!(prop_logical_physical_roundtrip_e, "e");

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1_000))]
    #[test]
    fn clamp_never_leaves_monitor(
        layout_index in 0usize..5,
        monitor_index in 0usize..16,
        x in -20_000i32..20_000,
        y in -20_000i32..20_000,
        width in 0u32..40_000,
        height in 0u32..40_000,
    ) {
        let name = ["a", "b", "c", "d", "e"][layout_index];
        let layout = layout(name);
        let m = &layout.monitors()[monitor_index % layout.monitors().len()];
        let input = PhysRect { x, y, width, height };
        let clamped = clamp_rect(input, m.physical);
        prop_assert!(clamped.x >= 0 && clamped.y >= 0);
        prop_assert!(i64::from(clamped.x) + i64::from(clamped.width) <= i64::from(m.physical.width));
        prop_assert!(i64::from(clamped.y) + i64::from(clamped.height) <= i64::from(m.physical.height));
        if clamped.width > 0 && clamped.height > 0 {
            prop_assert!(clamped.x >= x && clamped.y >= y);
            prop_assert!(i64::from(clamped.x) + i64::from(clamped.width) <= i64::from(x) + i64::from(width));
            prop_assert!(i64::from(clamped.y) + i64::from(clamped.height) <= i64::from(y) + i64::from(height));
        }
    }
}

#[test]
fn overlay_frame_covers_menu_bar() {
    for (name, entry) in fixture().layouts {
        for m in entry.monitors.monitors() {
            let frame = overlay_window_frame(m);
            let work = m.work_area.unwrap();
            assert_eq!(frame, m.logical, "{name} {:?}", m.id);
            assert!(frame.y < work.y, "{name} {:?}", m.id);
        }
    }
}

fn inside(inner: LogicalRect, outer: LogicalRect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.width <= outer.x + outer.width
        && inner.y + inner.height <= outer.y + outer.height
}

#[test]
fn quick_card_inside_work_area() {
    let card = LogicalSize {
        width: 380.0,
        height: 260.0,
    };
    for (name, entry) in fixture().layouts {
        for m in entry.monitors.monitors() {
            let area = m.work_area.unwrap();
            let placed = place_quick_card(area, card, 20.0);
            assert!(inside(placed, area), "{name} {:?} {placed:?}", m.id);
            assert_eq!(placed.x + placed.width, area.x + area.width - 20.0);
            assert_eq!(placed.y + placed.height, area.y + area.height - 20.0);
            assert_eq!((placed.width, placed.height), (380.0, 260.0));
        }
    }

    let primary = layout("a").monitors()[0].work_area.unwrap();
    assert_eq!(
        place_quick_card(primary, card, 20.0),
        LogicalRect {
            x: 1328.0,
            y: 837.0,
            width: 380.0,
            height: 260.0,
        }
    );

    let tiny = LogicalRect {
        x: -300.0,
        y: -200.0,
        width: 300.0,
        height: 200.0,
    };
    let squeezed = place_quick_card(tiny, card, 20.0);
    assert!(inside(squeezed, tiny), "{squeezed:?}");
    assert_eq!(squeezed, tiny);
}

fn diff(added: &[u32], removed: &[u32], changed: &[u32]) -> TopologyDiff {
    let ids = |v: &[u32]| v.iter().copied().map(MonitorId).collect();
    TopologyDiff {
        added: ids(added),
        removed: ids(removed),
        changed: ids(changed),
    }
}

#[test]
fn topology_diff_add() {
    assert_eq!(
        topology_diff(&layout("a"), &layout("b")),
        diff(&[2], &[], &[])
    );
    assert_eq!(
        topology_diff(&layout("c"), &layout("b")),
        diff(&[2], &[3], &[])
    );
}

#[test]
fn topology_diff_remove() {
    assert_eq!(
        topology_diff(&layout("c"), &layout("a")),
        diff(&[], &[3], &[])
    );
    assert_eq!(
        topology_diff(&layout("e"), &layout("b")),
        diff(&[], &[3], &[1, 2])
    );
    assert_eq!(
        topology_diff(&layout("b"), &layout("c")),
        diff(&[3], &[2], &[])
    );
}

#[test]
fn topology_diff_scale_change() {
    let before = layout("b");
    let mut monitors: Vec<MonitorInfo> = before.monitors().to_vec();
    let external = &mut monitors[1];
    external.scale = ScaleFactor::new(2.0).unwrap();
    external.logical.width = 1280.0;
    external.logical.height = 720.0;
    let after = MonitorLayout::new(monitors).unwrap();
    let result = topology_diff(&before, &after);
    assert_eq!(result, diff(&[], &[], &[2]));
    assert!(!result.is_empty());
}

#[test]
fn topology_diff_origin_move() {
    let before = layout("b");
    let mut monitors: Vec<MonitorInfo> = before.monitors().to_vec();
    monitors[1].logical.y = -200.0;
    let after = MonitorLayout::new(monitors).unwrap();
    assert_eq!(topology_diff(&before, &after), diff(&[], &[], &[2]));
}

#[test]
fn topology_diff_same() {
    let result = topology_diff(&layout("d"), &layout("d"));
    assert_eq!(result, diff(&[], &[], &[]));
    assert!(result.is_empty());
}
