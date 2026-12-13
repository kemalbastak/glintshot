use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use glintshot_core::errors::PlatformError;
use glintshot_core::system::{SessionState, SystemEventSink, SystemEvents};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetMessageW,
    GetWindowLongPtrW, KillTimer, MSG, PBT_APMRESUMEAUTOMATIC, PostMessageW, PostQuitMessage,
    RegisterClassW, SPI_SETWORKAREA, SetTimer, SetWindowLongPtrW, UnregisterClassW, WM_APP,
    WM_CLOSE, WM_DISPLAYCHANGE, WM_POWERBROADCAST, WM_SETTINGCHANGE, WM_TIMER,
    WM_WTSSESSION_CHANGE, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};
use windows::core::{Error, PCWSTR, w};

use super::win_messages::{
    CLOSE, DISPLAY_CHANGE, EventFeed, POWER_BROADCAST, ProcAction, RESUME_AUTOMATIC, RETRY_TIMER,
    RegistrationStep, SESSION_CHANGE, SESSION_LOCK, SESSION_UNLOCK, SET_WORK_AREA, SETTING_CHANGE,
    STOP, TIMER, after_registration, proc_action,
};
use crate::win_error::os_error;

const _: () = assert!(CLOSE == WM_CLOSE);
const _: () = assert!(SETTING_CHANGE == WM_SETTINGCHANGE);
const _: () = assert!(DISPLAY_CHANGE == WM_DISPLAYCHANGE);
const _: () = assert!(TIMER == WM_TIMER);
const _: () = assert!(POWER_BROADCAST == WM_POWERBROADCAST);
const _: () = assert!(SESSION_CHANGE == WM_WTSSESSION_CHANGE);
const _: () = assert!(STOP > WM_APP);
const _: () = assert!(RESUME_AUTOMATIC == PBT_APMRESUMEAUTOMATIC as usize);
const _: () = assert!(SESSION_LOCK == WTS_SESSION_LOCK as usize);
const _: () = assert!(SESSION_UNLOCK == WTS_SESSION_UNLOCK as usize);
const _: () = assert!(SET_WORK_AREA == SPI_SETWORKAREA.0 as usize);

const CLASS_NAME: PCWSTR = w!("GlintshotSystemEvents");
const THREAD_NAME: &str = "system-events";

struct Pump {
    feed: Arc<EventFeed>,
    failed_registrations: Cell<usize>,
    session_registered: Cell<bool>,
}

impl Pump {
    fn new(feed: Arc<EventFeed>) -> Self {
        Self {
            feed,
            failed_registrations: Cell::new(0),
            session_registered: Cell::new(false),
        }
    }

    fn handle(&self, window: HWND, msg: u32, wparam: usize) -> Option<LRESULT> {
        match proc_action(msg, wparam) {
            ProcAction::Forward => {
                self.feed.on_message(msg, wparam);
                return None;
            }
            ProcAction::Swallow => {}
            ProcAction::RegisterSession => {
                stop_retry_timer(window);
                self.register_session(window);
            }
            ProcAction::Stop => unsafe { PostQuitMessage(0) },
        }
        Some(LRESULT(0))
    }

    fn register_session(&self, window: HWND) {
        let outcome = unsafe { WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) };
        let failed_before = self.failed_registrations.get();
        match after_registration(failed_before, outcome.is_ok()) {
            RegistrationStep::Registered => self.session_registered.set(true),
            RegistrationStep::RetryIn(delay) => {
                self.failed_registrations.set(failed_before + 1);
                if unsafe { SetTimer(Some(window), RETRY_TIMER, delay, None) } == 0 {
                    report_unavailable(&Error::from_thread());
                }
            }
            RegistrationStep::Unavailable => {
                if let Err(error) = outcome {
                    report_unavailable(&error);
                }
            }
        }
    }
}

fn report_unavailable(error: &Error) {
    tracing::warn!(
        code = "session_events_unavailable",
        os_code = error.code().0
    );
}

