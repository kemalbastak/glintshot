use std::path::Path;

const VERBATIM: &[u8] = br"\\?\";
const VERBATIM_SHARE: &[u8] = br"\\?\UNC\";

struct WindowsFolder<'a> {
    prefix: &'static str,
    root: Vec<&'a [u8]>,
    parts: Vec<&'a [u8]>,
}

impl<'a> WindowsFolder<'a> {
    fn parse(path: &'a Path) -> Self {
        let bytes = path.as_os_str().as_encoded_bytes();
        let (prefix, rest, root_len) = if let Some(share) = bytes.strip_prefix(VERBATIM_SHARE) {
            (r"\\", share, 2)
        } else if let Some(local) = bytes.strip_prefix(VERBATIM).filter(|rest| has_drive(rest)) {
            ("", local, 1)
        } else if let [first, second, rest @ ..] = bytes
            && is_separator(first)
            && is_separator(second)
        {
            (r"\\", rest, 2)
        } else {
            ("", bytes, usize::from(has_drive(bytes)))
        };
        let mut root: Vec<&[u8]> = rest
            .split(is_separator)
            .filter(|part| !part.is_empty() && *part != b".")
            .collect();
        let parts = root.split_off(root_len.min(root.len()));
        Self {
            prefix,
            root,
            parts,
        }
    }

    fn inside(&self, home: &WindowsFolder<'_>) -> Option<&[&'a [u8]]> {
        let same_root = self.prefix == home.prefix
            && self.root.len() == home.root.len()
            && starts_with(&self.root, &home.root);
        (same_root && starts_with(&self.parts, &home.parts))
            .then(|| &self.parts[home.parts.len()..])
    }

    fn root_text(&self) -> String {
        self.prefix.to_owned() + &joined(&self.root)
    }
}

fn is_separator(byte: &u8) -> bool {
    matches!(byte, b'\\' | b'/')
}

fn has_drive(bytes: &[u8]) -> bool {
    matches!(bytes, [letter, b':', ..] if letter.is_ascii_alphabetic())
}

fn same_name(left: &[u8], right: &[u8]) -> bool {
    match (str::from_utf8(left), str::from_utf8(right)) {
        (Ok(left), Ok(right)) => left.to_lowercase() == right.to_lowercase(),
        _ => left == right,
    }
}

fn starts_with(parts: &[&[u8]], start: &[&[u8]]) -> bool {
    parts.len() >= start.len()
        && parts
            .iter()
            .zip(start)
            .all(|(part, wanted)| same_name(part, wanted))
}

