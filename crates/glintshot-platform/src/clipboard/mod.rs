use glintshot_core::clipboard::{ClipboardError, ClipboardFormat, ClipboardWrite, PrivacyMarkers};

#[cfg(any(target_os = "windows", test))]
mod dib;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod win_write;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::PasteboardBackend;
#[cfg(target_os = "windows")]
pub use windows::WindowsClipboard;

pub const MAX_CLIPBOARD_ENTRY_BYTES: usize = 1 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryType {
    Png,
    Tiff,
    Text,
}

pub(crate) fn writable_entries<'a>(
    data: &ClipboardWrite<'a>,
) -> Result<Vec<(EntryType, &'a [u8])>, ClipboardError> {
    if data.markers != PrivacyMarkers::default() {
        return Err(ClipboardError::NotImplemented {
            operation: "clipboard_privacy_markers",
            milestone: "v0.4",
        });
    }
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
                _ => {
                    return Err(ClipboardError::NotImplemented {
                        operation: "clipboard_write_format",
                        milestone: "v0.4",
                    });
                }
            };
            match bytes.len() {
                0 => Err(ClipboardError::WriteRejected),
                len if len > MAX_CLIPBOARD_ENTRY_BYTES => Err(ClipboardError::TooLarge { len }),
                _ => Ok((kind, *bytes)),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn other_formats_are_not_implemented_before_v0_4() {
        let html = b"hello";
        assert_eq!(
            writable_entries(&write(vec![(ClipboardFormat::Html, html.as_slice())])),
            Err(ClipboardError::NotImplemented {
                operation: "clipboard_write_format",
                milestone: "v0.4"
            })
        );
    }

    #[test]
    fn privacy_markers_are_not_implemented_before_v0_4() {
        let png = [1_u8];
        let data = ClipboardWrite {
            entries: vec![(ClipboardFormat::Png, png.as_slice())],
            markers: PrivacyMarkers {
                concealed: true,
                ..PrivacyMarkers::default()
            },
        };
        assert_eq!(
            writable_entries(&data),
            Err(ClipboardError::NotImplemented {
                operation: "clipboard_privacy_markers",
                milestone: "v0.4"
            })
        );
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
