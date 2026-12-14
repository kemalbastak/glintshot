use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::capture::controller::ToastKey;
use crate::capture::layout_cell::LayoutCell;
use crate::geometry::MonitorId;
use crate::shots::{ShotHolder, ShotId, ShotStore};
use crate::ui_port::{ToastAction, ToastId, ToastSpec, UiPort, close_toast_window};

pub const MAX_TOASTS: usize = 3;
pub const ACTION_TOAST_TTL_MS: u64 = 15_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToastEntry {
    pub id: ToastId,
    pub key: ToastKey,
    pub action: Option<ToastAction>,
}

#[derive(Debug, Default)]
struct OpenToasts {
    entries: VecDeque<ToastEntry>,
    leased: Vec<(ToastId, ShotId)>,
    running_timers: Vec<ToastId>,
}

impl OpenToasts {
    fn need(&self, shot: ShotId) -> bool {
        let action = Some(ToastAction::ChooseFolder { shot });
        self.leased.iter().any(|(_, leased)| *leased == shot)
            || self.entries.iter().any(|entry| entry.action == action)
    }

    fn is_leased(&self, id: ToastId) -> bool {
        self.leased.iter().any(|(toast, _)| *toast == id)
    }

    fn finish_timer(&mut self, id: ToastId) {
        if let Some(index) = self.running_timers.iter().position(|timer| *timer == id) {
            self.running_timers.swap_remove(index);
        }
    }
}

#[derive(Debug)]
pub struct ToastRegistry {
    shots: Arc<ShotStore>,
    open: Mutex<OpenToasts>,
    next_id: AtomicU64,
}

#[derive(Debug)]
pub struct ShotLease {
    toasts: Arc<ToastRegistry>,
    toast: ToastId,
    shot: ShotId,
}

impl ShotLease {
    pub fn shot(&self) -> ShotId {
        self.shot
    }
}

impl Drop for ShotLease {
    fn drop(&mut self) {
        self.toasts.end_lease(self.toast, self.shot);
    }
}

