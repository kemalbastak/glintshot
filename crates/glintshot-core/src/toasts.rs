use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::capture::controller::ToastKey;
use crate::shots::{ShotHolder, ShotId, ShotStore};
use crate::ui_port::{ToastAction, ToastId, ToastSpec};

pub const MAX_TOASTS: usize = 3;
pub const ACTION_TOAST_TTL_MS: u64 = 15_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToastEntry {
    pub id: ToastId,
    pub key: ToastKey,
    pub action: Option<ToastAction>,
}

#[derive(Debug)]
pub struct ToastRegistry {
    shots: Arc<ShotStore>,
    entries: Mutex<VecDeque<ToastEntry>>,
    next_id: AtomicU64,
}

impl ToastRegistry {
    pub fn new(shots: Arc<ShotStore>) -> Self {
        Self {
            shots,
            entries: Mutex::new(VecDeque::new()),
            next_id: AtomicU64::new(1),
        }
    }

    pub fn open(
        &self,
        key: ToastKey,
        params: BTreeMap<&'static str, String>,
        action: Option<ToastAction>,
    ) -> (ToastSpec, Option<ToastEntry>) {
        let id = ToastId(self.next_id.fetch_add(1, Ordering::Relaxed));
        let evicted = {
            let mut entries = self.lock();
            if let Some(ToastAction::ChooseFolder { shot }) = action {
                self.shots.hold(shot, ShotHolder::Toast);
            }
            entries.push_back(ToastEntry { id, key, action });
            let evicted = if entries.len() > MAX_TOASTS {
                entries.pop_front()
            } else {
                None
            };
            if let Some(entry) = &evicted {
                self.release_unneeded_hold(&entries, entry);
            }
            evicted
        };
        let spec = ToastSpec {
            id,
            key,
            params,
            action,
        };
        (spec, evicted)
    }

    pub fn action(&self, id: ToastId) -> Option<ToastAction> {
        self.lock().iter().find(|e| e.id == id)?.action
    }

    pub fn close(&self, id: ToastId) -> Option<ToastEntry> {
        let mut entries = self.lock();
        let index = entries.iter().position(|e| e.id == id)?;
        let closed = entries.remove(index)?;
        self.release_unneeded_hold(&entries, &closed);
        Some(closed)
    }

    pub fn clear_action_for_shot(&self, shot: ShotId) -> Option<ToastId> {
        let mut entries = self.lock();
        let entry = entries
            .iter_mut()
            .find(|e| e.action == Some(ToastAction::ChooseFolder { shot }))?;
        entry.action = None;
        Some(entry.id)
    }