fn stop_retry_timer(window: HWND) {
    if let Err(error) = unsafe { KillTimer(Some(window), RETRY_TIMER) } {
        tracing::debug!(code = "retry_timer_gone", os_code = error.code().0);
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let pump = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const Pump;
    if let Some(pump) = unsafe { pump.as_ref() } {
        match catch_unwind(AssertUnwindSafe(|| pump.handle(window, msg, wparam.0))) {
            Ok(Some(result)) => return result,
            Ok(None) => {}
            Err(_payload) => tracing::error!(code = "system_event_panicked", msg),
        }
    }
    unsafe { DefWindowProcW(window, msg, wparam, lparam) }
}

struct WindowClass(HINSTANCE);

impl WindowClass {
    fn register() -> Result<Self, PlatformError> {
        let instance = unsafe { GetModuleHandleW(None) }
            .map_err(os_error("module_handle"))?
            .into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        if unsafe { RegisterClassW(&class) } == 0 {
            return Err(os_error("register_window_class")(Error::from_thread()));
        }
        Ok(Self(instance))
    }
}

impl Drop for WindowClass {
    fn drop(&mut self) {
        if let Err(error) = unsafe { UnregisterClassW(CLASS_NAME, Some(self.0)) } {
            tracing::warn!(code = "window_class_left", os_code = error.code().0);
        }
    }
}

struct HiddenWindow<'a> {
    window: HWND,
    pump: &'a Pump,
    _class: &'a WindowClass,
}

impl<'a> HiddenWindow<'a> {
    fn create(class: &'a WindowClass, pump: &'a Pump) -> Result<Self, PlatformError> {
        let window = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                CLASS_NAME,
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(class.0),
                None,
            )
        }
        .map_err(os_error("create_event_window"))?;
        unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, std::ptr::from_ref(pump) as isize) };
        Ok(Self {
            window,
            pump,
            _class: class,
        })
    }
}

impl Drop for HiddenWindow<'_> {
    fn drop(&mut self) {
        unsafe { SetWindowLongPtrW(self.window, GWLP_USERDATA, 0) };
        if self.pump.session_registered.get()
            && let Err(error) = unsafe { WTSUnRegisterSessionNotification(self.window) }
        {
            tracing::warn!(code = "session_events_left", os_code = error.code().0);
        }
        if let Err(error) = unsafe { DestroyWindow(self.window) } {
            tracing::warn!(code = "event_window_left", os_code = error.code().0);
        }
    }
}

type Started = Result<isize, PlatformError>;

fn pump_messages(feed: Arc<EventFeed>, started: &Sender<Started>) -> Result<(), PlatformError> {
    let pump = Pump::new(feed);
    let class = WindowClass::register()?;
    let hidden = HiddenWindow::create(&class, &pump)?;
    pump.register_session(hidden.window);
    if started.send(Ok(hidden.window.0 as isize)).is_err() {
        return Ok(());
    }
    let mut message = MSG::default();
    loop {
        match unsafe { GetMessageW(&mut message, None, 0, 0) }.0 {
            0 => return Ok(()),
            -1 => return Err(os_error("read_message")(Error::from_thread())),
            _ => {
                unsafe { DispatchMessageW(&message) };
            }
        }
    }
}

fn run(feed: Arc<EventFeed>, started: &Sender<Started>) {
    if let Err(error) = pump_messages(feed, started) {
        tracing::warn!(code = "system_events_stopped", error = %error);
        if started.send(Err(error)).is_err() {
            tracing::debug!(code = "system_events_stopped_late");
        }
    }
}

#[derive(Default)]
pub struct WindowsSystemEvents {
    feed: Arc<EventFeed>,
    registered: AtomicBool,
    window: Mutex<Option<isize>>,
}

impl WindowsSystemEvents {
    pub fn new() -> Self {
        Self::default()
    }

    fn start(&self) -> Result<(), PlatformError> {
        let unavailable = PlatformError::Unavailable {
            operation: "system_events_thread",
        };
        let (started, outcome) = channel();
        let feed = Arc::clone(&self.feed);
        std::thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || run(feed, &started))
            .map_err(|_| unavailable)?;
        let window = outcome.recv().map_err(|_| unavailable)??;
        *self.window.lock().unwrap_or_else(PoisonError::into_inner) = Some(window);
        Ok(())
    }
}

impl SystemEvents for WindowsSystemEvents {
    fn session_state(&self) -> SessionState {
        self.feed.session()
    }

    fn subscribe(&self, sink: SystemEventSink) -> Result<(), PlatformError> {
        self.feed.add(sink)?;
        if self.registered.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        self.start()
            .inspect_err(|_| self.registered.store(false, Ordering::Release))
    }
}

impl Drop for WindowsSystemEvents {
    fn drop(&mut self) {
        let window = self
            .window
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(window) = window
            && let Err(error) =
                unsafe { PostMessageW(Some(HWND(window as _)), STOP, WPARAM(0), LPARAM(0)) }
        {
            tracing::warn!(code = "event_window_gone", os_code = error.code().0);
        }
    }
}
