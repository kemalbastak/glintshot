use std::mem::offset_of;
use std::ptr::copy_nonoverlapping;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Duration;

use glintshot_core::clipboard::{
    ChangeToken, ClipSample, ClipSubscription, ClipTick, ClipboardBackend, ClipboardError,
    ClipboardEvents, ClipboardFormat, ClipboardRead, ClipboardWrite,
};
use glintshot_core::errors::PlatformError;
use glintshot_core::spans::SPAN_CLIPBOARD_WRITE;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{BI_BITFIELDS, BITMAPV5HEADER, LCS_GM_IMAGES};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, EnumClipboardFormats,
    GetClipboardData, GetClipboardFormatNameW, GetClipboardOwner, GetClipboardSequenceNumber,
    OpenClipboard, RegisterClipboardFormatW, RemoveClipboardFormatListener, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_TIFF, CF_UNICODETEXT};
use windows::Win32::UI::Shell::DROPFILES;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetForegroundWindow, GetMessageW,
    HWND_MESSAGE, MSG, PostMessageW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLIPBOARDUPDATE,
};
use windows::core::{Error, HSTRING, PCWSTR, w};

use super::dib::{BITFIELDS, HEADER_BYTES, IMAGES_INTENT};
use super::win_read::{
    ClipboardSource, DIB_FORMAT, TIFF_FORMAT, list_formats, read_format, sample_apps,
};
use super::win_write::{
    ClipboardApi, ClipboardGate, DIB_V5_FORMAT, EXCLUSION_NAMES, FILE_DROP_FORMAT,
    FILE_DROP_HEADER_BYTES, FILE_DROP_WIDE_AT, HTML_NAME, PNG_NAME, RTF_NAME, RegisteredFormats,
    UNICODE_TEXT_FORMAT, change_token, clipboard_items, write_items,
};
use super::{log_read, run_tick};
use crate::app_info::window_app;
use crate::win_error::os_error;

const _: () = assert!(HEADER_BYTES == size_of::<BITMAPV5HEADER>());
const _: () = assert!(BITFIELDS == BI_BITFIELDS.0);
const _: () = assert!(IMAGES_INTENT == LCS_GM_IMAGES as u32);
const _: () = assert!(DIB_V5_FORMAT == CF_DIBV5.0 as u32);
const _: () = assert!(UNICODE_TEXT_FORMAT == CF_UNICODETEXT.0 as u32);
const _: () = assert!(DIB_FORMAT == CF_DIB.0 as u32);
const _: () = assert!(TIFF_FORMAT == CF_TIFF.0 as u32);
const _: () = assert!(FILE_DROP_FORMAT == CF_HDROP.0 as u32);
const _: () = assert!(FILE_DROP_HEADER_BYTES == size_of::<DROPFILES>());
const _: () = assert!(FILE_DROP_WIDE_AT == offset_of!(DROPFILES, fWide));

const PREDEFINED_CLASS: PCWSTR = w!("STATIC");
const MAX_FORMAT_NAME_UNITS: usize = 256;
const LISTENER_THREAD: &str = "clip-listener";
const STOP_LISTENING: u32 = WM_APP + 1;

#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsClipboard;

struct OwnerWindow(HWND);

impl OwnerWindow {
    fn create() -> Result<Self, PlatformError> {
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                PREDEFINED_CLASS,
                PCWSTR::null(),
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .map(Self)
        .map_err(os_error("clipboard_owner_window"))
    }
}

impl Drop for OwnerWindow {
    fn drop(&mut self) {
        if let Err(error) = unsafe { DestroyWindow(self.0) } {
            tracing::warn!(code = "clipboard_owner_left", os_code = error.code().0);
        }
    }
}

fn register(name: &str) -> Result<u32, PlatformError> {
    match unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) } {
        0 => Err(os_error("register_clipboard_format")(Error::from_thread())),
        format => Ok(format),
    }
}

fn registered_formats() -> Result<RegisteredFormats, PlatformError> {
    let [monitor, history, viewer] = EXCLUSION_NAMES;
    Ok(RegisteredFormats {
        png: register(PNG_NAME)?,
        html: register(HTML_NAME)?,
        rtf: register(RTF_NAME)?,
        exclusions: [register(monitor)?, register(history)?, register(viewer)?],
    })
}

fn open_for(owner: Option<HWND>) -> Result<(), ClipboardError> {
    unsafe { OpenClipboard(owner) }.map_err(|error| {
        tracing::debug!(code = "clipboard_open_refused", os_code = error.code().0);
        ClipboardError::Busy
    })
}

