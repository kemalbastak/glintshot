use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use glintshot_core::capture::controller::{CaptureMode, ControllerEvent, ToastKey};
use glintshot_core::capture::driver::{CaptureDriver, DriverError, HotkeyService};
use glintshot_core::history::{PasteFailed, ShelfClose};
use glintshot_core::settings::{Platform, Settings, SettingsError, SettingsPatch, SettingsStore};
use glintshot_core::shortcut::{
    Accelerator, HotkeyError, HotkeyReport, ShortcutId, ShortcutRegistrar, UnavailableReason,
    capture_mode, is_registered_now, parse, plugin_string, register_shortcuts,
};
use glintshot_core::ui_port::UiPort;
use tauri::{AppHandle, Runtime};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use crate::app_state::{AppFlags, AppState};
use crate::dto::ShortcutPressedEvent;
use crate::events::{EventName, emit_to};
use crate::scheduler::run_blocking;
use crate::window_manager::SETTINGS_LABEL;
use crate::{managed_state, tray};

pub struct PluginRegistrar<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> PluginRegistrar<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        Self { app }
    }
}

fn unavailable(
    shortcut: String,
) -> impl FnOnce(tauri_plugin_global_shortcut::Error) -> HotkeyError {
    move |error| {
        tracing::warn!(code = "hotkey_plugin_error", shortcut = %shortcut, error = %error);
        HotkeyError::Unavailable {
            shortcut,
            reason: UnavailableReason::RegistrationFailed,
        }
    }
}

impl<R: Runtime> ShortcutRegistrar for PluginRegistrar<R> {
    fn register(&self, id: ShortcutId, accel: &Accelerator) -> Result<(), HotkeyError> {
        let combo = plugin_string(accel);
        self.app
            .global_shortcut()
            .on_shortcut(combo.as_str(), move |app, _shortcut, event| {
                if event.state == ShortcutState::Pressed {
                    shortcut_pressed(app, id);
                }
            })
            .map_err(unavailable(combo))
    }

    fn unregister(&self, _id: ShortcutId, accel: &Accelerator) -> Result<(), HotkeyError> {
        let combo = plugin_string(accel);
        self.app
            .global_shortcut()
            .unregister(combo.as_str())
            .map_err(unavailable(combo))
    }

    fn unregister_all(&self) -> Result<(), HotkeyError> {
        self.app
            .global_shortcut()
            .unregister_all()
            .map_err(unavailable(String::from("all")))
    }
}

pub fn shortcut_pressed<R: Runtime>(app: &AppHandle<R>, id: ShortcutId) {
    let Some(state) = managed_state(app) else {
        return;
    };
    if state.flags.shortcut_recording.is_active() {
        let event = ShortcutPressedEvent { id: id.as_str() };
        if let Err(error) = emit_to(app, SETTINGS_LABEL, EventName::ShortcutPressed, &event) {
            tracing::warn!(code = "shortcut_pressed_lost", error = %error);
        }
        return;
    }
    if let Some(mode) = capture_mode(id) {
        let press = state.driver.hotkey_pressed();
        start_capture(&state, move |driver| driver.dispatch_hotkey(press, mode));
    } else if id == ShortcutId::ClipboardHistory {
        toggle_shelf(app);
    } else if id == ShortcutId::PasteNextQueued {
        paste_next(app);
    }
}

pub fn toggle_shelf<R: Runtime>(app: &AppHandle<R>) {
    if let Some(state) = managed_state(app) {
        let shelf = Arc::clone(&state.shelf);
        run_blocking("toggle_shelf", move || shelf.toggle());
    }
}

pub fn paste_next<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    run_blocking("paste_next", move || {
        if let Some(state) = managed_state(&app) {
            paste_next_or_tell(&state);
        }
    });
}

pub fn paste_next_or_tell(state: &AppState) {
    match state.shelf.paste_next() {
        Ok(_) | Err(PasteFailed::Busy) => {}
        Err(_) => {
            let toasts = &state.presenter;
            let monitor = toasts.cursor_monitor();
            toasts.show(ToastKey::ActionFailed, BTreeMap::new(), None, monitor);
        }
    }
}

pub fn trigger_capture<R: Runtime>(app: &AppHandle<R>, mode: CaptureMode) {
    if let Some(state) = managed_state(app) {
        start_capture(&state, move |driver| {
            driver.dispatch(ControllerEvent::Trigger { mode })
        });
    }
}

