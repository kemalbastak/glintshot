use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use glintshot_core::drag_out::DragSource;
use glintshot_core::errors::PlatformError;
use glintshot_core::geometry::{LogicalRect, MonitorInfo};
use glintshot_core::ui_port::UiError;
use glintshot_platform::QueuedRunner;
use glintshot_platform::drag::ShellDragSource;
use glintshot_platform::main_loop::perform_on_this_loop;
use glintshot_platform::main_thread::MainJob;
use glintshot_platform::window_native::win_policy::{
    EX_APP_WINDOW, EX_NO_ACTIVATE, EX_TOOL_WINDOW, FRAME_CHANGED, NO_ACTIVATE, NO_MOVE, NO_SIZE,
    NO_Z_ORDER, PLACE, RESTYLE, SHOW_ON_TOP, SHOW_WINDOW, WinWindowKind, WindowPx, ex_style,
    focus_after_menu, is_cloaked, settle, skips_transitions,
};
use tauri::menu::Menu;
use tauri::{App, AppHandle, Manager, RunEvent, Runtime, WebviewWindow};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAK, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST,
    IsWindowVisible, SET_WINDOW_POS_FLAGS, SW_HIDE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetForegroundWindow, SetWindowDisplayAffinity,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WDA_EXCLUDEFROMCAPTURE, WS_EX_APPWINDOW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, Error};

use super::menu_slot::schedule_menu;
use super::thread_name::is_main_thread;
use crate::window_manager::{QUICK_CARD_LABEL, tauri_failed};

const _: () = assert!(EX_TOOL_WINDOW == WS_EX_TOOLWINDOW.0);
const _: () = assert!(EX_APP_WINDOW == WS_EX_APPWINDOW.0);
const _: () = assert!(EX_NO_ACTIVATE == WS_EX_NOACTIVATE.0);
const _: () = assert!(NO_SIZE == SWP_NOSIZE.0);
const _: () = assert!(NO_MOVE == SWP_NOMOVE.0);
const _: () = assert!(NO_Z_ORDER == SWP_NOZORDER.0);
const _: () = assert!(NO_ACTIVATE == SWP_NOACTIVATE.0);
const _: () = assert!(FRAME_CHANGED == SWP_FRAMECHANGED.0);
const _: () = assert!(SHOW_WINDOW == SWP_SHOWWINDOW.0);

pub fn set_accessory<R: Runtime>(_app: &mut App<R>) {}

pub fn set_dock_visible<R: Runtime>(_app: &AppHandle<R>, _on: bool) {}

pub fn reopened(_event: &RunEvent) -> Option<bool> {
    None
}

fn post_outside_events<R: Runtime>(
    app: &AppHandle<R>,
    operation: &'static str,
    job: MainJob,
) -> Result<(), PlatformError> {
    app.run_on_main_thread(move || {
        if let Err(error) = perform_on_this_loop(job) {
            tracing::warn!(code = "loop_job_not_posted", operation, error = %error);
        }
    })
    .map_err(|_| PlatformError::Unavailable { operation })
}

pub fn drag_source<R: Runtime>(app: &AppHandle<R>) -> Arc<dyn DragSource> {
    let poster = app.clone();
    let runner = QueuedRunner::new(
        Arc::new(move |job| post_outside_events(&poster, "begin_drag", job)),
        Arc::new(is_main_thread),
    );
    let app = app.clone();
    let card = move || {
        let window = app.get_webview_window(QUICK_CARD_LABEL)?;
        native(&window).ok().map(|handle| handle.0 as isize)
    };
    Arc::new(ShellDragSource::new(Arc::new(runner), Arc::new(card)))
}

pub fn activate_app<R: Runtime>(_app: &AppHandle<R>) -> Result<(), UiError> {
    Ok(())
}

pub fn end_sheet<R: Runtime>(_w: &WebviewWindow<R>) -> Result<(), UiError> {
    Ok(())
}

pub fn install_should_terminate<R: Runtime>(_app: &AppHandle<R>) -> Result<(), UiError> {
    Ok(())
}

fn native<R: Runtime>(w: &WebviewWindow<R>) -> Result<HWND, UiError> {
    w.hwnd().map_err(tauri_failed("hwnd"))
}

fn report(operation: &'static str, error: &Error) {
    tracing::warn!(
        code = "native_window_failed",
        operation,
        os_code = error.code().0
    );
}

fn native_failed(operation: &'static str) -> impl FnOnce(Error) -> UiError {
    move |error| {
        report(operation, &error);
        UiError::Tauri { operation }
    }
}

fn set_dwm_flag(
    window: HWND,
    attribute: DWMWINDOWATTRIBUTE,
    on: bool,
) -> windows::core::Result<()> {
    let value = BOOL::from(on);
    unsafe {
        DwmSetWindowAttribute(
            window,
            attribute,
            std::ptr::from_ref(&value).cast::<c_void>(),
            size_of::<BOOL>() as u32,
        )
    }
}

fn exclude_from_capture(window: HWND) {
    if let Err(error) = unsafe { SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE) } {
        report("exclude_from_capture", &error);
    }
}