fn joined(parts: &[&[u8]]) -> String {
    parts
        .iter()
        .map(|part| String::from_utf8_lossy(part).into_owned() + r"\")
        .collect()
}

fn split_name(start: &str, parts: &[&[u8]]) -> (String, String) {
    let (parents, name) = match parts.split_last() {
        Some((name, parents)) => (parents, String::from_utf8_lossy(name).into_owned()),
        None => (parts, String::new()),
    };
    (start.to_owned() + &joined(parents), name)
}

pub fn shown(folder: &Path) -> String {
    let folder = WindowsFolder::parse(folder);
    let (parent, name) = split_name(&folder.root_text(), &folder.parts);
    parent + &name
}

pub fn abbreviated(folder: &Path, home: Option<&Path>) -> (String, String) {
    let folder = WindowsFolder::parse(folder);
    let home = home.map(WindowsFolder::parse);
    match home.as_ref().and_then(|home| folder.inside(home)) {
        Some([]) => (String::new(), "~".to_owned()),
        Some(rest) => split_name(r"~\", rest),
        None => split_name(&folder.root_text(), &folder.parts),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = r"C:\Users\me";

    fn check(cases: &[(&str, Option<&str>, &str, &str)]) {
        for (folder, home, parent, name) in cases {
            assert_eq!(
                abbreviated(Path::new(folder), home.map(Path::new)),
                ((*parent).to_owned(), (*name).to_owned()),
                "{folder} {home:?}"
            );
        }
    }

    #[test]
    fn a_folder_is_abbreviated_only_inside_the_home_directory() {
        check(&[
            (
                r"C:\Users\me\Pictures\Glintshot",
                Some(HOME),
                r"~\Pictures\",
                "Glintshot",
            ),
            (r"C:\Users\me\Shots\", Some(HOME), r"~\", "Shots"),
            (HOME, Some(HOME), "", "~"),
            (
                r"C:\Users\meryem\Shots",
                Some(HOME),
                r"C:\Users\meryem\",
                "Shots",
            ),
            (r"D:\Users\me\Shots", Some(HOME), r"D:\Users\me\", "Shots"),
            (r"C:\Users\me\Shots", None, r"C:\Users\me\", "Shots"),
            (r"C:\", Some(HOME), r"C:\", ""),
        ]);
    }

    #[test]
    fn case_separators_and_the_verbatim_prefix_do_not_matter() {
        check(&[
            (r"c:\USERS\Me\Shots", Some(HOME), r"~\", "Shots"),
            (
                "C:/Users/me/Work//Shots/",
                Some(r"C:\Users\me\"),
                r"~\Work\",
                "Shots",
            ),
            (r"C:\Users\.\me\Shots", Some(HOME), r"~\", "Shots"),
            (r"\\?\C:\Users\me\Shots", Some(HOME), r"~\", "Shots"),
            (
                r"C:\Users\me\Shots",
                Some(r"\\?\C:\Users\me"),
                r"~\",
                "Shots",
            ),
            (r"\\?\D:\Shots", Some(HOME), r"D:\", "Shots"),
            (
                r"C:\Users\ŞÜKRÜ\Shots",
                Some(r"C:\Users\Şükrü"),
                r"~\",
                "Shots",
            ),
        ]);
    }

    #[test]
    fn a_network_folder_keeps_its_server_and_share() {
        let home = Some(r"\\nas\homes\me");
        check(&[
            (r"\\nas\shots", Some(HOME), r"\\nas\shots\", ""),
            (
                r"\\nas\shots\Work\2026",
                Some(HOME),
                r"\\nas\shots\Work\",
                "2026",
            ),
            (r"\\NAS\homes\me\Shots", home, r"~\", "Shots"),
            (r"\\?\UNC\nas\homes\me\Shots", home, r"~\", "Shots"),
            (
                r"\\other\homes\me\Shots",
                home,
                r"\\other\homes\me\",
                "Shots",
            ),
        ]);
    }

    #[test]
    fn a_long_path_is_shown_completely() {
        let deep = ["a-long-folder-name"; 30].join(r"\");
        let folder = format!(r"\\?\C:\Users\me\{deep}\Shots");
        assert!(folder.len() > 260);
        check(&[(&folder, Some(HOME), &format!(r"~\{deep}\"), "Shots")]);
    }

    #[cfg(unix)]
    #[test]
    fn a_name_outside_utf8_is_compared_by_its_bytes_and_keeps_its_parent() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let path = |bytes: &'static [u8]| Path::new(OsStr::from_bytes(bytes));
        assert_eq!(
            abbreviated(path(b"C:\\Users\\me\\Caf\xe9"), Some(Path::new(HOME))),
            (r"~\".to_owned(), "Caf\u{fffd}".to_owned())
        );
        let folder = path(b"C:\\Users\\m\xe9\\Shots");
        assert_eq!(
            abbreviated(folder, Some(path(b"C:\\Users\\m\xe8"))),
            ("C:\\Users\\m\u{fffd}\\".to_owned(), "Shots".to_owned())
        );
        assert_eq!(
            abbreviated(folder, Some(path(b"C:\\Users\\m\xe9"))),
            (r"~\".to_owned(), "Shots".to_owned())
        );
    }

    #[test]
    fn the_full_folder_is_shown_without_the_verbatim_prefix() {
        for (folder, expected) in [
            (r"\\?\C:\Users\me\Shots", r"C:\Users\me\Shots"),
            (r"C:\Users\me\Shots", r"C:\Users\me\Shots"),
            (r"\\?\UNC\nas\shots\2026", r"\\nas\shots\2026"),
            (r"\\?\C:\", r"C:\"),
            (r"\\?\Volume{1}\Shots", r"\\?\Volume{1}\Shots"),
        ] {
            assert_eq!(shown(Path::new(folder)), expected, "{folder}");
        }
    }
}
