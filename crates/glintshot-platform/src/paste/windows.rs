use std::mem::size_of;

use glintshot_core::clipboard::{PasteError, PasteInjector, PasteMode};
use glintshot_core::errors::PlatformError;
use glintshot_core::system::AppIdentity;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TokenIntegrityLevel,
};
use windows::Win32::System::Threading::{GetCurrentProcess, GetExitCodeProcess, OpenProcessToken};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY,
};
use windows::core::{Error, Owned};

use super::win_keys::{KeyStroke, MODIFIERS, check_front, check_integrity, paste_keys};
use crate::app_info::{Process, front_pid};
use crate::win_error::os_error;

const LABEL_WORDS: usize = 16;
const STILL_ACTIVE: u32 = 259;

fn integrity_of(process: HANDLE) -> Result<u32, PlatformError> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }
        .map_err(os_error("open_process_token"))?;
    let token = unsafe { Owned::new(token) };
    let mut buffer = [0_u64; LABEL_WORDS];
    let mut length = 0;
    unsafe {
        GetTokenInformation(
            *token,
            TokenIntegrityLevel,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut length,
        )
    }
    .map_err(os_error("token_integrity"))?;
    let sid = unsafe { &*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>() }
        .Label
        .Sid;
    let last = u32::from(unsafe { *GetSidSubAuthorityCount(sid) })
        .checked_sub(1)
        .ok_or(PlatformError::Unavailable {
            operation: "token_integrity",
        })?;
    Ok(unsafe { *GetSidSubAuthority(sid, last) })
}

fn has_exited(process: HANDLE) -> bool {
    let mut code = 0;
    unsafe { GetExitCodeProcess(process, &mut code) }.is_ok() && code != STILL_ACTIVE
}

fn check_target(pid: u32) -> Result<(), PasteError> {
    let own = integrity_of(unsafe { GetCurrentProcess() })?;
    let process = Process::open(pid);
    if process.as_ref().is_ok_and(|it| has_exited(it.handle())) {
        return Err(PasteError::TargetGone);
    }
    check_integrity(own, process.and_then(|it| integrity_of(it.handle())))
}

fn input(stroke: &KeyStroke) -> INPUT {
    let up = if stroke.down {
        KEYBD_EVENT_FLAGS::default()
    } else {
        KEYEVENTF_KEYUP
    };
    let extended = if stroke.extended {
        KEYEVENTF_EXTENDEDKEY
    } else {
        KEYBD_EVENT_FLAGS::default()
    };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(stroke.key),
                dwFlags: up | extended,
                ..Default::default()
            },
        },
    }
}

fn send(keys: &[KeyStroke]) -> Result<(), PlatformError> {
    let inputs: Vec<INPUT> = keys.iter().map(input).collect();
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() {
        Ok(())
    } else {
        Err(os_error("send_input")(Error::from_thread()))
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsPaste;

impl PasteInjector for WindowsPaste {
    fn is_available(&self) -> Result<bool, PasteError> {
        Ok(true)
    }

    fn paste(&self, target: &AppIdentity, _mode: PasteMode) -> Result<(), PasteError> {
        let pid = u32::try_from(target.pid).map_err(|_| PasteError::TargetGone)?;
        check_target(pid)?;
        let held: Vec<u16> = MODIFIERS
            .into_iter()
            .filter(|key| unsafe { GetAsyncKeyState(i32::from(*key)) } < 0)
            .collect();
        let keys = paste_keys(&held);
        check_front(front_pid(), pid)?;
        Ok(send(&keys)?)
    }
}
