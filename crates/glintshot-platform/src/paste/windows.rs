use glintshot_core::clipboard::{PasteError, PasteInjector, PasteMode};
use glintshot_core::errors::PlatformError;
use glintshot_core::system::AppIdentity;

#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedPaste;

impl PasteInjector for UnsupportedPaste {
    fn is_available(&self) -> Result<bool, PasteError> {
        Err(PlatformError::Unsupported {
            operation: "paste_available",
        }
        .into())
    }

    fn paste(&self, _target: &AppIdentity, _mode: PasteMode) -> Result<(), PasteError> {
        Err(PlatformError::Unsupported { operation: "paste" }.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_paste_method_is_unsupported() {
        let target = AppIdentity {
            pid: 7,
            name: "Notes".to_owned(),
            bundle_id: None,
        };
        assert_eq!(
            UnsupportedPaste.is_available(),
            Err(PasteError::Platform(PlatformError::Unsupported {
                operation: "paste_available"
            }))
        );
        assert_eq!(
            UnsupportedPaste.paste(&target, PasteMode::Normal),
            Err(PasteError::Platform(PlatformError::Unsupported {
                operation: "paste"
            }))
        );
    }
}
