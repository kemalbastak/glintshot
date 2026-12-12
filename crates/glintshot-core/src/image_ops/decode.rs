use std::io::Cursor;

use image::codecs::png::PngDecoder;
use image::{DynamicImage, ImageDecoder, ImageError};

use super::{ImageOpsError, check_pixel_budget};

fn decode_failed(error: ImageError) -> ImageOpsError {
    tracing::warn!(code = "decode_failed", format = "png", error = %error);
    ImageOpsError::Encode { format: "png" }
}

pub(crate) fn decode_png(png: &[u8]) -> Result<(Vec<u8>, u32, u32), ImageOpsError> {
    let decoder = PngDecoder::new(Cursor::new(png)).map_err(decode_failed)?;
    let (width, height) = decoder.dimensions();
    check_pixel_budget(u64::from(width) * u64::from(height))?;
    let rgba = DynamicImage::from_decoder(decoder)
        .map_err(decode_failed)?
        .into_rgba8()
        .into_raw();
    Ok((rgba, width, height))
}
