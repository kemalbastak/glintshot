use std::io::Cursor;

use image::codecs::png::PngDecoder;
use image::codecs::tiff::TiffDecoder;
use image::{DynamicImage, ImageDecoder, ImageError, ImageResult};

use super::{ImageOpsError, check_pixel_budget};

fn decode_failed(format: &'static str) -> impl Fn(ImageError) -> ImageOpsError {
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
    check_pixel_budget(u64::from(width) * u64::from(height))?;
    Ok(decoder)
}

fn open_png(png: &[u8]) -> Result<PngDecoder<Cursor<&[u8]>>, ImageOpsError> {
    within_budget(PngDecoder::new(Cursor::new(png)), "png")
}

fn pixels_of(
    decoder: impl ImageDecoder,
    format: &'static str,
) -> Result<(Vec<u8>, u32, u32), ImageOpsError> {
    let (width, height) = decoder.dimensions();
    let rgba = DynamicImage::from_decoder(decoder)
        .map_err(decode_failed(format))?
        .into_rgba8()
        .into_raw();
    Ok((rgba, width, height))
}

pub(crate) fn png_size(png: &[u8]) -> Result<(u32, u32), ImageOpsError> {
    open_png(png).map(|decoder| decoder.dimensions())
}

pub fn decode_png(png: &[u8]) -> Result<(Vec<u8>, u32, u32), ImageOpsError> {
    pixels_of(open_png(png)?, "png")
}

pub fn decode_tiff(tiff: &[u8]) -> Result<(Vec<u8>, u32, u32), ImageOpsError> {
    let decoder = within_budget(TiffDecoder::new(Cursor::new(tiff)), "tiff")?;
    pixels_of(decoder, "tiff")
}

#[cfg(test)]
mod tests {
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
            decode_tiff(&with_header_size(tiff.clone(), width, height)),
            Err(ImageOpsError::TooLarge { pixels })
        );
        assert_eq!(decode_tiff(&tiff), Ok((vec![7; 4], 1, 1)));
    }

    #[test]
    fn bytes_that_are_no_tiff_are_refused() {
        assert_eq!(
            decode_tiff(b"II*\0SENTINEL"),
            Err(ImageOpsError::Encode { format: "tiff" })
        );
    }
}
