use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, MulDiv, PixelType, ResizeAlg, ResizeOptions, Resizer};

use crate::geometry::PhysSize;

use super::{ImageOpsError, validate_rgba};

fn resize_failed<E: std::fmt::Display>(error: E) -> ImageOpsError {
    tracing::warn!(code = "resize_failed", error = %error);
    ImageOpsError::Encode { format: "resize" }
}

pub fn resize(
    mut rgba: Vec<u8>,
    width: u32,
    height: u32,
    target: PhysSize,
) -> Result<Vec<u8>, ImageOpsError> {
    validate_rgba(&rgba, width, height)?;
    if target.width == 0 || target.height == 0 {
        return Err(ImageOpsError::ZeroSize);
    }
    if target == (PhysSize { width, height }) {
        return Ok(rgba);
    }
    let alpha = MulDiv::new();
    let mut source =
        Image::from_slice_u8(width, height, &mut rgba, PixelType::U8x4).map_err(resize_failed)?;
    alpha
        .multiply_alpha_inplace(&mut source)
        .map_err(resize_failed)?;
    let mut scaled = Image::new(target.width, target.height, PixelType::U8x4);
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear))
        .use_alpha(false);
    Resizer::new()
        .resize(&source, &mut scaled, &options)
        .map_err(resize_failed)?;
    drop(rgba);
    alpha
        .divide_alpha_inplace(&mut scaled)
        .map_err(resize_failed)?;
    Ok(scaled.into_vec())
}

#[cfg(test)]
mod tests {
    use fast_image_resize::images::ImageRef;

    use super::*;

    fn size(width: u32, height: u32) -> PhysSize {
        PhysSize { width, height }
    }

    fn library_resize(rgba: &[u8], from: PhysSize, to: PhysSize) -> Vec<u8> {
        let source = ImageRef::new(from.width, from.height, rgba, PixelType::U8x4).unwrap();
        let mut scaled = Image::new(to.width, to.height, PixelType::U8x4);
        let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear));
        Resizer::new()
            .resize(&source, &mut scaled, &options)
            .unwrap();
        scaled.into_vec()
    }

    #[test]
    fn resize_blends_neighbours_and_keeps_flat_areas() {
        let columns: Vec<u8> = [0, 0, 200, 200]
            .map(|level| [level, level, level, 255])
            .concat()
            .repeat(4);
        let out = resize(columns, 4, 4, size(2, 2)).unwrap();
        assert_eq!(out.len(), 16);
        assert_eq!(out[..4], out[8..12]);
        assert!(out[0] < out[4], "{out:?}");
        assert!(out.chunks(4).all(|p| p[3] == 255));
        let flat = resize([30, 140, 220, 255].repeat(24), 6, 4, size(3, 2)).unwrap();
        assert_eq!(flat, [30, 140, 220, 255].repeat(6));
    }

    #[test]
    fn resize_weighs_colours_by_their_alpha() {
        let mut state = 0x9e37_79b9_u32;
        let mut random = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()
        };
        let from = size(64, 48);
        let pixels: Vec<u8> = (0..64 * 48)
            .flat_map(|_| {
                let [red, green, blue, pick] = random();
                [red, green, blue, [0, 1, 128, 255][usize::from(pick % 4)]]
            })
            .collect();
        for to in [size(32, 24), size(41, 29), size(64, 20), from] {
            let expected = library_resize(&pixels, from, to);
            let out = resize(pixels.clone(), from.width, from.height, to).unwrap();
            assert_eq!(out.len(), expected.len(), "{to:?}");
            let furthest = out.iter().zip(&expected).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(furthest <= Some(1), "{to:?}: {furthest:?}");
        }
    }

    #[test]
    fn resize_rejects_an_empty_target_and_a_bad_buffer() {
        assert_eq!(
            resize(vec![0; 16], 2, 2, size(0, 1)),
            Err(ImageOpsError::ZeroSize)
        );
        assert_eq!(
            resize(vec![0; 15], 2, 2, size(1, 1)),
            Err(ImageOpsError::BadBuffer {
                expected: 16,
                actual: 15
            })
        );
    }
}
