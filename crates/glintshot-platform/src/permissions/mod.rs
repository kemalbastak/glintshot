#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::CgPermissionProbe;
#[cfg(target_os = "macos")]
pub(crate) use macos::is_trusted;
#[cfg(any(target_os = "windows", test))]
pub use windows::WindowsPermissions;

pub const SCREEN_RECORDING_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";
pub const ACCESSIBILITY_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";
pub const PASTEBOARD_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Pasteboard";
pub const PRIVACY_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy";
