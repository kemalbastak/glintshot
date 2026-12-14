#[cfg(target_os = "macos")]
mod macos;
pub mod win_keys;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::MacPaste;
#[cfg(target_os = "windows")]
pub use windows::WindowsPaste;
