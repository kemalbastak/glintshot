use std::io::{self, Cursor, Write};

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::codecs::tiff::TiffEncoder;
use image::codecs::webp::WebPEncoder;
use image::{ExtendedColorType, ImageEncoder, ImageError};

use super::{BYTES_PER_PIXEL, ImageFormat, ImageOpsError, PngSpeed, validate_rgba};

const JPEG_QUALITY: u8 = 90;

fn encode_failed(format: &'static str) -> impl FnOnce(ImageError) -> ImageOpsError {
    move |error| {
        tracing::warn!(code = "encode_failed", format, error = %error);
        ImageOpsError::Encode { format }
    }
}

const SPARE_BYTES: usize = 64;

/// The encoder hands over all compressed pixels in one write and a few bytes after it. A plain
/// `Vec` doubles for those few bytes.
struct ExactBuffer(Vec<u8>);

impl Write for ExactBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.capacity() - self.0.len() < bytes.len() {
            self.0.reserve_exact(bytes.len() + SPARE_BYTES);
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn encode_png(
    rgba: &[u8],
    width: u32,
    height: u32,
    speed: PngSpeed,
) -> Result<Vec<u8>, ImageOpsError> {
    validate_rgba(rgba, width, height)?;
    let compression = match speed {
        PngSpeed::Fast => CompressionType::Fast,
        PngSpeed::Default => CompressionType::Default,
    };
    let mut out = ExactBuffer(Vec::new());
    PngEncoder::new_with_quality(&mut out, compression, FilterType::Adaptive)
        .write_image(rgba, width, height, ExtendedColorType::Rgba8)
        .map_err(encode_failed("png"))?;
    Ok(out.0)
}

pub fn encode(
    rgba: &[u8],
    width: u32,
    height: u32,
    format: ImageFormat,
) -> Result<Vec<u8>, ImageOpsError> {
    match format {
        ImageFormat::Png => encode_png(rgba, width, height, PngSpeed::Default),
        ImageFormat::Jpg => encode_jpeg(rgba, width, height),
        ImageFormat::Webp => encode_webp(rgba, width, height),
    }
}

fn encode_jpeg(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, ImageOpsError> {
    validate_rgba(rgba, width, height)?;
    let rgb: Vec<u8> = rgba
        .as_chunks::<BYTES_PER_PIXEL>()
        .0
        .iter()
        .flat_map(|px| [px[0], px[1], px[2]])
        .collect();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
        .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
        .map_err(encode_failed("jpeg"))?;
    Ok(out)
}

fn encode_webp(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, ImageOpsError> {
    validate_rgba(rgba, width, height)?;
    let mut out = Vec::new();
    WebPEncoder::new_lossless(&mut out)
        .write_image(rgba, width, height, ExtendedColorType::Rgba8)
        .map_err(encode_failed("webp"))?;
    Ok(out)
}

pub fn encode_tiff(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, ImageOpsError> {
    validate_rgba(rgba, width, height)?;
    let mut out = Cursor::new(Vec::new());
    TiffEncoder::new(&mut out)
        .write_image(rgba, width, height, ExtendedColorType::Rgba8)
        .map_err(encode_failed("tiff"))?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: u32 = 48;
    const HEIGHT: u32 = 32;

    fn gradient() -> Vec<u8> {
        (0..HEIGHT)
            .flat_map(|y| {
                (0..WIDTH).flat_map(move |x| [(x * 5) as u8, (y * 7) as u8, 128, (255 - x) as u8])
            })
            .collect()
    }

    fn decode(bytes: &[u8]) -> image::DynamicImage {
        image::load_from_memory(bytes).unwrap()
    }

    fn png_chunk_types(png: &[u8]) -> Vec<String> {
        let mut types = Vec::new();
        let mut at = 8;
        while at + 8 <= png.len() {
            let len = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
            types.push(String::from_utf8(png[at + 4..at + 8].to_vec()).unwrap());
            at += 12 + len;
        }
        types
    }

    #[test]
    fn png_signature() {
        let rgba = gradient();
        for speed in [PngSpeed::Fast, PngSpeed::Default] {
            let png = encode_png(&rgba, WIDTH, HEIGHT, speed).unwrap();
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
            assert_eq!(decode(&png).to_rgba8().into_raw(), rgba, "{speed:?}");
        }
        let via_format = encode(&rgba, WIDTH, HEIGHT, ImageFormat::Png).unwrap();
        assert_eq!(&via_format[..8], b"\x89PNG\r\n\x1a\n");
        let fast = encode_png(&rgba, WIDTH, HEIGHT, PngSpeed::Fast).unwrap();
        assert!(
            fast.len() > via_format.len(),
            "{} {}",
            fast.len(),
            via_format.len()
        );
    }

    #[test]
    fn png_has_only_critical_chunks() {
        let rgba = gradient();
        for speed in [PngSpeed::Fast, PngSpeed::Default] {
            let png = encode_png(&rgba, WIDTH, HEIGHT, speed).unwrap();
            let types = png_chunk_types(&png);
            assert_eq!(types.first().map(String::as_str), Some("IHDR"));
            assert_eq!(types.last().map(String::as_str), Some("IEND"));
            assert!(
                types
                    .iter()
                    .all(|t| matches!(t.as_str(), "IHDR" | "IDAT" | "IEND")),
                "{types:?}"
            );
        }
    }

    fn first_luma_quant_value(jpeg: &[u8]) -> u8 {
        let at = jpeg.windows(2).position(|w| w == [0xFF, 0xDB]).unwrap();
        jpeg[at + 5]
    }

    #[test]
    fn jpeg_q90_decodes() {
        let rgba = gradient();
        let jpeg = encode(&rgba, WIDTH, HEIGHT, ImageFormat::Jpg).unwrap();
        assert_eq!(&jpeg[..3], [0xFF, 0xD8, 0xFF]);
        assert_eq!(first_luma_quant_value(&jpeg), 3);
        let decoded = decode(&jpeg);
        assert_eq!((decoded.width(), decoded.height()), (WIDTH, HEIGHT));
        assert!(!decoded.color().has_alpha());
        let rgb = decoded.to_rgb8().into_raw();
        let source_rgb: Vec<u8> = rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        let total_error: u64 = rgb
            .iter()
            .zip(&source_rgb)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum();
        assert!(total_error / (rgb.len() as u64) <= 3, "{total_error}");
    }

    #[test]
    fn webp_lossless_roundtrip() {
        let rgba = gradient();
        let webp = encode(&rgba, WIDTH, HEIGHT, ImageFormat::Webp).unwrap();
        assert_eq!(&webp[..4], b"RIFF");
        assert_eq!(&webp[8..12], b"WEBP");
        assert_eq!(decode(&webp).to_rgba8().into_raw(), rgba);
    }

    #[test]
    fn tiff_is_uncompressed_and_roundtrips() {
        let rgba = gradient();
        let tiff = encode_tiff(&rgba, WIDTH, HEIGHT).unwrap();
        assert!(tiff.len() >= rgba.len());
        assert_eq!(decode(&tiff).to_rgba8().into_raw(), rgba);
    }

    #[test]
    fn encoders_reject_bad_buffers() {
        let short = vec![0u8; 10];
        assert_eq!(
            encode_png(&short, 2, 2, PngSpeed::Fast),
            Err(ImageOpsError::BadBuffer {
                expected: 16,
                actual: 10
            })
        );
        for format in [ImageFormat::Png, ImageFormat::Jpg, ImageFormat::Webp] {
            assert_eq!(encode(&short, 0, 2, format), Err(ImageOpsError::ZeroSize));
        }
        assert_eq!(
            encode_tiff(&short, 3, 1),
            Err(ImageOpsError::BadBuffer {
                expected: 12,
                actual: 10
            })
        );
    }
}
