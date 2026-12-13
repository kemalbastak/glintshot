use std::sync::Arc;

use glintshot_core::clipboard::{
    ChangeToken, ClipboardBackend, ClipboardError, ClipboardFormat, ClipboardWrite,
};
use glintshot_core::spans::SPAN_CLIPBOARD_WRITE;
use objc2_app_kit::{
    NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardTypeTIFF,
};
use objc2_foundation::NSData;

use super::{EntryType, writable_entries};
use crate::main_thread::{MainThreadRunner, on_main};

pub struct PasteboardBackend {
    runner: Arc<dyn MainThreadRunner>,
}

impl PasteboardBackend {
    pub fn new(runner: Arc<dyn MainThreadRunner>) -> Self {
        Self { runner }
    }
}

fn write_to(
    pasteboard: &NSPasteboard,
    entries: Vec<(EntryType, Vec<u8>)>,
) -> Result<ChangeToken, ClipboardError> {
    pasteboard.clearContents();
    for (kind, bytes) in entries {
        let data = NSData::from_vec(bytes);
        let pasteboard_type = match kind {
            EntryType::Png => unsafe { NSPasteboardTypePNG },
            EntryType::Tiff => unsafe { NSPasteboardTypeTIFF },
            EntryType::Text => unsafe { NSPasteboardTypeString },
        };
        if !pasteboard.setData_forType(Some(&data), pasteboard_type) {
            return Err(ClipboardError::WriteRejected);
        }
    }
    Ok(ChangeToken(pasteboard.changeCount() as i64))
}

impl ClipboardBackend for PasteboardBackend {
    fn change_token(&self) -> Result<ChangeToken, ClipboardError> {
        let count = on_main(self.runner.as_ref(), "clipboard_change_token", || {
            NSPasteboard::generalPasteboard().changeCount()
        })?;
        Ok(ChangeToken(count as i64))
    }

    fn available_formats(&self) -> Result<Vec<ClipboardFormat>, ClipboardError> {
        Err(ClipboardError::NotImplemented {
            operation: "available_formats",
            milestone: "v0.4",
        })
    }

    fn read(
        &self,
        _format: &ClipboardFormat,
        _max_len: usize,
    ) -> Result<Option<Vec<u8>>, ClipboardError> {
        Err(ClipboardError::NotImplemented {
            operation: "clipboard_read",
            milestone: "v0.4",
        })
    }

    fn write(&self, data: &ClipboardWrite<'_>) -> Result<ChangeToken, ClipboardError> {
        let entries: Vec<(EntryType, Vec<u8>)> = writable_entries(data)?
            .into_iter()
            .map(|(kind, bytes)| (kind, bytes.to_vec()))
            .collect();
        let span = tracing::info_span!(SPAN_CLIPBOARD_WRITE, entries = entries.len());
        let _entered = span.enter();
        on_main(self.runner.as_ref(), "clipboard_write", move || {
            write_to(&NSPasteboard::generalPasteboard(), entries)
        })?
    }
}

#[cfg(test)]
mod tests {
    use objc2_foundation::NSString;

    use super::*;
    use crate::main_thread::{MainJob, QueuedRunner};

    fn backend() -> PasteboardBackend {
        PasteboardBackend::new(Arc::new(QueuedRunner::new(
            Arc::new(|job: MainJob| {
                job();
                Ok(())
            }),
            Arc::new(|| true),
        )))
    }

    #[test]
    fn reads_are_not_implemented_before_v0_4() {
        let clipboard = backend();
        assert_eq!(
            clipboard.available_formats(),
            Err(ClipboardError::NotImplemented {
                operation: "available_formats",
                milestone: "v0.4"
            })
        );
        assert_eq!(
            clipboard.read(&ClipboardFormat::Png, 10),
            Err(ClipboardError::NotImplemented {
                operation: "clipboard_read",
                milestone: "v0.4"
            })
        );
    }

    #[test]
    fn invalid_writes_never_reach_the_pasteboard() {
        let before = backend().change_token().unwrap();
        let html = b"hello";
        let data = ClipboardWrite {
            entries: vec![(ClipboardFormat::Html, html.as_slice())],
            markers: Default::default(),
        };
        assert!(backend().write(&data).is_err());
        assert_eq!(backend().change_token().unwrap(), before);
    }

    #[test]
    fn text_is_offered_as_a_string_and_replaces_what_was_there() {
        let pasteboard = NSPasteboard::pasteboardWithName(&NSString::from_str("glintshot-test"));
        let image = vec![(EntryType::Png, vec![1, 2, 3])];
        write_to(&pasteboard, image).unwrap();
        let text = "ışık\nl2";
        write_to(&pasteboard, vec![(EntryType::Text, text.into())]).unwrap();

        let read = pasteboard.stringForType(unsafe { NSPasteboardTypeString });
        assert_eq!(read.unwrap().to_string(), text);
        assert!(
            pasteboard
                .dataForType(unsafe { NSPasteboardTypePNG })
                .is_none()
        );
        pasteboard.clearContents();
    }
}