impl ToastRegistry {
    pub fn new(shots: Arc<ShotStore>) -> Self {
        Self {
            shots,
            open: Mutex::new(OpenToasts::default()),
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
            let mut open = self.lock();
            if let Some(ToastAction::ChooseFolder { shot }) = action {
                self.shots.hold(shot, ShotHolder::Toast);
            }
            open.entries.push_back(ToastEntry { id, key, action });
            let evicted = if open.entries.len() > MAX_TOASTS {
                open.entries.pop_front()
            } else {
                None
            };
            if let Some(entry) = &evicted {
                open.running_timers.retain(|timer| *timer != entry.id);
                self.release_closed(&open, entry);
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
        self.lock().entries.iter().find(|e| e.id == id)?.action
    }

    pub fn lease_shot(self: &Arc<Self>, id: ToastId) -> Option<ShotLease> {
        let mut open = self.lock();
        let entry = open.entries.iter().find(|e| e.id == id)?;
        let ToastAction::ChooseFolder { shot } = entry.action? else {
            return None;
        };
        if !self.shots.hold(shot, ShotHolder::Toast) {
            return None;
        }
        open.leased.push((id, shot));
        Some(ShotLease {
            toasts: Arc::clone(self),
            toast: id,
            shot,
        })
    }

    pub fn close(&self, id: ToastId) -> Option<ToastEntry> {
        self.remove(&mut self.lock(), id)
    }

    pub fn start_timer(&self, id: ToastId) -> bool {
        let mut open = self.lock();
        let is_open = open.entries.iter().any(|entry| entry.id == id);
        if is_open {
            open.running_timers.push(id);
        }
        is_open
    }

    pub fn expire(&self, id: ToastId) -> Option<ToastEntry> {
        let mut open = self.lock();
        open.finish_timer(id);
        if open.is_leased(id) || open.running_timers.contains(&id) {
            return None;
        }
        self.remove(&mut open, id)
    }

    fn remove(&self, open: &mut OpenToasts, id: ToastId) -> Option<ToastEntry> {
        let index = open.entries.iter().position(|e| e.id == id)?;
        let closed = open.entries.remove(index)?;
        open.running_timers.retain(|timer| *timer != id);
        self.release_closed(open, &closed);
        Some(closed)
    }

    pub fn clear_action_for_shot(&self, shot: ShotId) -> Option<ToastId> {
        let mut open = self.lock();
        let entry = open
            .entries
            .iter_mut()
            .find(|e| e.action == Some(ToastAction::ChooseFolder { shot }))?;
        entry.action = None;
        Some(entry.id)
    }

    fn end_lease(&self, toast: ToastId, shot: ShotId) {
        let mut open = self.lock();
        if let Some(index) = open.leased.iter().position(|l| *l == (toast, shot)) {
            open.leased.swap_remove(index);
        }
        self.release_unneeded(&open, shot);
    }

    fn release_closed(&self, open: &OpenToasts, closed: &ToastEntry) {
        if let Some(ToastAction::ChooseFolder { shot }) = closed.action {
            self.release_unneeded(open, shot);
        }
    }

    fn release_unneeded(&self, open: &OpenToasts, shot: ShotId) {
        if !open.need(shot) {
            self.shots.release(shot, ShotHolder::Toast);
        }
    }

    fn lock(&self) -> MutexGuard<'_, OpenToasts> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct ToastPresenter {
    ui: Arc<dyn UiPort>,
    toasts: Arc<ToastRegistry>,
    layout: LayoutCell,
}

impl ToastPresenter {
    pub fn new(ui: Arc<dyn UiPort>, toasts: Arc<ToastRegistry>, layout: LayoutCell) -> Self {
        Self { ui, toasts, layout }
    }

    pub fn cursor_monitor(&self) -> Option<MonitorId> {
        self.ui.cursor_monitor(&self.layout.get())
    }

    pub fn show(
        &self,
        key: ToastKey,
        params: BTreeMap<&'static str, String>,
        action: Option<ToastAction>,
        monitor: Option<MonitorId>,
    ) -> Option<ToastId> {
        let (spec, evicted) = self.toasts.open(key, params, action);
        let layout = self.layout.get();
        let shown = self
            .ui
            .toast(&spec, monitor.and_then(|id| layout.get(id)))
            .is_ok();
        if !shown {
            tracing::error!(code = "toast_failed", toast = spec.id.0);
            self.toasts.close(spec.id);
        }
        if let Some(entry) = evicted {
            close_toast_window(self.ui.as_ref(), entry.id);
        }
        shown.then_some(spec.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::mock::{layout_of, monitor};
    use crate::shots::{Shot, ShotInit, ShotSource};
    use crate::spans::trace_capture::capture_trace;
    use crate::ui_port::mock::{MockUi, UiCall, UiMethod};

    fn shot(id: u64) -> Shot {
        Shot::new(ShotInit {
            id: ShotId(id),
            width: 1,
            height: 1,
            monitor: Some(MonitorId(1)),
            created_unix_ms: 1_000,
            source_app: None,
            source: ShotSource::Area,
            scale: 1.0,
            place: None,
            rgba: vec![0; 4],
            png: vec![1],
        })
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
    fn ending_a_lease_keeps_the_shot_of_an_open_toast() {
        let (toasts, shots) = registry();
        let toasts = Arc::new(toasts);
        shots.insert(shot(4), ShotHolder::Toast);
        let (spec, _) = toasts.open(ToastKey::SaveFailed, BTreeMap::new(), choose_folder(4));
        let lease = toasts.lease_shot(spec.id).unwrap();
        assert_eq!(lease.shot(), ShotId(4));
        drop(lease);
        assert!(shots.get(ShotId(4)).is_some());
        toasts.close(spec.id);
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

    struct PresenterRig {
        ui: Arc<MockUi>,
        toasts: Arc<ToastRegistry>,
        presenter: ToastPresenter,
    }

    impl PresenterRig {
        fn new() -> Self {
            let ui = Arc::new(MockUi::new());
            let toasts = Arc::new(registry().0);
            let layout = layout_of(vec![
                monitor(1, 0.0, 4.0, 3.0, 2.0),
                monitor(2, 4.0, 5.0, 3.0, 1.0),
            ]);
            let presenter =
                ToastPresenter::new(ui.clone(), Arc::clone(&toasts), LayoutCell::new(layout));
            Self {
                ui,
                toasts,
                presenter,
            }
        }

        fn show(&self, monitor: Option<MonitorId>) -> Option<ToastId> {
            self.presenter
                .show(ToastKey::CaptureFailed, BTreeMap::new(), None, monitor)
        }
    }

    #[test]
    fn presenter_shows_the_toast_on_the_given_monitor() {
        for (monitor, shown_on) in [
            (Some(MonitorId(2)), Some(MonitorId(2))),
            (None, None),
            (Some(MonitorId(9)), None),
        ] {
            let rig = PresenterRig::new();
            let params = BTreeMap::from([("folder", "Screenshots".to_owned())]);
            let id = rig
                .presenter
                .show(
                    ToastKey::SaveFailed,
                    params.clone(),
                    choose_folder(4),
                    monitor,
                )
                .unwrap();
            let spec = ToastSpec {
                id,
                key: ToastKey::SaveFailed,
                params,
                action: choose_folder(4),
            };
            let call = UiCall::Toast {
                spec,
                monitor: shown_on,
            };
            assert_eq!(rig.ui.calls(), [call], "{monitor:?}");
            assert_eq!(rig.toasts.action(id), choose_folder(4));
        }
    }

    #[test]
    fn presenter_closes_the_entry_of_a_toast_whose_window_fails() {
        let rig = PresenterRig::new();
        rig.ui.set_fail(UiMethod::Toast, true);
        let (shown, trace) = capture_trace(|| rig.show(None));
        assert_eq!(shown, None);
        let Some(UiCall::Toast { spec, .. }) = rig.ui.calls().pop() else {
            panic!("no toast call");
        };
        assert_eq!(rig.toasts.close(spec.id), None);
        let failure = trace
            .lines()
            .find(|line| line.contains("toast_failed"))
            .unwrap_or_else(|| panic!("no toast_failed in {trace}"));
        assert!(failure.contains("ERROR"), "{failure}");
        assert!(
            failure.contains(&format!("toast={}", spec.id.0)),
            "{failure}"
        );
        assert!(!failure.contains("error="), "{failure}");
    }

    #[test]
    fn presenter_closes_the_evicted_window_after_the_new_one_is_shown() {
        let rig = PresenterRig::new();
        let oldest = rig.show(None).unwrap();
        for _ in 1..MAX_TOASTS {
            rig.show(None).unwrap();
        }
        assert_eq!(rig.ui.count(UiMethod::CloseToast), 0);
        let newest = rig.show(None).unwrap();
        let calls = rig.ui.calls();
        let [.., UiCall::Toast { spec, .. }, last] = calls.as_slice() else {
            panic!("{calls:?}");
        };
        assert_eq!(spec.id, newest);
        assert_eq!(last, &UiCall::CloseToast { id: oldest });
    }
}