fn apply_policy<R: Runtime>(w: &WebviewWindow<R>, kind: WinWindowKind) -> Result<(), UiError> {
    let window = native(w)?;
    let current = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
    unsafe { SetWindowLongPtrW(window, GWL_EXSTYLE, ex_style(kind, current) as isize) };
    unsafe { SetWindowPos(window, None, 0, 0, 0, 0, SET_WINDOW_POS_FLAGS(RESTYLE)) }
        .map_err(native_failed("window_style"))?;
    if skips_transitions(kind)
        && let Err(error) = set_dwm_flag(window, DWMWA_TRANSITIONS_FORCEDISABLED, true)
    {
        report("disable_transitions", &error);
    }
    exclude_from_capture(window);
    Ok(())
}

pub fn apply_overlay_policy<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    apply_policy(w, WinWindowKind::Overlay)
}

pub fn apply_card_policy<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    apply_policy(w, WinWindowKind::QuickCard)
}

pub fn apply_pin_policy<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    apply_policy(w, WinWindowKind::Pin)
}

pub fn apply_shelf_policy<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    apply_policy(w, WinWindowKind::Shelf)
}

pub fn set_alpha<R: Runtime>(w: &WebviewWindow<R>, a: f64) -> Result<(), UiError> {
    let window = native(w)?;
    if !is_cloaked(a) {
        return set_dwm_flag(window, DWMWA_CLOAK, false).map_err(native_failed("uncloak"));
    }
    if let Err(error) = set_dwm_flag(window, DWMWA_CLOAK, true) {
        report("cloak", &error);
    }
    Ok(())
}

pub fn dismiss_overlay<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    set_alpha(w, 0.0)
}

pub fn order_front_regardless<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    let window = native(w)?;
    let flags = SET_WINDOW_POS_FLAGS(SHOW_ON_TOP);
    unsafe { SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) }
        .map_err(native_failed("show"))?;
    exclude_from_capture(window);
    Ok(())
}

pub fn hide_window<R: Runtime>(
    w: &WebviewWindow<R>,
    operation: &'static str,
) -> Result<(), UiError> {
    let window = native(w)?;
    let was_visible = unsafe { ShowWindow(window, SW_HIDE) }.as_bool();
    if was_visible && unsafe { IsWindowVisible(window) }.as_bool() {
        tracing::warn!(code = "window_still_visible", operation);
        return Err(UiError::Tauri { operation });
    }
    Ok(())
}

pub fn focus_window<R: Runtime>(
    w: &WebviewWindow<R>,
    operation: &'static str,
) -> Result<(), UiError> {
    let window = native(w)?;
    if !unsafe { SetForegroundWindow(window) }.as_bool() {
        tracing::warn!(code = "foreground_refused", operation);
    }
    Ok(())
}

pub fn keep_out_of_captures<R: Runtime>(w: &WebviewWindow<R>) {
    if let Ok(window) = native(w) {
        exclude_from_capture(window);
    }
}

fn place(window: HWND, frame: WindowPx) -> windows::core::Result<WindowPx> {
    let mut found = RECT::default();
    unsafe {
        SetWindowPos(
            window,
            None,
            frame.x,
            frame.y,
            frame.width,
            frame.height,
            SET_WINDOW_POS_FLAGS(PLACE),
        )?;
        GetWindowRect(window, &mut found)?;
    }
    Ok(WindowPx::from_edges(
        found.left,
        found.top,
        found.right,
        found.bottom,
    ))
}

pub fn set_frame_exact<R: Runtime>(
    w: &WebviewWindow<R>,
    r: LogicalRect,
    m: &MonitorInfo,
) -> Result<(), UiError> {
    let window = native(w)?;
    let wanted = WindowPx::new(r, m);
    let settled =
        settle(wanted, || place(window, wanted)).map_err(native_failed("set_frame_exact"))?;
    if !settled {
        tracing::debug!(code = "window_frame_differs", monitor = m.id.0);
    }
    Ok(())
}

static MENU_OPEN: AtomicBool = AtomicBool::new(false);

fn track_menu<R: Runtime>(w: &WebviewWindow<R>, menu: &Menu<R>) -> Result<(), UiError> {
    let owner = native(w)?;
    let before = unsafe { GetForegroundWindow() };
    w.popup_menu(menu).map_err(tauri_failed("popup_menu"))?;
    let now = unsafe { GetForegroundWindow() };
    if let Some(previous) = focus_after_menu(owner.0 as isize, before.0 as isize, now.0 as isize)
        && !unsafe { SetForegroundWindow(HWND(previous as *mut c_void)) }.as_bool()
    {
        tracing::debug!(code = "foreground_refused", operation = "popup_menu");
    }
    Ok(())
}

pub fn popup_menu<R: Runtime>(w: &WebviewWindow<R>, menu: Menu<R>) -> Result<(), UiError> {
    let failed = |error: PlatformError| {
        tracing::warn!(code = "popup_menu_failed", error = %error);
        UiError::Tauri {
            operation: "popup_menu",
        }
    };
    let window = w.clone();
    let schedule = |job| post_outside_events(w.app_handle(), "popup_menu", job);
    schedule_menu(&MENU_OPEN, schedule, move || {
        if let Err(error) = track_menu(&window, &menu) {
            tracing::warn!(code = "popup_menu_failed", error = %error);
        }
    })
    .map_err(failed)
}
