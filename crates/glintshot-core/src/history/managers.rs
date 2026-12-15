const PASSWORD_MANAGERS: [&str; 19] = [
    "com.1password.1password",
    "com.agilebits.onepassword7",
    "com.bitwarden.desktop",
    "org.keepassxc.keepassxc",
    "org.keepassx.keepassxc",
    "com.dashlane.dashlanephonefinal",
    "com.lastpass.LastPass",
    "com.lastpass.lastpassmacdesktop",
    "com.apple.keychainaccess",
    "com.apple.Passwords",
    "me.proton.pass.electron",
    "in.sinew.Enpass-Desktop",
    "1Password.exe",
    "Bitwarden.exe",
    "KeePassXC.exe",
    "Dashlane.exe",
    "LastPass.exe",
    "ProtonPass.exe",
    "Enpass.exe",
];

pub(super) fn is_password_manager(app_id: &str) -> bool {
    PASSWORD_MANAGERS
        .iter()
        .any(|manager| same_app(manager, app_id))
}

pub(super) fn same_app(left: &str, right: &str) -> bool {
    match (exe_name(left), exe_name(right)) {
        (Some(left), Some(right)) => left
            .chars()
            .flat_map(char::to_lowercase)
            .eq(right.chars().flat_map(char::to_lowercase)),
        (None, None) => left == right,
        _ => false,
    }
}

fn exe_name(app_id: &str) -> Option<&str> {
    let name = app_id.rsplit(['\\', '/']).next()?;
    let has_exe_suffix = name
        .len()
        .checked_sub(4)
        .and_then(|start| name.get(start..))
        .is_some_and(|suffix| suffix.eq_ignore_ascii_case(".exe"));
    (has_exe_suffix || app_id.contains('\\')).then_some(name)
}
