use glintshot_core::updater::UpdaterEvent;
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

use super::{CommandResult, WindowKind, app_state, blocking, require};
use crate::dto::UpdaterView;
use crate::quit;

fn ask<R: Runtime>(app: &AppHandle<R>, ev: UpdaterEvent) -> CommandResult<UpdaterView> {
    let state = app_state(app)?;
    state.updater.request(ev)?;
    Ok(state.updater.view())
}

#[tauri::command]
pub async fn updater_state<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<UpdaterView> {
    require(&window, &[WindowKind::Settings])?;
    Ok(app_state(window.app_handle())?.updater.view())
}

#[tauri::command]
pub async fn updater_check<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<UpdaterView> {
    require(&window, &[WindowKind::Settings])?;
    let app = window.app_handle().clone();
    blocking("updater_check", move || {
        ask(&app, UpdaterEvent::CheckRequested)
    })
    .await?
}

#[tauri::command]
pub async fn updater_download<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<UpdaterView> {
    require(&window, &[WindowKind::Settings])?;
    let app = window.app_handle().clone();
    blocking("updater_download", move || {
        ask(&app, UpdaterEvent::DownloadRequested)
    })
    .await?
}

#[tauri::command]
pub async fn updater_install<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<()> {
    require(&window, &[WindowKind::Settings])?;
    let app = window.app_handle().clone();
    blocking("updater_install", move || {
        let run = app_state(&app)?.updater.begin_restart()?;
        quit::request_restart(&app, run);
        Ok(())
    })
    .await?
}
