use glintshot_core::geometry::{DesktopSpace, LogicalRect, MonitorInfo, to_desktop};

pub const EX_TOOL_WINDOW: u32 = 0x0000_0080;
pub const EX_APP_WINDOW: u32 = 0x0004_0000;
pub const EX_NO_ACTIVATE: u32 = 0x0800_0000;

pub const NO_SIZE: u32 = 0x0001;
pub const NO_MOVE: u32 = 0x0002;
pub const NO_Z_ORDER: u32 = 0x0004;
pub const NO_ACTIVATE: u32 = 0x0010;
pub const FRAME_CHANGED: u32 = 0x0020;
pub const SHOW_WINDOW: u32 = 0x0040;

pub const PLACE: u32 = NO_Z_ORDER | NO_ACTIVATE;
pub const RESTYLE: u32 = NO_SIZE | NO_MOVE | PLACE | FRAME_CHANGED;
pub const SHOW_ON_TOP: u32 = NO_SIZE | NO_MOVE | NO_ACTIVATE | SHOW_WINDOW;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WinWindowKind {
    Overlay,
    QuickCard,
    Pin,
    Shelf,
    Other,
}

pub fn ex_style(kind: WinWindowKind, current: u32) -> u32 {
    let hidden_from_switcher = (current & !EX_APP_WINDOW) | EX_TOOL_WINDOW;
    match kind {
        WinWindowKind::Overlay | WinWindowKind::Shelf => hidden_from_switcher,
        WinWindowKind::QuickCard | WinWindowKind::Pin => hidden_from_switcher | EX_NO_ACTIVATE,
        WinWindowKind::Other => current,
    }
}

pub fn skips_transitions(kind: WinWindowKind) -> bool {
    matches!(kind, WinWindowKind::Overlay | WinWindowKind::Shelf)
}

