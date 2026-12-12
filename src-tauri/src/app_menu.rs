use glintshot_core::i18n::resolve;
use glintshot_core::settings::LanguagePref;
use glintshot_core::tray_model::{MenuItemId, menu_id_string};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Runtime};

use crate::i18n;

pub const QUIT_ACCELERATOR: &str = "CmdOrCtrl+Q";
const QUIT_LABEL_KEY: &str = "tray.quit";
const QUIT_FALLBACK: &str = "Quit";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppMenuEntry {
    Quit,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppSubmenu {
    App,
    Edit,
}

const EDIT_TITLE: &str = "Edit";

pub fn spec() -> Vec<(AppSubmenu, Vec<AppMenuEntry>)> {
    vec![
        (AppSubmenu::App, vec![AppMenuEntry::Quit]),
        (
            AppSubmenu::Edit,
            vec![
                AppMenuEntry::Undo,
                AppMenuEntry::Redo,
                AppMenuEntry::Cut,
                AppMenuEntry::Copy,
                AppMenuEntry::Paste,
                AppMenuEntry::SelectAll,
            ],
        ),
    ]
}

pub fn build<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let menu = Menu::new(app)?;
    for (submenu, entries) in spec() {
        let title = match submenu {
            AppSubmenu::App => app.package_info().name.clone(),
            AppSubmenu::Edit => EDIT_TITLE.to_owned(),
        };
        let native = Submenu::new(app, title, true)?;
        for entry in entries {
            match entry {
                AppMenuEntry::Quit => native.append(&quit_item(app)?)?,
                AppMenuEntry::Undo => native.append(&PredefinedMenuItem::undo(app, None)?)?,
                AppMenuEntry::Redo => native.append(&PredefinedMenuItem::redo(app, None)?)?,
                AppMenuEntry::Cut => native.append(&PredefinedMenuItem::cut(app, None)?)?,
                AppMenuEntry::Copy => native.append(&PredefinedMenuItem::copy(app, None)?)?,
                AppMenuEntry::Paste => native.append(&PredefinedMenuItem::paste(app, None)?)?,
                AppMenuEntry::SelectAll => {
                    native.append(&PredefinedMenuItem::select_all(app, None)?)?;
                }
            }
        }
        menu.append(&native)?;
    }
    Ok(menu)
}

pub fn quit_id() -> String {
    menu_id_string(&MenuItemId::Quit)
}

pub fn quit_label(system_locale: Option<&str>) -> String {
    match i18n::translator(resolve(&LanguagePref::System, system_locale)) {
        Ok(translator) => translator.t(QUIT_LABEL_KEY),
        Err(error) => {
            tracing::warn!(code = "quit_label_failed", error = %error);
            QUIT_FALLBACK.to_owned()
        }
    }
}

fn quit_item<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<MenuItem<R>> {
    MenuItem::with_id(
        app,
        quit_id(),
        quit_label(i18n::system_locale().as_deref()),
        true,
        Some(QUIT_ACCELERATOR),
    )
}

#[cfg(test)]
mod tests {
    use glintshot_core::tray_model::{MenuAction, menu_action, parse_menu_id};

    use super::*;

    #[test]
    fn the_quit_item_shares_the_id_of_the_tray_quit_and_is_translated() {
        let id = parse_menu_id(&quit_id()).unwrap();
        assert_eq!(id, MenuItemId::Quit);
        assert_eq!(menu_action(&id), MenuAction::Exit);
        assert_eq!(QUIT_ACCELERATOR, "CmdOrCtrl+Q");
        assert_eq!(quit_label(Some("en-US")), "Quit Glintshot");
        assert_eq!(quit_label(Some("tr-TR")), "Glintshot'tan çık");
        assert_eq!(quit_label(None), "Quit Glintshot");
    }

    #[test]
    fn app_menu_has_edit_items_and_no_window_menu() {
        let spec = spec();
        assert_eq!(
            spec.iter().map(|(submenu, _)| *submenu).collect::<Vec<_>>(),
            [AppSubmenu::App, AppSubmenu::Edit]
        );
        let entries: Vec<AppMenuEntry> =
            spec.into_iter().flat_map(|(_, entries)| entries).collect();
        assert_eq!(
            entries,
            [
                AppMenuEntry::Quit,
                AppMenuEntry::Undo,
                AppMenuEntry::Redo,
                AppMenuEntry::Cut,
                AppMenuEntry::Copy,
                AppMenuEntry::Paste,
                AppMenuEntry::SelectAll,
            ]
        );
    }
}