fn start_capture(
    state: &AppState,
    trigger: impl FnOnce(&CaptureDriver) -> Result<(), DriverError> + Send + 'static,
) {
    let previous = state
        .platform
        .app_info
        .frontmost_app()
        .unwrap_or_else(|error| {
            tracing::warn!(code = "frontmost_app_failed", error = %error);
            None
        });
    state.driver.remember_previous_app(previous);
    let (driver, shelf) = (Arc::clone(&state.driver), Arc::clone(&state.shelf));
    run_blocking("trigger", move || {
        let below_shelf = shelf.take_target();
        shelf.close(ShelfClose::Capture);
        if below_shelf.is_some() {
            driver.remember_previous_app(below_shelf);
        }
        if let Err(error) = trigger(&driver) {
            tracing::warn!(code = "trigger_dispatch_failed", error = %error);
        }
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutChange {
    pub id: ShortcutId,
    pub from: Option<Accelerator>,
    pub to: Option<Accelerator>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("shortcut {} could not be changed: {reason}", .id.as_str())]
pub struct ChangeFailed {
    pub id: ShortcutId,
    pub reason: HotkeyError,
    pub restore_failed: Vec<ShortcutId>,
}

fn failed_ids(
    changes: &[ShortcutChange],
    step: impl Fn(&ShortcutChange) -> Result<(), HotkeyError>,
) -> Vec<ShortcutId> {
    changes
        .iter()
        .filter_map(|change| {
            let error = step(change).err()?;
            tracing::error!(
                code = "shortcut_restore_failed",
                shortcut = change.id.as_str(),
                error = %error
            );
            Some(change.id)
        })
        .collect()
}

fn restore(reg: &dyn ShortcutRegistrar, changes: &[ShortcutChange]) -> Vec<ShortcutId> {
    failed_ids(changes, |change| {
        change
            .from
            .map_or(Ok(()), |accel| reg.register(change.id, &accel))
    })
}

fn withdraw(reg: &dyn ShortcutRegistrar, changes: &[ShortcutChange]) -> Vec<ShortcutId> {
    failed_ids(changes, |change| {
        change
            .to
            .map_or(Ok(()), |accel| reg.unregister(change.id, &accel))
    })
}

pub fn apply_changes(
    reg: &dyn ShortcutRegistrar,
    changes: &[ShortcutChange],
) -> Result<(), ChangeFailed> {
    for (done, change) in changes.iter().enumerate() {
        if let Some(from) = &change.from
            && let Err(reason) = reg.unregister(change.id, from)
        {
            return Err(ChangeFailed {
                id: change.id,
                reason,
                restore_failed: restore(reg, &changes[..done]),
            });
        }
    }
    for (done, change) in changes.iter().enumerate() {
        if let Some(to) = &change.to
            && let Err(reason) = reg.register(change.id, to)
        {
            let mut restore_failed = withdraw(reg, &changes[..done]);
            restore_failed.extend(restore(reg, changes));
            return Err(ChangeFailed {
                id: change.id,
                reason,
                restore_failed,
            });
        }
    }
    Ok(())
}

pub type ShortcutLock = Arc<Mutex<()>>;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ShortcutPatchError {
    #[error(transparent)]
    Settings(#[from] SettingsError),
    #[error(transparent)]
    Change(#[from] ChangeFailed),
}

pub struct LiveShortcuts {
    pub registrar: Arc<dyn ShortcutRegistrar>,
    pub lock: ShortcutLock,
    pub settings: Arc<SettingsStore>,
    pub platform: Platform,
    pub flags: Arc<AppFlags>,
}

impl LiveShortcuts {
    fn locked(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn register(&self) -> HotkeyReport {
        let _guard = self.locked();
        self.register_stored()
    }

    pub fn reregister(&self) -> HotkeyReport {
        let _guard = self.locked();
        self.replace_all()
    }

    pub fn patch(&self, patch: SettingsPatch) -> Result<(), ShortcutPatchError> {
        let _guard = self.locked();
        if let SettingsPatch::SetShortcut { id, .. } = &patch {
            let id = *id;
            return self.set_one(id, patch);
        }
        self.settings.apply(patch)?;
        self.replace_all();
        Ok(())
    }

    fn set_one(&self, id: ShortcutId, patch: SettingsPatch) -> Result<(), ShortcutPatchError> {
        let next = self.settings.preview(patch.clone())?;
        let change = ShortcutChange {
            id,
            from: self
                .accelerator(&self.settings.get(), id)
                .filter(|_| !self.flags.hotkey_failed.contains(id)),
            to: self.accelerator(&next, id),
        };
        let unchanged = change.from == change.to;
        let changes: &[ShortcutChange] = if is_registered_now(id) && !unchanged {
            &[change]
        } else {
            &[]
        };
        let registrar = self.registrar.as_ref();
        if let Err(failed) = apply_changes(registrar, changes) {
            self.flags.hotkey_failed.add(&failed.restore_failed);
            return Err(failed.into());
        }
        if let Err(error) = self.settings.apply(patch) {
            if withdraw(registrar, changes).is_empty() {
                let lost = restore(registrar, changes);
                self.flags.hotkey_failed.add(&lost);
            } else {
                self.replace_all();
            }
            return Err(error.into());
        }
        self.flags.hotkey_failed.remove(id);
        Ok(())
    }

    fn accelerator(&self, settings: &Settings, id: ShortcutId) -> Option<Accelerator> {
        settings
            .shortcuts
            .pair(id)
            .for_platform(self.platform)
            .and_then(|raw| parse(raw).ok())
    }

    fn replace_all(&self) -> HotkeyReport {
        if let Err(error) = self.registrar.unregister_all() {
            tracing::warn!(code = "hotkey_unregister_failed", error = %error);
        }
        self.register_stored()
    }

    fn register_stored(&self) -> HotkeyReport {
        let shortcuts = self.settings.get().shortcuts;
        let report = register_shortcuts(self.registrar.as_ref(), &shortcuts, self.platform);
        let failed: Vec<ShortcutId> = report.failed.iter().map(|(id, _)| *id).collect();
        self.flags.hotkey_failed.replace(&failed);
        for (id, error) in &report.failed {
            tracing::warn!(code = "hotkey_unavailable", shortcut = id.as_str(), error = %error);
        }
        report
    }
}

pub fn register_startup<R: Runtime>(app: &AppHandle<R>) -> HotkeyReport {
    let Some(state) = managed_state(app) else {
        return HotkeyReport::default();
    };
    let report = state.shortcuts.register();
    if let Err(error) = tray::rebuild(app) {
        tracing::warn!(code = "tray_rebuild_failed", error = %error);
    }
    report
}

pub struct HotkeyServiceImpl {
    shortcuts: Arc<LiveShortcuts>,
    ui: Arc<dyn UiPort>,
}

impl HotkeyServiceImpl {
    pub fn new(shortcuts: Arc<LiveShortcuts>, ui: Arc<dyn UiPort>) -> Self {
        Self { shortcuts, ui }
    }
}

impl HotkeyService for HotkeyServiceImpl {
    fn reregister(&self) -> HotkeyReport {
        let report = self.shortcuts.reregister();
        if let Err(error) = self.ui.refresh_tray() {
            tracing::warn!(code = "tray_refresh_failed", error = %error);
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Barrier;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    use glintshot_core::clock::{LocalDateTime, MockClock};
    use glintshot_core::fs_port::FsError;
    use glintshot_core::fs_port::mock::{FsOp, MockFs};
    use glintshot_core::settings::Shortcuts;
    use glintshot_core::shortcut::REGISTERED_SHORTCUTS;
    use glintshot_core::shortcut::mock::{MockRegistrar, RegistrarCall};
    use glintshot_core::ui_port::mock::{MockUi, UiMethod};
    use serde_json::{Value, json};

    use super::*;
    use crate::app_state::ShortcutRecording;

    const SETTINGS_PATH: &str = "/data/settings.json";
    const ENOUGH: Duration = Duration::from_secs(10);

    type Hook = Mutex<Option<Box<dyn FnOnce() + Send>>>;

    #[derive(Default)]
    struct Probe {
        inner: MockRegistrar,
        lock: ShortcutLock,
        held: Mutex<Vec<bool>>,
        on_call: Hook,
    }

    impl Probe {
        fn called(&self) {
            self.held
                .lock()
                .unwrap()
                .push(self.lock.try_lock().is_err());
            let hook = self.on_call.lock().unwrap().take();
            if let Some(hook) = hook {
                hook();
            }
        }

        fn on_call(&self, hook: impl FnOnce() + Send + 'static) {
            *self.on_call.lock().unwrap() = Some(Box::new(hook));
        }

        fn always_locked(&self) -> bool {
            let held = self.held.lock().unwrap();
            !held.is_empty() && held.iter().all(|held| *held)
        }
    }

    impl ShortcutRegistrar for Probe {
        fn register(&self, id: ShortcutId, accel: &Accelerator) -> Result<(), HotkeyError> {
            self.called();
            self.inner.register(id, accel)
        }

        fn unregister(&self, id: ShortcutId, accel: &Accelerator) -> Result<(), HotkeyError> {
            self.called();
            self.inner.unregister(id, accel)
        }

        fn unregister_all(&self) -> Result<(), HotkeyError> {
            self.called();
            self.inner.unregister_all()
        }
    }

    struct Live {
        shortcuts: Arc<LiveShortcuts>,
        probe: Arc<Probe>,
        fs: Arc<MockFs>,
        ui: Arc<MockUi>,
    }

    fn live(platform: Platform) -> Live {
        live_on(platform, MockFs::new())
    }

    fn live_with(shortcuts: &Value) -> Live {
        let fs = MockFs::new();
        let file = json!({"version": 2, "shortcuts": shortcuts}).to_string();
        fs.add_file(Path::new(SETTINGS_PATH), file.as_bytes());
        live_on(Platform::MacOs, fs)
    }

    fn live_all_assigned() -> Live {
        live_with(&json!({
            "recaptureLast": {"mac": "Alt+Shift+4"},
            "captureText": {"mac": "Alt+Shift+5"},
            "pasteNextQueued": {"mac": "Alt+Shift+6"},
        }))
    }

    fn live_on(platform: Platform, fs: MockFs) -> Live {
        let local = LocalDateTime {
            year: 2026,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
        };
        let fs = Arc::new(fs);
        let (settings, _) = SettingsStore::load(
            Path::new(SETTINGS_PATH).to_path_buf(),
            fs.clone(),
            Arc::new(MockClock::new(0, 0, local)),
            platform,
            Path::new("/p"),
        )
        .unwrap();
        let probe = Arc::new(Probe::default());
        let shortcuts = Arc::new(LiveShortcuts {
            registrar: probe.clone(),
            lock: Arc::clone(&probe.lock),
            settings: Arc::new(settings),
            platform,
            flags: Arc::new(AppFlags::default()),
        });
        Live {
            shortcuts,
            probe,
            fs,
            ui: Arc::new(MockUi::new()),
        }
    }

    impl Live {
        fn registered() -> Self {
            let live = live_all_assigned();
            assert!(!live.shortcuts.register().any_failed());
            live.probe.inner.clear_calls();
            live.probe.held.lock().unwrap().clear();
            live
        }

        fn service(&self) -> HotkeyServiceImpl {
            HotkeyServiceImpl::new(Arc::clone(&self.shortcuts), self.ui.clone())
        }

        fn stored(&self, id: ShortcutId) -> Option<String> {
            let shortcuts = self.shortcuts.settings.get().shortcuts;
            shortcuts
                .pair(id)
                .for_platform(self.shortcuts.platform)
                .map(str::to_owned)
        }

        fn active(&self) -> Vec<(ShortcutId, String)> {
            self.probe
                .inner
                .registered()
                .iter()
                .map(|(id, accel)| (*id, plugin_string(accel)))
                .collect()
        }

        fn warns(&self) -> bool {
            self.shortcuts.flags.hotkey_failed.any()
        }

        fn assert_consistent(&self, after: &str) {
            let failed = &self.shortcuts.flags.hotkey_failed;
            let settings = self.shortcuts.settings.get();
            let working: Vec<(ShortcutId, Accelerator)> = REGISTERED_SHORTCUTS
                .into_iter()
                .filter(|id| !failed.contains(*id))
                .filter_map(|id| Some((id, self.shortcuts.accelerator(&settings, id)?)))
                .collect();
            let registered = self.probe.inner.registered();
            assert_eq!(registered.len(), working.len(), "{after}: {registered:?}");
            for entry in working {
                assert!(registered.contains(&entry), "{after}: {entry:?}");
            }
            for id in REGISTERED_SHORTCUTS {
                let warned_for_nothing = failed.contains(id) && self.stored(id).is_none();
                assert!(!warned_for_nothing, "{after}: {id:?}");
            }
        }

        fn fail_writes(&self) {
            self.fs.fail(
                FsOp::WriteAtomic,
                Path::new(SETTINGS_PATH),
                FsError::NoSpace,
            );
        }
    }

    fn set(id: ShortcutId, accelerator: Option<&str>) -> SettingsPatch {
        SettingsPatch::SetShortcut {
            id,
            accelerator: accelerator.map(str::to_owned),
            accept_reserved: false,
        }
    }

    fn change(id: ShortcutId, from: Option<&str>, to: Option<&str>) -> ShortcutChange {
        ShortcutChange {
            id,
            from: from.map(|raw| parse(raw).unwrap()),
            to: to.map(|raw| parse(raw).unwrap()),
        }
    }

    fn holding(changes: &[ShortcutChange]) -> MockRegistrar {
        let reg = MockRegistrar::new();
        assert!(restore(&reg, changes).is_empty());
        reg.clear_calls();
        reg
    }

    fn register(id: ShortcutId, combo: &str) -> RegistrarCall {
        RegistrarCall::Register(id, combo.to_owned())
    }

    fn unregister(id: ShortcutId, combo: &str) -> RegistrarCall {
        RegistrarCall::Unregister(id, combo.to_owned())
    }

    fn in_thread<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
        let (done, result) = channel();
        std::thread::spawn(move || done.send(job()));
        result
    }

    use ShortcutId::{
        CaptureArea, CaptureFull, CaptureText, OpenRecent, PasteNextQueued, RecaptureLast,
    };

    const AREA: &str = "super+shift+KeyD";
    const AREA_X: &str = "super+shift+KeyX";
    const TEXT: &str = "alt+shift+Digit5";

    #[test]
    fn a_change_takes_the_old_combination_away_before_it_registers_the_new_one() {
        let old = Some("Cmd+Shift+D");
        let new = Some("Cmd+Shift+X");
        let table = [
            (
                change(CaptureArea, old, new),
                vec![unregister(CaptureArea, AREA), register(CaptureArea, AREA_X)],
            ),
            (
                change(CaptureArea, old, None),
                vec![unregister(CaptureArea, AREA)],
            ),
            (
                change(CaptureArea, None, new),
                vec![register(CaptureArea, AREA_X)],
            ),
            (change(CaptureArea, None, None), Vec::new()),
        ];
        for (change, calls) in table {
            let reg = holding(&[change]);
            assert_eq!(apply_changes(&reg, &[change]), Ok(()));
            assert_eq!(reg.calls(), calls);
        }
    }

    #[test]
    fn a_failed_registration_brings_the_old_combination_back() {
        let change = change(CaptureArea, Some("Cmd+Shift+D"), Some("Cmd+Shift+X"));
        let reg = holding(&[change]);
        reg.set_failing_combos(&[AREA_X]);
        let failed = apply_changes(&reg, &[change]).unwrap_err();
        assert_eq!(failed.id, CaptureArea);
        assert!(matches!(failed.reason, HotkeyError::Unavailable { .. }));
        assert!(failed.restore_failed.is_empty());
        assert_eq!(
            reg.calls(),
            [
                unregister(CaptureArea, AREA),
                register(CaptureArea, AREA_X),
                register(CaptureArea, AREA),
            ]
        );
        assert_eq!(reg.registered(), [(CaptureArea, change.from.unwrap())]);
    }

    #[test]
    fn a_failed_restore_is_reported_with_its_id() {
        let change = change(CaptureArea, Some("Cmd+Shift+D"), Some("Cmd+Shift+X"));
        let reg = holding(&[change]);
        reg.set_failing_combos(&[AREA, AREA_X]);
        let failed = apply_changes(&reg, &[change]).unwrap_err();
        assert_eq!(failed.restore_failed, [CaptureArea]);
        assert!(reg.registered().is_empty());
    }

    #[test]
    fn a_combination_that_cannot_be_taken_away_is_kept() {
        let change = change(CaptureArea, Some("Cmd+Shift+D"), Some("Cmd+Shift+X"));
        let reg = holding(&[change]);
        reg.set_failing_unregister(true);
        let failed = apply_changes(&reg, &[change]).unwrap_err();
        assert_eq!((failed.id, failed.restore_failed), (CaptureArea, vec![]));
        assert_eq!(reg.calls(), [unregister(CaptureArea, AREA)]);
        assert_eq!(reg.registered(), [(CaptureArea, change.from.unwrap())]);
    }

    #[test]
    fn several_changes_are_undone_together() {
        let changes = [
            change(CaptureArea, Some("Ctrl+1"), Some("Ctrl+2")),
            change(RecaptureLast, Some("Ctrl+2"), Some("Ctrl+1")),
            change(CaptureFull, Some("Ctrl+3"), Some("Ctrl+F")),
        ];
        let reg = holding(&changes);
        reg.set_failing_combos(&["ctrl+KeyF"]);
        let failed = apply_changes(&reg, &changes).unwrap_err();
        assert_eq!((failed.id, failed.restore_failed), (CaptureFull, vec![]));
        assert_eq!(
            reg.calls(),
            [
                unregister(CaptureArea, "ctrl+Digit1"),
                unregister(RecaptureLast, "ctrl+Digit2"),
                unregister(CaptureFull, "ctrl+Digit3"),
                register(CaptureArea, "ctrl+Digit2"),
                register(RecaptureLast, "ctrl+Digit1"),
                register(CaptureFull, "ctrl+KeyF"),
                unregister(CaptureArea, "ctrl+Digit2"),
                unregister(RecaptureLast, "ctrl+Digit1"),
                register(CaptureArea, "ctrl+Digit1"),
                register(RecaptureLast, "ctrl+Digit2"),
                register(CaptureFull, "ctrl+Digit3"),
            ]
        );
    }

    #[test]
    fn startup_registers_every_shortcut_with_a_handler() {
        let live = live_all_assigned();
        live.shortcuts.flags.hotkey_failed.add(&[CaptureArea]);
        assert_eq!(live.shortcuts.register().registered, REGISTERED_SHORTCUTS);
        let ids: Vec<ShortcutId> = live.active().into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, REGISTERED_SHORTCUTS);
        assert!(!live.warns());
        assert!(live.probe.always_locked());
    }

    #[test]
    fn failing_shortcuts_are_named_and_warned_about() {
        let live = live_all_assigned();
        live.probe.inner.set_failing_combos(&[TEXT]);
        let report = live.shortcuts.register();
        assert_eq!(report.failed.len(), 1);
        assert!(matches!(
            report.failed[0],
            (
                CaptureText,
                HotkeyError::Unavailable {
                    reason: UnavailableReason::RegistrationFailed,
                    ..
                }
            )
        ));
        assert_eq!(live.active().len(), 5);
        assert!(live.shortcuts.flags.hotkey_failed.contains(CaptureText));
        assert!(!live.shortcuts.flags.hotkey_failed.contains(CaptureArea));
    }

    #[test]
    fn reregister_unregisters_registers_and_refreshes_tray() {
        let live = live_all_assigned();
        let service = live.service();
        let registrar = &live.probe.inner;
        registrar.set_fail(Some(UnavailableReason::RegistrationFailed));
        assert!(service.reregister().any_failed());
        assert!(live.warns());
        registrar.set_fail(None);
        for _ in 0..2 {
            assert_eq!(service.reregister().registered, REGISTERED_SHORTCUTS);
            assert_eq!(live.active().len(), 6);
        }
        assert!(!live.warns());
        assert_eq!(registrar.unregister_calls(), 3);
        assert_eq!(live.ui.methods(), [UiMethod::RefreshTray; 3]);
        assert!(live.probe.always_locked());
    }

    #[test]
    fn a_recorded_shortcut_is_registered_then_stored() {
        let live = Live::registered();
        assert_eq!(
            live.shortcuts.patch(set(CaptureArea, Some("Cmd+Shift+X"))),
            Ok(())
        );
        assert_eq!(
            live.probe.inner.calls(),
            [unregister(CaptureArea, AREA), register(CaptureArea, AREA_X)]
        );
        assert_eq!(live.stored(CaptureArea).as_deref(), Some("Cmd+Shift+X"));
        assert!(live.probe.always_locked());
        assert_eq!(live.shortcuts.patch(set(CaptureArea, None)), Ok(()));
        assert_eq!(live.stored(CaptureArea), None);
        assert!(!live.active().iter().any(|(id, _)| *id == CaptureArea));
    }

    #[test]
    fn the_text_capture_shortcut_is_changed_live_and_reverts_when_it_is_refused() {
        let live = Live::registered();
        let changed = live.shortcuts.patch(set(CaptureText, Some("Cmd+Shift+X")));
        assert_eq!(changed, Ok(()));
        assert_eq!(
            live.probe.inner.calls(),
            [unregister(CaptureText, TEXT), register(CaptureText, AREA_X)]
        );
        live.probe.inner.set_failing_combos(&[TEXT]);
        let refused = live.shortcuts.patch(set(CaptureText, Some("Alt+Shift+5")));
        assert!(matches!(refused, Err(ShortcutPatchError::Change(_))));
        assert_eq!(live.stored(CaptureText).as_deref(), Some("Cmd+Shift+X"));
        assert!(live.active().contains(&(CaptureText, AREA_X.to_owned())));
        assert!(!live.warns());
    }

    #[test]
    fn a_combination_in_use_elsewhere_leaves_everything_as_it_was() {
        let live = Live::registered();
        let before = live.active();
        live.probe.inner.set_failing_combos(&[AREA_X]);
        let result = live.shortcuts.patch(set(CaptureArea, Some("Cmd+Shift+X")));
        assert!(matches!(
            result,
            Err(ShortcutPatchError::Change(ChangeFailed {
                id: CaptureArea,
                ..
            }))
        ));
        assert_eq!(live.stored(CaptureArea).as_deref(), Some("Cmd+Shift+D"));
        let mut after = live.active();
        after.rotate_right(1);
        assert_eq!(after, before);
        assert!(!live.warns());

        live.probe.inner.set_failing_combos(&[AREA, AREA_X]);
        assert!(
            live.shortcuts
                .patch(set(CaptureArea, Some("Cmd+Shift+X")))
                .is_err()
        );
        assert!(live.shortcuts.flags.hotkey_failed.contains(CaptureArea));
        assert_eq!(live.stored(CaptureArea).as_deref(), Some("Cmd+Shift+D"));
    }

    #[test]
    fn a_failed_write_puts_the_old_shortcut_back() {
        let live = Live::registered();
        live.fail_writes();
        assert_eq!(
            live.shortcuts.patch(set(CaptureArea, Some("Cmd+Shift+X"))),
            Err(SettingsError::Io(FsError::NoSpace).into())
        );
        assert_eq!(
            live.probe.inner.calls(),
            [
                unregister(CaptureArea, AREA),
                register(CaptureArea, AREA_X),
                unregister(CaptureArea, AREA_X),
                register(CaptureArea, AREA),
            ]
        );
        assert_eq!(live.stored(CaptureArea).as_deref(), Some("Cmd+Shift+D"));
        assert!(!live.warns());
    }

    #[test]
    fn a_failed_write_with_a_failed_restore_is_warned_about() {
        let live = Live::registered();
        live.fail_writes();
        live.probe.inner.set_failing_combos(&[AREA]);
        assert!(
            live.shortcuts
                .patch(set(CaptureArea, Some("Cmd+Shift+X")))
                .is_err()
        );
        assert!(live.shortcuts.flags.hotkey_failed.contains(CaptureArea));
        assert!(!live.active().iter().any(|(_, combo)| combo == AREA_X));
    }

    #[test]
    fn a_refused_combination_never_reaches_the_registrar() {
        let live = Live::registered();
        for (patch, error) in [
            (
                set(CaptureArea, Some("Shift+D")),
                SettingsError::ShortcutNeedsModifier,
            ),
            (
                set(CaptureArea, Some("Alt+Shift+3")),
                SettingsError::ShortcutDuplicate(CaptureFull),
            ),
            (
                set(CaptureArea, Some("Cmd+Shift+4")),
                SettingsError::ShortcutReserved,
            ),
        ] {
            assert_eq!(live.shortcuts.patch(patch), Err(error.into()));
        }
        assert!(live.probe.inner.calls().is_empty());
        assert_eq!(live.stored(CaptureArea).as_deref(), Some("Cmd+Shift+D"));
    }

    #[test]
    fn a_shortcut_without_a_feature_yet_is_only_stored() {
        let live = Live::registered();
        live.shortcuts
            .patch(set(OpenRecent, Some("Cmd+Shift+X")))
            .unwrap();
        assert_eq!(live.stored(OpenRecent).as_deref(), Some("Cmd+Shift+X"));
        assert!(live.probe.inner.calls().is_empty());
    }

    #[test]
    fn the_paste_of_the_next_item_has_no_shortcut_until_one_is_chosen() {
        let live = live(Platform::MacOs);
        live.shortcuts.register();
        let has_one = || live.active().iter().any(|(id, _)| *id == PasteNextQueued);
        assert!(!has_one());
        live.shortcuts
            .patch(set(PasteNextQueued, Some("Cmd+Alt+V")))
            .unwrap();
        assert!(has_one());
    }

    #[test]
    fn the_same_combination_is_tried_again_only_after_it_failed() {
        let live = Live::registered();
        let same = || set(CaptureArea, Some("Cmd+Shift+D"));
        live.shortcuts.patch(same()).unwrap();
        assert!(live.probe.inner.calls().is_empty());

        live.probe.inner.set_failing_combos(&[AREA]);
        assert!(live.shortcuts.reregister().any_failed());
        live.probe.inner.set_failing_combos(&[]);
        live.shortcuts.patch(same()).unwrap();
        assert!(live.active().contains(&(CaptureArea, AREA.to_owned())));
        assert!(!live.warns());
    }

    #[test]
    fn a_new_combination_clears_only_its_own_warning() {
        let live = live(Platform::MacOs);
        live.probe
            .inner
            .set_failing_combos(&[AREA, "alt+shift+Digit3"]);
        live.shortcuts.register();
        live.shortcuts
            .patch(set(CaptureArea, Some("Cmd+Shift+X")))
            .unwrap();
        assert!(live.warns());
        live.shortcuts.patch(set(CaptureFull, None)).unwrap();
        assert!(!live.warns());
    }

    #[test]
    fn a_failed_shortcut_can_be_changed_and_cleared() {
        for (to, active) in [
            (Some("Cmd+Shift+X"), Some((CaptureArea, AREA_X.to_owned()))),
            (None, None),
        ] {
            let live = live(Platform::MacOs);
            live.probe.inner.set_failing_combos(&[AREA]);
            live.shortcuts.register();
            live.probe.inner.clear_calls();
            assert_eq!(live.shortcuts.patch(set(CaptureArea, to)), Ok(()));
            assert_eq!(live.stored(CaptureArea).as_deref(), to);
            let area = live.active().into_iter().find(|(id, _)| *id == CaptureArea);
            assert_eq!(area, active);
            assert!(!live.warns());
            live.assert_consistent("change of a failed shortcut");
        }
    }

    #[test]
    fn changing_a_duplicate_keeps_the_other_row_registered() {
        let same = json!({"mac": "Cmd+Shift+D", "win": null});
        for to in [Some("Cmd+Shift+X"), None] {
            let live = live_with(&json!({"captureArea": same, "captureFull": same}));
            live.shortcuts.register();
            assert!(live.shortcuts.flags.hotkey_failed.contains(CaptureFull));
            assert_eq!(live.shortcuts.patch(set(CaptureFull, to)), Ok(()));
            assert!(live.active().contains(&(CaptureArea, AREA.to_owned())));
            assert!(!live.warns());
            live.assert_consistent("change of a duplicate");
        }
    }

    #[test]
    fn a_refused_change_of_a_failed_shortcut_keeps_its_warning() {
        let live = live(Platform::MacOs);
        live.probe.inner.set_failing_combos(&[AREA]);
        live.shortcuts.register();
        live.probe.inner.set_failing_combos(&[AREA_X]);
        let refused = live.shortcuts.patch(set(CaptureArea, Some("Cmd+Shift+X")));
        assert!(matches!(refused, Err(ShortcutPatchError::Change(_))));
        assert!(live.shortcuts.flags.hotkey_failed.contains(CaptureArea));
        assert!(!live.active().iter().any(|(id, _)| *id == CaptureArea));
        assert_eq!(live.stored(CaptureArea).as_deref(), Some("Cmd+Shift+D"));
        live.assert_consistent("refused change");

        live.shortcuts
            .patch(set(CaptureArea, Some("Cmd+Shift+D")))
            .unwrap();
        assert!(!live.warns());
        live.assert_consistent("second try");
    }

    #[test]
    fn a_new_combination_that_cannot_be_withdrawn_after_a_failed_write_is_cleaned_up() {
        let live = Live::registered();
        live.shortcuts.patch(set(CaptureArea, None)).unwrap();
        live.fail_writes();
        live.probe.inner.set_failing_unregister(true);
        let result = live.shortcuts.patch(set(CaptureArea, Some("Cmd+Shift+X")));
        assert_eq!(result, Err(SettingsError::Io(FsError::NoSpace).into()));
        live.assert_consistent("failed write");
    }

    #[test]
    fn registered_stored_and_warned_about_agree_after_every_sequence() {
        const COMBOS: [&str; 4] = ["Cmd+Shift+D", "Cmd+Shift+X", "Alt+Shift+3", "Ctrl+F13"];
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut pick = |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            usize::try_from(seed >> 33).unwrap() % below
        };
        let same = json!({"mac": "Cmd+Shift+D", "win": null});
        for round in 0..200 {
            let live = live_with(&json!({"captureFull": same, "recaptureLast": same}));
            live.shortcuts.register();
            for step in 0..12 {
                let refused: Vec<String> = COMBOS
                    .into_iter()
                    .filter(|_| pick(4) == 0)
                    .map(|raw| plugin_string(&parse(raw).unwrap()))
                    .collect();
                let refused: Vec<&str> = refused.iter().map(String::as_str).collect();
                live.probe.inner.set_failing_combos(&refused);
                live.fs.clear_faults();
                if pick(4) == 0 {
                    live.fail_writes();
                }
                let id = REGISTERED_SHORTCUTS[pick(REGISTERED_SHORTCUTS.len())];
                let result = match pick(10) {
                    0 => live.shortcuts.patch(SettingsPatch::ResetShortcuts),
                    1 => {
                        live.shortcuts.reregister();
                        Ok(())
                    }
                    2 | 3 => live.shortcuts.patch(set(id, None)),
                    _ => live
                        .shortcuts
                        .patch(set(id, Some(COMBOS[pick(COMBOS.len())]))),
                };
                live.assert_consistent(&format!("round {round} step {step} {id:?} {result:?}"));
            }
        }
    }

    #[test]
    fn reset_registers_three_shortcuts_on_macos_and_two_on_windows() {
        for (platform, count) in [(Platform::MacOs, 3), (Platform::Windows, 2)] {
            let live = live(platform);
            live.shortcuts.register();
            live.shortcuts
                .patch(set(CaptureArea, Some("Ctrl+Alt+X")))
                .unwrap();
            live.probe.inner.clear_calls();
            live.shortcuts.patch(SettingsPatch::ResetShortcuts).unwrap();
            let calls = live.probe.inner.calls();
            assert_eq!(calls[0], RegistrarCall::UnregisterAll);
            assert_eq!(calls.len(), 1 + count, "{calls:?}");
            assert_eq!(live.active().len(), count);
            assert_eq!(
                live.shortcuts.settings.get().shortcuts,
                Shortcuts::defaults()
            );
            assert!(live.probe.always_locked());
        }
    }

    #[test]
    fn restore_registers_the_previous_set_again() {
        let live = Live::registered();
        live.shortcuts
            .patch(set(CaptureArea, Some("Cmd+Shift+X")))
            .unwrap();
        let previous = live.shortcuts.settings.get().shortcuts;
        live.shortcuts.patch(SettingsPatch::ResetShortcuts).unwrap();
        assert!(live.active().contains(&(CaptureArea, AREA.to_owned())));
        live.shortcuts
            .patch(SettingsPatch::RestoreShortcuts(Box::new(previous.clone())))
            .unwrap();
        assert!(live.active().contains(&(CaptureArea, AREA_X.to_owned())));
        assert_eq!(live.active().len(), 6);
        assert_eq!(live.shortcuts.settings.get().shortcuts, previous);
    }

    #[test]
    fn a_reset_is_kept_when_a_shortcut_cannot_be_registered() {
        let live = Live::registered();
        live.shortcuts
            .patch(set(CaptureArea, Some("Cmd+Shift+X")))
            .unwrap();
        live.probe.inner.set_failing_combos(&[AREA]);
        live.shortcuts.patch(SettingsPatch::ResetShortcuts).unwrap();
        assert!(live.shortcuts.flags.hotkey_failed.contains(CaptureArea));
        assert_eq!(live.stored(CaptureArea).as_deref(), Some("Cmd+Shift+D"));
    }

    #[test]
    fn a_reset_that_cannot_be_written_touches_no_registration() {
        let live = Live::registered();
        live.fail_writes();
        assert_eq!(
            live.shortcuts.patch(SettingsPatch::ResetShortcuts),
            Err(SettingsError::Io(FsError::NoSpace).into())
        );
        assert!(live.probe.inner.calls().is_empty());
        assert_eq!(live.active().len(), 6);
    }

    #[test]
    fn no_recording_is_left_when_its_start_meets_the_end_of_the_window() {
        for _ in 0..200 {
            let recording = ShortcutRecording::default();
            let together = Barrier::new(2);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    together.wait();
                    recording.start();
                });
                scope.spawn(|| {
                    together.wait();
                    recording.window_left();
                });
            });
            assert!(!recording.is_active());
            assert!(!recording.start());
            recording.stop();
            assert!(!recording.start(), "the end of a recording opens nothing");
            recording.window_focused();
            assert!(recording.start());
        }
    }

    #[test]
    fn wake_during_shortcut_change_keeps_the_new_shortcut() {
        let live = Live::registered();
        let service = live.service();
        let (woken, wake) = channel();
        live.probe.on_call(move || {
            let (started, running) = channel();
            let result = in_thread(move || {
                started.send(()).unwrap();
                service.reregister()
            });
            running.recv_timeout(ENOUGH).unwrap();
            woken.send(result).unwrap();
        });
        let shortcuts = Arc::clone(&live.shortcuts);
        let changed = in_thread(move || shortcuts.patch(set(CaptureArea, Some("Cmd+Shift+X"))));
        assert_eq!(changed.recv_timeout(ENOUGH).unwrap(), Ok(()));
        let report = wake
            .recv_timeout(ENOUGH)
            .unwrap()
            .recv_timeout(ENOUGH)
            .unwrap();
        assert_eq!(report.registered, REGISTERED_SHORTCUTS);
        assert_eq!(live.stored(CaptureArea).as_deref(), Some("Cmd+Shift+X"));
        assert!(live.active().contains(&(CaptureArea, AREA_X.to_owned())));
        assert_eq!(live.active().len(), 6);
        assert!(live.probe.always_locked());
    }

    #[test]
    fn a_wake_reads_the_settings_once_it_has_the_lock() {
        let live = Live::registered();
        let settings = Arc::clone(&live.shortcuts.settings);
        live.probe.on_call(move || {
            settings
                .apply(set(CaptureArea, Some("Cmd+Shift+X")))
                .unwrap();
        });
        live.service().reregister();
        assert!(live.active().contains(&(CaptureArea, AREA_X.to_owned())));
    }
}
