use std::ptr::copy_nonoverlapping;
use std::thread;
use std::time::Duration;

use glintshot_core::clipboard::{
    ChangeToken, ClipboardBackend, ClipboardError, ClipboardFormat, ClipboardWrite,
};
use glintshot_core::errors::PlatformError;
use glintshot_core::spans::SPAN_CLIPBOARD_WRITE;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{BI_BITFIELDS, BITMAPV5HEADER, LCS_GM_IMAGES};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIBV5, CF_UNICODETEXT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::{Error, PCWSTR, w};

use super::dib::{BITFIELDS, HEADER_BYTES, IMAGES_INTENT};
use super::win_write::{
    ClipboardApi, DIB_V5_FORMAT, UNICODE_TEXT_FORMAT, change_token, clipboard_items, write_items,
};
use crate::win_error::os_error;

const _: () = assert!(HEADER_BYTES == size_of::<BITMAPV5HEADER>());
const _: () = assert!(BITFIELDS == BI_BITFIELDS.0);
const _: () = assert!(IMAGES_INTENT == LCS_GM_IMAGES as u32);
const _: () = assert!(DIB_V5_FORMAT == CF_DIBV5.0 as u32);
const _: () = assert!(UNICODE_TEXT_FORMAT == CF_UNICODETEXT.0 as u32);

const PNG_FORMAT_NAME: PCWSTR = w!("PNG");
const PREDEFINED_CLASS: PCWSTR = w!("STATIC");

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

fn png_format() -> Result<u32, PlatformError> {
    match unsafe { RegisterClipboardFormatW(PNG_FORMAT_NAME) } {
        0 => Err(os_error("register_clipboard_format")(Error::from_thread())),
        format => Ok(format),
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
    match unsafe { GlobalUnlock(memory) } {
        Err(error) if error.code().is_err() => Err(os_error("global_unlock")(error)),
        _ => Ok(()),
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

    fn open(&self) -> Result<(), ClipboardError> {
        unsafe { OpenClipboard(Some(self.0)) }.map_err(|error| {
            tracing::debug!(code = "clipboard_open_refused", os_code = error.code().0);
            ClipboardError::Busy
        })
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

    fn close(&self) {
        if let Err(error) = unsafe { CloseClipboard() } {
            tracing::warn!(code = "clipboard_left_open", os_code = error.code().0);
        }
    }
}

impl ClipboardBackend for WindowsClipboard {
    fn change_token(&self) -> Result<ChangeToken, ClipboardError> {
        change_token(unsafe { GetClipboardSequenceNumber() })
    }

    fn available_formats(&self) -> Result<Vec<ClipboardFormat>, ClipboardError> {
        Err(ClipboardError::NotImplemented {
            operation: "available_formats",
            milestone: "v0.4",
        })
    }

    fn read(
        &self,
        _format: &ClipboardFormat,
        _max_len: usize,
    ) -> Result<Option<Vec<u8>>, ClipboardError> {
        Err(ClipboardError::NotImplemented {
            operation: "clipboard_read",
            milestone: "v0.4",
        })
    }

    fn write(&self, data: &ClipboardWrite<'_>) -> Result<ChangeToken, ClipboardError> {
        let span = tracing::info_span!(SPAN_CLIPBOARD_WRITE, entries = data.entries.len());
        let _entered = span.enter();
        let items = clipboard_items(data, png_format()?)?;
        let owner = OwnerWindow::create()?;
        write_items(
            &owner,
            &|delay_ms| thread::sleep(Duration::from_millis(delay_ms)),
            items,
        )
    }
}
