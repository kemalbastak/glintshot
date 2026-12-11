#[cfg(any(target_os = "windows", test))]
mod windows;

#[cfg(any(target_os = "windows", test))]
pub use windows::UnsupportedPaste;
