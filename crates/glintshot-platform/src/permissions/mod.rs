#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::CgPermissionProbe;
#[cfg(any(target_os = "windows", test))]
pub use windows::UnsupportedPermissions;

pub const SCREEN_RECORDING_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";
