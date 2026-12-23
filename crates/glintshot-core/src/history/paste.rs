use std::collections::BTreeMap;
use std::mem;
use std::sync::{MutexGuard, TryLockError};

use crate::capture::controller::ToastKey;
use crate::clipboard::{
    ChangeToken, ClipboardBackend, ClipboardError, ClipboardFormat, ClipboardKind, ClipboardWrite,
    PasteError, PasteMode, PrivacyMarkers,
};
use crate::image_ops::{decode_png, encode_tiff};
use crate::settings::Platform;
use crate::store::{HistoryError, ItemContent, image_failed};
use crate::system::{AppIdentity, PermissionState};
use crate::ui_port::ToastAction;

use super::ItemId;
use super::content::encode_files;
use super::shelf::ShelfService;

const FOCUS_WAIT_MS: u64 = 60;
const READ_WAIT_MS: u64 = 150;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyOnlyCause {
    Accessibility,
    SecureInput,
    TargetGone,
    Elevated,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteOutcome {
    Pasted,
    CopiedOnly(CopyOnlyCause),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PasteFailed {
    #[error("history item not found")]
    NotFound,
    #[error("the item cannot be pasted as plain text")]
    InvalidInput,
    #[error("another paste is running")]
    Busy,
    #[error(transparent)]
    Clipboard(#[from] ClipboardError),
    #[error(transparent)]
    History(HistoryError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
enum NotPressed {
    #[error(transparent)]
    Refused(#[from] PasteError),
    #[error("another app changed the clipboard")]
    ClipboardTaken,
}

impl NotPressed {
    fn cause(self) -> CopyOnlyCause {
        match self {
            Self::Refused(error) => error.into(),
            Self::ClipboardTaken => CopyOnlyCause::Failed,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct PasteSession {
    is_permission_asked: bool,
}

#[derive(Debug)]
enum PasteTarget {
    Shelf(Option<u64>),
    ShelfOrFront(Option<u64>),
}

#[derive(Debug, Clone, Copy)]
struct Sent {
    id: ItemId,
    not_pressed: Option<NotPressed>,
    is_truncated: bool,
}

type Entries = Vec<(ClipboardFormat, Vec<u8>)>;

impl From<HistoryError> for PasteFailed {
    fn from(error: HistoryError) -> Self {
        match error {
            HistoryError::NotFound => Self::NotFound,
            other => Self::History(other),
        }
    }
}

impl From<PasteError> for CopyOnlyCause {
    fn from(error: PasteError) -> Self {
        match error {
            PasteError::AccessibilityDenied => Self::Accessibility,
            PasteError::SecureInput => Self::SecureInput,
            PasteError::TargetGone => Self::TargetGone,
            PasteError::TargetElevated => Self::Elevated,
            PasteError::Platform(_) => Self::Failed,
        }
    }
}

impl ShelfService {
    pub fn paste(&self, id: ItemId, mode: PasteMode) -> Result<PasteOutcome, PasteFailed> {
        self.paste_item(id, mode)
            .inspect(|outcome| tracing::debug!(code = "shelf_pasted", outcome = ?outcome))
            .inspect_err(|error| tracing::warn!(code = "shelf_paste_failed", error = %error))
    }

    pub fn paste_next(&self) -> Result<Option<PasteOutcome>, PasteFailed> {
        self.paste_front()
            .inspect(|outcome| tracing::debug!(code = "queued_pasted", outcome = ?outcome))
            .inspect_err(|error| match error {
                PasteFailed::Busy => tracing::debug!(code = "queued_paste_busy"),
                error => tracing::warn!(code = "queued_paste_failed", error = %error),
            })
    }

    pub fn copy_text(&self, id: ItemId) -> Result<(), PasteFailed> {
        self.text_of(id)
            .and_then(|content| self.put_on_clipboard(content, PasteMode::PlainText))
            .map(|_| tracing::debug!(code = "shelf_text_copied"))
            .map_err(|error| match error {
                PasteFailed::InvalidInput => PasteFailed::NotFound,
                other => other,
            })
            .inspect_err(|error| tracing::warn!(code = "shelf_text_not_copied", error = %error))
    }

    fn text_of(&self, id: ItemId) -> Result<ItemContent, PasteFailed> {
        let store = &self.deps.store;
        let Some(text) = store.picture_text(id)? else {
            return Ok(store.content(id)?);
        };
        Ok(ItemContent {
            kind: ClipboardKind::Text,
            text: Some(text),
            html: None,
            rtf: None,
            png: None,
            files: Vec::new(),
            truncated: false,
        })
    }

    fn paste_item(&self, id: ItemId, mode: PasteMode) -> Result<PasteOutcome, PasteFailed> {
        let mut session = self.start_paste()?;
        let target = PasteTarget::Shelf(self.generation());
        let sent = self.paste_to(id, mode, target, &mut session)?;
        drop(session);
        Ok(self.finish_paste(sent))
    }

    fn paste_front(&self) -> Result<Option<PasteOutcome>, PasteFailed> {
        let mut session = self.start_paste()?;
        if self.queue().is_empty() || (self.deps.is_capturing)() {
            drop(session);
            self.tell_reset();
            return Ok(None);
        }
        let sent = self.send_front(&mut session);
        drop(session);
        self.tell_queue();
        Ok(sent?.map(|sent| self.finish_paste(sent)))
    }

    fn send_front(&self, session: &mut PasteSession) -> Result<Option<Sent>, PasteFailed> {
        for _ in 0..self.queue().len() {
            let Some(id) = self.queued().queue.front() else {
                break;
            };
            let target = PasteTarget::ShelfOrFront(self.generation());
            let sent = self.paste_to(id, PasteMode::Normal, target, session);
            if matches!(sent, Ok(_) | Err(PasteFailed::NotFound)) {
                self.queued().queue.remove(id);
            }
            match sent {
                Err(PasteFailed::NotFound) => {
                    tracing::debug!(code = "queued_item_missing", id = id.0);
                }
                sent => return sent.map(Some),
            }
        }
        Ok(None)
    }

    fn start_paste(&self) -> Result<MutexGuard<'_, PasteSession>, PasteFailed> {
        match self.pasting.try_lock() {
            Ok(session) => Ok(session),
            Err(TryLockError::Poisoned(poisoned)) => Ok(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => Err(PasteFailed::Busy),
        }
    }

    fn paste_to(
        &self,
        id: ItemId,
        mode: PasteMode,
        target: PasteTarget,
        session: &mut PasteSession,
    ) -> Result<Sent, PasteFailed> {
        let content = self.deps.store.content(id)?;
        let is_truncated = content.truncated;
        let pasted = self.put_on_clipboard(content, mode)?;
        let target = match target {
            PasteTarget::Shelf(generation) => self.leave_to_paste(generation),
            PasteTarget::ShelfOrFront(generation) => self
                .leave_to_paste(generation)
                .or_else(|| self.app_in_front()),
        };
        let not_pressed = self
            .press_paste(target, pasted, mode, session)
            .inspect_err(|error| tracing::warn!(code = "shelf_paste_not_sent", error = %error))
            .err();
        Ok(Sent {
            id,
            not_pressed,
            is_truncated,
        })
    }

    fn finish_paste(&self, sent: Sent) -> PasteOutcome {
        self.announce(sent.not_pressed, sent.is_truncated);
        if let Err(error) = self.deps.store.touch(sent.id) {
            tracing::warn!(code = "paste_not_noted", error = %error);
        }
        sent.not_pressed.map_or(PasteOutcome::Pasted, |why| {
            PasteOutcome::CopiedOnly(why.cause())
        })
    }

    fn put_on_clipboard(
        &self,
        content: ItemContent,
        mode: PasteMode,
    ) -> Result<ChangeToken, PasteFailed> {
        let (entries, markers) = written(content, mode)?;
        self.deps.clipboard.write(&ClipboardWrite {
            entries: entries
                .iter()
                .map(|(format, bytes)| (format.clone(), bytes.as_slice()))
                .collect(),
            markers,
        })?;
        Ok(self.deps.clipboard.change_token()?)
    }

    fn press_paste(
        &self,
        target: Option<AppIdentity>,
        pasted: ChangeToken,
        mode: PasteMode,
        session: &mut PasteSession,
    ) -> Result<(), NotPressed> {
        let target = target.ok_or(PasteError::TargetGone)?;
        let is_first = !mem::replace(&mut session.is_permission_asked, true);
        let permission = self.deps.permissions.accessibility(is_first);
        let app_info = &self.deps.app_info;
        if let Err(error) = app_info.reactivate(&target) {
            tracing::warn!(code = "shelf_reactivate_failed", error = %error);
        }
        if permission.map_err(PasteError::from)? == PermissionState::NotGranted {
            return Err(PasteError::AccessibilityDenied.into());
        }
        (self.deps.sleep)(FOCUS_WAIT_MS);
        let in_front = app_info.frontmost_app().map_err(PasteError::from)?;
        if in_front.is_none_or(|app| app.pid != target.pid) {
            return Err(PasteError::TargetGone.into());
        }
        if self.deps.clipboard.change_token() != Ok(pasted) {
            return Err(NotPressed::ClipboardTaken);
        }
        self.deps.paste.paste(&target, mode)?;
        (self.deps.sleep)(READ_WAIT_MS);
        Ok(())
    }

    fn announce(&self, not_pressed: Option<NotPressed>, is_truncated: bool) {
        let toasts = &self.deps.toasts;
        let monitor = toasts.cursor_monitor();
        match not_pressed {
            None => {}
            Some(NotPressed::ClipboardTaken) => {
                toasts.show(ToastKey::ActionFailed, BTreeMap::new(), None, monitor);
            }
            Some(NotPressed::Refused(error)) => {
                let platform = self.deps.platform;
                let key = match platform {
                    Platform::MacOs => "⌘V",
                    Platform::Windows => "Ctrl+V",
                };
                let can_grant =
                    error == PasteError::AccessibilityDenied && platform == Platform::MacOs;
                toasts.show(
                    ToastKey::CopiedPressPaste,
                    BTreeMap::from([("key", key.to_owned())]),
                    can_grant.then_some(ToastAction::OpenAccessibility),
                    monitor,
                );
            }
        }
        if is_truncated {
            toasts.show(ToastKey::PasteTruncated, BTreeMap::new(), None, monitor);
        }
    }
}

fn written(
    content: ItemContent,
    mode: PasteMode,
) -> Result<(Entries, PrivacyMarkers), PasteFailed> {
    let is_plain = mode == PasteMode::PlainText;
    let entries = match content.kind {
        ClipboardKind::Image | ClipboardKind::Screenshot => {
            if is_plain {
                return Err(PasteFailed::InvalidInput);
            }
            let png = content.png.ok_or(PasteFailed::NotFound)?;
            let tiff = decode_png(&png)
                .and_then(|(rgba, width, height)| encode_tiff(&rgba, width, height))
                .map_err(image_failed)?;
            vec![(ClipboardFormat::Png, png), (ClipboardFormat::Tiff, tiff)]
        }
        ClipboardKind::File => {
            let format = if is_plain {
                ClipboardFormat::PlainText
            } else {
                ClipboardFormat::FileUrls
            };
            vec![(format, encode_files(&content.files).into_bytes())]
        }
        ClipboardKind::Text
        | ClipboardKind::RichText
        | ClipboardKind::Link
        | ClipboardKind::Color
        | ClipboardKind::Code => {
            let text = content.text.ok_or(PasteFailed::NotFound)?;
            let mut entries = vec![(ClipboardFormat::PlainText, text.into_bytes())];
            if !is_plain {
                entries.extend(content.html.map(|html| (ClipboardFormat::Html, html)));
                entries.extend(content.rtf.map(|rtf| (ClipboardFormat::Rtf, rtf)));
            }
            entries
        }
    };
    let is_private = content.kind != ClipboardKind::Screenshot;
    let markers = PrivacyMarkers {
        transient: is_private,
        concealed: false,
        exclude_from_history: is_private,
    };
    Ok((entries, markers))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::image_ops::{PngSpeed, decode_tiff, encode_png};

    const PIXELS: [u8; 8] = [1, 2, 3, 255, 4, 5, 6, 255];
    const HIDDEN: PrivacyMarkers = PrivacyMarkers {
        transient: true,
        concealed: false,
        exclude_from_history: true,
    };

    fn content(kind: ClipboardKind) -> ItemContent {
        ItemContent {
            kind,
            text: None,
            html: None,
            rtf: None,
            png: None,
            files: Vec::new(),
            truncated: false,
        }
    }

    fn entry(format: ClipboardFormat, bytes: &str) -> (ClipboardFormat, Vec<u8>) {
        (format, bytes.as_bytes().to_vec())
    }

    #[test]
    fn text_and_files_are_written_with_their_formats_or_as_plain_text_only() {
        use ClipboardFormat::{FileUrls, Html, PlainText, Rtf};
        let rich = ItemContent {
            text: Some("a".to_owned()),
            html: Some(b"<b>a</b>".to_vec()),
            rtf: Some(b"{a}".to_vec()),
            ..content(ClipboardKind::RichText)
        };
        let root = if cfg!(windows) { "C:/" } else { "/" };
        let list = format!("{root}a b\n{root}c");
        let files = ItemContent {
            text: Some(list.clone()),
            files: vec![
                PathBuf::from(format!("{root}a b")),
                PathBuf::from(format!("{root}c")),
            ],
            ..content(ClipboardKind::File)
        };
        let cases = [
            (
                rich.clone(),
                PasteMode::Normal,
                vec![
                    entry(PlainText, "a"),
                    entry(Html, "<b>a</b>"),
                    entry(Rtf, "{a}"),
                ],
            ),
            (rich, PasteMode::PlainText, vec![entry(PlainText, "a")]),
            (
                files.clone(),
                PasteMode::Normal,
                vec![entry(FileUrls, &list)],
            ),
            (files, PasteMode::PlainText, vec![entry(PlainText, &list)]),
        ];
        for (item, mode, entries) in cases {
            assert_eq!(written(item, mode), Ok((entries, HIDDEN)));
        }
    }

    #[test]
    fn a_picture_is_written_as_png_and_tiff_and_only_a_screenshot_may_be_kept_by_others() {
        let png = encode_png(&PIXELS, 2, 1, PngSpeed::Fast).unwrap();
        for (kind, markers) in [
            (ClipboardKind::Image, HIDDEN),
            (ClipboardKind::Screenshot, PrivacyMarkers::default()),
        ] {
            let picture = ItemContent {
                png: Some(png.clone()),
                ..content(kind)
            };
            let (entries, marked) = written(picture, PasteMode::Normal).unwrap();
            assert_eq!(marked, markers, "{kind:?}");
            let [(first, as_png), (second, as_tiff)] = entries.as_slice() else {
                panic!("two formats: {}", entries.len());
            };
            assert_eq!(
                (first, second),
                (&ClipboardFormat::Png, &ClipboardFormat::Tiff)
            );
            assert_eq!(as_png, &png);
            assert_eq!(decode_tiff(as_tiff).unwrap(), (PIXELS.to_vec(), 2, 1));
        }
    }
}
