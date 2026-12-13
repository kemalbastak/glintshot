use std::ffi::c_void;
use std::path::Path;
use std::sync::Arc;

use glintshot_core::drag_out::{DragError, DragPreview, DragSource};
use glintshot_core::errors::PlatformError;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{IBindCtx, IDataObject};
use windows::Win32::System::Ole::{
    DROPEFFECT_COPY, DROPEFFECT_NONE, IDropSource, OleInitialize, OleUninitialize,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::Shell::{
    BHID_DataObject, IShellItem, SHCreateItemFromParsingName, SHDoDragDrop,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
use windows::core::HSTRING;

use super::modal::{
    LEFT_BUTTON, ModalDrag, NO_EFFECT, RIGHT_BUTTON, is_down, post_drag, primary_button,
};
use super::sessions::{EndSink, NativeDrag, OnEnd, Sessions};
use crate::main_loop::perform_on_this_loop;
use crate::main_thread::{MainThreadRunner, on_main};
use crate::win_error::os_error;

const _: () = assert!(NO_EFFECT == DROPEFFECT_NONE.0);
const _: () = assert!(LEFT_BUTTON == VK_LBUTTON.0 as i32);
const _: () = assert!(RIGHT_BUTTON == VK_RBUTTON.0 as i32);

const UNTIL_ITS_END: u32 = 0;

pub type DragWindow = Arc<dyn Fn() -> Option<isize> + Send + Sync>;

pub struct ShellDragSource {
    runner: Arc<dyn MainThreadRunner>,
    window: DragWindow,
    sessions: Arc<Sessions>,
}

impl ShellDragSource {
    pub fn new(runner: Arc<dyn MainThreadRunner>, window: DragWindow) -> Self {
        Self {
            runner,
            window,
            sessions: Arc::default(),
        }
    }
}

impl DragSource for ShellDragSource {
    fn is_active(&self) -> bool {
        self.sessions.is_active(UNTIL_ITS_END)
    }

    fn begin(&self, file: &Path, preview: &DragPreview, on_end: OnEnd) -> Result<(), DragError> {
        let (sessions, window) = (Arc::clone(&self.sessions), Arc::clone(&self.window));
        let (file, preview) = (file.to_owned(), preview.clone());
        on_main(self.runner.as_ref(), "begin_drag", move || {
            sessions.begin(&ShellDrag { window }, &file, &preview, on_end)
        })
        .map_err(DragError::Platform)?
    }
}

fn is_primary_button_down() -> bool {
    let is_swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    is_down(unsafe { GetAsyncKeyState(primary_button(is_swapped)) })
}

struct ShellDrag {
    window: DragWindow,
}

impl NativeDrag for ShellDrag {
    fn button_ups(&self) -> u32 {
        UNTIL_ITS_END
    }

    fn is_pressed(&self) -> bool {
        is_primary_button_down()
    }

    fn begin(&self, file: &Path, _preview: &DragPreview, sink: EndSink) -> Result<(), DragError> {
        let window = (self.window)().ok_or(DragError::WindowMissing)?;
        let drag = FileDrag::prepare(window, file).map_err(DragError::Platform)?;
        post_drag(perform_on_this_loop, drag, sink)
    }
}

struct OleScope;

impl OleScope {
    fn enter() -> Result<Self, PlatformError> {
        unsafe { OleInitialize(None) }
            .map(|()| Self)
            .map_err(os_error("ole_initialize"))
    }
}

impl Drop for OleScope {
    fn drop(&mut self) {
        unsafe { OleUninitialize() };
    }
}

struct FileDrag {
    data: IDataObject,
    window: HWND,
    _ole: OleScope,
}

impl FileDrag {
    fn prepare(window: isize, file: &Path) -> Result<Self, PlatformError> {
        let ole = OleScope::enter()?;
        let path = HSTRING::from(file.as_os_str());
        let item: IShellItem = unsafe { SHCreateItemFromParsingName(&path, None::<&IBindCtx>) }
            .map_err(os_error("drag_shell_item"))?;
        let data = unsafe { item.BindToHandler(None::<&IBindCtx>, &BHID_DataObject) }
            .map_err(os_error("drag_data_object"))?;
        Ok(Self {
            data,
            window: HWND(window as *mut c_void),
            _ole: ole,
        })
    }
}

impl ModalDrag for FileDrag {
    fn is_pressed(&self) -> bool {
        is_primary_button_down()
    }

    fn run(self) -> Result<u32, PlatformError> {
        unsafe {
            SHDoDragDrop(
                Some(self.window),
                &self.data,
                None::<&IDropSource>,
                DROPEFFECT_COPY,
            )
        }
        .map(|effect| effect.0)
        .map_err(os_error("do_drag_drop"))
    }
}
