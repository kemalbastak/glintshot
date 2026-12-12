use std::io::Cursor;

use image::ImageReader;

use crate::geometry::PhysSize;
use crate::image_ops::ImageFormat;

pub const MAX_IMAGE_FILE_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_IMAGE_PIXELS: u64 = 50_000_000;
pub const MAX_IMAGE_DIM: u32 = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ImageProbeError {
    #[error("not a png, jpeg or webp image")]
    Format,
    #[error("image of {width}x{height} pixels is above the limit")]
    TooLarge { width: u32, height: u32 },
    #[error("image header is damaged")]
    Corrupt,
}

fn accepted_format(guessed: Option<image::ImageFormat>) -> Option<ImageFormat> {
    match guessed? {
        image::ImageFormat::Png => Some(ImageFormat::Png),
        image::ImageFormat::Jpeg => Some(ImageFormat::Jpg),
        image::ImageFormat::WebP => Some(ImageFormat::Webp),
        _ => None,
    }
}

pub fn probe_image(bytes: &[u8]) -> Result<(ImageFormat, PhysSize), ImageProbeError> {
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| ImageProbeError::Corrupt)?;
    let format = accepted_format(reader.format()).ok_or(ImageProbeError::Format)?;
    let (width, height) = reader
        .into_dimensions()
        .map_err(|_| ImageProbeError::Corrupt)?;
    if width == 0 || height == 0 {
        return Err(ImageProbeError::Corrupt);
    }
    if width.max(height) > MAX_IMAGE_DIM || u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS
    {
        return Err(ImageProbeError::TooLarge { width, height });
    }
    Ok((format, PhysSize { width, height }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_ops::{encode, encode_tiff};

    const SIZE: PhysSize = PhysSize {
        width: 37,
        height: 23,
    };

    fn encoded(format: ImageFormat) -> Vec<u8> {
        let rgba = vec![128; (SIZE.width * SIZE.height * 4) as usize];
        encode(&rgba, SIZE.width, SIZE.height, format).unwrap()
    }

    fn jpeg_claiming(width: u16, height: u16) -> Vec<u8> {
        let mut jpeg = encoded(ImageFormat::Jpg);
        let frame = jpeg
            .windows(2)
            .position(|marker| marker == [0xff, 0xc0])
            .unwrap();
        jpeg[frame + 5..frame + 7].copy_from_slice(&height.to_be_bytes());
        jpeg[frame + 7..frame + 9].copy_from_slice(&width.to_be_bytes());
        jpeg
    }

    #[test]
    fn reads_format_and_size_of_png_jpeg_and_webp() {
        for format in [ImageFormat::Png, ImageFormat::Jpg, ImageFormat::Webp] {
            assert_eq!(probe_image(&encoded(format)), Ok((format, SIZE)));
        }
    }

    #[test]
    fn accepts_the_limits_and_refuses_one_pixel_more_from_the_header_alone() {
        let accepted = |width: u16, height: u16| {
            let size = PhysSize {
                width: width.into(),
                height: height.into(),
            };
            assert_eq!(
                probe_image(&jpeg_claiming(width, height)),
                Ok((ImageFormat::Jpg, size))
            );
        };
        accepted(10_000, 5_000);
        accepted(16_384, 1);
        accepted(1, 16_384);
        for (width, height) in [(3_561, 14_041), (16_385, 1), (1, 16_385), (65_000, 65_000)] {
            assert_eq!(
                probe_image(&jpeg_claiming(width, height)),
                Err(ImageProbeError::TooLarge {
                    width: width.into(),
                    height: height.into()
                })
            );
        }
        assert_eq!(MAX_IMAGE_PIXELS + 1, 3_561 * 14_041);
    }

    #[test]
    fn refuses_every_other_format() {
        let tiff = encode_tiff(&[9; 4], 1, 1).unwrap();
        for bytes in [
            b"GIF89a\x01\0\x01\0\0\0\0;".as_slice(),
            &tiff,
            b"<svg xmlns='http://www.w3.org/2000/svg'/>",
            b"",
        ] {
            assert_eq!(probe_image(bytes), Err(ImageProbeError::Format));
        }
    }

    #[test]
    fn refuses_a_header_that_is_cut_off_or_without_a_size() {
        for format in [ImageFormat::Png, ImageFormat::Jpg, ImageFormat::Webp] {
            assert_eq!(
                probe_image(&encoded(format)[..18]),
                Err(ImageProbeError::Corrupt),
                "{format:?}"
            );
        }
        for (width, height) in [(0, 23), (37, 0)] {
            assert_eq!(
                probe_image(&jpeg_claiming(width, height)),
                Err(ImageProbeError::Corrupt)
            );
        }
    }

    #[test]
    fn allows_files_up_to_128_mib() {
        assert_eq!(MAX_IMAGE_FILE_BYTES, 134_217_728);
    }
}
