#[cfg(target_os = "macos")]
mod macos;
pub mod picker;
pub mod win_process;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::WorkspaceAppInfo;
#[cfg(target_os = "macos")]
pub(crate) use macos::identity;
#[cfg(target_os = "windows")]
pub use windows::ForegroundAppInfo;
#[cfg(target_os = "windows")]
pub(crate) use windows::{Process, front_pid, window_app};

pub(crate) fn own_pid() -> i32 {
    i32::try_from(std::process::id()).unwrap_or(i32::MAX)
}
