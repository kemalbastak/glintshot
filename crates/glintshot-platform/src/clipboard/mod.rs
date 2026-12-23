use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use glintshot_core::clipboard::{
    ClipTick, ClipboardError, ClipboardFormat, ClipboardRead, ClipboardWrite,
};
use glintshot_core::history::decode_files;

#[cfg(any(target_os = "windows", test))]
mod dib;
#[cfg(any(target_os = "macos", test))]
mod front_app;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod win_read;
#[cfg(any(target_os = "windows", test))]
mod win_write;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::{PasteboardBackend, PasteboardEvents};
#[cfg(target_os = "windows")]
pub use windows::{WindowsClipboard, WindowsClipboardEvents};

pub const MAX_CLIPBOARD_ENTRY_BYTES: usize = 1 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryType {
    Png,
    Tiff,
    Text,
    Html,
    Rtf,
    Files,
}

pub(crate) fn writable_entries<'a>(
    data: &ClipboardWrite<'a>,
) -> Result<Vec<(EntryType, &'a [u8])>, ClipboardError> {
    if data.entries.is_empty() {
        return Err(ClipboardError::WriteRejected);
    }
    data.entries
        .iter()
        .map(|(format, bytes)| {
            let kind = match format {
                ClipboardFormat::Png => EntryType::Png,
                ClipboardFormat::Tiff => EntryType::Tiff,
                ClipboardFormat::PlainText if std::str::from_utf8(bytes).is_err() => {
                    return Err(ClipboardError::WriteRejected);
                }
                ClipboardFormat::PlainText => EntryType::Text,
                ClipboardFormat::Html => EntryType::Html,
                ClipboardFormat::Rtf => EntryType::Rtf,
                ClipboardFormat::FileUrls if written_files(bytes).is_some() => EntryType::Files,
                _ => return Err(ClipboardError::WriteRejected),
            };
            match bytes.len() {
                0 => Err(ClipboardError::WriteRejected),
                len if len > MAX_CLIPBOARD_ENTRY_BYTES => Err(ClipboardError::TooLarge { len }),
                _ => Ok((kind, *bytes)),
            }
        })
        .collect()
}

pub(crate) fn written_files(list: &[u8]) -> Option<Vec<PathBuf>> {
    let list = std::str::from_utf8(list).ok()?;
    let files = decode_files(list);
    let is_writable =
        !files.is_empty() && !list.contains('\0') && files.iter().all(|file| file.is_absolute());
    is_writable.then_some(files)
}

pub(crate) fn run_tick(tick: &ClipTick) {
    if catch_unwind(AssertUnwindSafe(|| tick())).is_err() {
        tracing::error!(code = "clip_tick_panicked");
    }
}

pub(crate) fn log_read(
    format: &ClipboardFormat,
    outcome: &Result<Option<ClipboardRead>, ClipboardError>,
) {
    let kind = kind_name(format);
    match outcome {
        Ok(read) => tracing::debug!(
            operation = "clipboard_read",
            kind,
            bytes = read.as_ref().map(|read| read.full_len),
        ),
        Err(error) => tracing::debug!(
            operation = "clipboard_read",
            kind,
            code = "clipboard_read_failed",
            error = %error,
        ),
    }
}