fn close_opened() {
    if let Err(error) = unsafe { CloseClipboard() } {
        tracing::warn!(code = "clipboard_left_open", os_code = error.code().0);
    }
}

fn unlock(memory: HGLOBAL) -> Result<(), PlatformError> {
    match unsafe { GlobalUnlock(memory) } {
        Err(error) if error.code().is_err() => Err(os_error("global_unlock")(error)),
        _ => Ok(()),
    }
}

fn free_memory(memory: HGLOBAL) {
    let still_allocated = unsafe { GlobalFree(Some(memory)) };
    if still_allocated.is_ok() {
        tracing::warn!(code = "clipboard_memory_left");
    }
}

fn fill(memory: HGLOBAL, bytes: &[u8]) -> Result<(), PlatformError> {
    let target = unsafe { GlobalLock(memory) };
    if target.is_null() {
        return Err(os_error("global_lock")(Error::from_thread()));
    }
    unsafe { copy_nonoverlapping(bytes.as_ptr(), target.cast(), bytes.len()) };
    unlock(memory)
}

impl ClipboardGate for OwnerWindow {
    fn open(&self) -> Result<(), ClipboardError> {
        open_for(Some(self.0))
    }

    fn close(&self) {
        close_opened();
    }
}

impl ClipboardApi for OwnerWindow {
    type Block = HGLOBAL;

    fn allocate(&self, bytes: &[u8]) -> Result<HGLOBAL, PlatformError> {
        let memory =
            unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }.map_err(os_error("global_alloc"))?;
        if let Err(error) = fill(memory, bytes) {
            free_memory(memory);
            return Err(error);
        }
        Ok(memory)
    }

    fn free(&self, block: HGLOBAL) {
        free_memory(block);
    }

    fn empty(&self) -> Result<(), PlatformError> {
        unsafe { EmptyClipboard() }.map_err(os_error("empty_clipboard"))
    }

    fn set(&self, format: u32, block: HGLOBAL) -> Result<(), PlatformError> {
        unsafe { SetClipboardData(format, Some(HANDLE(block.0))) }
            .map(|_| ())
            .map_err(os_error("set_clipboard_data"))
    }

    fn change_count(&self) -> u32 {
        unsafe { GetClipboardSequenceNumber() }
    }
}

struct SystemClipboard;

impl ClipboardGate for SystemClipboard {
    fn open(&self) -> Result<(), ClipboardError> {
        open_for(None)
    }

    fn close(&self) {
        close_opened();
    }
}

struct LockedMemory {
    memory: HGLOBAL,
    start: *const u8,
}

impl LockedMemory {
    fn lock(memory: HGLOBAL) -> Result<Self, PlatformError> {
        let start = unsafe { GlobalLock(memory) }.cast_const().cast::<u8>();
        if start.is_null() {
            return Err(os_error("global_lock")(Error::from_thread()));
        }
        Ok(Self { memory, start })
    }

    fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.start, GlobalSize(self.memory)) }
    }
}

impl Drop for LockedMemory {
    fn drop(&mut self) {
        if let Err(error) = unlock(self.memory) {
            tracing::warn!(code = "clipboard_memory_locked", error = %error);
        }
    }
}

impl ClipboardSource for SystemClipboard {
    fn formats(&self) -> Result<Vec<u32>, PlatformError> {
        let mut formats = Vec::new();
        let mut last = 0;
        loop {
            last = unsafe { EnumClipboardFormats(last) };
            if last == 0 {
                break;
            }
            formats.push(last);
        }
        let ended = Error::from_thread();
        if ended.code().is_err() {
            return Err(os_error("enum_clipboard_formats")(ended));
        }
        Ok(formats)
    }

    fn name(&self, format: u32) -> Option<String> {
        let mut name = [0_u16; MAX_FORMAT_NAME_UNITS];
        let length = unsafe { GetClipboardFormatNameW(format, &mut name) };
        let length = usize::try_from(length).ok().filter(|length| *length > 0)?;
        Some(String::from_utf16_lossy(name.get(..length)?))
    }

    fn with_data(&self, format: u32, take: &mut dyn FnMut(&[u8])) -> Result<(), PlatformError> {
        let handle = unsafe { GetClipboardData(format) }.map_err(os_error("get_clipboard_data"))?;
        let locked = LockedMemory::lock(HGLOBAL(handle.0))?;
        take(locked.bytes());
        Ok(())
    }
}

