use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use glintshot_core::fs_port::FsPort;
use glintshot_core::image_probe::{MAX_IMAGE_FILE_BYTES, probe_image};
use tauri::ipc::Response;
use tauri::{Manager, Runtime, WebviewWindow};

use super::{CommandResult, WindowKind, app_state, blocking, caller, shell};
use crate::app_state::AppFlags;
use crate::error::{CommandError, ErrorCode};

type Wanted = Arc<dyn Fn() -> bool + Send + Sync>;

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
    let kind = caller(&window)?;
    let app = window.app_handle();
    let state = app_state(app)?;
    let (wanted, gone): (Wanted, ErrorCode) = match kind {
        WindowKind::Overlay(_) => {
            let driver = Arc::clone(&state.driver);
            let capture = driver
                .active_capture()
                .ok_or_else(|| CommandError::new(ErrorCode::CaptureInactive))?;
            (
                Arc::new(move || driver.active_capture() == Some(capture)),
                ErrorCode::CaptureInactive,
            )
        }
        WindowKind::Editor(id) => {
            let editors = Arc::clone(&state.editors);
            if editors.get(id).is_none() {
                return Err(CommandError::not_found());
            }
            (
                Arc::new(move || editors.get(id).is_some()),
                ErrorCode::NotFound,
            )
        }
        _ => return Err(CommandError::invalid_input()),
    };
    let dialog = ImageDialog::open(&state.flags)?;
    let shell = shell(app)?;
    let fs = Arc::clone(&state.platform.fs);
    let owner = window.label().to_owned();
    blocking("insert_image_pick", move || {
        let still = Arc::clone(&wanted);
        let chosen = shell.pick_image(&owner, Box::new(move || still()));
        drop(dialog);
        let chosen = chosen?;
        if !wanted() {
            return Err(CommandError::new(gone));
        }
        let path = chosen.ok_or_else(|| CommandError::new(ErrorCode::DialogCancelled))?;
        read_image(fs.as_ref(), &path).map(Response::new)
    })
    .await?
}
