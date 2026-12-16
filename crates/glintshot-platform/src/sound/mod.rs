#[cfg(target_os = "macos")]
mod macos;
pub mod win_alias;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::NsSoundPlayer;
#[cfg(target_os = "windows")]
pub use windows::AliasSoundPlayer;

pub const SHUTTER_SOUND_PATH: &str = "/System/Library/Components/CoreAudio.component/Contents/SharedSupport/SystemSounds/system/Screen Capture.aif";
pub const FALLBACK_SOUND_NAME: &str = "Tink";
pub const COPY_SOUND_NAME: &str = "Pop";
