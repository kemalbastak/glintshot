use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use glintshot_core::fs_port::FsPort;
use glintshot_core::image_probe::{MAX_IMAGE_FILE_BYTES, probe_image};
use tauri::ipc::Response;
use tauri::{Manager, Runtime, WebviewWindow};

use super::{CommandResult, app_state, blocking, require_overlay, shell};
use crate::app_state::AppFlags;
use crate::error::{CommandError, ErrorCode};

struct ImageDialog(Arc<AppFlags>);

impl ImageDialog {
    fn open(flags: &Arc<AppFlags>) -> CommandResult<Self> {
        if flags.image_dialog_open.swap(true, Ordering::SeqCst) {
            return Err(CommandError::invalid_input());
        }
        Ok(Self(Arc::clone(flags)))
    }
}

impl Drop for ImageDialog {
    fn drop(&mut self) {
        self.0.image_dialog_open.store(false, Ordering::SeqCst);
    }
}

fn refused(error: &dyn std::fmt::Display) -> CommandError {
    tracing::warn!(code = "image_refused", error = %error);
    CommandError::new(ErrorCode::ImageInvalid)
}

fn read_image(fs: &dyn FsPort, path: &Path) -> CommandResult<Vec<u8>> {
    let bytes = fs
        .read(path, MAX_IMAGE_FILE_BYTES)
        .map_err(|error| refused(&error))?;
    probe_image(&bytes).map_err(|error| refused(&error))?;
    Ok(bytes)
}

#[tauri::command]
pub async fn insert_image_pick<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<Response> {
    require_overlay(&window)?;
    let app = window.app_handle();
    let state = app_state(app)?;
    let inactive = || CommandError::new(ErrorCode::CaptureInactive);
    let capture = state.driver.active_capture().ok_or_else(inactive)?;
    let dialog = ImageDialog::open(&state.flags)?;
    let shell = shell(app)?;
    let driver = Arc::clone(&state.driver);
    let fs = Arc::clone(&state.platform.fs);
    let owner = window.label().to_owned();
    blocking("insert_image_pick", move || {
        let still = Arc::clone(&driver);
        let wanted = move || still.active_capture() == Some(capture);
        let chosen = shell.pick_image(&owner, Box::new(wanted));
        drop(dialog);
        let chosen = chosen?;
        if driver.active_capture() != Some(capture) {
            return Err(inactive());
        }
        let path = chosen.ok_or_else(|| CommandError::new(ErrorCode::DialogCancelled))?;
        read_image(fs.as_ref(), &path).map(Response::new)
    })
    .await?
}
