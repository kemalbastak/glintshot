use std::fmt::Display;
use std::io::Cursor;

use image::codecs::png::PngDecoder;
use image::codecs::tiff::TiffDecoder;
use image::{DynamicImage, ExtendedColorType, ImageBuffer, ImageDecoder, ImageResult, Limits};
use tiff::decoder::{Decoder, DecodingResult};

use super::{BYTES_PER_PIXEL, ImageOpsError, MAX_TOTAL_PIXELS, check_pixel_budget};

const MAX_DECODED_BYTES: u64 = MAX_TOTAL_PIXELS * BYTES_PER_PIXEL as u64;
const TIFF_WORK_BYTES: u64 = 128 * 1024 * 1024;
const TIFF_MAX_ALLOC: u64 = MAX_DECODED_BYTES + TIFF_WORK_BYTES;

fn decode_failed<E: Display>(format: &'static str) -> impl Fn(E) -> ImageOpsError {
    move |error| {
        tracing::warn!(code = "decode_failed", format, error = %error);
        ImageOpsError::Encode { format }
    }
}

fn within_budget<D: ImageDecoder>(
    opened: ImageResult<D>,
    format: &'static str,
) -> Result<D, ImageOpsError> {
    let decoder = opened.map_err(decode_failed(format))?;
    let (width, height) = decoder.dimensions();
    let pixels = u64::from(width) * u64::from(height);
    check_pixel_budget(pixels)?;
    if decoder.total_bytes() > MAX_DECODED_BYTES {
        return Err(ImageOpsError::TooLarge { pixels });
    }
    Ok(decoder)
}

fn open_png(png: &[u8]) -> Result<PngDecoder<Cursor<&[u8]>>, ImageOpsError> {
    within_budget(PngDecoder::new(Cursor::new(png)), "png")
}

fn png_image(png: &[u8]) -> Result<DynamicImage, ImageOpsError> {
    DynamicImage::from_decoder(open_png(png)?).map_err(decode_failed("png"))
}

fn tiff_image(tiff: &[u8]) -> Result<DynamicImage, ImageOpsError> {
    let mut decoder = within_budget(TiffDecoder::new(Cursor::new(tiff)), "tiff")?;
    if let Some(image) = uncopied_tiff(tiff, &decoder)? {
        return Ok(image);
    }
    let mut limits = Limits::no_limits();
    limits.max_alloc = Some(TIFF_MAX_ALLOC);
    decoder.set_limits(limits).map_err(decode_failed("tiff"))?;
    DynamicImage::from_decoder(decoder).map_err(decode_failed("tiff"))
}

fn uncopied_tiff(
    tiff: &[u8],
    header: &impl ImageDecoder,
) -> Result<Option<DynamicImage>, ImageOpsError> {
    use ExtendedColorType::{Rgb8, Rgb16, Rgba8, Rgba16};
    let color = header.original_color_type();
    if !matches!(color, Rgb8 | Rgb16 | Rgba8 | Rgba16) {
        return Ok(None);
    }
    let mut limits = tiff::decoder::Limits::default();
    limits.decoding_buffer_size = header.total_bytes() as usize;
    limits.intermediate_buffer_size = (TIFF_MAX_ALLOC - header.total_bytes()) as usize;
    limits.ifd_value_size = limits.intermediate_buffer_size;
    let mut decoder = Decoder::new(Cursor::new(tiff))
        .map_err(decode_failed("tiff"))?
        .with_limits(limits);
    let layout = decoder
        .image_buffer_layout()
        .map_err(decode_failed("tiff"))?;
    if layout.planes > 1 {
        return Ok(None);
    }
    let (width, height) = header.dimensions();
    let image = match (color, decoder.read_image().map_err(decode_failed("tiff"))?) {
        (Rgb8, DecodingResult::U8(samples)) => {
            ImageBuffer::from_raw(width, height, samples).map(DynamicImage::ImageRgb8)
        }
        (Rgba8, DecodingResult::U8(samples)) => {
            ImageBuffer::from_raw(width, height, samples).map(DynamicImage::ImageRgba8)
        }
        (Rgb16, DecodingResult::U16(samples)) => {
            ImageBuffer::from_raw(width, height, samples).map(DynamicImage::ImageRgb16)
        }
        (Rgba16, DecodingResult::U16(samples)) => {
            ImageBuffer::from_raw(width, height, samples).map(DynamicImage::ImageRgba16)
        }
        _ => None,
    };
    image
        .map(Some)
        .ok_or_else(|| decode_failed("tiff")("unexpected samples"))
}

