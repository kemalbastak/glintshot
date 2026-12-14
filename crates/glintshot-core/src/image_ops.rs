mod color;
mod decode;
mod encode;
mod resize;
mod thumbnail;

use crate::geometry::{PhysRect, PhysSize, clamp_rect};

pub use color::{display_p3_to_srgb_in_place, display_p3_to_srgb_pixel};
pub(crate) use decode::png_size;
pub use decode::{decode_png, decode_tiff};
pub use encode::{encode, encode_png, encode_tiff};
pub use resize::resize;
pub use thumbnail::thumbnail;

pub const MAX_TOTAL_PIXELS: u64 = 200_000_000;

const BYTES_PER_PIXEL: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpg,
    Webp,
}

impl ImageFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpg => "jpg",
            Self::Webp => "webp",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PngSpeed {
    Fast,
    Default,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ImageOpsError {
    #[error("pixel buffer has {actual} bytes, expected {expected}")]
    BadBuffer { expected: usize, actual: usize },
    #[error("{format} encoding failed")]
    Encode { format: &'static str },
    #[error("image has a zero size")]
    ZeroSize,
    #[error("image has {pixels} pixels, above the limit")]
    TooLarge { pixels: u64 },
}

pub fn check_pixel_budget(pixels: u64) -> Result<(), ImageOpsError> {
    if pixels > MAX_TOTAL_PIXELS {
        return Err(ImageOpsError::TooLarge { pixels });
    }
    Ok(())
}

pub(crate) fn rows_of(rgba: &[u8], width: u32) -> Result<u32, ImageOpsError> {
    let row_bytes = width as usize * BYTES_PER_PIXEL;
    if row_bytes == 0 || rgba.is_empty() {
        return Err(ImageOpsError::ZeroSize);
    }
    if !rgba.len().is_multiple_of(row_bytes) {
        return Err(ImageOpsError::BadBuffer {
            expected: rgba.len().div_ceil(row_bytes) * row_bytes,
            actual: rgba.len(),
        });
    }
    let rows = u32::try_from(rgba.len() / row_bytes).map_err(|_| ImageOpsError::TooLarge {
        pixels: (rgba.len() / BYTES_PER_PIXEL) as u64,
    })?;
    validate_rgba(rgba, width, rows)?;
    Ok(rows)
}

pub(crate) fn validate_rgba(rgba: &[u8], width: u32, height: u32) -> Result<(), ImageOpsError> {
    if width == 0 || height == 0 {
        return Err(ImageOpsError::ZeroSize);
    }
    let pixels = u64::from(width) * u64::from(height);
    check_pixel_budget(pixels)?;
    let expected = pixels as usize * BYTES_PER_PIXEL;
    if rgba.len() != expected {
        return Err(ImageOpsError::BadBuffer {
            expected,
            actual: rgba.len(),
        });
    }
    Ok(())
}

pub fn crop(rgba: &[u8], width: u32, rect: PhysRect) -> Result<Vec<u8>, ImageOpsError> {
    let height = rows_of(rgba, width)?;
    let area = clamp_rect(rect, PhysSize { width, height });
    if area.width == 0 || area.height == 0 {
        return Err(ImageOpsError::ZeroSize);
    }
    let row_bytes = width as usize * BYTES_PER_PIXEL;
    let start = area.x as usize * BYTES_PER_PIXEL;
    let len = area.width as usize * BYTES_PER_PIXEL;
    let top = area.y as usize;
    let mut out = Vec::with_capacity(len * area.height as usize);
    for row in rgba
        .chunks_exact(row_bytes)
        .skip(top)
        .take(area.height as usize)
    {
        out.extend_from_slice(&row[start..start + len]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_200m_ok_200m1_err() {
        assert_eq!(check_pixel_budget(200_000_000), Ok(()));
        assert_eq!(
            check_pixel_budget(200_000_001),
            Err(ImageOpsError::TooLarge {
                pixels: 200_000_001
            })
        );
        assert_eq!(
            validate_rgba(&[], 20_000, 10_001),
            Err(ImageOpsError::TooLarge {
                pixels: 200_020_000
            })
        );
    }

    fn numbered(width: u32, height: u32) -> Vec<u8> {
        (0..width * height)
            .flat_map(|i| [i as u8, (i >> 8) as u8, 7, 255])
            .collect()
    }

    #[test]
    fn crop_copies_rows_and_clamps_to_image() {
        let image = numbered(4, 3);
        let inner = crop(
            &image,
            4,
            PhysRect {
                x: 1,
                y: 1,
                width: 2,
                height: 2,
            },
        )
        .unwrap();
        let pixel_ids: Vec<u8> = inner.chunks(4).map(|p| p[0]).collect();
        assert_eq!(pixel_ids, [5, 6, 9, 10]);

        let clamped = crop(
            &image,
            4,
            PhysRect {
                x: 3,
                y: -1,
                width: 5,
                height: 2,
            },
        )
        .unwrap();
        assert_eq!(clamped, image[12..16]);

        let outside = PhysRect {
            x: 9,
            y: 0,
            width: 2,
            height: 2,
        };
        assert_eq!(crop(&image, 4, outside), Err(ImageOpsError::ZeroSize));
        assert_eq!(
            crop(&image[..47], 4, outside),
            Err(ImageOpsError::BadBuffer {
                expected: 48,
                actual: 47
            })
        );
    }
}
