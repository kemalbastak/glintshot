use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};

use crate::geometry::PhysSize;

use super::{ImageOpsError, validate_rgba};

fn resize_failed<E: std::fmt::Display>(error: E) -> ImageOpsError {
    tracing::warn!(code = "resize_failed", error = %error);
    ImageOpsError::Encode { format: "resize" }
}

pub fn resize(
    rgba: &[u8],
    width: u32,
    height: u32,
    target: PhysSize,
) -> Result<Vec<u8>, ImageOpsError> {
    validate_rgba(rgba, width, height)?;
    if target.width == 0 || target.height == 0 {
        return Err(ImageOpsError::ZeroSize);
    }
    let source = ImageRef::new(width, height, rgba, PixelType::U8x4).map_err(resize_failed)?;
    let mut scaled = Image::new(target.width, target.height, PixelType::U8x4);
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear));
    Resizer::new()
        .resize(&source, &mut scaled, &options)
        .map_err(resize_failed)?;
    Ok(scaled.into_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width: u32, height: u32) -> PhysSize {
        PhysSize { width, height }
    }

    #[test]
    fn resize_blends_neighbours_and_keeps_flat_areas() {
        let columns: Vec<u8> = [0, 0, 200, 200]
            .map(|level| [level, level, level, 255])
            .concat()
            .repeat(4);
        let out = resize(&columns, 4, 4, size(2, 2)).unwrap();
        assert_eq!(out.len(), 16);
        assert_eq!(out[..4], out[8..12]);
        assert!(out[0] < out[4], "{out:?}");
        assert!(out.chunks(4).all(|p| p[3] == 255));
        let flat = resize(&[30, 140, 220, 255].repeat(24), 6, 4, size(3, 2)).unwrap();
        assert_eq!(flat, [30, 140, 220, 255].repeat(6));
    }

    #[test]
    fn resize_rejects_an_empty_target_and_a_bad_buffer() {
        assert_eq!(
            resize(&[0; 16], 2, 2, size(0, 1)),
            Err(ImageOpsError::ZeroSize)
        );
        assert_eq!(
            resize(&[0; 15], 2, 2, size(1, 1)),
            Err(ImageOpsError::BadBuffer {
                expected: 16,
                actual: 15
            })
        );
    }
}
