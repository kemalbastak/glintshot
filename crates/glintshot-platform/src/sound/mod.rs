#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::NsSoundPlayer;
#[cfg(any(target_os = "windows", test))]
pub use windows::UnsupportedSound;

pub const SHUTTER_SOUND_PATH: &str = "/System/Library/Components/CoreAudio.component/Contents/SharedSupport/SystemSounds/system/Screen Capture.aif";
pub const FALLBACK_SOUND_NAME: &str = "Tink";
