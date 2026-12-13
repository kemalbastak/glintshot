use std::sync::Arc;
use std::sync::atomic::Ordering;

use glintshot_core::capture::controller::{CaptureMode, ControllerEvent};
use glintshot_core::capture::driver::{CaptureDriver, DriverError, HotkeyService};
use glintshot_core::settings::{Platform, SettingsStore};
use glintshot_core::shortcut::{
    Accelerator, HotkeyError, HotkeyReport, ShortcutId, ShortcutRegistrar, UnavailableReason,
    capture_mode, plugin_string, register_captures,
};
use glintshot_core::ui_port::UiPort;
use glintshot_platform::current_platform;
use tauri::{AppHandle, Runtime};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use crate::app_state::{AppFlags, AppState};
use crate::scheduler::run_blocking;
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
    if let Some(mode) = capture_mode(id)
        && let Some(state) = managed_state(app)
    {
        let press = state.driver.hotkey_pressed();
        start_capture(&state, move |driver| driver.dispatch_hotkey(press, mode));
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
    let driver = Arc::clone(&state.driver);
    run_blocking("trigger", move || {
        if let Err(error) = trigger(&driver) {
            tracing::warn!(code = "trigger_dispatch_failed", error = %error);
        }
    });
}

pub fn register_with(
    registrar: &dyn ShortcutRegistrar,
    settings: &SettingsStore,
    platform: Platform,
    flags: &AppFlags,
) -> HotkeyReport {
    let report = register_captures(registrar, &settings.get().shortcuts, platform);
    flags
        .hotkey_failed
        .store(report.any_failed(), Ordering::SeqCst);
    for (id, error) in &report.failed {
        tracing::warn!(code = "hotkey_unavailable", shortcut = ?id, error = %error);
    }
    report
}

pub fn register_startup<R: Runtime>(app: &AppHandle<R>) -> HotkeyReport {
    let Some(state) = managed_state(app) else {
        return HotkeyReport::default();
    };
    let registrar = PluginRegistrar::new(app.clone());
    let report = register_with(
        &registrar,
        &state.settings,
        current_platform(),
        &state.flags,
    );
    if let Err(error) = tray::rebuild(app) {
        tracing::warn!(code = "tray_rebuild_failed", error = %error);
    }
    report
}

pub struct HotkeyServiceImpl {
    registrar: Arc<dyn ShortcutRegistrar>,
    settings: Arc<SettingsStore>,
    platform: Platform,
    flags: Arc<AppFlags>,
    ui: Arc<dyn UiPort>,
}

impl HotkeyServiceImpl {
    pub fn new(
        registrar: Arc<dyn ShortcutRegistrar>,
        settings: Arc<SettingsStore>,
        platform: Platform,
        flags: Arc<AppFlags>,
        ui: Arc<dyn UiPort>,
    ) -> Self {
        Self {
            registrar,
            settings,
            platform,
            flags,
            ui,
        }
    }
}

impl HotkeyService for HotkeyServiceImpl {
    fn reregister(&self) -> HotkeyReport {
        if let Err(error) = self.registrar.unregister_all() {
            tracing::warn!(code = "hotkey_unregister_failed", error = %error);
        }
        let report = register_with(
            self.registrar.as_ref(),
            &self.settings,
            self.platform,
            &self.flags,
        );
        if let Err(error) = self.ui.refresh_tray() {
            tracing::warn!(code = "tray_refresh_failed", error = %error);
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use glintshot_core::clock::{LocalDateTime, MockClock};
    use glintshot_core::fs_port::mock::MockFs;
    use glintshot_core::shortcut::CAPTURE_SHORTCUTS;
    use glintshot_core::shortcut::mock::MockRegistrar;
    use glintshot_core::ui_port::mock::{MockUi, UiMethod};

    use super::*;

    fn registered_ids(registrar: &MockRegistrar) -> Vec<ShortcutId> {
        registrar
            .registered()
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    fn settings() -> Arc<SettingsStore> {
        let clock = MockClock::new(
            0,
            0,
            LocalDateTime {
                year: 2026,
                month: 1,
                day: 1,
                hour: 0,
                minute: 0,
                second: 0,
            },
        );
        let (store, _) = SettingsStore::load(
            Path::new("/data/settings.json").to_path_buf(),
            Arc::new(MockFs::new()),
            Arc::new(clock),
            Platform::MacOs,
            Path::new("/p"),
        )
        .unwrap();
        Arc::new(store)
    }

    #[test]
    fn startup_registers_the_four_capture_shortcuts() {
        let registrar = MockRegistrar::new();
        let flags = AppFlags::default();
        flags.hotkey_failed.store(true, Ordering::SeqCst);
        let report = register_with(&registrar, &settings(), Platform::MacOs, &flags);
        assert_eq!(report.registered, CAPTURE_SHORTCUTS);
        assert_eq!(registered_ids(&registrar), CAPTURE_SHORTCUTS);
        assert!(!flags.hotkey_failed.load(Ordering::SeqCst));
    }

    #[test]
    fn one_failing_capture_shortcut_sets_hotkey_failed() {
        let registrar = MockRegistrar::failing_only(&[ShortcutId::CaptureFull]);
        let flags = AppFlags::default();
        let report = register_with(&registrar, &settings(), Platform::MacOs, &flags);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(registered_ids(&registrar).len(), 3);
        assert!(flags.hotkey_failed.load(Ordering::SeqCst));
    }

    #[test]
    fn failing_registrar_sets_hotkey_failed_with_typed_error() {
        let registrar = MockRegistrar::failing(UnavailableReason::RegistrationFailed);
        let flags = AppFlags::default();
        let report = register_with(&registrar, &settings(), Platform::MacOs, &flags);
        assert!(flags.hotkey_failed.load(Ordering::SeqCst));
        assert!(matches!(
            report.failed.as_slice(),
            [
                (
                    ShortcutId::CaptureArea,
                    HotkeyError::Unavailable {
                        reason: UnavailableReason::RegistrationFailed,
                        ..
                    }
                ),
                _,
                _,
                _
            ]
        ));
    }

    #[test]
    fn reregister_unregisters_registers_and_refreshes_tray() {
        let registrar = Arc::new(MockRegistrar::new());
        let ui = Arc::new(MockUi::new());
        let flags = Arc::new(AppFlags::default());
        let service = HotkeyServiceImpl::new(
            Arc::clone(&registrar) as Arc<dyn ShortcutRegistrar>,
            settings(),
            Platform::MacOs,
            Arc::clone(&flags),
            Arc::clone(&ui) as Arc<dyn UiPort>,
        );
        registrar.set_fail(Some(UnavailableReason::RegistrationFailed));
        assert!(service.reregister().any_failed());
        assert!(flags.hotkey_failed.load(Ordering::SeqCst));
        registrar.set_fail(None);
        for _ in 0..2 {
            assert_eq!(service.reregister().registered, CAPTURE_SHORTCUTS);
            assert_eq!(registered_ids(&registrar), CAPTURE_SHORTCUTS);
        }
        assert!(!flags.hotkey_failed.load(Ordering::SeqCst));
        assert_eq!(registrar.unregister_calls(), 3);
        assert_eq!(ui.methods(), [UiMethod::RefreshTray; 3]);
    }
}
