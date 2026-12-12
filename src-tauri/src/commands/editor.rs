use std::sync::Arc;

use glintshot_core::editor::{
    EditorExportAction, EditorExportMeta, EditorRegistry, parse_editor_export,
    validate_editor_export,
};
use glintshot_core::fs_port::FsPort;
use glintshot_core::post_capture::{PostCaptureError, PostCaptureService};
use glintshot_core::save::{SaveError, SaveTarget, chosen_path};
use glintshot_core::shots::EditorId;
use glintshot_core::spans::{record_editor_open, record_export};
use glintshot_platform::current_platform;
use tauri::ipc::{InvokeBody, Request};
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

use super::overlay::{EXPORT_MS_HEADER, META_HEADER, parse_export_ms};
use super::{Arg, CommandResult, app_state, blocking, require_editor};
use crate::dialogs::{self, Dialogs};
use crate::dto::{EditorExportView, EditorView, ToolDefaultsView, platform_name};
use crate::editor_windows::{self, editor_label};
use crate::error::{CommandError, ErrorCode};

#[tauri::command]
pub async fn editor_open<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<EditorView> {
    let id = require_editor(&window)?;
    let state = app_state(window.app_handle())?;
    let known = state.editors.get(id).ok_or_else(CommandError::not_found)?;
    if state.shots.get(known.shot).is_none() {
        return Err(CommandError::not_found());
    }
    let entry = state
        .editors
        .page_opened(id)
        .ok_or_else(CommandError::not_found)?;
    let now = state.platform.clock.monotonic_ms();
    state
        .editor_pages
        .page(id, now)
        .opened
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let last_tool = state.app_state.snapshot().last_tool;
    Ok(EditorView {
        editor_id: entry.id.0,
        shot_id: entry.shot.0,
        width: entry.size.width,
        height: entry.size.height,
        scale: entry.scale,
        title: entry.title,
        tools: ToolDefaultsView::new(&state.settings.get(), last_tool.as_ref()),
        platform: platform_name(current_platform()),
    })
}

#[tauri::command]
pub async fn editor_painted<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<()> {
    let id = require_editor(&window)?;
    let state = app_state(window.app_handle())?;
    if state.editors.get(id).is_none() {
        return Err(CommandError::not_found());
    }
    let now = state.platform.clock.monotonic_ms();
    let created = state.editor_pages.page(id, now).created_ms;
    let post = Arc::clone(&state.post);
    let painted = blocking("editor_painted", move || post.editor_painted(id)).await?;
    if !painted {
        return Err(CommandError::not_found());
    }
    record_editor_open(now.saturating_sub(created));
    Ok(())
}

#[tauri::command]
pub async fn editor_dirty<R: Runtime>(
    window: WebviewWindow<R>,
    revision: Arg<u64>,
    dirty: Arg<bool>,
) -> CommandResult<()> {
    let id = require_editor(&window)?;
    let revision = revision.get()?;
    let dirty = dirty.get()?;
    let state = app_state(window.app_handle())?;
    if state.editors.get(id).is_none() {
        return Err(CommandError::not_found());
    }
    let now = state.platform.clock.monotonic_ms();
    let page = state.editor_pages.page(id, now);
    let _report = page.reports.lock().await;
    if state.editors.set_dirty(id, revision, dirty) || state.editors.get(id).is_some() {
        Ok(())
    } else {
        Err(CommandError::not_found())
    }
}

#[tauri::command]
pub async fn editor_close<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<()> {
    let id = require_editor(&window)?;
    let app = window.app_handle().clone();
    let state = app_state(&app)?;
    if state.editors.get(id).is_none() {
        return Err(CommandError::not_found());
    }
    let now = state.platform.clock.monotonic_ms();
    state.editor_pages.page(id, now).reports_settled().await;
    let closing = app.clone();
    blocking("editor_close", move || editor_windows::close(&closing, id)).await?
}

fn header<'a>(request: &'a Request<'_>, name: &str) -> Option<&'a str> {
    request
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
}

struct ExportJob<R: Runtime> {
    app: AppHandle<R>,
    post: Arc<PostCaptureService>,
    editors: Arc<EditorRegistry>,
    fs: Arc<dyn FsPort>,
    dialogs: Option<Arc<dyn Dialogs>>,
    id: EditorId,
    meta: EditorExportMeta,
    rgba: Vec<u8>,
}

fn save_error(error: PostCaptureError) -> CommandError {
    CommandError::from(error)
}

impl<R: Runtime> ExportJob<R> {
    fn run(self) -> CommandResult<EditorExportView> {
        let gone = CommandError::not_found;
        let entry = self.editors.get(self.id).ok_or_else(gone)?;
        let target = match self.meta.action {
            EditorExportAction::Copy => None,
            EditorExportAction::Save => Some(
                entry
                    .saved
                    .clone()
                    .map_or(SaveTarget::Configured, SaveTarget::Original),
            ),
            EditorExportAction::SaveAs => {
                let dialogs = self
                    .dialogs
                    .as_ref()
                    .ok_or_else(|| CommandError::internal("dialogs_missing", &"not managed"))?;
                let path = dialogs
                    .save_as(&editor_label(self.id), &entry.title)
                    .ok_or_else(|| CommandError::new(ErrorCode::DialogCancelled))?;
                chosen_path(&path, self.fs.as_ref()).map_err(|error| match error {
                    SaveError::TargetInvalid => CommandError::new(ErrorCode::SaveTargetInvalid),
                    other => save_error(PostCaptureError::Save(other)),
                })?;
                if self.editors.get(self.id).is_none() {
                    return Err(gone());
                }
                Some(SaveTarget::Chosen(path))
            }
        };
        let shot = self
            .post
            .export_shot(&entry, &self.meta, self.rgba)
            .map_err(save_error)?;
        let Some(target) = target else {
            self.post.copy_shot(&shot).map_err(save_error)?;
            return Ok(EditorExportView::Copied);
        };
        let saved = self.post.save_export(&shot, target).map_err(save_error)?;
        editor_windows::retitle(&self.app, self.id);
        Ok(saved.into())
    }
}

#[tauri::command]
pub async fn editor_export<R: Runtime>(
    window: WebviewWindow<R>,
    request: Request<'_>,
) -> CommandResult<EditorExportView> {
    let id = require_editor(&window)?;
    let InvokeBody::Raw(body) = request.body() else {
        return Err(CommandError::invalid_input());
    };
    let meta = parse_editor_export(
        header(&request, META_HEADER).ok_or_else(CommandError::invalid_input)?,
        body.len(),
    )?;
    let app = window.app_handle().clone();
    let state = app_state(&app)?;
    let entry = state.editors.get(id).ok_or_else(CommandError::not_found)?;
    validate_editor_export(&meta, &entry)?;
    let now = state.platform.clock.monotonic_ms();
    let page = state.editor_pages.page(id, now);
    let slot = page
        .begin_export()
        .ok_or_else(CommandError::invalid_input)?;
    if let Some(ms) = parse_export_ms(header(&request, EXPORT_MS_HEADER)) {
        record_export(ms);
    }
    let job = ExportJob {
        app: app.clone(),
        post: Arc::clone(&state.post),
        editors: Arc::clone(&state.editors),
        fs: Arc::clone(&state.platform.fs),
        dialogs: dialogs::managed(&app),
        id,
        meta,
        rgba: body.clone(),
    };
    page.reports_settled().await;
    blocking("editor_export", move || {
        let _slot = slot;
        job.run()
    })
    .await?
}
