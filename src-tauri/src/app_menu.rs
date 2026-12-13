use glintshot_core::i18n::Translator;
use glintshot_core::settings::Platform;
use glintshot_core::tray_model::{MenuItemId, menu_id_string};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Runtime};

pub const QUIT_ACCELERATOR: &str = "CmdOrCtrl+Q";
const QUIT_LABEL_KEY: &str = "tray.quit";
const EDIT_TITLE_KEY: &str = "menu.edit";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppMenuEntry {
    Quit { label: String },
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSubmenu {
    pub title: String,
    pub entries: Vec<AppMenuEntry>,
}

pub fn is_used_on(platform: Platform) -> bool {
    platform == Platform::MacOs
}

pub fn spec(app_name: &str, translator: &Translator) -> [AppSubmenu; 2] {
    [
        AppSubmenu {
            title: app_name.to_owned(),
            entries: vec![AppMenuEntry::Quit {
                label: translator.t(QUIT_LABEL_KEY),
            }],
        },
        AppSubmenu {
            title: translator.t(EDIT_TITLE_KEY),
            entries: vec![
                AppMenuEntry::Undo,
                AppMenuEntry::Redo,
                AppMenuEntry::Cut,
                AppMenuEntry::Copy,
                AppMenuEntry::Paste,
                AppMenuEntry::SelectAll,
            ],
        },
    ]
}

pub fn build<R: Runtime>(app: &AppHandle<R>, translator: &Translator) -> tauri::Result<Menu<R>> {
    let menu = Menu::new(app)?;
    for submenu in spec(&app.package_info().name, translator) {
        let native = Submenu::new(app, submenu.title, true)?;
        for entry in submenu.entries {
            match entry {
                AppMenuEntry::Quit { label } => native.append(&MenuItem::with_id(
                    app,
                    quit_id(),
                    label,
                    true,
                    Some(QUIT_ACCELERATOR),
                )?)?,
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

#[cfg(test)]
mod tests {
    use glintshot_core::i18n::Locale;
    use glintshot_core::tray_model::{MenuAction, menu_action, parse_menu_id};

    use super::*;
    use crate::i18n;

    fn menu(locale: Locale) -> [AppSubmenu; 2] {
        spec("Glintshot", &i18n::translator(locale).unwrap())
    }

    #[test]
    fn the_quit_item_shares_the_id_of_the_tray_quit_and_is_translated() {
        let id = parse_menu_id(&quit_id()).unwrap();
        assert_eq!(id, MenuItemId::Quit);
        assert_eq!(menu_action(&id), MenuAction::Exit);
        assert_eq!(QUIT_ACCELERATOR, "CmdOrCtrl+Q");
        for (locale, label) in [
            (Locale::En, "Quit Glintshot"),
            (Locale::Tr, "Glintshot'tan çık"),
        ] {
            let quit = AppMenuEntry::Quit {
                label: label.to_owned(),
            };
            assert_eq!(menu(locale)[0].entries, [quit]);
        }
    }

    #[test]
    fn only_macos_has_an_app_menu() {
        assert!(is_used_on(Platform::MacOs));
        assert!(!is_used_on(Platform::Windows));
    }

    #[test]
    fn edit_menu_title_follows_language() {
        for (locale, title) in [(Locale::En, "Edit"), (Locale::Tr, "Düzen")] {
            assert_eq!(
                menu(locale).map(|submenu| submenu.title),
                ["Glintshot", title]
            );
        }
    }

    #[test]
    fn app_menu_has_edit_items_and_no_window_menu() {
        let [_, edit] = menu(Locale::En);
        assert_eq!(
            edit.entries,
            [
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
