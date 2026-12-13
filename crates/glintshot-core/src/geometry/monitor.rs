use std::fmt;

use serde::{Deserialize, Serialize};

use super::{GeometryError, LogicalPoint, LogicalRect, MonitorId, PhysSize, ScaleFactor};

pub const MAX_MONITORS: usize = 16;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorInfo {
    pub id: MonitorId,
    pub name: String,
    pub logical: LogicalRect,
    pub physical: PhysSize,
    pub scale: ScaleFactor,
    pub work_area: Option<LogicalRect>,
    pub is_primary: bool,
}

impl fmt::Debug for MonitorInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MonitorInfo")
            .field("id", &self.id)
            .field("name_len", &self.name.len())
            .field("logical", &self.logical)
            .field("physical", &self.physical)
            .field("scale", &self.scale)
            .field("work_area", &self.work_area)
            .field("is_primary", &self.is_primary)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Vec<MonitorInfo>", into = "Vec<MonitorInfo>")]
pub struct MonitorLayout {
    monitors: Vec<MonitorInfo>,
}

impl MonitorLayout {
    pub fn new(mut monitors: Vec<MonitorInfo>) -> Result<Self, GeometryError> {
        if monitors.is_empty() {
            return Err(GeometryError::EmptyLayout);
        }
        if monitors.len() > MAX_MONITORS {
            return Err(GeometryError::TooManyMonitors {
                count: monitors.len(),
            });
        }
        monitors.sort_by_key(|m| m.id);
        if let Some(pair) = monitors.windows(2).find(|pair| pair[0].id == pair[1].id) {
            return Err(GeometryError::DuplicateMonitor { id: pair[0].id.0 });
        }
        if let Some(m) = monitors.iter().find(|m| has_zero_size(m)) {
            return Err(GeometryError::ZeroSize { id: m.id.0 });
        }
        Ok(Self { monitors })
    }

    pub fn empty() -> Self {
        Self {
            monitors: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.monitors.is_empty()
    }

    pub fn monitors(&self) -> &[MonitorInfo] {
        &self.monitors
    }

    pub fn get(&self, id: MonitorId) -> Option<&MonitorInfo> {
        self.index_of(id).map(|i| &self.monitors[i])
    }

    pub fn monitor_at(&self, p: LogicalPoint) -> Option<MonitorId> {
        self.monitors
            .iter()
            .find(|m| contains(m.logical, p))
            .map(|m| m.id)
    }

    pub fn total_physical_pixels(&self) -> u64 {
        self.monitors
            .iter()
            .map(|m| u64::from(m.physical.width) * u64::from(m.physical.height))
            .sum()
    }

    pub fn set_work_area(&mut self, id: MonitorId, area: LogicalRect) -> Result<(), GeometryError> {
        let index = self
            .index_of(id)
            .ok_or(GeometryError::UnknownMonitor { id: id.0 })?;
        self.monitors[index].work_area = Some(area);
        Ok(())
    }

    fn index_of(&self, id: MonitorId) -> Option<usize> {
        self.monitors.binary_search_by_key(&id, |m| m.id).ok()
    }
}

fn has_zero_size(m: &MonitorInfo) -> bool {
    m.physical.width == 0
        || m.physical.height == 0
        || !(m.logical.width > 0.0 && m.logical.height > 0.0)
}

fn contains(r: LogicalRect, p: LogicalPoint) -> bool {
    p.x >= r.x && p.x < r.x + r.width && p.y >= r.y && p.y < r.y + r.height
}

const ORIGIN_TOLERANCE: f64 = 1.0;

fn same_origin(a: LogicalRect, b: LogicalRect) -> bool {
    (a.x - b.x).abs() <= ORIGIN_TOLERANCE && (a.y - b.y).abs() <= ORIGIN_TOLERANCE
}

impl TryFrom<Vec<MonitorInfo>> for MonitorLayout {
    type Error = GeometryError;

