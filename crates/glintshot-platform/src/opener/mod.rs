#[cfg(target_os = "macos")]
mod macos;
pub mod win_result;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::WorkspaceOpener;
#[cfg(target_os = "windows")]
pub use windows::ShellOpener;

const OPEN_URL: &str = "open_url";