pub fn is_cloaked(alpha: f64) -> bool {
    alpha <= 0.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowPx {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl WindowPx {
    pub fn new(frame: LogicalRect, monitor: &MonitorInfo) -> Self {
        let frame = to_desktop(monitor, frame, DesktopSpace::Pixels);
        Self {
            x: frame.x as i32,
            y: frame.y as i32,
            width: frame.width as i32,
            height: frame.height as i32,
        }
    }

    pub fn from_edges(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            x: left,
            y: top,
            width: right.saturating_sub(left),
            height: bottom.saturating_sub(top),
        }
    }
}

pub fn settle<E>(
    wanted: WindowPx,
    mut place: impl FnMut() -> Result<WindowPx, E>,
) -> Result<bool, E> {
    Ok(place()? == wanted || place()? == wanted)
}

pub fn focus_after_menu(owner: isize, before: isize, now: isize) -> Option<isize> {
    (now == owner && before != owner && before != 0).then_some(before)
}

#[cfg(test)]
mod tests {
    use glintshot_core::geometry::{
        LogicalSize, MonitorId, MonitorLayout, SignedPxRect, overlay_window_frame, place_quick_card,
    };
    use glintshot_core::pin::{PinPlace, place_pin, rescale_pin};
    use glintshot_core::shots::{Shot, ShotId, ShotInit, ShotSource};

    use super::*;
    use crate::capture::win_layout::{RawMonitor, build_layout, rect_from_edges};

    const TOPMOST: u32 = 0x8;
    const LAYERED: u32 = 0x0008_0000;

    #[test]
    fn floating_windows_stay_out_of_alt_tab_and_only_overlay_and_shelf_may_take_focus() {
        use WinWindowKind::{Other, Overlay, Pin, QuickCard, Shelf};

        let kept = TOPMOST | LAYERED;
        for (kind, current, expected) in [
            (Overlay, kept, kept | EX_TOOL_WINDOW),
            (Overlay, EX_APP_WINDOW, EX_TOOL_WINDOW),
            (QuickCard, kept, kept | EX_TOOL_WINDOW | EX_NO_ACTIVATE),
            (QuickCard, EX_APP_WINDOW, EX_TOOL_WINDOW | EX_NO_ACTIVATE),
            (Pin, kept, kept | EX_TOOL_WINDOW | EX_NO_ACTIVATE),
            (Pin, EX_APP_WINDOW, EX_TOOL_WINDOW | EX_NO_ACTIVATE),
            (Shelf, kept, kept | EX_TOOL_WINDOW),
            (Shelf, EX_APP_WINDOW, EX_TOOL_WINDOW),
            (Other, EX_APP_WINDOW | kept, EX_APP_WINDOW | kept),
            (Other, 0, 0),
        ] {
            let style = ex_style(kind, current);
            assert_eq!(style, expected, "{kind:?} {current:#x}");
            assert_eq!(ex_style(kind, style), style, "{kind:?} again");
        }
    }

    #[test]
    fn only_overlays_and_the_shelf_skip_the_window_transitions() {
        for kind in [WinWindowKind::Overlay, WinWindowKind::Shelf] {
            assert!(skips_transitions(kind), "{kind:?}");
        }
        for kind in [
            WinWindowKind::QuickCard,
            WinWindowKind::Pin,
            WinWindowKind::Other,
        ] {
            assert!(!skips_transitions(kind), "{kind:?}");
        }
    }

    #[test]
    fn only_an_invisible_window_is_cloaked() {
        for (alpha, cloaked) in [(0.0, true), (-1.0, true), (0.01, false), (1.0, false)] {
            assert_eq!(is_cloaked(alpha), cloaked, "{alpha}");
        }
    }

    #[test]
    fn no_position_change_activates_a_window() {
        assert_eq!(PLACE, 0x4 | 0x10);
        assert_eq!(RESTYLE, 0x1 | 0x2 | 0x4 | 0x10 | 0x20);
        assert_eq!(SHOW_ON_TOP, 0x1 | 0x2 | 0x10 | 0x40);
    }

    #[test]
    fn a_closed_menu_gives_the_focus_back_only_when_its_pin_still_has_it() {
        for (owner, before, now, expected) in [
            (7, 3, 7, Some(3)),
            (7, 3, 4, None),
            (7, 3, 3, None),
            (7, 3, 0, None),
            (7, 0, 7, None),
            (7, 7, 7, None),
        ] {
            assert_eq!(
                focus_after_menu(owner, before, now),
                expected,
                "{before} {now}"
            );
        }
    }

    #[test]
    fn a_window_that_a_scale_change_moved_is_placed_once_more() {
        let wanted = px(3840, 0, 400, 300);
        let other = px(3840, 0, 320, 240);
        for (found, places, settled) in [
            (vec![wanted], 1, true),
            (vec![other, wanted], 2, true),
            (vec![other, other, wanted], 2, false),
        ] {
            let mut answers = found.clone().into_iter();
            let mut placed = 0;
            let done = settle::<()>(wanted, || {
                placed += 1;
                Ok(answers.next().unwrap())
            });
            assert_eq!((placed, done), (places, Ok(settled)), "{found:?}");
        }
        assert_eq!(settle(wanted, || Err("gone")), Err("gone"));
    }

    #[test]
    fn a_window_rect_is_read_from_its_edges() {
        assert_eq!(
            WindowPx::from_edges(-1920, 40, -1520, 340),
            px(-1920, 40, 400, 300)
        );
        assert_eq!(
            WindowPx::from_edges(i32::MIN, 0, i32::MAX, 1).width,
            i32::MAX
        );
    }

    fn px(x: i32, y: i32, width: i32, height: i32) -> WindowPx {
        WindowPx {
            x,
            y,
            width,
            height,
        }
    }

    fn raw(id: u32, frame: SignedPxRect, work: SignedPxRect, dpi: u32) -> RawMonitor {
        RawMonitor {
            id: MonitorId(id),
            name: format!("DISPLAY{id}"),
            frame,
            work,
            dpi,
            primary: id == 1,
        }
    }

    fn three_taskbars() -> MonitorLayout {
        let left = rect_from_edges(0, 0, 3840, 2160);
        let bottom = rect_from_edges(-1920, 40, 0, 1120);
        let hidden = rect_from_edges(3840, 0, 5760, 1080);
        build_layout(&[
            raw(1, left, rect_from_edges(72, 0, 3840, 2160), 144),
            raw(2, bottom, rect_from_edges(-1920, 40, 0, 1072), 96),
            raw(3, hidden, hidden, 120),
        ])
        .unwrap()
    }

    fn per_monitor(frame: impl Fn(&MonitorInfo) -> LogicalRect) -> [WindowPx; 3] {
        let layout = three_taskbars();
        [1, 2, 3].map(|id| {
            let monitor = layout.get(MonitorId(id)).unwrap();
            WindowPx::new(frame(monitor), monitor)
        })
    }

    #[test]
    fn an_overlay_covers_its_monitor_with_the_taskbar() {
        assert_eq!(
            per_monitor(overlay_window_frame),
            [
                px(0, 0, 3840, 2160),
                px(-1920, 40, 1920, 1080),
                px(3840, 0, 1920, 1080),
            ]
        );
    }

    #[test]
    fn the_card_keeps_its_margin_to_the_work_area_of_its_monitor() {
        let card = LogicalSize {
            width: 320.0,
            height: 200.0,
        };
        assert_eq!(
            per_monitor(|m| place_quick_card(m.work_area.unwrap(), card, 16.0)),
            [
                px(3840 - 480 - 24, 2160 - 300 - 24, 480, 300),
                px(-320 - 16, 1072 - 200 - 16, 320, 200),
                px(5760 - 400 - 20, 1080 - 250 - 20, 400, 250),
            ]
        );
    }

    #[test]
    fn a_wide_card_starts_beside_a_taskbar_on_the_left() {
        let layout = three_taskbars();
        let monitor = layout.get(MonitorId(1)).unwrap();
        let card = LogicalSize {
            width: 9_000.0,
            height: 200.0,
        };
        let frame = place_quick_card(monitor.work_area.unwrap(), card, 16.0);
        assert_eq!(
            WindowPx::new(frame, monitor),
            px(72, 2160 - 300 - 24, 3768, 300)
        );
    }

    fn pin_of(monitor: &MonitorInfo, known: bool) -> PinPlace {
        let layout = three_taskbars();
        let scale = monitor.scale.get();
        let shot = Shot::new(ShotInit {
            id: ShotId(1),
            width: 600,
            height: 300,
            monitor: Some(monitor.id),
            created_unix_ms: 0,
            source_app: None,
            source: ShotSource::Area,
            scale,
            place: known.then(|| LogicalRect {
                x: monitor.logical.x + 30.0 / scale,
                y: monitor.logical.y + 60.0 / scale,
                width: 600.0 / scale,
                height: 300.0 / scale,
            }),
            rgba: Vec::new(),
            png: Vec::new(),
        });
        place_pin(&shot, &layout, monitor, DesktopSpace::Pixels)
    }

    #[test]
    fn a_pin_covers_the_pixels_of_its_capture_on_every_monitor() {
        let covered = |known: bool| {
            per_monitor(|monitor| {
                let place = pin_of(monitor, known);
                assert_eq!(place.monitor.id, monitor.id);
                place.frame
            })
        };
        assert_eq!(
            covered(true),
            [
                px(30, 60, 600, 300),
                px(-1890, 100, 600, 300),
                px(3870, 60, 600, 300),
            ]
        );
        assert_eq!(
            covered(false),
            [
                px(72 + (3768 - 600) / 2, 930, 600, 300),
                px(-1260, 40 + (1032 - 300) / 2, 600, 300),
                px(4500, 390, 600, 300),
            ]
        );
    }

    #[test]
    fn a_zoomed_pin_keeps_the_corner_under_the_pointer_in_pixels() {
        let layout = three_taskbars();
        let monitor = layout.get(MonitorId(3)).unwrap();
        let place = pin_of(monitor, true);
        let base = LogicalSize {
            width: place.frame.width,
            height: place.frame.height,
        };
        let (zoomed, _) = rescale_pin(place.frame, base, 2.0, (0.0, 0.0));
        assert_eq!(WindowPx::new(zoomed, monitor), px(3870, 60, 1200, 600));
    }
}
