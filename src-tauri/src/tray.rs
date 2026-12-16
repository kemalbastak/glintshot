use glintshot_core::tray_model::{
    MenuAction, MenuEntry, TrayState, build_menu, menu_action, menu_id_string, parse_menu_id,
};
use glintshot_core::ui_port::UiError;
use glintshot_platform::current_platform;
use tauri::image::Image;
use tauri::menu::{Menu, MenuId, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Runtime};

use crate::app_state::AppState;
use crate::scheduler::run_blocking;
use crate::{editor_windows, hotkeys, managed_state, quit, window_manager};

pub const TRAY_ID: &str = "main";
const TEMPLATE_ICON: &[u8] = include_bytes!("../icons/tray-template@2x.png");

pub fn menu_model(state: &AppState, version: String) -> Vec<MenuEntry> {
    let tray_state = TrayState {
        version,
        platform: current_platform(),
        update_ready: state.updater.view().is_ready(),
        hotkey_failed: state.flags.hotkey_failed.any(),
        screen_recording: state.platform.permissions.screen_recording(),
        recents: state.recents.list(),
        queued: state.shelf.queue().len(),
    };
    let translator = state
        .translator
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    build_menu(
        &tray_state,
        &translator,
        &state.settings.get().shortcuts,
        state.platform.clock.unix_ms(),
    )
}

fn native_menu<R: Runtime>(app: &AppHandle<R>, state: &AppState) -> tauri::Result<Menu<R>> {
    let menu = Menu::new(app)?;
    for entry in menu_model(state, app.package_info().version.to_string()) {
        match entry {
            MenuEntry::Item {
                id,
                label,
                enabled,
                accelerator,
            } => menu.append(&MenuItem::with_id(
                app,
                menu_id_string(&id),
                label,
                enabled,
                accelerator.as_deref(),
            )?)?,
            MenuEntry::Separator => menu.append(&PredefinedMenuItem::separator(app)?)?,
        }
    }
    Ok(menu)
}

pub fn create<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let Some(state) = managed_state(app) else {
        return Ok(());
    };
    let menu = native_menu(app, &state)?;
    TrayIconBuilder::with_id(TRAY_ID)
        .icon_templated(Image::from_bytes(TEMPLATE_ICON)?)
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| on_menu(app, event.id().clone()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Enter { .. } = event
                && let Err(error) = rebuild(tray.app_handle())
            {
                tracing::warn!(code = "tray_rebuild_failed", error = %error);
            }
        })
        .build(app)?;
    Ok(())
}

pub fn rebuild<R: Runtime>(app: &AppHandle<R>) -> Result<(), UiError> {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return Ok(());
    };
    let Some(state) = managed_state(app) else {
        return Ok(());
    };
    let failed = |operation: &'static str| {
        move |error: tauri::Error| {
            tracing::warn!(code = "tray_failed", operation, error = %error);
            UiError::Tauri { operation }
        }
    };
    let menu = native_menu(app, &state).map_err(failed("tray_menu"))?;
    tray.set_menu(Some(menu)).map_err(failed("tray_set_menu"))
}

pub fn on_menu<R: Runtime>(app: &AppHandle<R>, id: MenuId) {
    let Some(item) = parse_menu_id(id.as_ref()) else {
        return;
    };
    match menu_action(&item) {
        MenuAction::Trigger(mode) => hotkeys::trigger_capture(app, mode),
        MenuAction::OpenSettings { tab } => window_manager::open_settings_from(app, tab),
        MenuAction::OpenOnboarding => {
            if let Some(state) = managed_state(app)
                && let Err(error) = state.ui.open_onboarding()
            {
                tracing::warn!(code = "open_onboarding_failed", error = %error);
            }
        }
        MenuAction::OpenRecent(shot) => {
            let app = app.clone();
            run_blocking("open_recent", move || {
                if let Err(error) = editor_windows::open_recent(&app, shot) {
                    tracing::warn!(code = "open_recent_failed", error = ?error.code);
                }
            });
        }
        MenuAction::OpenShelf => hotkeys::toggle_shelf(app),
        MenuAction::PasteNext => hotkeys::paste_next(app),
        MenuAction::Exit => quit::request_quit(app),
        MenuAction::None => {}
    }
}
