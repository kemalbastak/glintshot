use glintshot_core::tray_model::SettingsTab;
use tauri::{AppHandle, Manager, Runtime};

use crate::dialogs::StartupFailed;
use crate::managed_state;
use crate::scheduler::run_blocking;
use crate::window_manager::{DockWindows, dock_windows, open_settings_from, restore_dock_windows};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReopenAction {
    Nothing,
    RestoreWindows,
    OpenSettings,
}

pub fn reopen_action(windows: DockWindows, has_visible_windows: bool) -> ReopenAction {
    match windows {
        DockWindows::Closed => ReopenAction::OpenSettings,
        DockWindows::Shown if has_visible_windows => ReopenAction::Nothing,
        DockWindows::Minimized | DockWindows::Shown => ReopenAction::RestoreWindows,
    }
}

pub fn planned<R: Runtime>(app: &AppHandle<R>, has_visible_windows: bool) -> ReopenAction {
    if app.try_state::<StartupFailed>().is_some() {
        return ReopenAction::Nothing;
    }
    match managed_state(app) {
        Some(state) if !state.driver.is_capturing() => {
            reopen_action(dock_windows(app), has_visible_windows)
        }
        Some(_) | None => ReopenAction::Nothing,
    }
}

pub fn reopen<R: Runtime>(app: &AppHandle<R>, has_visible_windows: bool) {
    match planned(app, has_visible_windows) {
        ReopenAction::Nothing => {}
        ReopenAction::RestoreWindows => restore_dock_windows(app),
        ReopenAction::OpenSettings => open_settings_from(app, SettingsTab::General),
    }
}

pub fn on_reopen<R: Runtime>(app: &AppHandle<R>, has_visible_windows: bool) {
    let app = app.clone();
    run_blocking("reopen", move || reopen(&app, has_visible_windows));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_open_only_when_no_window_with_a_dock_icon_is_open() {
        use DockWindows::{Closed, Minimized, Shown};
        use ReopenAction::{Nothing, OpenSettings, RestoreWindows};
        for (windows, has_visible_windows, action) in [
            (Closed, false, OpenSettings),
            (Closed, true, OpenSettings),
            (Shown, true, Nothing),
            (Shown, false, RestoreWindows),
            (Minimized, false, RestoreWindows),
            (Minimized, true, RestoreWindows),
        ] {
            assert_eq!(
                reopen_action(windows, has_visible_windows),
                action,
                "{windows:?} {has_visible_windows}"
            );
        }
    }
}