fn pixels_of(
    source: impl AsRef<[u8]>,
    decode: impl FnOnce(&[u8]) -> Result<DynamicImage, ImageOpsError>,
) -> Result<(Vec<u8>, u32, u32), ImageOpsError> {
    let image = decode(source.as_ref())?;
    drop(source);
    let (width, height) = (image.width(), image.height());
    Ok((image.into_rgba8().into_raw(), width, height))
}

pub(crate) fn png_size(png: &[u8]) -> Result<(u32, u32), ImageOpsError> {
    open_png(png).map(|decoder| decoder.dimensions())
}

pub fn decode_png(png: impl AsRef<[u8]>) -> Result<(Vec<u8>, u32, u32), ImageOpsError> {
    pixels_of(png, png_image)
}

pub fn decode_tiff(tiff: impl AsRef<[u8]>) -> Result<(Vec<u8>, u32, u32), ImageOpsError> {
    pixels_of(tiff, tiff_image)
}

#[cfg(test)]
mod tests {
    use image::codecs::png::PngEncoder;
    use image::codecs::tiff::TiffEncoder;
    use image::{ExtendedColorType, ImageEncoder};

    use super::*;
    use crate::image_ops::{MAX_TOTAL_PIXELS, encode_tiff};

    const WIDTH_TAG: u16 = 256;
    const HEIGHT_TAG: u16 = 257;
    const ROWS_PER_STRIP_TAG: u16 = 278;

    fn with_header_size(mut tiff: Vec<u8>, width: u32, height: u32) -> Vec<u8> {
        let directory = u32::from_le_bytes(tiff[4..8].try_into().unwrap()) as usize;
        let entries = usize::from(u16::from_le_bytes(
            tiff[directory..directory + 2].try_into().unwrap(),
        ));
        for entry in 0..entries {
            let at = directory + 2 + entry * 12;
            let value = match u16::from_le_bytes(tiff[at..at + 2].try_into().unwrap()) {
                WIDTH_TAG => width,
                HEIGHT_TAG | ROWS_PER_STRIP_TAG => height,
                _ => continue,
            };
            tiff[at + 8..at + 12].copy_from_slice(&value.to_le_bytes());
        }
        tiff
    }

    #[test]
    fn tiff_decodes_to_the_pixels_it_was_made_from() {
        let rgba: Vec<u8> = (0..24).collect();
        let tiff = encode_tiff(&rgba, 3, 2).unwrap();
        assert_eq!(decode_tiff(&tiff), Ok((rgba, 3, 2)));
    }

    #[test]
    fn tiff_above_the_pixel_budget_is_refused_by_its_header() {
        let tiff = encode_tiff(&[7; 4], 1, 1).unwrap();
        let (width, height) = (20_000, 10_001);
        let pixels = u64::from(width) * u64::from(height);
        assert!(pixels > MAX_TOTAL_PIXELS);
        assert_eq!(
            decode_tiff(with_header_size(tiff.clone(), width, height)),
            Err(ImageOpsError::TooLarge { pixels })
        );
        assert_eq!(decode_tiff(&tiff), Ok((vec![7; 4], 1, 1)));
    }