fn kind_name(format: &ClipboardFormat) -> &'static str {
    match format {
        ClipboardFormat::Png => "png",
        ClipboardFormat::Tiff => "tiff",
        ClipboardFormat::PlainText => "text",
        ClipboardFormat::Html => "html",
        ClipboardFormat::Rtf => "rtf",
        ClipboardFormat::FileUrls => "files",
        _ => "custom",
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glintshot_core::clipboard::PrivacyMarkers;

    use super::*;
    use crate::trace_capture::capture_trace;

    fn write<'a>(entries: Vec<(ClipboardFormat, &'a [u8])>) -> ClipboardWrite<'a> {
        ClipboardWrite {
            entries,
            markers: PrivacyMarkers::default(),
        }
    }

    #[test]
    fn png_and_tiff_entries_are_written_in_order() {
        let png = [1_u8, 2];
        let tiff = [3_u8];
        let data = write(vec![
            (ClipboardFormat::Png, png.as_slice()),
            (ClipboardFormat::Tiff, tiff.as_slice()),
        ]);
        assert_eq!(
            writable_entries(&data),
            Ok(vec![
                (EntryType::Png, png.as_slice()),
                (EntryType::Tiff, tiff.as_slice())
            ])
        );
    }

    #[test]
    fn plain_text_is_written_when_it_is_utf_8() {
        let text = "ışık\nl2".as_bytes();
        assert_eq!(
            writable_entries(&write(vec![(ClipboardFormat::PlainText, text)])),
            Ok(vec![(EntryType::Text, text)])
        );
        assert_eq!(
            writable_entries(&write(vec![(ClipboardFormat::PlainText, &[0xff, 0xfe])])),
            Err(ClipboardError::WriteRejected)
        );
    }

    #[test]
    fn empty_writes_are_rejected() {
        assert_eq!(
            writable_entries(&write(Vec::new())),
            Err(ClipboardError::WriteRejected)
        );
        let empty: [u8; 0] = [];
        assert_eq!(
            writable_entries(&write(vec![(ClipboardFormat::Png, empty.as_slice())])),
            Err(ClipboardError::WriteRejected)
        );
    }

    #[test]
    fn rich_text_and_files_are_written_and_custom_formats_are_not() {
        let root = if cfg!(windows) { "C:/" } else { "/" };
        let list = format!("{root}a\n{root}b");
        let data = write(vec![
            (ClipboardFormat::Html, b"<b>a</b>".as_slice()),
            (ClipboardFormat::Rtf, b"{\\rtf1 a}"),
            (ClipboardFormat::FileUrls, list.as_bytes()),
        ]);
        assert_eq!(
            writable_entries(&data),
            Ok(vec![
                (EntryType::Html, &b"<b>a</b>"[..]),
                (EntryType::Rtf, &b"{\\rtf1 a}"[..]),
                (EntryType::Files, list.as_bytes()),
            ])
        );
        let custom = ClipboardFormat::Custom("app.private".to_owned());
        assert_eq!(
            writable_entries(&write(vec![(custom, b"a")])),
            Err(ClipboardError::WriteRejected)
        );
    }

    #[test]
    fn a_file_list_is_written_only_with_absolute_paths() {
        let root = if cfg!(windows) { "C:/" } else { "/" };
        let list = format!("{root}a b\n{root}\u{e7}");
        assert_eq!(
            written_files(list.as_bytes()),
            Some(vec![
                PathBuf::from(format!("{root}a b")),
                PathBuf::from(format!("{root}\u{e7}"))
            ])
        );
        let mixed = format!("{root}a\nb");
        let zero = format!("{root}a\0b");
        for broken in [&b""[..], b"\n", mixed.as_bytes(), zero.as_bytes(), &[0xff]] {
            assert_eq!(written_files(broken), None);
            assert_eq!(
                writable_entries(&write(vec![(ClipboardFormat::FileUrls, broken)])),
                Err(ClipboardError::WriteRejected)
            );
        }
    }

    #[test]
    fn a_tick_that_panics_does_not_end_the_ticks() {
        let tick: ClipTick = Arc::new(|| panic!("SENTINEL"));
        let ((), trace) = capture_trace(|| run_tick(&tick));
        assert!(trace.contains("clip_tick_panicked"), "{trace}");
        assert!(!trace.contains("SENTINEL"), "{trace}");
    }

    #[test]
    fn oversized_entries_are_too_large() {
        let huge = vec![0_u8; MAX_CLIPBOARD_ENTRY_BYTES + 1];
        assert_eq!(
            writable_entries(&write(vec![(ClipboardFormat::Png, huge.as_slice())])),
            Err(ClipboardError::TooLarge { len: huge.len() })
        );
    }
}
