use glintshot_core::errors::PlatformError;
use glintshot_core::ocr::{OcrEngine, OcrError, OcrOutput, OcrRequest};

#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedOcr;

impl OcrEngine for UnsupportedOcr {
    fn supported_languages(&self) -> Result<Vec<String>, OcrError> {
        Err(PlatformError::Unsupported {
            operation: "ocr_languages",
        }
        .into())
    }

    fn max_side(&self) -> Result<u32, OcrError> {
        Err(PlatformError::Unsupported {
            operation: "ocr_max_side",
        }
        .into())
    }

    fn recognize(
        &self,
        _req: &OcrRequest<'_>,
        _cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<OcrOutput, OcrError> {
        Err(PlatformError::Unsupported {
            operation: "ocr_recognize",
        }
        .into())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glintshot_core::geometry::PhysRect;

    use super::*;

    #[test]
    fn every_ocr_method_is_unsupported() {
        let pixels = Arc::new(vec![0_u8; 4]);
        let request = OcrRequest {
            pixels: &pixels,
            stride: 4,
            tile: PhysRect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            languages: &[],
            word_seams: &[],
        };
        assert_eq!(
            UnsupportedOcr.supported_languages(),
            Err(OcrError::Platform(PlatformError::Unsupported {
                operation: "ocr_languages"
            }))
        );
        assert_eq!(
            UnsupportedOcr.max_side(),
            Err(OcrError::Platform(PlatformError::Unsupported {
                operation: "ocr_max_side"
            }))
        );
        assert_eq!(
            UnsupportedOcr.recognize(&request, &|| false),
            Err(OcrError::Platform(PlatformError::Unsupported {
                operation: "ocr_recognize"
            }))
        );
    }
}
