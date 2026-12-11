use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};

use crate::geometry::PhysSize;

use super::{ImageOpsError, PngSpeed, encode_png, validate_rgba};

fn fit(width: u32, height: u32, max: PhysSize) -> PhysSize {
    let scale = (f64::from(max.width) / f64::from(width))
        .min(f64::from(max.height) / f64::from(height))
        .min(1.0);
    let side = |v: u32, limit: u32| ((f64::from(v) * scale).round() as u32).clamp(1, limit);
    PhysSize {
        width: side(width, max.width),
        height: side(height, max.height),
    }
}

fn resize_failed<E: std::fmt::Display>(error: E) -> ImageOpsError {
    tracing::warn!(code = "thumbnail_resize_failed", error = %error);
    ImageOpsError::Encode {
        format: "thumbnail",
    }
}

pub fn thumbnail(
    rgba: &[u8],
    width: u32,
    height: u32,
    max: PhysSize,
) -> Result<(Vec<u8>, PhysSize), ImageOpsError> {
    validate_rgba(rgba, width, height)?;
    if max.width == 0 || max.height == 0 {
        return Err(ImageOpsError::ZeroSize);
    }
    let target = fit(width, height, max);
    if target.width == width && target.height == height {
        return Ok((encode_png(rgba, width, height, PngSpeed::Fast)?, target));
    }
    let source = ImageRef::new(width, height, rgba, PixelType::U8x4).map_err(resize_failed)?;
    let mut scaled = Image::new(target.width, target.height, PixelType::U8x4);
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear));
    Resizer::new()
        .resize(&source, &mut scaled, &options)
        .map_err(resize_failed)?;
    let png = encode_png(scaled.buffer(), target.width, target.height, PngSpeed::Fast)?;
    Ok((png, target))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32) -> Vec<u8> {
        [30u8, 140, 220, 255].repeat((width * height) as usize)
    }

    fn size(width: u32, height: u32) -> PhysSize {
        PhysSize { width, height }
    }

    #[test]
    fn thumbnail_fits_box_and_keeps_aspect() {
        let cases = [
            ((512, 288), size(68, 34), size(60, 34)),
            ((300, 600), size(100, 100), size(50, 100)),
            ((1000, 3), size(100, 100), size(100, 1)),
            ((40, 20), size(340, 340), size(40, 20)),
        ];
        for ((width, height), max, expected) in cases {
            let (png, got) = thumbnail(&solid(width, height), width, height, max).unwrap();
            assert_eq!(got, expected, "{width}x{height} into {max:?}");
            let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
            assert_eq!(decoded.dimensions(), (expected.width, expected.height));
            assert_eq!(decoded.get_pixel(0, 0).0, [30, 140, 220, 255]);
        }
    }

    #[test]
    fn thumbnail_rejects_zero_box_and_bad_buffer() {
        assert_eq!(
            thumbnail(&solid(4, 4), 4, 4, size(0, 10)),
            Err(ImageOpsError::ZeroSize)
        );
        assert_eq!(
            thumbnail(&solid(4, 3), 4, 4, size(10, 10)),
            Err(ImageOpsError::BadBuffer {
                expected: 64,
                actual: 48
            })
        );
    }
}
