use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::geometry::{
    DesktopRect, DesktopSpace, LogicalRect, LogicalSize, MonitorInfo, MonitorLayout, from_desktop,
    monitor_of_window, to_desktop,
};
use crate::i18n::Translator;
use crate::shots::{Shot, ShotHolder, ShotId, ShotStore};

pub const MAX_PINS: usize = 12;
pub const PIN_MIN_SCALE: f64 = 0.1;
pub const PIN_MAX_SCALE: f64 = 8.0;
pub const PIN_MAX_EXTENT: f64 = 16_384.0;
pub const PIN_MIN_SIDE: f64 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PinId(pub u32);

#[derive(Debug, Clone, PartialEq)]
pub struct PinPlace {
    pub frame: LogicalRect,
    pub monitor: MonitorInfo,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PinEntry {
    pub id: PinId,
    pub shot: ShotId,
    pub base: LogicalSize,
    pub frame: LogicalRect,
    pub monitor: MonitorInfo,
    pub scale: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinAction {
    Copy,
    Save,
    Edit,
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinMenuItem {
    pub id: String,
    pub label: String,
}

impl PinAction {
    const MENU: [Self; 4] = [Self::Copy, Self::Save, Self::Edit, Self::Close];

    fn menu_suffix(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Save => "save",
            Self::Edit => "edit",
            Self::Close => "close",
        }
    }

    fn label(self, t: &Translator) -> String {
        match self {
            Self::Copy => t.t("pin.copy"),
            Self::Save => t.t("pin.save"),
            Self::Edit => t.t("pin.edit"),
            Self::Close => t.t("pin.close"),
        }
    }
}

const MENU_PREFIX: &str = "pin-";
const ROUNDING: f64 = 1.0;

const MIN_VISIBLE: f64 = 32.0;

fn shows_enough(start: f64, length: f64, from: f64, to: f64, unit: f64) -> bool {
    let visible = (start + length).min(to) - start.max(from);
    visible >= (MIN_VISIBLE * unit).min(length / 2.0)
}

fn is_reachable(place: &PinPlace, layout: &MonitorLayout, space: DesktopSpace) -> bool {
    let unit = match space {
        DesktopSpace::Points => 1.0,
        DesktopSpace::Pixels => place.monitor.scale.get(),
    };
    let frame = to_desktop(&place.monitor, place.frame, space);
    layout.monitors().iter().any(|monitor| {
        let area = to_desktop(monitor, monitor.logical, space);
        shows_enough(frame.x, frame.width, area.x, area.right(), unit)
            && shows_enough(frame.y, frame.height, area.y, area.bottom(), unit)
    })
}

fn captured_place(
    shot: &Shot,
    layout: &MonitorLayout,
    cursor: &MonitorInfo,
    space: DesktopSpace,
) -> Option<PinPlace> {
    let LogicalSize { width, height } = shot.logical_size();
    let frame = LogicalRect {
        width,
        height,
        ..shot.place?
    };
    let known = shot.monitor.and_then(|id| layout.get(id));
    let monitor = match space {
        DesktopSpace::Points => known.unwrap_or(cursor),
        DesktopSpace::Pixels => known?,
    };
    let place = PinPlace {
        frame,
        monitor: monitor.clone(),
    };
    is_reachable(&place, layout, space).then_some(place)
}

pub fn place_pin(
    shot: &Shot,
    layout: &MonitorLayout,
    cursor: &MonitorInfo,
    space: DesktopSpace,
) -> PinPlace {
    captured_place(shot, layout, cursor, space).unwrap_or_else(|| {
        let area = cursor.work_area.unwrap_or(cursor.logical);
        let LogicalSize { width, height } = shot.logical_size();
        PinPlace {
            frame: LogicalRect {
                x: area.x + (area.width - width) / 2.0,
                y: area.y + (area.height - height) / 2.0,
                width,
                height,
            },
            monitor: cursor.clone(),
        }
    })
}

pub fn pin_min_scale(base: LogicalSize) -> f64 {
    (PIN_MIN_SIDE / base.width.min(base.height)).clamp(PIN_MIN_SCALE, 1.0)
}

pub fn pin_max_scale(base: LogicalSize) -> f64 {
    (PIN_MAX_EXTENT / base.width.max(base.height)).clamp(pin_min_scale(base), PIN_MAX_SCALE)
}

pub fn rescale_pin(
    frame: LogicalRect,
    base: LogicalSize,
    scale: f64,
    anchor: (f64, f64),
) -> (LogicalRect, f64) {
    let scale = scale.clamp(pin_min_scale(base), pin_max_scale(base));
    let (width, height) = (base.width * scale, base.height * scale);
    let next = LogicalRect {
        x: frame.x + (frame.width - width) * anchor.0,
        y: frame.y + (frame.height - height) * anchor.1,
        width,
        height,
    };
    (next, scale)
}

fn menu_id(id: PinId, action: PinAction) -> String {
    format!("{MENU_PREFIX}{}-{}", id.0, action.menu_suffix())
}

pub fn pin_menu(t: &Translator, id: PinId) -> [PinMenuItem; 4] {
    PinAction::MENU.map(|action| PinMenuItem {
        id: menu_id(id, action),
        label: action.label(t),
    })
}

pub fn parse_pin_menu_id(s: &str) -> Option<(PinId, PinAction)> {
    let (digits, suffix) = s.strip_prefix(MENU_PREFIX)?.split_once('-')?;
    let id = PinId(digits.parse().ok()?);
    let action = PinAction::MENU
        .into_iter()
        .find(|action| action.menu_suffix() == suffix)?;
    (menu_id(id, action) == s).then_some((id, action))
}

#[derive(Debug, Default)]
struct RegistryState {
    pins: Vec<PinEntry>,
    last_id: u32,
}

#[derive(Debug)]
pub struct PinRegistry {
    shots: Arc<ShotStore>,
    space: DesktopSpace,
    state: Mutex<RegistryState>,
}

impl PinRegistry {
    pub fn new(shots: Arc<ShotStore>, space: DesktopSpace) -> Self {
        Self {
            shots,
            space,
            state: Mutex::default(),
        }
    }

    pub fn space(&self) -> DesktopSpace {
        self.space
    }

    fn lock(&self) -> MutexGuard<'_, RegistryState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn open(&self, shot: ShotId, base: LogicalSize, place: PinPlace) -> Option<PinId> {
        let mut state = self.lock();
        if state.pins.len() >= MAX_PINS || !self.shots.hold(shot, ShotHolder::Pin) {
            return None;
        }
        state.last_id = state.last_id.saturating_add(1);
        let id = PinId(state.last_id);
        state.pins.push(PinEntry {
            id,
            shot,
            base,
            frame: place.frame,
            monitor: place.monitor,
            scale: 1.0,
        });
        Some(id)
    }

    pub fn get(&self, id: PinId) -> Option<PinEntry> {
        self.lock().pins.iter().find(|pin| pin.id == id).cloned()
    }

    pub fn len(&self) -> usize {
        self.lock().pins.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lock().pins.is_empty()
    }

    pub fn zoom(&self, id: PinId, scale: f64, anchor: (f64, f64)) -> Option<PinEntry> {
        let mut state = self.lock();
        let pin = state.pins.iter_mut().find(|pin| pin.id == id)?;
        (pin.frame, pin.scale) = rescale_pin(pin.frame, pin.base, scale, anchor);
        Some(pin.clone())
    }

    pub fn moved(&self, id: PinId, window: DesktopRect, layout: &MonitorLayout) {
        let mut state = self.lock();
        let Some(pin) = state.pins.iter_mut().find(|pin| pin.id == id) else {
            return;
        };
        if let Some(monitor) = monitor_of_window(layout, window, self.space) {
            pin.monitor = monitor.clone();
        }
        let origin = from_desktop(&pin.monitor, window.x, window.y, self.space);
        let moves = |from: f64, to: f64| (from - to).abs() >= ROUNDING;
        if moves(pin.frame.x, origin.x) || moves(pin.frame.y, origin.y) {
            pin.frame.x = origin.x;
            pin.frame.y = origin.y;
        }
    }

    pub fn remove(&self, id: PinId) -> Option<PinEntry> {
        let mut state = self.lock();
        let index = state.pins.iter().position(|pin| pin.id == id)?;
        let removed = state.pins.remove(index);
        if state.pins.iter().all(|pin| pin.shot != removed.shot) {
            self.shots.release(removed.shot, ShotHolder::Pin);
        }
        Some(removed)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::capture::mock::{layout_of, monitor};
    use crate::geometry::MonitorId;
    use crate::i18n::{Catalog, Locale};
    use crate::shots::{ShotInit, ShotSource};

    const EN: &str = include_str!("../../../src/locales/en.json");
    const TR: &str = include_str!("../../../src/locales/tr.json");

    fn rect(x: f64, y: f64, width: f64, height: f64) -> LogicalRect {
        LogicalRect {
            x,
            y,
            width,
            height,
        }
    }

    fn size(width: f64, height: f64) -> LogicalSize {
        LogicalSize { width, height }
    }

    fn shot(id: u64, pixels: (u32, u32), scale: f64, place: Option<LogicalRect>) -> Shot {
        Shot::new(ShotInit {
            id: ShotId(id),
            width: pixels.0,
            height: pixels.1,
            monitor: None,
            created_unix_ms: 0,
            source_app: None,
            source: ShotSource::Area,
            scale,
            place,
            rgba: Vec::new(),
            png: Vec::new(),
        })
    }

    fn desktop() -> MonitorLayout {
        layout_of(vec![
            monitor(1, 0.0, 1000.0, 800.0, 1.0),
            monitor(2, -1000.0, 1000.0, 800.0, 2.0),
        ])
    }

    fn placed(shot: &Shot, work_area: LogicalRect) -> LogicalRect {
        let mut cursor = monitor(1, 0.0, 1000.0, 800.0, 1.0);
        cursor.work_area = Some(work_area);
        place_pin(shot, &desktop(), &cursor, DesktopSpace::Points).frame
    }

    #[test]
    fn a_pin_covers_its_capture_at_one_to_one() {
        let area = rect(1728.0, 40.0, 1000.0, 800.0);
        for (scale, expected) in [
            (1.0, size(600.0, 300.0)),
            (1.5, size(400.0, 200.0)),
            (2.0, size(300.0, 150.0)),
        ] {
            let place = rect(-120.5, 64.0, expected.width, expected.height);
            let placed = placed(&shot(1, (600, 300), scale, Some(place)), area);
            assert_eq!(placed, place, "{scale}");
        }
    }

    #[test]
    fn a_place_without_a_usable_part_on_a_monitor_is_replaced_by_the_centre() {
        let area = rect(0.0, 0.0, 1000.0, 800.0);
        for (pixels, at, stays) in [
            ((300, 150), (968.0, 100.0), true),
            ((300, 150), (968.5, 100.0), false),
            ((300, 150), (999.0, 100.0), false),
            ((300, 150), (1000.0, 100.0), false),
            ((300, 150), (4000.0, 100.0), false),
            ((300, 150), (-1268.0, 100.0), true),
            ((300, 150), (-1268.5, 100.0), false),
            ((300, 150), (100.0, 768.0), true),
            ((300, 150), (100.0, 768.5), false),
            ((300, 150), (100.0, -118.0), true),
            ((300, 150), (100.0, -118.5), false),
            ((300, 150), (999.0, 799.0), false),
            ((20, 4), (989.0, 797.5), true),
            ((20, 4), (991.0, 100.0), false),
            ((20, 4), (100.0, 798.5), false),
            ((20, 4), (-10.0, 100.0), true),
            ((2400, 900), (-1200.0, -50.0), true),
        ] {
            let (width, height) = (f64::from(pixels.0), f64::from(pixels.1));
            let place = rect(at.0, at.1, width, height);
            let centre = rect(500.0 - width / 2.0, 400.0 - height / 2.0, width, height);
            assert_eq!(
                placed(&shot(1, pixels, 1.0, Some(place)), area),
                if stays { place } else { centre },
                "{pixels:?} {at:?}"
            );
        }
    }

    #[test]
    fn a_pin_of_a_halved_export_keeps_the_origin_and_its_own_size() {
        let place = rect(10.0, 20.0, 101.5, 50.5);
        let placed = placed(&shot(1, (102, 51), 1.0, Some(place)), place);
        assert_eq!(placed, rect(10.0, 20.0, 102.0, 51.0));
    }

    #[test]
    fn a_pin_without_a_known_place_is_centred_at_one_to_one() {
        let area = rect(1728.0, 40.0, 1000.0, 800.0);
        assert_eq!(
            placed(&shot(1, (600, 300), 2.0, None), area),
            rect(2078.0, 365.0, 300.0, 150.0)
        );
        assert_eq!(
            placed(&shot(1, (1200, 1000), 1.0, None), area),
            rect(1628.0, -60.0, 1200.0, 1000.0)
        );
    }

    #[test]
    fn the_scale_is_clamped_to_10_and_800_percent_and_to_the_largest_layer() {
        let frame = rect(100.0, 100.0, 200.0, 100.0);
        for (base, wanted, expected) in [
            (size(200.0, 100.0), 0.1, 0.1),
            (size(200.0, 100.0), 0.099, 0.1),
            (size(200.0, 100.0), 8.0, 8.0),
            (size(200.0, 100.0), 8.001, 8.0),
            (size(2048.0, 100.0), 9.0, 8.0),
            (size(4096.0, 100.0), 8.0, 4.0),
            (size(100.0, 8192.0), 8.0, 2.0),
            (size(4096.0, 100.0), 3.0, 3.0),
        ] {
            let (next, scale) = rescale_pin(frame, base, wanted, (0.5, 0.5));
            assert_eq!(scale, expected, "{base:?} {wanted}");
            assert_eq!(size(next.width, next.height).width, base.width * expected);
            assert_eq!(size(next.width, next.height).height, base.height * expected);
        }
        assert_eq!(pin_max_scale(size(200.0, 100.0)), 8.0);
        assert_eq!(pin_max_scale(size(100.0, 8192.0)), 2.0);
    }

    #[test]
    fn a_thin_or_tiny_pin_keeps_at_least_eight_points_or_its_own_size() {
        for (base, smallest) in [
            (size(200.0, 100.0), 0.1),
            (size(400.0, 80.0), 0.1),
            (size(400.0, 79.0), 8.0 / 79.0),
            (size(40.0, 500.0), 0.2),
            (size(500.0, 8.0), 1.0),
            (size(500.0, 1.0), 1.0),
            (size(1.0, 1.0), 1.0),
            (size(20_000.0, 4.0), 1.0),
        ] {
            assert_eq!(pin_min_scale(base), smallest, "{base:?}");
            assert!(pin_min_scale(base) <= pin_max_scale(base), "{base:?}");
            let frame = rect(0.0, 0.0, base.width, base.height);
            let (next, scale) = rescale_pin(frame, base, 0.01, (0.5, 0.5));
            assert_eq!(scale, smallest, "{base:?}");
            let side = next.width.min(next.height);
            assert!(
                side >= base.width.min(base.height).min(8.0) - 1e-9,
                "{side}"
            );
        }
    }

    #[test]
    fn a_pin_opens_inside_its_own_limits() {
        for base in [size(1.0, 1.0), size(500.0, 1.0), size(20_000.0, 4.0)] {
            let (_, pins) = registry(&[5]);
            let frame = rect(0.0, 0.0, base.width, base.height);
            let id = pins.open(ShotId(5), base, at(frame)).unwrap();
            let scale = pins.get(id).map(|pin| pin.scale).unwrap();
            assert!((pin_min_scale(base)..=pin_max_scale(base)).contains(&scale));
            assert_eq!(
                pins.zoom(id, 0.01, (0.0, 0.0)).map(|pin| pin.frame),
                Some(frame)
            );
        }
    }

    #[test]
    fn zooming_at_the_corners_keeps_that_corner() {
        let frame = rect(100.0, 50.0, 200.0, 100.0);
        let base = size(200.0, 100.0);
        assert_eq!(
            rescale_pin(frame, base, 2.0, (0.0, 0.0)).0,
            rect(100.0, 50.0, 400.0, 200.0)
        );
        assert_eq!(
            rescale_pin(frame, base, 2.0, (1.0, 1.0)).0,
            rect(-100.0, -50.0, 400.0, 200.0)
        );
        assert_eq!(
            rescale_pin(frame, base, 0.5, (0.25, 1.0)).0,
            rect(125.0, 100.0, 100.0, 50.0)
        );
    }

    proptest! {
        #[test]
        fn the_point_under_the_pointer_stays_within_one_pixel(
            origin in (-4000.0f64..4000.0, -4000.0f64..4000.0),
            base in (1.0f64..5000.0, 1.0f64..5000.0),
            from in 0.1f64..8.0,
            to in 0.0f64..20.0,
            anchor in (0.0f64..=1.0, 0.0f64..=1.0),
        ) {
            let base = size(base.0, base.1);
            let start = rect(origin.0, origin.1, base.width * from, base.height * from);
            let (next, scale) = rescale_pin(start, base, to, anchor);
            let under = |r: LogicalRect| (r.x + r.width * anchor.0, r.y + r.height * anchor.1);
            let (before, after) = (under(start), under(next));
            prop_assert!((before.0 - after.0).abs() <= 1.0, "{before:?} {after:?}");
            prop_assert!((before.1 - after.1).abs() <= 1.0, "{before:?} {after:?}");
            prop_assert!((0.1..=8.0).contains(&scale));
            prop_assert!(next.width.max(next.height) <= 16_384.0 + 1e-6);
        }
    }

    fn translator(locale: Locale) -> Translator {
        let catalog = |text| Catalog::from_json(text).unwrap();
        let active = match locale {
            Locale::En => EN,
            Locale::Tr => TR,
        };
        Translator::new(catalog(EN), catalog(active), locale)
    }

    #[test]
    fn the_menu_has_four_translated_items_in_order() {
        let rows = |locale| {
            pin_menu(&translator(locale), PinId(3))
                .map(|item| format!("{} {}", item.id, item.label))
        };
        assert_eq!(
            rows(Locale::En),
            [
                "pin-3-copy Copy",
                "pin-3-save Save",
                "pin-3-edit Edit",
                "pin-3-close Close"
            ]
        );
        assert_eq!(
            rows(Locale::Tr),
            [
                "pin-3-copy Kopyala",
                "pin-3-save Kaydet",
                "pin-3-edit Düzenle",
                "pin-3-close Kapat"
            ]
        );
    }

    #[test]
    fn menu_ids_parse_back_and_other_spellings_are_refused() {
        for (id, expected) in [
            ("pin-1-copy", (PinId(1), PinAction::Copy)),
            ("pin-12-save", (PinId(12), PinAction::Save)),
            ("pin-7-edit", (PinId(7), PinAction::Edit)),
            ("pin-4294967295-close", (PinId(u32::MAX), PinAction::Close)),
        ] {
            assert_eq!(parse_pin_menu_id(id), Some(expected), "{id}");
        }
        for id in [
            "pin-1",
            "pin-1-",
            "pin--copy",
            "pin-x-copy",
            "pin-01-copy",
            "pin-+1-copy",
            "pin-1-Copy",
            "pin-1-delete",
            "pin-1-copy-2",
            "pin-4294967296-copy",
            "recent-1",
            "quit",
            "",
        ] {
            assert_eq!(parse_pin_menu_id(id), None, "{id}");
        }
    }

    fn registry(shots: &[u64]) -> (Arc<ShotStore>, PinRegistry) {
        let store = Arc::new(ShotStore::new());
        for id in shots {
            store.insert(shot(*id, (200, 100), 1.0, None), ShotHolder::Card);
        }
        let pins = PinRegistry::new(Arc::clone(&store), DesktopSpace::Points);
        (store, pins)
    }

    fn at(frame: LogicalRect) -> PinPlace {
        PinPlace {
            frame,
            monitor: monitor(1, 0.0, 1000.0, 800.0, 1.0),
        }
    }

    fn move_to(pins: &PinRegistry, id: PinId, x: f64, y: f64) {
        let window = DesktopRect {
            x,
            y,
            width: 200.0,
            height: 100.0,
        };
        pins.moved(id, window, &desktop());
    }

    const BASE: LogicalSize = LogicalSize {
        width: 200.0,
        height: 100.0,
    };
    const FRAME: LogicalRect = LogicalRect {
        x: 10.0,
        y: 20.0,
        width: 200.0,
        height: 100.0,
    };

    #[test]
    fn an_open_pin_holds_its_shot_until_it_is_removed() {
        let (shots, pins) = registry(&[5]);
        let id = pins.open(ShotId(5), BASE, at(FRAME)).unwrap();
        let entry = PinEntry {
            id,
            shot: ShotId(5),
            base: BASE,
            frame: FRAME,
            monitor: at(FRAME).monitor,
            scale: 1.0,
        };
        assert_eq!(id, PinId(1));
        assert_eq!(pins.get(id), Some(entry.clone()));
        assert!(shots.is_held_by(ShotId(5), ShotHolder::Pin));
        assert!(!shots.release(ShotId(5), ShotHolder::Card));
        assert_eq!(pins.remove(id), Some(entry));
        assert!(shots.is_empty());
        assert!(pins.is_empty());
        assert_eq!(pins.remove(id), None);
    }

    #[test]
    fn closing_one_of_two_pins_keeps_the_shot() {
        let (shots, pins) = registry(&[5, 6]);
        let first = pins.open(ShotId(5), BASE, at(FRAME)).unwrap();
        let second = pins.open(ShotId(5), BASE, at(FRAME)).unwrap();
        let other = pins.open(ShotId(6), BASE, at(FRAME)).unwrap();
        for id in [5, 6] {
            shots.release(ShotId(id), ShotHolder::Card);
        }
        pins.remove(first);
        assert!(shots.is_held_by(ShotId(5), ShotHolder::Pin));
        pins.remove(second);
        assert!(shots.get(ShotId(5)).is_none());
        assert!(shots.is_held_by(ShotId(6), ShotHolder::Pin));
        assert_eq!(pins.get(other).map(|pin| pin.shot), Some(ShotId(6)));
    }

    #[test]
    fn the_thirteenth_pin_is_refused_without_a_hold_until_one_is_closed() {
        let (shots, pins) = registry(&[5, 6]);
        let ids: Vec<PinId> = (0..12)
            .map(|_| pins.open(ShotId(5), BASE, at(FRAME)).unwrap())
            .collect();
        assert_eq!(pins.open(ShotId(6), BASE, at(FRAME)), None);
        assert!(!shots.is_held_by(ShotId(6), ShotHolder::Pin));
        assert_eq!(pins.len(), 12);
        pins.remove(ids[3]);
        assert_eq!(pins.open(ShotId(6), BASE, at(FRAME)), Some(PinId(13)));
        assert!(shots.is_held_by(ShotId(6), ShotHolder::Pin));
    }

    #[test]
    fn a_shot_that_is_gone_gets_no_pin() {
        let (_, pins) = registry(&[]);
        assert_eq!(pins.open(ShotId(9), BASE, at(FRAME)), None);
        assert!(pins.is_empty());
    }

    #[test]
    fn zoom_and_move_change_only_their_pin() {
        let (_, pins) = registry(&[5]);
        let id = pins.open(ShotId(5), BASE, at(FRAME)).unwrap();
        let other = pins.open(ShotId(5), BASE, at(FRAME)).unwrap();
        let zoomed = pins.zoom(id, 2.0, (1.0, 0.0)).unwrap();
        assert_eq!(zoomed.frame, rect(-190.0, 20.0, 400.0, 200.0));
        assert_eq!(zoomed.scale, 2.0);
        assert_eq!(pins.get(id), Some(zoomed));
        move_to(&pins, id, 300.0, 80.5);
        let back = pins.zoom(id, 1.0, (0.0, 0.0)).unwrap();
        assert_eq!(back.frame, rect(300.0, 80.5, 200.0, 100.0));
        assert_eq!(pins.get(other).map(|pin| pin.frame), Some(FRAME));
        assert_eq!(pins.get(other).map(|pin| pin.scale), Some(1.0));
        pins.remove(id);
        assert_eq!(pins.zoom(id, 2.0, (0.0, 0.0)), None);
        move_to(&pins, id, 0.0, 0.0);
        assert_eq!(pins.get(id), None);
    }

    #[test]
    fn a_position_rounded_to_whole_pixels_does_not_move_the_pin() {
        let (_, pins) = registry(&[5]);
        let frame = rect(10.4, 20.6, 200.0, 100.0);
        let id = pins.open(ShotId(5), BASE, at(frame)).unwrap();
        let origin = |pins: &PinRegistry| pins.get(id).map(|pin| (pin.frame.x, pin.frame.y));
        move_to(&pins, id, 10.0, 21.0);
        assert_eq!(origin(&pins), Some((10.4, 20.6)));
        move_to(&pins, id, 11.4, 20.6);
        assert_eq!(origin(&pins), Some((11.4, 20.6)));
        move_to(&pins, id, 11.4, 19.0);
        assert_eq!(origin(&pins), Some((11.4, 19.0)));
    }

    fn windows_desktop() -> MonitorLayout {
        layout_of(vec![
            monitor(1, 0.0, 2560.0, 1440.0, 1.5),
            monitor(2, 3072.0, 1536.0, 864.0, 1.25),
        ])
    }

    fn windows_shot(monitor: Option<u32>, scale: f64, place: LogicalRect) -> Shot {
        Shot::new(ShotInit {
            id: ShotId(1),
            width: (place.width * scale) as u32,
            height: (place.height * scale) as u32,
            monitor: monitor.map(MonitorId),
            created_unix_ms: 0,
            source_app: None,
            source: ShotSource::Area,
            scale,
            place: Some(place),
            rgba: Vec::new(),
            png: Vec::new(),
        })
    }

    #[test]
    fn a_windows_pin_stays_on_the_monitor_of_its_capture() {
        let layout = windows_desktop();
        let cursor = layout.monitors()[0].clone();
        let place = |shot: &Shot| {
            let placed = place_pin(shot, &layout, &cursor, DesktopSpace::Pixels);
            (placed.frame, placed.monitor.id.0)
        };
        let on_second = rect(3100.0, 100.0, 400.0, 200.0);
        assert_eq!(
            place(&windows_shot(Some(2), 1.25, on_second)),
            (on_second, 2)
        );
        let centre = rect(1080.0, 620.0, 400.0, 200.0);
        let beside_every_monitor = rect(2560.0 + 1280.0, 100.0, 400.0, 200.0);
        for (monitor, scale, at) in [
            (Some(1), 1.5, beside_every_monitor),
            (Some(9), 1.25, on_second),
            (None, 1.25, on_second),
        ] {
            assert_eq!(
                place(&windows_shot(monitor, scale, at)),
                (centre, 1),
                "{monitor:?}"
            );
        }
    }

    #[test]
    fn the_smallest_usable_part_of_a_windows_pin_is_measured_in_its_own_scale() {
        let layout = layout_of(vec![monitor(1, 0.0, 1000.0, 800.0, 2.0)]);
        let cursor = layout.monitors()[0].clone();
        for (x, stays) in [(968.0, true), (970.0, false)] {
            let at = rect(x, 100.0, 300.0, 150.0);
            let placed = place_pin(
                &windows_shot(Some(1), 2.0, at),
                &layout,
                &cursor,
                DesktopSpace::Pixels,
            );
            assert_eq!(placed.frame == at, stays, "{x}");
        }
    }

    #[test]
    fn a_moved_windows_pin_takes_the_scale_of_the_monitor_below_it() {
        let layout = windows_desktop();
        let store = Arc::new(ShotStore::new());
        store.insert(shot(5, (200, 100), 1.0, None), ShotHolder::Card);
        let pins = PinRegistry::new(store, DesktopSpace::Pixels);
        let start = PinPlace {
            frame: FRAME,
            monitor: layout.monitors()[0].clone(),
        };
        let id = pins.open(ShotId(5), BASE, start).unwrap();
        let moved = |x: f64, y: f64| {
            let window = DesktopRect {
                x,
                y,
                width: 250.0,
                height: 125.0,
            };
            pins.moved(id, window, &layout);
            let pin = pins.get(id).unwrap();
            (pin.frame.x, pin.frame.y, pin.monitor.id.0)
        };
        assert_eq!(moved(300.0, 150.0), (200.0, 100.0, 1));
        assert_eq!(moved(4000.0, 250.0), (3200.0, 200.0, 2));
        assert_eq!(moved(300.0, -5000.0), (240.0, -4000.0, 2));
    }

    #[test]
    fn a_windows_pin_that_crosses_the_edge_by_one_pixel_changes_its_coordinates() {
        let layout = windows_desktop();
        let store = Arc::new(ShotStore::new());
        store.insert(shot(5, (200, 100), 1.0, None), ShotHolder::Card);
        let pins = PinRegistry::new(store, DesktopSpace::Pixels);
        let start = PinPlace {
            frame: rect(3715.0 / 1.5, 0.0, 200.0, 100.0),
            monitor: layout.monitors()[0].clone(),
        };
        let id = pins.open(ShotId(5), BASE, start).unwrap();
        let window = DesktopRect {
            x: 3716.0,
            y: 0.0,
            width: 250.0,
            height: 125.0,
        };
        pins.moved(id, window, &layout);
        let pin = pins.get(id).unwrap();
        assert_eq!((pin.frame.x, pin.monitor.id.0), (3716.0 / 1.25, 2));
    }
}
