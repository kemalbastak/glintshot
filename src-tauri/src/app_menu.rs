use tauri::menu::{Menu, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Runtime};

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
            native.append(&predefined(app, entry)?)?;
        }
        menu.append(&native)?;
    }
    Ok(menu)
}

fn predefined<R: Runtime>(
    app: &AppHandle<R>,
    entry: AppMenuEntry,
) -> tauri::Result<PredefinedMenuItem<R>> {
    match entry {
        AppMenuEntry::Quit => PredefinedMenuItem::quit(app, None),
        AppMenuEntry::Undo => PredefinedMenuItem::undo(app, None),
        AppMenuEntry::Redo => PredefinedMenuItem::redo(app, None),
        AppMenuEntry::Cut => PredefinedMenuItem::cut(app, None),
        AppMenuEntry::Copy => PredefinedMenuItem::copy(app, None),
        AppMenuEntry::Paste => PredefinedMenuItem::paste(app, None),
        AppMenuEntry::SelectAll => PredefinedMenuItem::select_all(app, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