    fn release_unneeded_hold(&self, open: &VecDeque<ToastEntry>, closed: &ToastEntry) {
        if let Some(ToastAction::ChooseFolder { shot }) = closed.action
            && !open.iter().any(|entry| entry.action == closed.action)
        {
            self.shots.release(shot, ShotHolder::Toast);
        }
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<ToastEntry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::MonitorId;
    use crate::shots::Shot;

    fn shot(id: u64) -> Shot {
        Shot::new(ShotId(id), 1, 1, MonitorId(1), 1_000, vec![0; 4], vec![1])
    }

    fn registry() -> (ToastRegistry, Arc<ShotStore>) {
        let shots = Arc::new(ShotStore::new());
        (ToastRegistry::new(Arc::clone(&shots)), shots)
    }

    fn choose_folder(id: u64) -> Option<ToastAction> {
        Some(ToastAction::ChooseFolder { shot: ShotId(id) })
    }

    #[test]
    fn open_returns_spec_with_fresh_id_params_and_action() {
        let (toasts, _shots) = registry();
        let params = BTreeMap::from([("folder", "Screenshots".to_owned())]);
        let (first, evicted) = toasts.open(ToastKey::SaveFailed, params.clone(), choose_folder(4));
        assert_eq!(evicted, None);
        assert_eq!(
            first,
            ToastSpec {
                id: first.id,
                key: ToastKey::SaveFailed,
                params,
                action: choose_folder(4)
            }
        );
        let (second, _) = toasts.open(ToastKey::CaptureFailed, BTreeMap::new(), None);
        assert_ne!(first.id, second.id);
        assert_eq!(toasts.action(first.id), choose_folder(4));
        assert_eq!(toasts.action(second.id), None);
        assert_eq!(toasts.action(ToastId(999)), None);
    }

    #[test]
    fn fourth_toast_evicts_oldest() {
        let (toasts, _shots) = registry();
        let ids: Vec<ToastId> = (0..MAX_TOASTS)
            .map(|_| {
                let (spec, evicted) = toasts.open(ToastKey::CaptureFailed, BTreeMap::new(), None);
                assert_eq!(evicted, None);
                spec.id
            })
            .collect();
        let (fourth, evicted) = toasts.open(ToastKey::DisplayChanged, BTreeMap::new(), None);
        assert_eq!(
            evicted,
            Some(ToastEntry {
                id: ids[0],
                key: ToastKey::CaptureFailed,
                action: None
            })
        );
        assert_eq!(toasts.close(ids[0]), None);
        assert!(toasts.close(ids[1]).is_some());
        assert!(toasts.close(ids[2]).is_some());
        assert_eq!(
            toasts.close(fourth.id).map(|e| e.key),
            Some(ToastKey::DisplayChanged)
        );
    }

    #[test]
    fn close_is_idempotent_and_releases_the_toast_hold() {
        let (toasts, shots) = registry();
        shots.insert(shot(4), ShotHolder::Toast);
        let (spec, _) = toasts.open(ToastKey::SaveFailed, BTreeMap::new(), choose_folder(4));
        let closed = toasts.close(spec.id);
        assert_eq!(
            closed,
            Some(ToastEntry {
                id: spec.id,
                key: ToastKey::SaveFailed,
                action: choose_folder(4)
            })
        );
        assert_eq!(shots.len(), 0);
        assert_eq!(toasts.close(spec.id), None);
        assert_eq!(toasts.action(spec.id), None);
    }

    #[test]
    fn close_releases_only_the_toast_hold() {
        let (toasts, shots) = registry();
        shots.insert(shot(4), ShotHolder::Card);
        shots.hold(ShotId(4), ShotHolder::Toast);
        let (spec, _) = toasts.open(ToastKey::SaveFailed, BTreeMap::new(), choose_folder(4));
        toasts.close(spec.id);
        assert_eq!(shots.len(), 1);
        assert!(shots.release(ShotId(4), ShotHolder::Card));
    }

    #[test]
    fn the_shot_stays_held_until_its_last_toast_closes() {
        let (toasts, shots) = registry();
        shots.insert(shot(4), ShotHolder::Toast);
        let (first, _) = toasts.open(ToastKey::SaveFailed, BTreeMap::new(), choose_folder(4));
        let (second, _) = toasts.open(ToastKey::SaveFailed, BTreeMap::new(), choose_folder(4));
        toasts.close(first.id);
        assert!(shots.get(ShotId(4)).is_some());
        toasts.close(second.id);
        assert!(shots.get(ShotId(4)).is_none());
    }

    #[test]
    fn evicting_a_choose_folder_toast_releases_its_hold() {
        let (toasts, shots) = registry();
        shots.insert(shot(4), ShotHolder::Toast);
        let (held, _) = toasts.open(ToastKey::SaveFailed, BTreeMap::new(), choose_folder(4));
        for _ in 1..MAX_TOASTS {
            toasts.open(ToastKey::CaptureFailed, BTreeMap::new(), None);
            assert_eq!(shots.len(), 1);
        }
        let (_, evicted) = toasts.open(ToastKey::CaptureFailed, BTreeMap::new(), None);
        assert_eq!(evicted.map(|e| e.id), Some(held.id));
        assert_eq!(shots.len(), 0);
    }

    #[test]
    fn store_eviction_clears_the_toast_action() {
        let (toasts, shots) = registry();
        shots.insert(shot(1), ShotHolder::Toast);
        shots.insert(shot(2), ShotHolder::Toast);
        let (first, _) = toasts.open(ToastKey::SaveFailed, BTreeMap::new(), choose_folder(1));
        let (second, _) = toasts.open(ToastKey::SaveFailed, BTreeMap::new(), choose_folder(2));
        let (_, evicted) = shots.insert(shot(3), ShotHolder::Pipeline);
        let evicted = evicted.unwrap();
        assert_eq!(evicted, ShotId(1));
        assert_eq!(toasts.clear_action_for_shot(evicted), Some(first.id));
        assert_eq!(toasts.action(first.id), None);
        assert_eq!(toasts.action(second.id), choose_folder(2));
        assert_eq!(toasts.clear_action_for_shot(evicted), None);
        assert_eq!(
            toasts.close(first.id),
            Some(ToastEntry {
                id: first.id,
                key: ToastKey::SaveFailed,
                action: None
            })
        );
        assert_eq!(shots.len(), 2);
    }
}
