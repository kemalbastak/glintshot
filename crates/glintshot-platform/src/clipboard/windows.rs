use glintshot_core::clipboard::{
    ChangeToken, ClipboardBackend, ClipboardError, ClipboardFormat, ClipboardWrite,
};
use glintshot_core::errors::PlatformError;

#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedClipboard;

fn unsupported(operation: &'static str) -> ClipboardError {
    ClipboardError::Platform(PlatformError::Unsupported { operation })
}

impl ClipboardBackend for UnsupportedClipboard {
    fn change_token(&self) -> Result<ChangeToken, ClipboardError> {
        Err(unsupported("change_token"))
    }

    fn available_formats(&self) -> Result<Vec<ClipboardFormat>, ClipboardError> {
        Err(unsupported("available_formats"))
    }

    fn read(
        &self,
        _format: &ClipboardFormat,
        _max_len: usize,
    ) -> Result<Option<Vec<u8>>, ClipboardError> {
        Err(unsupported("clipboard_read"))
    }

    fn write(&self, _data: &ClipboardWrite<'_>) -> Result<ChangeToken, ClipboardError> {
        Err(unsupported("clipboard_write"))
    }
}

#[cfg(test)]
mod tests {
    use glintshot_core::clipboard::PrivacyMarkers;

    use super::*;

    #[test]
    fn every_clipboard_method_is_unsupported() {
        let clipboard = UnsupportedClipboard;
        let png = [1_u8, 2, 3];
        let write = ClipboardWrite {
            entries: vec![(ClipboardFormat::Png, png.as_slice())],
            markers: PrivacyMarkers::default(),
        };
        assert_eq!(clipboard.change_token(), Err(unsupported("change_token")));
        assert_eq!(
            clipboard.available_formats(),
            Err(unsupported("available_formats"))
        );
        assert_eq!(
            clipboard.read(&ClipboardFormat::Png, 10),
            Err(unsupported("clipboard_read"))
        );
        assert_eq!(clipboard.write(&write), Err(unsupported("clipboard_write")));
    }
}
