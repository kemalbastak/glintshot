#[cfg(target_os = "macos")]
mod macos;
#[cfg(test)]
mod mock;
#[cfg(any(target_os = "windows", test))]
mod modal;
#[cfg(any(target_os = "macos", target_os = "windows", test))]
mod sessions;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::{AppKitDragSource, DragWindow, left_button_ups, start_session};
#[cfg(target_os = "windows")]
pub use windows::{DragWindow, ShellDragSource};
