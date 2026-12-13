use glintshot_core::clipboard::ClipboardError;

use super::MAX_CLIPBOARD_ENTRY_BYTES;

pub(crate) const HEADER_BYTES: usize = 124;
pub(crate) const BITFIELDS: u32 = 3;
pub(crate) const SRGB_COLOR_SPACE: u32 = 0x7352_4742;
pub(crate) const IMAGES_INTENT: u32 = 4;

const PLANES_AND_BITS: u32 = 1 | (32 << 16);
const RED_GREEN_BLUE_ALPHA: [u32; 4] = [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000];
const PIXEL_BYTES: usize = 4;

fn dib_len(width: u32, height: u32) -> Result<usize, ClipboardError> {
    let len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(PIXEL_BYTES))
        .and_then(|bytes| bytes.checked_add(HEADER_BYTES))
        .unwrap_or(usize::MAX);
    if len > MAX_CLIPBOARD_ENTRY_BYTES {
        return Err(ClipboardError::TooLarge { len });
    }
    Ok(len)
}

fn header(width: u32, height: u32, image_bytes: u32) -> [u32; HEADER_BYTES / 4] {
    let mut words = [0; HEADER_BYTES / 4];
    words[0] = HEADER_BYTES as u32;
    words[1] = width;
    words[2] = height;
    words[3] = PLANES_AND_BITS;
    words[4] = BITFIELDS;
    words[5] = image_bytes;
    words[10..14].copy_from_slice(&RED_GREEN_BLUE_ALPHA);
    words[14] = SRGB_COLOR_SPACE;
    words[27] = IMAGES_INTENT;
    words
}

pub(crate) fn dib_v5(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, ClipboardError> {
    let len = dib_len(width, height)?;
    let image_bytes = len - HEADER_BYTES;
    if image_bytes == 0 || rgba.len() != image_bytes {
        return Err(ClipboardError::WriteRejected);
    }
    let mut dib = Vec::with_capacity(len);
    for word in header(width, height, image_bytes as u32) {
        dib.extend_from_slice(&word.to_le_bytes());
    }
    for row in rgba.rchunks_exact(width as usize * PIXEL_BYTES) {
        dib.extend(
            row.as_chunks()
                .0
                .iter()
                .flat_map(|[r, g, b, a]| [*b, *g, *r, *a]),
        );
    }
    Ok(dib)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(dib: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(dib[at..at + 4].try_into().unwrap())
    }

    fn half(dib: &[u8], at: usize) -> u16 {
        u16::from_le_bytes(dib[at..at + 2].try_into().unwrap())
    }

    #[test]
    fn the_header_describes_a_bottom_up_srgb_image_with_alpha() {
        let dib = dib_v5(&[0; 24], 3, 2).unwrap();
        assert_eq!(dib.len(), 124 + 24);
        assert_eq!([word(&dib, 0), word(&dib, 4), word(&dib, 8)], [124, 3, 2]);
        assert_eq!([half(&dib, 12), half(&dib, 14)], [1, 32]);
        assert_eq!([word(&dib, 16), word(&dib, 20)], [3, 24]);
        assert_eq!(
            [40, 44, 48, 52].map(|at| word(&dib, at)),
            [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000]
        );
        assert_eq!([word(&dib, 56), word(&dib, 108)], [0x7352_4742, 4]);
        let set = [0, 4, 8, 12, 16, 20, 40, 44, 48, 52, 56, 108];
        for at in (0..HEADER_BYTES).step_by(4).filter(|at| !set.contains(at)) {
            assert_eq!(word(&dib, at), 0, "{at}");
        }
    }

    #[test]
    fn rows_are_bgra_from_the_bottom_to_the_top_without_padding() {
        let rgba = [
            [1, 2, 3, 255],
            [4, 5, 6, 128],
            [7, 8, 9, 0],
            [10, 11, 12, 255],
            [13, 14, 15, 64],
            [16, 17, 18, 1],
        ];
        let dib = dib_v5(&rgba.concat(), 3, 2).unwrap();
        let expected = [
            [12, 11, 10, 255],
            [15, 14, 13, 64],
            [18, 17, 16, 1],
            [3, 2, 1, 255],
            [6, 5, 4, 128],
            [9, 8, 7, 0],
        ];
        assert_eq!(dib[HEADER_BYTES..], expected.concat());
    }

    #[test]
    fn a_buffer_that_does_not_fit_its_size_is_rejected() {
        for (bytes, width, height) in [(0, 0, 2), (0, 2, 0), (15, 2, 2), (17, 2, 2), (0, 2, 2)] {
            assert_eq!(
                dib_v5(&vec![0; bytes], width, height),
                Err(ClipboardError::WriteRejected),
                "{bytes} {width}x{height}"
            );
        }
    }

    #[test]
    fn an_image_above_the_entry_limit_is_too_large() {
        let limit = MAX_CLIPBOARD_ENTRY_BYTES;
        assert_eq!(dib_len(16_384, 16_383), Ok(124 + 16_384 * 16_383 * 4));
        assert_eq!(
            dib_len(16_384, 16_384),
            Err(ClipboardError::TooLarge { len: limit + 124 })
        );
        assert_eq!(
            dib_len(u32::MAX, u32::MAX),
            Err(ClipboardError::TooLarge { len: usize::MAX })
        );
    }
}
