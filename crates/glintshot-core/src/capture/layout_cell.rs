use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::geometry::MonitorLayout;

#[derive(Debug, Clone)]
pub struct LayoutCell(Arc<Mutex<MonitorLayout>>);

impl LayoutCell {
    pub fn new(layout: MonitorLayout) -> Self {
        Self(Arc::new(Mutex::new(layout)))
    }

    fn lock(&self) -> MutexGuard<'_, MonitorLayout> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn get(&self) -> MonitorLayout {
        self.lock().clone()
    }

    pub fn set(&self, layout: MonitorLayout) {
        *self.lock() = layout;
    }

    pub fn replace(&self, layout: MonitorLayout) -> MonitorLayout {
        std::mem::replace(&mut self.lock(), layout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::mock::{layout_of, monitor};

    #[test]
    fn clones_share_one_layout() {
        let one = layout_of(vec![monitor(1, 0.0, 4.0, 3.0, 2.0)]);
        let two = layout_of(vec![monitor(2, 0.0, 5.0, 3.0, 1.0)]);
        let cell = LayoutCell::new(MonitorLayout::empty());
        let shared = cell.clone();
        cell.set(one.clone());
        assert_eq!(shared.get(), one);
        assert_eq!(shared.replace(two.clone()), one);
        assert_eq!(cell.get(), two);
    }
}
