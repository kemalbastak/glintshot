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

    fn recognize(&self, _req: &OcrRequest<'_>) -> Result<OcrOutput, OcrError> {
        Err(PlatformError::Unsupported {
            operation: "ocr_recognize",
        }
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ocr_method_is_unsupported() {
        let rgba = [0_u8; 4];
        let request = OcrRequest {
            rgba: &rgba,
            width: 1,
            height: 1,
            languages: &[],
        };
        assert_eq!(
            UnsupportedOcr.supported_languages(),
            Err(OcrError::Platform(PlatformError::Unsupported {
                operation: "ocr_languages"
            }))
        );
        assert!(matches!(
            UnsupportedOcr.recognize(&request),
            Err(OcrError::Platform(PlatformError::Unsupported {
                operation: "ocr_recognize"
            }))
        ));
    }
}
