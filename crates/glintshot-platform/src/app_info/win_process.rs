use std::path::Path;

use glintshot_core::system::AppRef;

use crate::window_native::win_policy::{EX_APP_WINDOW, EX_TOOL_WINDOW};

const PROGRAM_SUFFIX: &str = ".exe";

fn without_program_suffix(file: &str) -> &str {
    file.len()
        .checked_sub(PROGRAM_SUFFIX.len())
        .and_then(|at| file.split_at_checked(at))
        .filter(|(_, suffix)| suffix.eq_ignore_ascii_case(PROGRAM_SUFFIX))
        .map_or(file, |(stem, _)| stem)
}

pub fn app_name_from_path(path: &str) -> Option<String> {
    let file = path.rsplit(['\\', '/']).next()?;
    let name = without_program_suffix(file);
    (!name.is_empty()).then(|| name.to_owned())
}

pub fn program_ref(path: &Path) -> Option<AppRef> {
    path.extension()
        .filter(|extension| extension.eq_ignore_ascii_case("exe"))?;
    let id = path.to_str()?;
    Some(AppRef {
        id: id.to_owned(),
        name: app_name_from_path(id)?,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowFacts {
    pub visible: bool,
    pub owned: bool,
    pub ex_style: u32,
    pub cloaked: bool,
}

pub fn is_main_window(window: WindowFacts) -> bool {
    let in_switcher = window.ex_style & (EX_TOOL_WINDOW | EX_APP_WINDOW) != EX_TOOL_WINDOW;
    window.visible && !window.owned && !window.cloaked && in_switcher
}

#[cfg(test)]
mod tests {
    use glintshot_core::clock::LocalDateTime;
    use glintshot_core::filename::{FilenameContext, render_pattern, sanitize_stem};

    use super::*;

    #[test]
    fn the_name_of_an_app_is_its_program_file_without_the_folder() {
        for (path, expected) in [
            (r"C:\Program Files\App\app.exe", Some("app")),
            (r"C:\Program Files\App\App.EXE", Some("App")),
            (r"\\server\share\Tool Box.exe", Some("Tool Box")),
            (r"C:\Apps\my.editor.exe", Some("my.editor")),
            (r"C:\Apps\Çizim.exe", Some("Çizim")),
            ("C:/Apps/forward.exe", Some("forward")),
            (r"C:\Windows\System32\screen.scr", Some("screen.scr")),
            (r"C:\Apps\ş.x", Some("ş.x")),
            ("app.exe", Some("app")),
            (r"C:\Apps\.exe", None),
            (r"C:\Apps\", None),
            ("", None),
        ] {
            assert_eq!(app_name_from_path(path).as_deref(), expected, "{path}");
        }
    }

    #[test]
    fn only_a_program_file_can_be_chosen() {
        for (path, expected) in [
            (r"C:\Apps\Notes.exe", Some("Notes")),
            (r"C:\Apps\Notes.EXE", Some("Notes")),
            (r"C:\Apps\Notes.txt", None),
            (r"C:\Apps\exe", None),
            (r"C:\Apps\.exe", None),
        ] {
            let chosen = program_ref(Path::new(path));
            let expected = expected.map(|name| AppRef {
                id: path.to_owned(),
                name: name.to_owned(),
            });
            assert_eq!(chosen, expected, "{path}");
        }
    }

    #[test]
    fn a_windows_path_never_reaches_the_file_name() {
        for (path, expected) in [
            (r"C:\Program Files\App\app.exe", "app 1"),
            (r"\\server\share\Tool Box.exe", "Tool Box 1"),
            (r"C:\Users\me\CON.exe", "CON 1"),
        ] {
            let app = app_name_from_path(path);
            let context = FilenameContext {
                now: LocalDateTime {
                    year: 2026,
                    month: 12,
                    day: 13,
                    hour: 9,
                    minute: 5,
                    second: 3,
                },
                counter: 1,
                app: app.as_deref(),
            };
            let stem = sanitize_stem(&render_pattern("{app} {n}", &context), 0);
            assert_eq!(stem, expected, "{path}");
        }
    }

    #[test]
    fn only_a_visible_unowned_window_is_brought_back() {
        const TOOL: u32 = 0x80;
        const APP: u32 = 0x4_0000;
        let main = WindowFacts {
            visible: true,
            owned: false,
            ex_style: 0x100,
            cloaked: false,
        };
        let hidden = WindowFacts {
            visible: false,
            ..main
        };
        let owned = WindowFacts {
            owned: true,
            ..main
        };
        let cloaked = WindowFacts {
            cloaked: true,
            ..main
        };
        let tool = WindowFacts {
            ex_style: TOOL,
            ..main
        };
        let shown_tool = WindowFacts {
            ex_style: TOOL | APP,
            ..main
        };
        for (window, expected) in [
            (main, true),
            (hidden, false),
            (owned, false),
            (cloaked, false),
            (tool, false),
            (shown_tool, true),
        ] {
            assert_eq!(is_main_window(window), expected, "{window:?}");
        }
    }
}
