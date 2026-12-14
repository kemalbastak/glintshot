pub mod app_menu;
pub mod app_state;
pub mod autostart;
pub mod card_page;
pub mod commands;
pub mod dialogs;
pub mod drag_source;
pub mod dto;
pub mod editor_windows;
pub mod error;
pub mod events;
pub mod history;
pub mod hotkeys;
pub mod i18n;
pub mod links;
pub mod logging;
pub mod main_thread;
pub mod navigation;
pub mod overlay_windows;
pub mod paths;
pub mod pin_windows;
pub mod platform;
pub mod protocol;
pub mod quit;
pub mod reopen;
pub mod scheduler;
pub mod setup;
pub mod shelf_window;
pub mod tray;
pub mod updater;
pub mod updater_cache;
pub mod updater_transport;
pub mod window_manager;
pub mod window_renewal;
pub mod windows_folder;

use std::time::Instant;

use glintshot_core::tray_model::SettingsTab;
use tauri::{Manager, RunEvent, Runtime};
use tauri_plugin_autostart::MacosLauncher;

use crate::app_state::AppState;
use crate::commands::permissions::PermissionTracker;

pub struct TestDeps {
    pub state: AppState,
}

pub fn run() -> anyhow::Result<()> {
    build_app(tauri::Builder::default(), None)
        .build(tauri::generate_context!())?
        .run(|app, event| match event {
            RunEvent::ExitRequested {
                code: None, api, ..
            } => {
                api.prevent_exit();
                quit::request_quit(app);
            }
            RunEvent::Exit => setup::on_exit(app),
            event => {
                if let Some(has_visible_windows) = platform::reopened(&event) {
                    reopen::on_reopen(app, has_visible_windows);
                }
            }
        });
    Ok(())
}

pub fn build_app<R: Runtime>(b: tauri::Builder<R>, test: Option<TestDeps>) -> tauri::Builder<R> {
    match test {
        None => {
            let started = Instant::now();
            with_plugins(
                b.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
                    window_manager::open_settings_from(app, SettingsTab::General);
                }))
                .plugin(tauri_plugin_global_shortcut::Builder::new().build()),
            )
            .enable_macos_default_menu(false)
            .setup(move |app| {
                if let Err(error) = setup::setup(app, started) {
                    tracing::error!(code = "setup_failed", error = %error);
                    dialogs::startup_failed(app.handle());
                }
                Ok(())
            })
        }
        Some(test) => with_plugins(b)
            .enable_macos_default_menu(false)
            .manage(test.state),
    }
}

fn with_plugins<R: Runtime>(b: tauri::Builder<R>) -> tauri::Builder<R> {
    let b = b
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_dialog::init());
    protocol::register(b)
        .on_menu_event(|app, event| pin_windows::on_menu(app, event.id()))
        .invoke_handler(commands::handler())
        .manage(PermissionTracker::default())
}

pub(crate) fn managed_state<R: Runtime>(
    app: &tauri::AppHandle<R>,
) -> Option<tauri::State<'_, AppState>> {
    let state = app.try_state::<AppState>();
    if state.is_none() {
        tracing::warn!(code = "app_state_missing");
    }
    state
}
