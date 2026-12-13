#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::VisionOcr;
#[cfg(any(target_os = "windows", test))]
pub use windows::UnsupportedOcr;