fn wait(delay_ms: u64) {
    thread::sleep(Duration::from_millis(delay_ms));
}

impl ClipboardBackend for WindowsClipboard {
    fn change_token(&self) -> Result<ChangeToken, ClipboardError> {
        change_token(unsafe { GetClipboardSequenceNumber() })
    }

    fn available_formats(&self) -> Result<Vec<ClipboardFormat>, ClipboardError> {
        list_formats(&SystemClipboard, &wait)
    }

    fn read(
        &self,
        format: &ClipboardFormat,
        max_len: usize,
    ) -> Result<Option<ClipboardRead>, ClipboardError> {
        let outcome = read_format(&SystemClipboard, &wait, format, max_len);
        log_read(format, &outcome);
        outcome
    }

    fn write(&self, data: &ClipboardWrite<'_>) -> Result<ChangeToken, ClipboardError> {
        let span = tracing::info_span!(SPAN_CLIPBOARD_WRITE, entries = data.entries.len());
        let _entered = span.enter();
        let items = clipboard_items(data, &registered_formats()?)?;
        let owner = OwnerWindow::create()?;
        write_items(&owner, &wait, items)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsClipboardEvents;

struct FormatListener(OwnerWindow);

impl FormatListener {
    fn add() -> Result<Self, PlatformError> {
        let window = OwnerWindow::create()?;
        unsafe { AddClipboardFormatListener(window.0) }
            .map_err(os_error("add_clipboard_listener"))?;
        Ok(Self(window))
    }
}

impl Drop for FormatListener {
    fn drop(&mut self) {
        if let Err(error) = unsafe { RemoveClipboardFormatListener(self.0.0) } {
            tracing::warn!(code = "clipboard_listener_left", os_code = error.code().0);
        }
    }
}

type Started = Result<isize, PlatformError>;

fn listen(
    tick: &ClipTick,
    stopped: &AtomicBool,
    started: &Sender<Started>,
) -> Result<(), PlatformError> {
    let listener = FormatListener::add()?;
    if started.send(Ok(listener.0.0.0 as isize)).is_err() {
        return Ok(());
    }
    let mut message = MSG::default();
    loop {
        match unsafe { GetMessageW(&mut message, None, 0, 0) }.0 {
            0 => return Ok(()),
            -1 => return Err(os_error("read_message")(Error::from_thread())),
            _ => {}
        }
        if stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        if message.message == WM_CLIPBOARDUPDATE {
            run_tick(tick);
        } else {
            unsafe { DispatchMessageW(&message) };
        }
    }
}

struct ListenerGuard {
    window: isize,
    stopped: Arc<AtomicBool>,
}

impl Drop for ListenerGuard {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        let window = HWND(self.window as _);
        let posted = unsafe { PostMessageW(Some(window), STOP_LISTENING, WPARAM(0), LPARAM(0)) };
        if let Err(error) = posted {
            tracing::warn!(code = "clipboard_listener_gone", os_code = error.code().0);
        }
    }
}

impl ClipboardEvents for WindowsClipboardEvents {
    fn subscribe(&self, tick: ClipTick) -> Result<ClipSubscription, PlatformError> {
        let unavailable = PlatformError::Unavailable {
            operation: "clip_listener_thread",
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let thread_stopped = Arc::clone(&stopped);
        let (started, outcome) = channel();
        thread::Builder::new()
            .name(LISTENER_THREAD.to_owned())
            .spawn(move || {
                if let Err(error) = listen(&tick, &thread_stopped, &started) {
                    tracing::warn!(code = "clipboard_listener_stopped", error = %error);
                    if started.send(Err(error)).is_err() {
                        tracing::debug!(code = "clipboard_listener_stopped_late");
                    }
                }
            })
            .map_err(|_| unavailable)?;
        let window = outcome.recv().map_err(|_| unavailable)??;
        Ok(ClipSubscription {
            max_gap_ms: None,
            guard: Box::new(ListenerGuard { window, stopped }),
        })
    }

    fn sample(&self) -> Result<ClipSample, PlatformError> {
        let token = change_token(unsafe { GetClipboardSequenceNumber() }).map_err(|_| {
            PlatformError::Unavailable {
                operation: "clipboard_sample",
            }
        })?;
        let foreground = window_app(unsafe { GetForegroundWindow() });
        let owner = unsafe { GetClipboardOwner() }.ok().and_then(window_app);
        Ok(ClipSample {
            token,
            apps: sample_apps(foreground, owner),
        })
    }
}