    fn crc32(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(u32::MAX, |crc, byte| {
            (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
                (crc >> 1) ^ (0xedb8_8320 * (crc & 1))
            })
        })
    }

    fn png_claiming(color: ExtendedColorType, width: u32, height: u32) -> Vec<u8> {
        let mut png = Vec::new();
        let pixel = vec![7; usize::from(color.bits_per_pixel() / 8)];
        PngEncoder::new(&mut png)
            .write_image(&pixel, 1, 1, color)
            .unwrap();
        png[16..20].copy_from_slice(&width.to_be_bytes());
        png[20..24].copy_from_slice(&height.to_be_bytes());
        let crc = crc32(&png[12..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        png
    }

    fn tiff_claiming(color: ExtendedColorType, width: u32, height: u32) -> Vec<u8> {
        let mut tiff = Cursor::new(Vec::new());
        let pixel = vec![7; usize::from(color.bits_per_pixel() / 8)];
        TiffEncoder::new(&mut tiff)
            .write_image(&pixel, 1, 1, color)
            .unwrap();
        with_header_size(tiff.into_inner(), width, height)
    }

    #[test]
    fn an_image_is_bounded_by_its_decoded_bytes() {
        use ExtendedColorType::{Rgba8, Rgba16};
        for (color, width, is_too_large) in [
            (Rgba16, 10_000, false),
            (Rgba16, 10_001, true),
            (Rgba8, 10_001, false),
        ] {
            let refused = |format| {
                Err(if is_too_large {
                    ImageOpsError::TooLarge {
                        pixels: u64::from(width) * 10_000,
                    }
                } else {
                    ImageOpsError::Encode { format }
                })
            };
            let png = png_claiming(color, width, 10_000);
            assert_eq!(decode_png(&png), refused("png"), "{color:?} {width}");
            let tiff = tiff_claiming(color, width, 10_000);
            assert_eq!(decode_tiff(&tiff), refused("tiff"), "{color:?} {width}");
        }
    }

    #[test]
    fn tiff_keeps_its_pixels_in_every_color_type() {
        use ExtendedColorType::{L8, Rgb8, Rgb16, Rgba16};
        let deep = |levels: &[u16]| -> Vec<u8> {
            levels
                .iter()
                .flat_map(|level| level.to_ne_bytes())
                .collect()
        };
        for (color, samples, expected) in [
            (L8, vec![9, 200], [9, 9, 9, 255, 200, 200, 200, 255]),
            (Rgb8, vec![1, 2, 3, 4, 5, 6], [1, 2, 3, 255, 4, 5, 6, 255]),
            (
                Rgb16,
                deep(&[257, 514, 771, 1_028, 1_285, 65_535]),
                [1, 2, 3, 255, 4, 5, 255, 255],
            ),
            (
                Rgba16,
                deep(&[257, 514, 771, 1_028, 1_285, 1_542, 1_799, 65_535]),
                [1, 2, 3, 4, 5, 6, 7, 255],
            ),
        ] {
            let mut tiff = Cursor::new(Vec::new());
            TiffEncoder::new(&mut tiff)
                .write_image(&samples, 2, 1, color)
                .unwrap();
            let decoded = decode_tiff(tiff.get_ref());
            assert_eq!(decoded, Ok((expected.to_vec(), 2, 1)), "{color:?}");
        }
    }

    fn planar_tiff() -> Vec<u8> {
        const SHORT: u32 = 3;
        const LONG: u32 = 4;
        let bits: [u16; 3] = [8; 3];
        let offsets: [u32; 3] = [40, 42, 44];
        let lengths: [u32; 3] = [2; 3];
        let directory: [(u32, u32, u32, u32); 10] = [
            (256, LONG, 1, 2),
            (257, LONG, 1, 1),
            (258, SHORT, 3, 8),
            (259, SHORT, 1, 1),
            (262, SHORT, 1, 2),
            (273, LONG, 3, 16),
            (277, SHORT, 1, 3),
            (278, LONG, 1, 1),
            (279, LONG, 3, 28),
            (284, SHORT, 1, 2),
        ];
        let mut tiff = b"II*\0\x2e\0\0\0".to_vec();
        tiff.extend(bits.iter().flat_map(|bits| bits.to_le_bytes()));
        tiff.extend([0; 2]);
        tiff.extend(offsets.iter().flat_map(|offset| offset.to_le_bytes()));
        tiff.extend(lengths.iter().flat_map(|length| length.to_le_bytes()));
        tiff.extend([1, 4, 2, 5, 3, 6]);
        tiff.extend((directory.len() as u16).to_le_bytes());
        for (tag, kind, count, value) in directory {
            tiff.extend((tag | kind << 16).to_le_bytes());
            tiff.extend(count.to_le_bytes());
            tiff.extend(value.to_le_bytes());
        }
        tiff.extend([0; 4]);
        tiff
    }

    #[test]
    fn tiff_with_a_plane_per_color_keeps_its_pixels() {
        let pixels = vec![1, 2, 3, 255, 4, 5, 6, 255];
        assert_eq!(decode_tiff(planar_tiff()), Ok((pixels, 2, 1)));
    }

    #[test]
    fn tiff_above_256_mib_of_pixels_is_decoded() {
        let edge = 8_200;
        let rgba = vec![7; edge as usize * edge as usize * 4];
        let tiff = encode_tiff(&rgba, edge, edge).unwrap();
        let (pixels, width, height) = decode_tiff(&tiff).unwrap();
        assert_eq!((width, height), (edge, edge));
        assert!(pixels == rgba);
    }

    #[test]
    fn bytes_that_are_no_tiff_are_refused() {
        assert_eq!(
            decode_tiff(b"II*\0SENTINEL"),
            Err(ImageOpsError::Encode { format: "tiff" })
        );
    }
}
