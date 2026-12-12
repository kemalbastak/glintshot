#[cfg(target_os = "macos")]
mod macos;
#[cfg(test)]
mod mock;
#[cfg(any(target_os = "macos", test))]
mod sessions;
mod windows;

#[cfg(target_os = "macos")]
pub use macos::{AppKitDragSource, DragWindow, left_button_ups, start_session};
pub use windows::UnsupportedDragSource;
