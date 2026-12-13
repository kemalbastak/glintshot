use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use glintshot_core::system::PermissionState;
use glintshot_platform::current_platform;
use tauri::{AppHandle, Manager, Runtime, State, WebviewWindow};

use super::{CommandResult, WindowKind, app_state, blocking, require, shell};
use crate::dto::PermissionView;
use crate::error::CommandError;
use crate::events::{EventName, broadcast};

#[derive(Debug, Default)]
pub struct PermissionTracker {
    last: Mutex<Option<PermissionState>>,
    requested: AtomicBool,
}

impl PermissionTracker {
    pub fn observe(&self, now: PermissionState) -> Option<PermissionState> {
        self.last
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(now)
    }

    pub fn mark_requested(&self) {
        self.requested.store(true, Ordering::SeqCst);
    }

    pub fn requested(&self) -> bool {
        self.requested.load(Ordering::SeqCst)
    }
}

pub fn tracker<R: Runtime>(app: &AppHandle<R>) -> CommandResult<State<'_, PermissionTracker>> {
    app.try_state::<PermissionTracker>()
        .ok_or_else(|| CommandError::internal("permission_tracker_missing", &"not managed"))
}

fn on_granted<R: Runtime>(app: &AppHandle<R>) -> CommandResult<()> {
    let state = app_state(app)?;
    let shell = shell(app)?;
    if let Err(error) = shell.close_onboarding() {
        tracing::warn!(code = "close_onboarding_failed", error = %error);
    }
    if let Err(error) = shell.ensure_overlays(&state.driver.layout()) {
        tracing::warn!(code = "overlay_create_failed", error = %error);
    }
    Ok(())
}

fn settle<R: Runtime>(app: &AppHandle<R>, now: PermissionState) -> CommandResult<PermissionView> {
    let tracker = tracker(app)?;
    let previous = tracker.observe(now);
    let view = PermissionView::new(now, tracker.requested(), current_platform());
    if previous != Some(now) {
        if now == PermissionState::Granted {
            on_granted(app)?;
        }
        if let Err(error) = app_state(app)?.ui.refresh_tray() {
            tracing::warn!(code = "tray_rebuild_failed", error = %error);
        }
        if let Err(error) = broadcast(app, EventName::PermissionChanged, &view) {
            tracing::warn!(code = "permission_broadcast_failed", error = %error);
        }
    }
    Ok(view)
}

#[tauri::command]
pub async fn permission_status<R: Runtime>(
    window: WebviewWindow<R>,
) -> CommandResult<PermissionView> {
    require(&window, &[WindowKind::Settings, WindowKind::Onboarding])?;
    let app = window.app_handle().clone();
    blocking("permission_status", move || {
        let now = app_state(&app)?.platform.permissions.screen_recording();
        settle(&app, now)
    })
    .await?
}

#[tauri::command]
pub async fn request_screen_recording<R: Runtime>(
    window: WebviewWindow<R>,
) -> CommandResult<PermissionView> {
    require(&window, &[WindowKind::Onboarding])?;
    let app = window.app_handle().clone();
    blocking("request_screen_recording", move || {
        tracker(&app)?.mark_requested();
        let now = app_state(&app)?
            .platform
            .permissions
            .request_screen_recording()?;
        settle(&app, now)
    })
    .await?
}

#[tauri::command]
pub async fn open_screen_recording_settings<R: Runtime>(
    window: WebviewWindow<R>,
) -> CommandResult<()> {
    require(&window, &[WindowKind::Settings, WindowKind::Onboarding])?;
    let app = window.app_handle().clone();
    blocking("open_screen_recording_settings", move || {
        app_state(&app)?
            .platform
            .permissions
            .open_screen_recording_settings()
            .map_err(CommandError::from)
    })
    .await?
}

#[tauri::command]
pub async fn onboarding_close<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<()> {
    require(&window, &[WindowKind::Onboarding])?;
    let shell = shell(window.app_handle())?;
    blocking("onboarding_close", move || shell.close_onboarding())
        .await?
        .map_err(CommandError::from)
}

#[tauri::command]
pub async fn onboarding_restart<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<()> {
    require(&window, &[WindowKind::Onboarding])?;
    tracing::info!(code = "onboarding_restart");
    window.app_handle().restart()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracker_reports_the_previous_state_and_request_flag() {
        let tracker = PermissionTracker::default();
        assert_eq!(tracker.observe(PermissionState::NotGranted), None);
        assert_eq!(
            tracker.observe(PermissionState::Granted),
            Some(PermissionState::NotGranted)
        );
        assert!(!tracker.requested());
        tracker.mark_requested();
        assert!(tracker.requested());
    }
}
