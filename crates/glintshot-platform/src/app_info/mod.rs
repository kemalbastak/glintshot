#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::WorkspaceAppInfo;
#[cfg(any(target_os = "windows", test))]
pub use windows::UnsupportedAppInfo;

pub(crate) fn own_pid() -> i32 {
    i32::try_from(std::process::id()).unwrap_or(i32::MAX)
}
