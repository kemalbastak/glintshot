pub mod app_info;
pub mod app_placement;
pub mod capture;
pub mod clipboard;
pub mod clock;
pub mod drag;
pub mod fs;
pub mod main_loop;
pub mod main_thread;
pub mod ocr;
pub mod opener;
pub mod paste;
pub mod permissions;
pub mod services;
pub mod shutter;
pub mod sound;
pub mod system_events;
#[cfg(target_os = "windows")]
mod win_error;
pub mod window_native;

pub use main_thread::{MAIN_THREAD_TIMEOUT_MS, MainThreadRunner, QueuedRunner, on_main};
pub use services::{PlatformServices, current_platform, services};

#[cfg(test)]
pub(crate) mod trace_capture;
