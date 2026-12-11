use std::cmp::Ordering;

use super::{MonitorId, MonitorInfo, MonitorLayout};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TopologyDiff {
    pub added: Vec<MonitorId>,
    pub removed: Vec<MonitorId>,
    pub changed: Vec<MonitorId>,
}

impl TopologyDiff {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }
}

fn same_geometry(a: &MonitorInfo, b: &MonitorInfo) -> bool {
    a.logical == b.logical && a.physical == b.physical && a.scale == b.scale
}

pub fn topology_diff(old: &MonitorLayout, new: &MonitorLayout) -> TopologyDiff {
    let mut diff = TopologyDiff::default();
    let mut old_iter = old.monitors().iter().peekable();
    let mut new_iter = new.monitors().iter().peekable();
    loop {
        match (old_iter.peek(), new_iter.peek()) {
            (Some(a), Some(b)) => match a.id.cmp(&b.id) {
                Ordering::Less => {
                    diff.removed.push(a.id);
                    old_iter.next();
                }
                Ordering::Greater => {
                    diff.added.push(b.id);
                    new_iter.next();
                }
                Ordering::Equal => {
                    if !same_geometry(a, b) {
                        diff.changed.push(a.id);
                    }
                    old_iter.next();
                    new_iter.next();
                }
            },
            (Some(a), None) => {
                diff.removed.push(a.id);
                old_iter.next();
            }
            (None, Some(b)) => {
                diff.added.push(b.id);
                new_iter.next();
            }
            (None, None) => return diff,
        }
    }
}
