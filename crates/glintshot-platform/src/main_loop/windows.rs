use std::cell::RefCell;

use glintshot_core::errors::PlatformError;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer, USER_TIMER_MINIMUM};
use windows::core::Error;

use super::timer_jobs::{TimerJobs, run_contained};
use crate::main_thread::LoopJob;
use crate::win_error::os_error;

thread_local! {
    static JOBS: RefCell<TimerJobs> = const { RefCell::new(TimerJobs::new()) };
}

unsafe extern "system" fn on_timer(_window: HWND, _msg: u32, timer: usize, _now: u32) {
    if let Err(error) = unsafe { KillTimer(None, timer) } {
        tracing::warn!(code = "loop_timer_left", os_code = error.code().0);
    }
    if let Some(job) = JOBS.with_borrow_mut(|jobs| jobs.take(timer)) {
        run_contained(job);
    }
}

pub fn perform_on_this_loop(job: LoopJob) -> Result<(), PlatformError> {
    let timer = unsafe { SetTimer(None, 0, USER_TIMER_MINIMUM, Some(on_timer)) };
    if timer == 0 {
        return Err(os_error("set_timer")(Error::from_thread()));
    }
    JOBS.with_borrow_mut(|jobs| jobs.add(timer, job));
    Ok(())
}