    fn try_from(monitors: Vec<MonitorInfo>) -> Result<Self, Self::Error> {
        Self::new(monitors)
    }
}

impl From<MonitorLayout> for Vec<MonitorInfo> {
    fn from(layout: MonitorLayout) -> Self {
        layout.monitors
    }
}

pub fn apply_work_areas(layout: &mut MonitorLayout, areas: &[(LogicalRect, LogicalRect)]) -> usize {
    let areas = &areas[..areas.len().min(MAX_MONITORS)];
    let mut matched = 0;
    for monitor in &mut layout.monitors {
        if let Some((_, work_area)) = areas
            .iter()
            .find(|(frame, _)| same_origin(*frame, monitor.logical))
        {
            monitor.work_area.get_or_insert(*work_area);
            matched += 1;
        }
    }
    matched
}

pub fn expected_physical(m: &MonitorInfo) -> PhysSize {
    let scaled = |v: f64| (v * m.scale.get()).round().clamp(0.0, f64::from(u32::MAX)) as u32;
    PhysSize {
        width: scaled(m.logical.width),
        height: scaled(m.logical.height),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> LogicalRect {
        LogicalRect {
            x,
            y,
            width,
            height,
        }
    }

    fn monitor(id: u32, logical: LogicalRect, scale: f64) -> MonitorInfo {
        MonitorInfo {
            id: MonitorId(id),
            name: format!("Display {id}"),
            logical,
            physical: PhysSize {
                width: (logical.width * scale).round() as u32,
                height: (logical.height * scale).round() as u32,
            },
            scale: ScaleFactor::new(scale).unwrap(),
            work_area: None,
            is_primary: id == 1,
        }
    }

    fn two_monitors() -> MonitorLayout {
        MonitorLayout::new(vec![
            monitor(2, rect(1728.0, 0.0, 2560.0, 1440.0), 1.0),
            monitor(1, rect(0.0, 0.0, 1728.0, 1117.0), 2.0),
        ])
        .unwrap()
    }

    #[test]
    fn new_validates_and_sorts_by_id() {
        let layout = two_monitors();
        let ids: Vec<u32> = layout.monitors().iter().map(|m| m.id.0).collect();
        assert_eq!(ids, [1, 2]);
        assert_eq!(layout.get(MonitorId(2)).map(|m| m.logical.x), Some(1728.0));
        assert_eq!(layout.total_physical_pixels(), 3456 * 2234 + 2560 * 1440);

        let base = rect(0.0, 0.0, 100.0, 100.0);
        assert_eq!(MonitorLayout::new(vec![]), Err(GeometryError::EmptyLayout));
        let seventeen = (0..=MAX_MONITORS as u32)
            .map(|id| monitor(id, rect(f64::from(id) * 100.0, 0.0, 100.0, 100.0), 1.0))
            .collect();
        assert_eq!(
            MonitorLayout::new(seventeen),
            Err(GeometryError::TooManyMonitors { count: 17 })
        );
        let sixteen: Vec<MonitorInfo> = (0..MAX_MONITORS as u32)
            .map(|id| monitor(id, rect(f64::from(id) * 100.0, 0.0, 100.0, 100.0), 1.0))
            .collect();
        assert!(MonitorLayout::new(sixteen).is_ok());
        assert_eq!(
            MonitorLayout::new(vec![monitor(3, base, 1.0), monitor(3, base, 2.0)]),
            Err(GeometryError::DuplicateMonitor { id: 3 })
        );
        let mut flat = monitor(4, rect(0.0, 0.0, 100.0, 0.0), 1.0);
        assert_eq!(
            MonitorLayout::new(vec![flat.clone()]),
            Err(GeometryError::ZeroSize { id: 4 })
        );
        flat.logical.height = 100.0;
        flat.physical.width = 0;
        assert_eq!(
            MonitorLayout::new(vec![flat.clone()]),
            Err(GeometryError::ZeroSize { id: 4 })
        );
        flat.physical.width = 100;
        flat.physical.height = 0;
        assert_eq!(
            MonitorLayout::new(vec![flat.clone()]),
            Err(GeometryError::ZeroSize { id: 4 })
        );
        flat.physical.height = 100;
        flat.logical.width = 0.0;
        assert_eq!(
            MonitorLayout::new(vec![flat]),
            Err(GeometryError::ZeroSize { id: 4 })
        );
    }

    #[test]
    fn expected_physical_rounds_logical_times_scale() {
        let m = monitor(1, rect(0.0, 0.0, 1706.67, 960.0), 1.5);
        assert_eq!(
            expected_physical(&m),
            PhysSize {
                width: 2560,
                height: 1440,
            }
        );
    }

    #[test]
    fn a_work_area_from_the_capturer_is_never_replaced() {
        let mut layout = two_monitors();
        let own = rect(0.0, 0.0, 1728.0, 1080.0);
        let other = rect(0.0, 0.0, 10.0, 10.0);
        layout.set_work_area(MonitorId(1), own).unwrap();
        let areas = layout.monitors().iter().map(|m| (m.logical, other));
        let areas: Vec<(LogicalRect, LogicalRect)> = areas.collect();
        assert_eq!(apply_work_areas(&mut layout, &areas), 2);
        let applied: Vec<Option<LogicalRect>> =
            layout.monitors().iter().map(|m| m.work_area).collect();
        assert_eq!(applied, [Some(own), Some(other)]);
    }

    #[test]
    fn apply_work_areas_match_origin_pm1() {
        let mut layout = two_monitors();
        let primary_area = rect(0.0, 38.0, 1728.0, 1079.0);
        let external_area = rect(1728.0, 25.0, 2560.0, 1415.0);
        let matched = apply_work_areas(
            &mut layout,
            &[
                (rect(1.0, -1.0, 1728.0, 1117.0), primary_area),
                (rect(1729.01, 0.0, 2560.0, 1440.0), external_area),
            ],
        );
        assert_eq!(matched, 1);
        assert_eq!(
            layout.get(MonitorId(1)).unwrap().work_area,
            Some(primary_area)
        );
        assert_eq!(layout.get(MonitorId(2)).unwrap().work_area, None);

        let matched = apply_work_areas(
            &mut layout,
            &[(rect(1727.0, 1.0, 2560.0, 1440.0), external_area)],
        );
        assert_eq!(matched, 1);
        assert_eq!(
            layout.get(MonitorId(2)).unwrap().work_area,
            Some(external_area)
        );
    }

    #[test]
    fn set_work_area_unknown_monitor_err() {
        let mut layout = two_monitors();
        let area = rect(0.0, 38.0, 1728.0, 1079.0);
        assert_eq!(
            layout.set_work_area(MonitorId(9), area),
            Err(GeometryError::UnknownMonitor { id: 9 })
        );
        assert_eq!(layout.set_work_area(MonitorId(1), area), Ok(()));
        assert_eq!(layout.get(MonitorId(1)).unwrap().work_area, Some(area));
    }
}
