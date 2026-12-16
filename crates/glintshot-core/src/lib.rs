#![forbid(unsafe_code)]

#[cfg(test)]
extern crate self as glintshot_core;

pub mod app_state;
pub mod capture;
pub mod clipboard;
pub mod clock;
pub mod drag_out;
pub mod editor;
pub mod errors;
pub mod filename;
pub mod fs_port;
pub mod geometry;
pub mod history;
pub mod i18n;
pub mod image_ops;
pub mod image_probe;
pub mod ocr;
pub mod pin;
pub mod post_capture;
pub mod quick_card;
pub mod recents;
pub mod redact;
pub mod retry;
pub mod save;
pub mod sensitive;
pub mod settings;
pub mod shortcut;
pub mod shots;
pub mod shutter;
pub mod spans;
pub mod store;
pub mod system;
pub mod toasts;
pub mod tray_model;
pub mod ui_port;
pub mod updater;
