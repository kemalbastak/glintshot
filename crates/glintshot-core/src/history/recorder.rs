use crate::clipboard::{
    ChangeToken, ClipboardBackend, ClipboardError, ClipboardFormat, ClipboardRead,
};
use crate::image_ops::{decode_png, decode_tiff};
use crate::sensitive::detect;
use crate::settings::ClipboardSettings;
use crate::store::NewItem;
use crate::system::AppIdentity;

use super::classify::{allowed, classify, image_wins};
use super::content::{Body, ClipImage, ClipText, Snapshot, decode_files};
use super::filter::{FilterInput, Skip, Sources, filter};
use super::limits::{ALTERNATE_MAX_BYTES, IMAGE_MAX_LEN, TEXT_MAX_BYTES};
use super::markers::{can_include_format, is_private};
use super::own_writes::TrackedClipboard;

const MARKER_LEN: usize = 4;

pub(super) struct Copied<'a> {
    pub(super) token: ChangeToken,
    pub(super) sources: &'a Sources,
    pub(super) source: Option<&'a AppIdentity>,
}

#[derive(Debug)]
pub(super) enum Capture {
    Filtered(Skip),
    Changed,
    Unstorable(&'static str),
    Item(Box<NewItem>),
}

pub(super) fn capture(
    clipboard: &TrackedClipboard,
    copied: &Copied<'_>,
    settings: &ClipboardSettings,
) -> Result<Capture, ClipboardError> {
    let formats = clipboard.available_formats()?;
    let can_include = match can_include_format(&formats) {
        Some(marker) => clipboard
            .read(marker, MARKER_LEN)?
            .map(|marker| marker.bytes),
        None => None,
    };
    let passed = filter(&FilterInput {
        enabled: settings.enabled,
        sources: copied.sources,
        skip_managers: settings.skip_password_managers,
        excluded: &settings.excluded_apps,
        formats: &formats,
        can_include: can_include.as_deref(),
        own_write: clipboard.is_own(copied.token),
    });
    if let Err(skip) = passed {
        return Ok(Capture::Filtered(skip));
    }
    let snapshot = read_snapshot(clipboard, &formats)?;
    let formats = clipboard.available_formats()?;
    if clipboard.change_token()? != copied.token {
        return Ok(Capture::Changed);
    }
    if is_private(&formats, can_include.as_deref()) {
        return Ok(Capture::Filtered(Skip::PrivacyMarker));
    }
    let Some(item) = classify(snapshot, copied.source) else {
        return Ok(Capture::Unstorable("nothing_to_store"));
    };
    if !allowed(item.kind, &settings.types) {
        return Ok(Capture::Unstorable("type_off"));
    }
    let sensitive = match &item.body {
        Body::Text(text) => detect(&text.text),
        Body::Image(_) | Body::Files(_) => None,
    };
    Ok(Capture::Item(Box::new(NewItem {
        item,
        source: copied.source.cloned(),
        sensitive,
        scale: None,
    })))
}

fn read_snapshot(
    clipboard: &TrackedClipboard,
    formats: &[ClipboardFormat],
) -> Result<Snapshot, ClipboardError> {
    let read = |format: ClipboardFormat, max_len: usize| {
        if formats.contains(&format) {
            clipboard.read(&format, max_len)
        } else {
            Ok(None)
        }
    };
    let mut snapshot = Snapshot::default();
    if let Some(list) = read(ClipboardFormat::FileUrls, TEXT_MAX_BYTES)? {
        snapshot.files = decode_files(&String::from_utf8_lossy(&list.bytes));
    }
    if !snapshot.files.is_empty() {
        return Ok(snapshot);
    }
    snapshot.text = read(ClipboardFormat::PlainText, TEXT_MAX_BYTES)?.map(|text| ClipText {
        text: String::from_utf8_lossy(&text.bytes).into_owned(),
        full_len: text.full_len,
    });
    if image_wins(snapshot.text.as_ref().map(|text| text.text.as_str())) {
        let format = [ClipboardFormat::Png, ClipboardFormat::Tiff]
            .into_iter()
            .find(|format| formats.contains(format));
        if let Some(format) = format {
            snapshot.image = clipboard
                .read(&format, IMAGE_MAX_LEN)?
                .and_then(|image| decoded(&format, image));
        }
    }
    if snapshot.text.is_some() && snapshot.image.is_none() {
        snapshot.html = read(ClipboardFormat::Html, ALTERNATE_MAX_BYTES)?.and_then(whole);
        snapshot.rtf = read(ClipboardFormat::Rtf, ALTERNATE_MAX_BYTES)?.and_then(whole);
    }
    Ok(snapshot)
}

fn whole(read: ClipboardRead) -> Option<Vec<u8>> {
    (read.full_len <= read.bytes.len()).then_some(read.bytes)
}

fn decoded(format: &ClipboardFormat, image: ClipboardRead) -> Option<ClipImage> {
    if image.full_len > image.bytes.len() {
        tracing::debug!(code = "history_image_too_long", bytes = image.full_len);
        return None;
    }
    let pixels = match format {
        ClipboardFormat::Tiff => decode_tiff(image.bytes),
        _ => decode_png(image.bytes),
    };
    match pixels {
        Ok((rgba, width, height)) => Some(ClipImage {
            rgba,
            width,
            height,
            png: None,
        }),
        Err(error) => {
            tracing::debug!(code = "history_image_unreadable", bytes = image.full_len, error = %error);
            None
        }
    }
}
