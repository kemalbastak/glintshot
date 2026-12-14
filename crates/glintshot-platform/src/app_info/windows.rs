use std::mem::size_of;
use std::path::Path;

use glintshot_core::errors::PlatformError;
use glintshot_core::system::{AppIdentity, AppInfoProvider, AppRef};
use windows::Win32::Foundation::{CloseHandle, FALSE, HANDLE, HWND, LPARAM, TRUE};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetForegroundWindow, GetWindow, GetWindowLongW,
    GetWindowThreadProcessId, IsWindowVisible, SetForegroundWindow,
};
use windows::core::{BOOL, PWSTR};

use super::own_pid;
use super::picker::{Candidate, pickable};
use super::win_process::{WindowFacts, app_name_from_path, is_main_window, program_ref};
use crate::win_error::os_error;

const MAX_PATH_UNITS: usize = 32_768;

#[derive(Debug, Default, Clone, Copy)]
pub struct ForegroundAppInfo;

pub(crate) struct Process(HANDLE);

impl Process {
    pub(crate) fn open(pid: u32) -> Result<Self, PlatformError> {
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .map(Self)
            .map_err(os_error("open_process"))
    }

    pub(crate) fn handle(&self) -> HANDLE {
        self.0
    }

    fn path(&self) -> Result<String, PlatformError> {
        let mut path = vec![0_u16; MAX_PATH_UNITS];
        let mut length = MAX_PATH_UNITS as u32;
        unsafe {
            QueryFullProcessImageNameW(
                self.0,
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut length,
            )
        }
        .map_err(os_error("process_path"))?;
        path.truncate(length as usize);
        Ok(String::from_utf16_lossy(&path))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if let Err(error) = unsafe { CloseHandle(self.0) } {
            tracing::warn!(code = "process_handle_left", os_code = error.code().0);
        }
    }
}

fn pid_of(window: HWND) -> Option<u32> {
    let mut pid = 0;
    let thread = unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    (thread != 0 && pid != 0).then_some(pid)
}

pub(crate) fn front_pid() -> Option<u32> {
    pid_of(unsafe { GetForegroundWindow() })
}

fn exe_path(pid: u32) -> Option<String> {
    Process::open(pid)
        .and_then(|process| process.path())
        .inspect_err(|error| tracing::warn!(code = "app_path_unavailable", error = %error))
        .ok()
}

pub(crate) fn window_app(window: HWND) -> Option<AppIdentity> {
    let pid = pid_of(window)?;
    let path = exe_path(pid);
    Some(AppIdentity {
        pid: i32::try_from(pid).ok()?,
        name: path
            .as_deref()
            .and_then(app_name_from_path)
            .unwrap_or_default(),
        app_id: path,
    })
}

fn is_cloaked(window: HWND) -> bool {
    let mut reason = 0_u32;
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut reason).cast(),
            size_of::<u32>() as u32,
        )
    };
    read.is_ok() && reason != 0
}

fn facts(window: HWND) -> WindowFacts {
    WindowFacts {
        visible: unsafe { IsWindowVisible(window) }.as_bool(),
        owned: unsafe { GetWindow(window, GW_OWNER) }.is_ok(),
        ex_style: unsafe { GetWindowLongW(window, GWL_EXSTYLE) }.cast_unsigned(),
        cloaked: is_cloaked(window),
    }
}

struct Search {
    pid: u32,
    found: Option<HWND>,
}

unsafe extern "system" fn look_for_main_window(window: HWND, state: LPARAM) -> BOOL {
    let search = unsafe { &mut *(state.0 as *mut Search) };
    if pid_of(window) != Some(search.pid) || !is_main_window(facts(window)) {
        return TRUE;
    }
    search.found = Some(window);
    FALSE
}

fn main_window(pid: u32) -> Option<HWND> {
    let mut search = Search { pid, found: None };
    let state = LPARAM(&raw mut search as isize);
    let listed = unsafe { EnumWindows(Some(look_for_main_window), state) };
    if let Err(error) = listed
        && search.found.is_none()
    {
        tracing::warn!(code = "window_search_failed", os_code = error.code().0);
    }
    search.found
}

unsafe extern "system" fn collect_main_windows(window: HWND, state: LPARAM) -> BOOL {
    let pids = unsafe { &mut *(state.0 as *mut Vec<u32>) };
    if is_main_window(facts(window))
        && let Some(pid) = pid_of(window)
        && !pids.contains(&pid)
    {
        pids.push(pid);
    }
    TRUE
}

fn pids_with_main_window() -> Result<Vec<u32>, PlatformError> {
    let mut pids: Vec<u32> = Vec::new();
    let state = LPARAM(&raw mut pids as isize);
    unsafe { EnumWindows(Some(collect_main_windows), state) }.map_err(os_error("list_windows"))?;
    Ok(pids)
}

fn candidate(pid: u32) -> Option<Candidate> {
    let id = exe_path(pid);
    Some(Candidate {
        pid: i32::try_from(pid).ok()?,
        regular: true,
        name: id.as_deref().and_then(app_name_from_path),
        id,
    })
}

impl AppInfoProvider for ForegroundAppInfo {
    fn frontmost_app(&self) -> Result<Option<AppIdentity>, PlatformError> {
        Ok(window_app(unsafe { GetForegroundWindow() }))
    }

    fn reactivate(&self, app: &AppIdentity) -> Result<(), PlatformError> {
        let gone = PlatformError::Unavailable {
            operation: "reactivate",
        };
        let pid = u32::try_from(app.pid).map_err(|_| gone)?;
        if front_pid() == Some(pid) {
            return Ok(());
        }
        let window = main_window(pid).ok_or(gone)?;
        if unsafe { SetForegroundWindow(window) }.as_bool() {
            Ok(())
        } else {
            Err(gone)
        }
    }

    fn own_pid(&self) -> i32 {
        own_pid()
    }

    fn running_apps(&self) -> Result<Vec<AppRef>, PlatformError> {
        let apps = pids_with_main_window()?.into_iter().filter_map(candidate);
        Ok(pickable(apps, own_pid()))
    }

    fn identify(&self, path: &Path) -> Result<Option<AppRef>, PlatformError> {
        Ok(program_ref(path).filter(|_| path.is_file()))
    }
}
