use std::path::PathBuf;
use std::sync::Arc;

use glintshot_core::clipboard::{ClipboardKind, PasteMode};
use glintshot_core::fs_port::{FsError, FsPort};
use glintshot_core::history::limits::MAX_SECTIONS;
use glintshot_core::history::{ItemId, ShelfClose, ShelfError, ShelfService};
use glintshot_core::post_capture::{EditOutcome, HistoryPicture, PostCaptureError};
use glintshot_core::settings::ShelfPosition;
use glintshot_core::shots::UNSCALED;
use glintshot_core::store::{HistoryError, HistoryStore, SectionError};
use glintshot_core::system::AppIdentity;
use glintshot_core::ui_port::ShelfFrame;
use glintshot_platform::current_platform;
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

use super::settings::publish_settings;
use super::{Arg, CommandResult, WindowKind, app_state, blocking, require};
use crate::app_state::AppState;
use crate::dto::{
    Named, PasteResult, PictureReading, ShelfEditResult, ShelfFileStatus, ShelfFrameView,
    ShelfItemId, ShelfItemsView, ShelfPage, ShelfPreview, ShelfQuery, ShelfRevealView,
    ShelfSectionId, ShelfSectionView, ShelfSettingsTab, ShelfView, TypedSectionName, queued_ids,
};
use crate::error::{CommandError, ErrorCode};
use crate::window_manager::{WindowManager, open_settings_from};

const MAX_STATUS_IDS: usize = 50;
const MAX_STATUS_PATHS: usize = 20;
const SHELF_SIZES: std::ops::RangeInclusive<f64> = 1.0..=4_000.0;

async fn with_state<R: Runtime, T: Send + 'static>(
    window: &WebviewWindow<R>,
    op: &'static str,
    job: impl FnOnce(&AppHandle<R>, &AppState) -> CommandResult<T> + Send + 'static,
) -> CommandResult<T> {
    let app = window.app_handle().clone();
    blocking(op, move || job(&app, &*app_state(&app)?)).await?
}

fn file_status(fs: &dyn FsPort, id: ItemId, paths: &[PathBuf]) -> ShelfFileStatus {
    let stamps: Vec<_> = paths
        .iter()
        .take(MAX_STATUS_PATHS)
        .map(|path| fs.stamp(path))
        .collect();
    let bytes = match stamps.as_slice() {
        [Ok(stamp)] => Some(stamp.len),
        _ => None,
    };
    ShelfFileStatus {
        id: id.0,
        missing: stamps.contains(&Err(FsError::NotFound)),
        bytes,
    }
}

fn change_frame<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    change: impl FnOnce(&ShelfService) -> Result<ShelfFrame, ShelfError>,
) -> CommandResult<ShelfFrameView> {
    let before = state.settings.get().clipboard;
    let framed = change(&state.shelf);
    if state.settings.get().clipboard != before {
        publish_settings(app, state)?;
    }
    Ok(ShelfFrameView::from(&framed?))
}

async fn change_sections<R: Runtime>(
    window: &WebviewWindow<R>,
    op: &'static str,
    change: impl FnOnce(&AppState) -> Result<(), SectionError> + Send + 'static,
) -> CommandResult<Vec<ShelfSectionView>> {
    with_state(window, op, move |_, state| {
        change(state)?;
        let sections = state.store.sections()?;
        Ok(sections.iter().map(ShelfSectionView::from).collect())
    })
    .await
}

fn history_picture(store: &HistoryStore, id: ItemId) -> CommandResult<HistoryPicture> {
    let found = store.item_preview(id)?;
    if !matches!(
        found.row.kind,
        ClipboardKind::Image | ClipboardKind::Screenshot
    ) {
        return Err(CommandError::invalid_input());
    }
    let png = store.image(id).map_err(|error| match error {
        HistoryError::NotFound => unreadable(id),
        other => other.into(),
    })?;
    Ok(HistoryPicture {
        id,
        png,
        created_unix_ms: found.created_at,
        source_app: found.row.app.map(|name| AppIdentity {
            pid: 0,
            name,
            app_id: None,
        }),
        scale: found.scale.unwrap_or(UNSCALED),
    })
}

fn unreadable(id: ItemId) -> CommandError {
    tracing::warn!(code = "history_picture_unreadable", id = id.0);
    CommandError::new(ErrorCode::HistoryFailed)
}

