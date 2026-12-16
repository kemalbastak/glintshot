use std::mem;
use std::sync::{MutexGuard, PoisonError};

use super::ItemId;
use super::limits::MAX_QUEUED;
use super::shelf::ShelfService;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the paste queue is full")]
pub struct QueueFull;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct PasteQueue {
    ids: Vec<ItemId>,
}

impl PasteQueue {
    pub fn toggle(&mut self, id: ItemId) -> Result<bool, QueueFull> {
        if self.ids.contains(&id) {
            self.remove(id);
            return Ok(false);
        }
        if self.ids.len() >= MAX_QUEUED {
            return Err(QueueFull);
        }
        self.ids.push(id);
        Ok(true)
    }

    pub fn front(&self) -> Option<ItemId> {
        self.ids.first().copied()
    }

    pub fn remove(&mut self, id: ItemId) {
        self.ids.retain(|queued| *queued != id);
    }

    pub fn clear(&mut self) {
        self.ids.clear();
    }

    pub fn ids(&self) -> Vec<ItemId> {
        self.ids.clone()
    }
}

#[derive(Debug, Default)]
pub(super) struct Queued {
    pub queue: PasteQueue,
    resets: u64,
    is_reset_untold: bool,
}

impl ShelfService {
    pub fn queue(&self) -> Vec<ItemId> {
        self.queued().queue.ids()
    }

    pub fn toggle_queued(&self, id: ItemId) -> Result<Vec<ItemId>, QueueFull> {
        self.change_queue(|queue| queue.toggle(id).map(|_| queue.ids()))
    }

    pub fn drop_queued(&self, id: ItemId) {
        self.change_queue(|queue| queue.remove(id));
    }

    pub fn drop_gone(&self) {
        let is_gone = |id: &ItemId| match self.deps.store.contains(*id) {
            Ok(is_there) => !is_there,
            Err(error) => {
                tracing::warn!(code = "queued_item_unknown", id = id.0, error = %error);
                false
            }
        };
        let gone: Vec<ItemId> = self.queue().into_iter().filter(is_gone).collect();
        self.change_queue(|queue| gone.iter().for_each(|id| queue.remove(*id)));
    }

    pub fn clear_queue(&self) {
        self.change_queue(PasteQueue::clear);
    }

    pub(super) fn queued(&self) -> MutexGuard<'_, Queued> {
        let mut queued = self.queued.lock().unwrap_or_else(PoisonError::into_inner);
        let resets = self.deps.store.resets();
        if queued.resets != resets {
            queued.is_reset_untold |= queued.queue.front().is_some();
            queued.queue.clear();
            queued.resets = resets;
        }
        queued
    }

    pub(super) fn tell_queue(&self) {
        tracing::debug!(code = "shelf_queue_changed", queued = self.queue().len());
        if let Err(error) = self.deps.ui.refresh_tray() {
            tracing::warn!(code = "tray_refresh_failed", error = %error);
        }
    }

    pub(super) fn tell_reset(&self) {
        self.change_queue(|_| ());
    }

    fn change_queue<T>(&self, change: impl FnOnce(&mut PasteQueue) -> T) -> T {
        let (outcome, is_changed) = {
            let mut queued = self.queued();
            let is_reset = mem::take(&mut queued.is_reset_untold);
            let before = queued.queue.ids.len();
            let outcome = change(&mut queued.queue);
            (outcome, is_reset || queued.queue.ids.len() != before)
        };
        if is_changed {
            self.tell_queue();
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(ids: impl IntoIterator<Item = i64>) -> Vec<ItemId> {
        ids.into_iter().map(ItemId).collect()
    }

    #[test]
    fn items_are_kept_in_the_order_they_were_added_and_each_only_once() {
        let mut queue = PasteQueue::default();
        assert_eq!(queue.front(), None);
        for id in [3, 1, 2] {
            assert_eq!(queue.toggle(ItemId(id)), Ok(true));
        }
        assert_eq!(
            (queue.front(), queue.ids()),
            (Some(ItemId(3)), ids([3, 1, 2]))
        );

        assert_eq!(queue.toggle(ItemId(1)), Ok(false));
        assert_eq!(queue.ids(), ids([3, 2]));
        queue.remove(ItemId(9));
        assert_eq!(queue.ids(), ids([3, 2]));
        queue.remove(ItemId(3));
        assert_eq!(queue.front(), Some(ItemId(2)));
        queue.clear();
        assert_eq!(queue, PasteQueue::default());
    }

    #[test]
    fn a_full_queue_takes_no_item_but_gives_one_back() {
        let mut queue = PasteQueue::default();
        for id in 1..=100 {
            assert_eq!(queue.toggle(ItemId(id)), Ok(true), "{id}");
        }
        assert_eq!(queue.toggle(ItemId(101)), Err(QueueFull));
        assert_eq!(queue.ids(), ids(1..=100));
        assert_eq!(queue.toggle(ItemId(50)), Ok(false));
        assert_eq!(queue.toggle(ItemId(101)), Ok(true));
    }
}
