#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod timer_jobs;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::perform_on_main_loop;
#[cfg(test)]
pub(crate) use timer_jobs::run_contained;
#[cfg(target_os = "windows")]
pub use windows::perform_on_this_loop;
