use std::sync::Arc;

use glintshot_core::app_state::LastArea;
use glintshot_core::capture::CaptureId;
use glintshot_core::capture::controller::{ControllerEvent, FinishAction};
use glintshot_core::capture::driver::CaptureDriver;
use glintshot_core::capture::export::{
    ExportError, FinishMeta, confirmed_area, parse_finish_meta, validate_export,
};
use glintshot_core::geometry::MonitorId;
use glintshot_core::ocr::{ExportedPixels, TextReader, read_limit_ms};
use glintshot_core::post_capture::{PostCaptureService, on_desktop};
use glintshot_core::shots::Shot;
use glintshot_core::spans::record_export;
use glintshot_core::system::AppIdentity;
use tauri::ipc::{InvokeBody, Request};
use tauri::{Manager, Runtime, WebviewWindow};

use super::{Arg, CommandResult, WindowKind, app_state, blocking, caller, require_overlay, shell};
use crate::dto::{FinishOutcomeView, SelectionClaimedEvent, ToolStateView};
use crate::error::{CommandError, ErrorCode};
use crate::events::{EventName, broadcast};
use crate::i18n;

pub const META_HEADER: &str = "x-glintshot-meta";
pub const EXPORT_MS_HEADER: &str = "x-glintshot-export-ms";
pub const MAX_EXPORT_MS: u32 = 60_000;

pub fn parse_export_ms(value: Option<&str>) -> Option<u32> {
    let value = value?;
    if value.is_empty() || value.len() > 5 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok().filter(|ms| *ms <= MAX_EXPORT_MS)
}

fn same_monitor(caller: MonitorId, requested: MonitorId) -> CommandResult<()> {
    if caller == requested {
        Ok(())
    } else {
        Err(CommandError::invalid_input())
    }
}

fn require_active(active: Option<CaptureId>, capture: CaptureId) -> CommandResult<()> {
    if active == Some(capture) {
        Ok(())
    } else {
        Err(CommandError::new(ErrorCode::CaptureInactive))
    }
}

#[tauri::command]
pub async fn overlay_ready<R: Runtime>(
    window: WebviewWindow<R>,
    monitor_id: Arg<u32>,
) -> CommandResult<()> {
    let caller = require_overlay(&window)?;
    let monitor = MonitorId(monitor_id.get()?);
    same_monitor(caller, monitor)?;
    shell(window.app_handle())?.overlay_ready(monitor);
    Ok(())
}

#[tauri::command]
pub async fn overlay_painted<R: Runtime>(
    window: WebviewWindow<R>,
    capture_id: Arg<u64>,
    monitor_id: Arg<u32>,
) -> CommandResult<()> {
    let caller = require_overlay(&window)?;
    let capture = CaptureId(capture_id.get()?);
    let monitor = MonitorId(monitor_id.get()?);
    same_monitor(caller, monitor)?;
    let driver = Arc::clone(&app_state(window.app_handle())?.driver);
    require_active(driver.active_capture(), capture)?;
    blocking("overlay_painted", move || {
        driver.dispatch(ControllerEvent::OverlayPainted { capture, monitor })
    })
    .await?
    .map_err(CommandError::from)
}

#[tauri::command]
pub async fn overlay_cancel<R: Runtime>(
    window: WebviewWindow<R>,
    capture_id: Arg<u64>,
) -> CommandResult<()> {
    require_overlay(&window)?;
    let capture = CaptureId(capture_id.get()?);
    let driver = Arc::clone(&app_state(window.app_handle())?.driver);
    if driver.active_capture() != Some(capture) {
        return Ok(());
    }
    blocking("overlay_cancel", move || {
        driver.dispatch(ControllerEvent::Cancel { capture })
    })
    .await?
    .map_err(CommandError::from)
}

#[tauri::command]
pub async fn overlay_claim_selection<R: Runtime>(
    window: WebviewWindow<R>,
    capture_id: Arg<u64>,
    monitor_id: Arg<u32>,
) -> CommandResult<()> {
    let caller = require_overlay(&window)?;
    let capture = CaptureId(capture_id.get()?);
    let monitor = MonitorId(monitor_id.get()?);
    same_monitor(caller, monitor)?;
    let app = window.app_handle();
    require_active(app_state(app)?.driver.selectable_capture(), capture)?;
    broadcast(
        app,
        EventName::SelectionClaimed,
        &SelectionClaimedEvent {
            capture_id: capture.0,
            monitor_id: monitor.0,
        },
    )
    .map_err(CommandError::from)
}

fn header<'a>(request: &'a Request<'_>, name: &str) -> Option<&'a str> {
    request
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
}

fn finish_meta(caller: MonitorId, request: &Request<'_>) -> CommandResult<(FinishMeta, usize)> {
    let InvokeBody::Raw(body) = request.body() else {
        return Err(CommandError::invalid_input());
    };
    let meta =
        parse_finish_meta(header(request, META_HEADER).ok_or_else(CommandError::invalid_input)?)?;
    same_monitor(caller, meta.monitor)?;
    Ok((meta, body.len()))
}

