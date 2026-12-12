pub mod app_info;
pub mod capture;
pub mod clipboard;
pub mod clock;
pub mod drag;
pub mod fs;
pub mod main_loop;
pub mod main_thread;
pub mod ocr;
pub mod paste;
pub mod permissions;
pub mod services;
pub mod sound;
pub mod system_events;
pub mod window_native;

pub use main_thread::{MAIN_THREAD_TIMEOUT_MS, MainThreadRunner, QueuedRunner, on_main};
pub use services::{PlatformServices, current_platform, services};

#[cfg(any(target_os = "windows", test))]
pub use services::windows_stub_services;

#[cfg(test)]
pub(crate) mod trace_capture;
