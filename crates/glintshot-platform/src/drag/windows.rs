use std::path::Path;

use glintshot_core::drag_out::{DragEnd, DragError, DragPreview, DragSource};
use glintshot_core::errors::PlatformError;

#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedDragSource;

impl DragSource for UnsupportedDragSource {
    fn is_active(&self) -> bool {
        false
    }

    fn begin(
        &self,
        _file: &Path,
        _preview: &DragPreview,
        _on_end: Box<dyn FnOnce(DragEnd) + Send>,
    ) -> Result<(), DragError> {
        Err(DragError::Platform(PlatformError::Unsupported {
            operation: "drag",
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use glintshot_core::geometry::{LogicalPoint, LogicalSize};

    use super::*;

    #[test]
    fn a_drag_is_unsupported_and_never_reports_an_end() {
        let preview = DragPreview {
            png: Vec::new(),
            size: LogicalSize {
                width: 1.0,
                height: 1.0,
            },
            origin: LogicalPoint { x: 0.0, y: 0.0 },
        };
        let ended = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ended);
        let begun = UnsupportedDragSource.begin(
            Path::new("a.png"),
            &preview,
            Box::new(move |_| flag.store(true, Ordering::SeqCst)),
        );
        assert_eq!(
            begun,
            Err(DragError::Platform(PlatformError::Unsupported {
                operation: "drag"
            }))
        );
        assert!(!UnsupportedDragSource.is_active());
        assert!(!ended.load(Ordering::SeqCst));
    }
}