pub fn build_finished_shot(
    post: &PostCaptureService,
    meta: &FinishMeta,
    rgba: Vec<u8>,
    source_app: Option<AppIdentity>,
) -> CommandResult<Arc<Shot>> {
    post.build_shot(meta, rgba, source_app).map_err(|error| {
        tracing::warn!(code = "build_shot_failed", error = %error);
        post.report_finish_failure(&error);
        CommandError::new(ErrorCode::CaptureFailed)
    })
}

fn refused_finish(action: FinishAction) -> CommandError {
    tracing::warn!(code = "finish_refused", action = action.as_str());
    CommandError::new(ErrorCode::CaptureInactive)
}

pub struct FinishRequest {
    pub meta: FinishMeta,
    pub rgba: Vec<u8>,
    pub area: Option<LastArea>,
    pub export_ms: Option<u32>,
}

fn read_text(
    driver: &Arc<CaptureDriver>,
    reader: &TextReader,
    request: FinishRequest,
) -> CommandResult<FinishOutcomeView> {
    let FinishMeta {
        capture,
        width,
        height,
        ..
    } = request.meta;
    let guard = driver
        .begin_reading(capture, read_limit_ms(width, height))?
        .ok_or_else(|| refused_finish(FinishAction::Ocr))?;
    if let Some(ms) = request.export_ms {
        record_export(ms);
    }
    let image = ExportedPixels {
        width,
        height,
        rgba: Arc::new(request.rgba),
    };
    Ok(reader.read(guard, image, &i18n::system_languages()).into())
}

pub fn finish_capture(
    driver: &Arc<CaptureDriver>,
    post: &PostCaptureService,
    reader: &TextReader,
    request: FinishRequest,
) -> CommandResult<FinishOutcomeView> {
    if request.meta.action == FinishAction::Ocr {
        return read_text(driver, reader, request);
    }
    let FinishRequest {
        meta,
        rgba,
        area,
        export_ms,
    } = request;
    if !driver.finish(meta.capture, meta.action)? {
        return Err(refused_finish(meta.action));
    }
    match driver.layout().get(meta.monitor) {
        Some(monitor) => post.shutter(meta.action, on_desktop(monitor, meta.rect), monitor),
        None => post.shutter_sound_only(meta.action),
    }
    let shot = build_finished_shot(post, &meta, rgba, driver.previous_app())?;
    let report = post.run(&shot, meta.action, export_ms);
    if let Some(area) = area {
        post.remember_area(area);
    }
    tracing::debug!(
        copied = report.copied,
        card = report.card_shown,
        errors = report.errors.len(),
        "post_capture_done"
    );
    Ok(FinishOutcomeView::Shot { shot_id: shot.id.0 })
}

#[tauri::command]
pub async fn overlay_finish<R: Runtime>(
    window: WebviewWindow<R>,
    request: Request<'_>,
) -> CommandResult<FinishOutcomeView> {
    let caller = require_overlay(&window)?;
    let (meta, len) = finish_meta(caller, &request)?;
    let state = app_state(window.app_handle())?;
    let layout = state.driver.layout();
    let monitor = layout.get(meta.monitor);
    validate_export(&meta, state.driver.selectable_capture(), monitor, len).map_err(|error| {
        match error {
            ExportError::CaptureNotActive => refused_finish(meta.action),
            error => error.into(),
        }
    })?;
    let area = monitor.and_then(|monitor| confirmed_area(&meta, monitor));
    let export_ms = parse_export_ms(header(&request, EXPORT_MS_HEADER));
    let rgba = match request.body() {
        InvokeBody::Raw(body) => body.clone(),
        InvokeBody::Json(_) => return Err(CommandError::invalid_input()),
    };
    let driver = Arc::clone(&state.driver);
    let post = Arc::clone(&state.post);
    let reader = Arc::clone(&state.reader);
    blocking("overlay_finish", move || {
        let request = FinishRequest {
            meta,
            rgba,
            area,
            export_ms,
        };
        finish_capture(&driver, &post, &reader, request)
    })
    .await?
}

#[tauri::command]
pub async fn remember_tool_state<R: Runtime>(
    window: WebviewWindow<R>,
    tool_state: Arg<ToolStateView>,
) -> CommandResult<()> {
    if !matches!(
        caller(&window)?,
        WindowKind::Overlay(_) | WindowKind::Editor(_)
    ) {
        return Err(CommandError::invalid_input());
    }
    let tool = tool_state.get()?.parse()?;
    let state = app_state(window.app_handle())?;
    if !state.settings.get().editor.remember_last_tool
        || state.app_state.snapshot().last_tool.as_ref() == Some(&tool)
    {
        return Ok(());
    }
    let store = Arc::clone(&state.app_state);
    blocking("remember_tool_state", move || {
        store.update(|file| file.last_tool = Some(tool))
    })
    .await?
    .map_err(CommandError::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_ms_header_accepts_0_to_60000_only() {
        for (raw, expected) in [
            (Some("0"), Some(0)),
            (Some("120"), Some(120)),
            (Some("60000"), Some(60_000)),
            (Some("60001"), None),
            (Some("99999"), None),
            (Some("100000"), None),
            (Some("-1"), None),
            (Some("+5"), None),
            (Some("1e3"), None),
            (Some("12.5"), None),
            (Some(""), None),
            (Some(" 5"), None),
            (None, None),
        ] {
            assert_eq!(parse_export_ms(raw), expected, "{raw:?}");
        }
    }
}