#[tauri::command]
pub async fn shelf_ready<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<Option<ShelfView>> {
    require(&window, &[WindowKind::Shelf])?;
    let label = window.label().to_owned();
    with_state(&window, "shelf_ready", move |app, state| {
        let is_spare = app
            .try_state::<Arc<WindowManager<R>>>()
            .is_some_and(|windows| windows.is_spare_shelf(&label));
        if is_spare {
            return Ok(None);
        }
        let shortcuts = state.settings.get().shortcuts;
        let has_queue_shortcut = shortcuts
            .paste_next_queued
            .for_platform(current_platform())
            .is_some();
        let open = state.shelf.current();
        Ok(open.map(|open| ShelfView::new(&open, &state.shelf.queue(), has_queue_shortcut)))
    })
    .await
}

#[tauri::command]
pub async fn shelf_close<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<()> {
    require(&window, &[WindowKind::Shelf])?;
    with_state(&window, "shelf_close", |_, state| {
        state.shelf.close(ShelfClose::Escape);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn shelf_open_settings<R: Runtime>(
    window: WebviewWindow<R>,
    tab: Arg<Named<ShelfSettingsTab>>,
) -> CommandResult<()> {
    require(&window, &[WindowKind::Shelf])?;
    let Named(ShelfSettingsTab(tab)) = tab.get()?;
    with_state(&window, "shelf_open_settings", move |app, state| {
        state.shelf.close(ShelfClose::Settings);
        open_settings_from(app, tab);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn shelf_painted<R: Runtime>(
    window: WebviewWindow<R>,
    generation: Arg<u64>,
) -> CommandResult<()> {
    require(&window, &[WindowKind::Shelf])?;
    let generation = generation.get()?;
    with_state(&window, "shelf_painted", move |_, state| {
        state.shelf.painted(generation);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn shelf_hidden<R: Runtime>(
    window: WebviewWindow<R>,
    generation: Arg<u64>,
) -> CommandResult<()> {
    require(&window, &[WindowKind::Shelf])?;
    let generation = generation.get()?;
    with_state(&window, "shelf_hidden", move |_, state| {
        state.shelf.hidden(generation);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn shelf_items<R: Runtime>(
    window: WebviewWindow<R>,
    query: Arg<ShelfQuery>,
) -> CommandResult<ShelfItemsView> {
    require(&window, &[WindowKind::Shelf])?;
    let query = query.get()?.into_query()?;
    with_state(&window, "shelf_items", move |_, state| {
        let page = state.store.page(&query)?;
        let mask_sensitive = state.settings.get().clipboard.mask_sensitive;
        Ok(ShelfItemsView {
            page: ShelfPage::from((&page, mask_sensitive)),
            queue: queued_ids(&state.shelf.queue()),
        })
    })
    .await
}

#[tauri::command]
pub async fn shelf_file_status<R: Runtime>(
    window: WebviewWindow<R>,
    ids: Arg<Vec<ShelfItemId>>,
) -> CommandResult<Vec<ShelfFileStatus>> {
    require(&window, &[WindowKind::Shelf])?;
    let ids: Vec<ItemId> = ids.get()?.into_iter().map(|ShelfItemId(id)| id).collect();
    if ids.len() > MAX_STATUS_IDS {
        return Err(CommandError::invalid_input());
    }
    with_state(&window, "shelf_file_status", move |_, state| {
        let mut files = match state.store.file_paths(&ids) {
            Err(HistoryError::NotFound) => Vec::new(),
            found => found?,
        };
        files.sort_by_key(|(id, _)| ids.iter().position(|asked| asked == id));
        let fs = state.platform.fs.as_ref();
        Ok(files
            .iter()
            .map(|(id, paths)| file_status(fs, *id, paths))
            .collect())
    })
    .await
}

#[tauri::command]
pub async fn shelf_paste<R: Runtime>(
    window: WebviewWindow<R>,
    id: Arg<ShelfItemId>,
    plain: Arg<bool>,
) -> CommandResult<PasteResult> {
    require(&window, &[WindowKind::Shelf])?;
    let ShelfItemId(id) = id.get()?;
    let mode = if plain.get()? {
        PasteMode::PlainText
    } else {
        PasteMode::Normal
    };
    with_state(&window, "shelf_paste", move |_, state| {
        Ok(state.shelf.paste(id, mode)?.into())
    })
    .await
}

#[tauri::command]
pub async fn shelf_pin<R: Runtime>(
    window: WebviewWindow<R>,
    id: Arg<ShelfItemId>,
    pinned: Arg<bool>,
) -> CommandResult<()> {
    require(&window, &[WindowKind::Shelf])?;
    let ShelfItemId(id) = id.get()?;
    let pinned = pinned.get()?;
    with_state(&window, "shelf_pin", move |_, state| {
        state.store.set_pinned(id, pinned)?;
        state.history.publish();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn shelf_delete<R: Runtime>(
    window: WebviewWindow<R>,
    id: Arg<ShelfItemId>,
) -> CommandResult<()> {
    require(&window, &[WindowKind::Shelf])?;
    let ShelfItemId(id) = id.get()?;
    with_state(&window, "shelf_delete", move |_, state| {
        state.store.delete(id)?;
        state.shelf.drop_queued(id);
        state.pictures.forget(Some(id));
        state.history.publish();
        state.history.removed();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn shelf_reveal<R: Runtime>(
    window: WebviewWindow<R>,
    id: Arg<ShelfItemId>,
) -> CommandResult<ShelfRevealView> {
    require(&window, &[WindowKind::Shelf])?;
    let ShelfItemId(id) = id.get()?;
    with_state(&window, "shelf_reveal", move |_, state| {
        let text = state.store.reveal(id)?.into_inner();
        Ok(ShelfRevealView { text })
    })
    .await
}

#[tauri::command]
pub async fn shelf_preview<R: Runtime>(
    window: WebviewWindow<R>,
    id: Arg<ShelfItemId>,
) -> CommandResult<ShelfPreview> {
    require(&window, &[WindowKind::Shelf])?;
    let ShelfItemId(id) = id.get()?;
    with_state(&window, "shelf_preview", move |_, state| {
        let found = state.store.item_preview(id)?;
        let clipboard = state.settings.get().clipboard;
        let reading = PictureReading {
            is_on: clipboard.ocr_images,
            can_read: state.pictures.can_read(),
        };
        let preview = ShelfPreview::new(found, clipboard.mask_sensitive, reading);
        if preview.is_reading() {
            state.pictures.read_first(id);
        }
        Ok(preview)
    })
    .await
}

#[tauri::command]
pub async fn shelf_preview_frame<R: Runtime>(
    window: WebviewWindow<R>,
    open: Arg<bool>,
) -> CommandResult<ShelfFrameView> {
    require(&window, &[WindowKind::Shelf])?;
    let open = open.get()?;
    with_state(&window, "shelf_preview_frame", move |_, state| {
        Ok(ShelfFrameView::from(&state.shelf.set_preview(open)?))
    })
    .await
}

#[tauri::command]
pub async fn shelf_copy_text<R: Runtime>(
    window: WebviewWindow<R>,
    id: Arg<ShelfItemId>,
) -> CommandResult<()> {
    require(&window, &[WindowKind::Shelf])?;
    let ShelfItemId(id) = id.get()?;
    with_state(&window, "shelf_copy_text", move |_, state| {
        Ok(state.shelf.copy_text(id)?)
    })
    .await
}

#[tauri::command]
pub async fn shelf_edit<R: Runtime>(
    window: WebviewWindow<R>,
    id: Arg<ShelfItemId>,
) -> CommandResult<ShelfEditResult> {
    require(&window, &[WindowKind::Shelf])?;
    let ShelfItemId(id) = id.get()?;
    with_state(&window, "shelf_edit", move |_, state| {
        let picture = history_picture(&state.store, id)?;
        let outcome = state.post.edit_item(picture).map_err(|error| match error {
            PostCaptureError::Encode(_) => unreadable(id),
            other => other.into(),
        })?;
        if outcome != EditOutcome::LimitReached {
            state.shelf.close(ShelfClose::Editor);
        }
        Ok(outcome.into())
    })
    .await
}

#[tauri::command]
pub async fn shelf_resize<R: Runtime>(
    window: WebviewWindow<R>,
    size: Arg<f64>,
    commit: Arg<bool>,
) -> CommandResult<ShelfFrameView> {
    require(&window, &[WindowKind::Shelf])?;
    let size = size.get()?;
    let commit = commit.get()?;
    if !SHELF_SIZES.contains(&size) {
        return Err(CommandError::invalid_input());
    }
    with_state(&window, "shelf_resize", move |app, state| {
        change_frame(app, state, |shelf| shelf.resize(size, commit))
    })
    .await
}

#[tauri::command]
pub async fn shelf_set_position<R: Runtime>(
    window: WebviewWindow<R>,
    position: Arg<Named<ShelfPosition>>,
) -> CommandResult<ShelfFrameView> {
    require(&window, &[WindowKind::Shelf])?;
    let Named(position) = position.get()?;
    with_state(&window, "shelf_set_position", move |app, state| {
        change_frame(app, state, |shelf| shelf.set_position(position))
    })
    .await
}

#[tauri::command]
pub async fn shelf_section_create<R: Runtime>(
    window: WebviewWindow<R>,
    name: Arg<TypedSectionName>,
) -> CommandResult<Vec<ShelfSectionView>> {
    require(&window, &[WindowKind::Shelf])?;
    let TypedSectionName(name) = name.get()?;
    change_sections(&window, "shelf_section_create", move |state| {
        state.store.create_section(&name).map(|_| ())
    })
    .await
}

#[tauri::command]
pub async fn shelf_section_rename<R: Runtime>(
    window: WebviewWindow<R>,
    id: Arg<ShelfSectionId>,
    name: Arg<TypedSectionName>,
) -> CommandResult<Vec<ShelfSectionView>> {
    require(&window, &[WindowKind::Shelf])?;
    let ShelfSectionId(id) = id.get()?;
    let TypedSectionName(name) = name.get()?;
    change_sections(&window, "shelf_section_rename", move |state| {
        state.store.rename_section(id, &name)
    })
    .await
}

#[tauri::command]
pub async fn shelf_section_delete<R: Runtime>(
    window: WebviewWindow<R>,
    id: Arg<ShelfSectionId>,
) -> CommandResult<Vec<ShelfSectionView>> {
    require(&window, &[WindowKind::Shelf])?;
    let ShelfSectionId(id) = id.get()?;
    change_sections(&window, "shelf_section_delete", move |state| {
        state.store.delete_section(id)?;
        state.history.publish();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn shelf_section_move<R: Runtime>(
    window: WebviewWindow<R>,
    id: Arg<ShelfSectionId>,
    index: Arg<usize>,
) -> CommandResult<Vec<ShelfSectionView>> {
    require(&window, &[WindowKind::Shelf])?;
    let ShelfSectionId(id) = id.get()?;
    let index = index.get()?;
    if index > MAX_SECTIONS {
        return Err(CommandError::invalid_input());
    }
    change_sections(&window, "shelf_section_move", move |state| {
        state.store.move_section(id, index)
    })
    .await
}

#[tauri::command]
pub async fn shelf_set_section<R: Runtime>(
    window: WebviewWindow<R>,
    id: Arg<ShelfItemId>,
    section: Arg<Option<ShelfSectionId>>,
) -> CommandResult<()> {
    require(&window, &[WindowKind::Shelf])?;
    let ShelfItemId(id) = id.get()?;
    let section = section.get()?.map(|ShelfSectionId(section)| section);
    with_state(&window, "shelf_set_section", move |_, state| {
        state.store.set_item_section(id, section)?;
        state.history.publish();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn shelf_queue_toggle<R: Runtime>(
    window: WebviewWindow<R>,
    id: Arg<ShelfItemId>,
) -> CommandResult<Vec<i64>> {
    require(&window, &[WindowKind::Shelf])?;
    let ShelfItemId(id) = id.get()?;
    with_state(&window, "shelf_queue_toggle", move |_, state| {
        if !state.store.contains(id)? {
            return Err(CommandError::not_found());
        }
        Ok(queued_ids(&state.shelf.toggle_queued(id)?))
    })
    .await
}

#[tauri::command]
pub async fn shelf_queue_clear<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<Vec<i64>> {
    require(&window, &[WindowKind::Shelf])?;
    with_state(&window, "shelf_queue_clear", |_, state| {
        state.shelf.clear_queue();
        Ok(queued_ids(&state.shelf.queue()))
    })
    .await
}

#[tauri::command]
pub async fn shelf_queue_paste<R: Runtime>(
    window: WebviewWindow<R>,
) -> CommandResult<Option<PasteResult>> {
    require(&window, &[WindowKind::Shelf])?;
    with_state(&window, "shelf_queue_paste", |_, state| {
        Ok(state.shelf.paste_next()?.map(PasteResult::from))
    })
    .await
}
