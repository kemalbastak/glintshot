use std::path::PathBuf;

use glintshot_core::clipboard::{ClipboardError, ClipboardFormat, ClipboardRead};
use glintshot_core::errors::PlatformError;
use glintshot_core::history::encode_files;
use glintshot_core::image_ops::{PngSpeed, encode_png};
use glintshot_core::system::AppIdentity;

use super::dib::BITFIELDS;
use super::win_write::{
    ClipboardGate, DIB_V5_FORMAT, FILE_DROP_FORMAT, FILE_DROP_HEADER_BYTES, FILE_DROP_WIDE_AT,
    HTML_NAME, PNG_NAME, RTF_NAME, UNICODE_TEXT_FORMAT, open_clipboard,
};

pub(crate) const TIFF_FORMAT: u32 = 6;
pub(crate) const DIB_FORMAT: u32 = 8;

pub(crate) trait ClipboardSource: ClipboardGate {
    fn formats(&self) -> Result<Vec<u32>, PlatformError>;
    fn name(&self, format: u32) -> Option<String>;
    fn with_data(&self, format: u32, take: &mut dyn FnMut(&[u8])) -> Result<(), PlatformError>;
}

fn format_of(source: &impl ClipboardSource, id: u32) -> Option<ClipboardFormat> {
    Some(match id {
        UNICODE_TEXT_FORMAT => ClipboardFormat::PlainText,
        TIFF_FORMAT => ClipboardFormat::Tiff,
        DIB_FORMAT | DIB_V5_FORMAT => ClipboardFormat::Png,
        FILE_DROP_FORMAT => ClipboardFormat::FileUrls,
        _ => match source.name(id)? {
            name if name.eq_ignore_ascii_case(PNG_NAME) => ClipboardFormat::Png,
            name if name.eq_ignore_ascii_case(HTML_NAME) => ClipboardFormat::Html,
            name if name.eq_ignore_ascii_case(RTF_NAME) => ClipboardFormat::Rtf,
            name => ClipboardFormat::Custom(name),
        },
    })
}

fn is_same(offered: &ClipboardFormat, wanted: &ClipboardFormat) -> bool {
    match (offered, wanted) {
        (ClipboardFormat::Custom(offered), ClipboardFormat::Custom(wanted)) => {
            offered.eq_ignore_ascii_case(wanted)
        }
        _ => offered == wanted,
    }
}

fn is_dib(id: u32) -> bool {
    matches!(id, DIB_FORMAT | DIB_V5_FORMAT)
}

pub(crate) fn list_formats(
    source: &impl ClipboardSource,
    sleep: &dyn Fn(u64),
) -> Result<Vec<ClipboardFormat>, ClipboardError> {
    let _opened = open_clipboard(source, sleep)?;
    let mut formats = Vec::new();
    for id in source.formats()? {
        if let Some(format) = format_of(source, id)
            && !formats.contains(&format)
        {
            formats.push(format);
        }
    }
    Ok(formats)
}

enum Content {
    Read(Option<ClipboardRead>),
    Dib(Vec<u8>),
}

pub(crate) fn read_format(
    source: &impl ClipboardSource,
    sleep: &dyn Fn(u64),
    format: &ClipboardFormat,
    max_len: usize,
) -> Result<Option<ClipboardRead>, ClipboardError> {
    match take_content(source, sleep, format, max_len)? {
        Content::Read(read) => Ok(read),
        Content::Dib(dib) => {
            let Some((rgba, width, height)) = dib_pixels(&dib) else {
                return Ok(None);
            };
            drop(dib);
            let png = encode_png(&rgba, width, height, PngSpeed::Fast)
                .map_err(|_| ClipboardError::Unavailable)?;
            Ok(Some(ClipboardRead::limited(format, &png, max_len)))
        }
    }
}

fn take_content(
    source: &impl ClipboardSource,
    sleep: &dyn Fn(u64),
    format: &ClipboardFormat,
    max_len: usize,
) -> Result<Content, ClipboardError> {
    let _opened = open_clipboard(source, sleep)?;
    let offered: Vec<u32> = source
        .formats()?
        .into_iter()
        .filter(|id| format_of(source, *id).is_some_and(|offered| is_same(&offered, format)))
        .collect();
    let Some(id) = offered
        .iter()
        .find(|id| !is_dib(**id))
        .or(offered.first())
        .copied()
    else {
        return Ok(Content::Read(None));
    };
    let mut content = Content::Read(None);
    source
        .with_data(id, &mut |bytes| {
            content = convert(id, format, bytes, max_len);
        })
        .map_err(|error| {
            tracing::debug!(code = "clipboard_data_unavailable", error = %error);
            ClipboardError::Unavailable
        })?;
    Ok(content)
}

fn convert(id: u32, format: &ClipboardFormat, bytes: &[u8], max_len: usize) -> Content {
    let limited = |content: &[u8]| ClipboardRead::limited(format, content, max_len);
    Content::Read(match format {
        ClipboardFormat::PlainText => Some(unicode_text(bytes, max_len)),
        ClipboardFormat::Html => html_fragment(bytes).map(limited),
        ClipboardFormat::Rtf => Some(limited(until_zero(bytes))),
        ClipboardFormat::FileUrls => dropped_files(bytes)
            .map(|files| encode_files(&files))
            .filter(|list| !list.is_empty())
            .map(|list| limited(list.as_bytes())),
        _ if is_dib(id) && bytes.len() <= max_len => return Content::Dib(bytes.to_vec()),
        _ => Some(limited(bytes)),
    })
}

fn until_zero(bytes: &[u8]) -> &[u8] {
    bytes.split(|byte| *byte == 0).next().unwrap_or(bytes)
}

fn units(bytes: &[u8]) -> impl Iterator<Item = u16> {
    let (pairs, _) = bytes.as_chunks();
    pairs.iter().map(|pair| u16::from_le_bytes(*pair))
}

fn unicode_text(bytes: &[u8], max_len: usize) -> ClipboardRead {
    let mut text = String::new();
    let mut full_len = 0;
    for decoded in char::decode_utf16(units(bytes).take_while(|unit| *unit != 0)) {
        let letter = decoded.unwrap_or(char::REPLACEMENT_CHARACTER);
        full_len += letter.len_utf8();
        if full_len <= max_len {
            text.push(letter);
        }
    }
    ClipboardRead {
        bytes: text.into_bytes(),
        full_len,
    }
}

fn html_fragment(bytes: &[u8]) -> Option<&[u8]> {
    let header = bytes.split(|byte| *byte == b'<').next()?;
    let start = html_offset(header, b"StartFragment:")?;
    let end = html_offset(header, b"EndFragment:")?;
    bytes.get(start..end)
}

fn html_offset(header: &[u8], key: &[u8]) -> Option<usize> {
    let value = header
        .split(|byte| matches!(byte, b'\r' | b'\n'))
        .find_map(|line| line.strip_prefix(key))?;
    std::str::from_utf8(value).ok()?.trim().parse().ok()
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    bytes
        .get(at..)?
        .first_chunk()
        .copied()
        .map(u32::from_le_bytes)
}

fn dropped_files(bytes: &[u8]) -> Option<Vec<PathBuf>> {
    let start = word(bytes, 0)? as usize;
    let is_wide = word(bytes, FILE_DROP_WIDE_AT)? != 0;
    if !is_wide || start < FILE_DROP_HEADER_BYTES {
        return None;
    }
    let list: Vec<u16> = units(bytes.get(start..)?).collect();
    Some(
        list.split(|unit| *unit == 0)
            .take_while(|path| !path.is_empty())
            .filter_map(|path| String::from_utf16(path).ok())
            .map(PathBuf::from)
            .collect(),
    )
}

const INFO_HEADER_BYTES: usize = 40;
const MASKS_HEADER_BYTES: usize = 52;
const ALPHA_HEADER_BYTES: usize = 56;
const UNCOMPRESSED: u32 = 0;
const BGR_MASKS: [u32; 3] = [0x00FF_0000, 0x0000_FF00, 0x0000_00FF];

fn dib_pixels(dib: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let header = word(dib, 0)? as usize;
    let width = word(dib, 4)?;
    let signed_height = word(dib, 8)?.cast_signed();
    let height = signed_height.unsigned_abs();
    let pixel_bytes = match word(dib, 12)? >> 16 {
        24 => 3,
        32 => 4,
        _ => return None,
    };
    if header < INFO_HEADER_BYTES || width == 0 || height == 0 {
        return None;
    }

    let (masks, alpha_mask, masks_after_header) = match word(dib, 16)? {
        UNCOMPRESSED => (BGR_MASKS, 0, 0),
        BITFIELDS if pixel_bytes == 4 => {
            let masks = [word(dib, 40)?, word(dib, 44)?, word(dib, 48)?];
            let alpha = if header >= ALPHA_HEADER_BYTES {
                word(dib, 52)?
            } else {
                0
            };
            let after = MASKS_HEADER_BYTES.saturating_sub(header);
            (masks, alpha, after)
        }
        _ => return None,
    };
    let [red, green, blue] = masks.map(byte_of_mask);
    let (red, green, blue) = (red?, green?, blue?);
    let alpha = if alpha_mask == 0 {
        None
    } else {
        Some(byte_of_mask(alpha_mask)?)
    };

    let palette = (word(dib, 32)? as usize).checked_mul(4)?;
    let start = header
        .checked_add(masks_after_header)?
        .checked_add(palette)?;
    let row_bytes = (width as usize).checked_mul(pixel_bytes)?;
    let stride = row_bytes.checked_next_multiple_of(4)?;
    let len = stride.checked_mul(height as usize)?;
    let rows = dib.get(start..start.checked_add(len)?)?;

    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    let mut push_row = |row: &[u8]| {
        for pixel in row[..row_bytes].chunks_exact(pixel_bytes) {
            let opacity = alpha.map_or(u8::MAX, |alpha| pixel[alpha]);
            rgba.extend([pixel[red], pixel[green], pixel[blue], opacity]);
        }
    };
    if signed_height < 0 {
        rows.chunks_exact(stride).for_each(&mut push_row);
    } else {
        rows.rchunks_exact(stride).for_each(&mut push_row);
    }
    let pixels = rgba.as_chunks_mut::<4>().0;
    if pixels.iter().all(|pixel| pixel[3] == 0) {
        pixels.iter_mut().for_each(|pixel| pixel[3] = u8::MAX);
    }
    Some((rgba, width, height))
}

fn byte_of_mask(mask: u32) -> Option<usize> {
    mask.to_le_bytes()
        .iter()
        .position(|byte| *byte != 0)
        .filter(|byte| mask == 0xFF << (8 * byte))
}

pub(crate) fn sample_apps(
    foreground: Option<AppIdentity>,
    owner: Option<AppIdentity>,
) -> Vec<AppIdentity> {
    let front_pid = foreground.as_ref().map(|app| app.pid);
    let owner = owner.filter(|app| Some(app.pid) != front_pid);
    foreground.into_iter().chain(owner).collect()
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use glintshot_core::image_ops::decode_png;

    use super::super::dib::dib_v5;
    use super::super::win_write::file_drop;
    use super::*;

    const LIMIT: usize = 1 << 20;
    const LOCALE_FORMAT: u32 = 16;

    #[derive(Default)]
    struct FakeSource {
        items: Vec<(u32, &'static str, Vec<u8>)>,
        busy_opens: Cell<usize>,
        unreadable: bool,
        panic_in_data: bool,
        opens: Cell<usize>,
        closes: Cell<usize>,
    }

    impl ClipboardGate for FakeSource {
        fn open(&self) -> Result<(), ClipboardError> {
            if self.busy_opens.get() > 0 {
                self.busy_opens.set(self.busy_opens.get() - 1);
                return Err(ClipboardError::Busy);
            }
            self.opens.set(self.opens.get() + 1);
            Ok(())
        }

        fn close(&self) {
            self.closes.set(self.closes.get() + 1);
        }
    }

    impl ClipboardSource for FakeSource {
        fn formats(&self) -> Result<Vec<u32>, PlatformError> {
            Ok(self.items.iter().map(|(format, ..)| *format).collect())
        }

        fn name(&self, format: u32) -> Option<String> {
            let (_, name, _) = self.items.iter().find(|(id, ..)| *id == format)?;
            (!name.is_empty()).then(|| (*name).to_owned())
        }

        fn with_data(&self, format: u32, take: &mut dyn FnMut(&[u8])) -> Result<(), PlatformError> {
            assert!(!self.panic_in_data, "data panicked");
            assert!(self.opens.get() > self.closes.get());
            if self.unreadable {
                return Err(PlatformError::Os {
                    operation: "clipboard_data",
                    code: 5,
                });
            }
            let item = self.items.iter().find(|(id, ..)| *id == format).unwrap();
            take(&item.2);
            Ok(())
        }
    }

    fn source(items: Vec<(u32, &'static str, Vec<u8>)>) -> FakeSource {
        FakeSource {
            items,
            ..FakeSource::default()
        }
    }

    fn custom(name: &str) -> ClipboardFormat {
        ClipboardFormat::Custom(name.to_owned())
    }

    fn read(
        source: &FakeSource,
        format: &ClipboardFormat,
        max_len: usize,
    ) -> Result<Option<(Vec<u8>, usize)>, ClipboardError> {
        let read = read_format(source, &|_| {}, format, max_len)?;
        assert_eq!(source.opens.get(), source.closes.get());
        Ok(read.map(|read| (read.bytes, read.full_len)))
    }

    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn formats_are_listed_once_by_kind_and_unknown_ones_by_name() {
        let source = source(vec![
            (UNICODE_TEXT_FORMAT, "", vec![]),
            (50_001, "HTML Format", vec![]),
            (50_002, "Rich Text Format", vec![]),
            (50_003, "PNG", vec![]),
            (DIB_FORMAT, "", vec![]),
            (DIB_V5_FORMAT, "", vec![]),
            (TIFF_FORMAT, "", vec![]),
            (FILE_DROP_FORMAT, "", vec![]),
            (LOCALE_FORMAT, "", vec![]),
            (50_004, "Clipboard Viewer Ignore", vec![]),
        ]);
        assert_eq!(
            list_formats(&source, &|_| {}),
            Ok(vec![
                ClipboardFormat::PlainText,
                ClipboardFormat::Html,
                ClipboardFormat::Rtf,
                ClipboardFormat::Png,
                ClipboardFormat::Tiff,
                ClipboardFormat::FileUrls,
                custom("Clipboard Viewer Ignore"),
            ])
        );
        assert_eq!((source.opens.get(), source.closes.get()), (1, 1));
    }

    #[test]
    fn utf_16_text_ends_at_its_zero_or_at_the_end_of_the_memory() {
        let all = |bytes: &[u8]| {
            let read = unicode_text(bytes, LIMIT);
            assert_eq!(read.full_len, read.bytes.len());
            String::from_utf8(read.bytes).unwrap()
        };
        assert_eq!(all(&wide("ı\r\n\u{1F600}\0rest")), "ı\r\n\u{1F600}");
        assert_eq!(all(&wide("no zero")), "no zero");
        let mut odd = wide("ab");
        odd.push(0x63);
        assert_eq!(all(&odd), "ab");
        assert_eq!(all(&[0x3d, 0xd8, 0x61, 0]), "\u{fffd}a");
        assert_eq!(all(&[]), "");
    }

    #[test]
    fn long_text_is_cut_between_characters_and_counted_in_full() {
        let bytes = wide("abéd\0");
        for (max_len, kept) in [(5, "abéd"), (4, "abé"), (3, "ab"), (0, "")] {
            let read = unicode_text(&bytes, max_len);
            assert_eq!(read.bytes, kept.as_bytes(), "{max_len}");
            assert_eq!(read.full_len, 5);
        }
    }

    #[test]
    fn html_is_the_fragment_between_the_byte_offsets() {
        let html = "Version:0.9\r\nStartHTML:-1\r\nEndHTML:-1\r\n\
            StartFragment:0000000089\r\nEndFragment:0000000100\r\n\
            <b>ış</b>\0";
        assert_eq!(
            html_fragment(html.as_bytes()).map(|b| std::str::from_utf8(b).unwrap()),
            Some("<b>ış</b>")
        );
    }

    #[test]
    fn html_with_a_broken_header_is_no_html() {
        for broken in [
            "",
            "<b>\r\nStartFragment:0\r\nEndFragment:3\r\n</b>",
            "Version:0.9\r\nStartFragment:0000000010\r\n<b>a</b>",
            "StartFragment:x\r\nEndFragment:40\r\n<b>a</b>",
            "StartFragment:40\r\nEndFragment:38\r\n<b>a</b>",
            "StartFragment:38\r\nEndFragment:99\r\n<b>a</b>",
            "StartFragment:38\r\nEndFragment:99999999999999999999999\r\n<b>a</b>",
        ] {
            assert_eq!(html_fragment(broken.as_bytes()), None, "{broken}");
        }
    }

    #[test]
    fn a_file_drop_lists_its_paths_in_order() {
        for paths in [&[][..], &["C:\\a b"], &["C:\\ı", "\\\\host\\b", "D:\\c"]] {
            let expected: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            assert_eq!(dropped_files(&file_drop(paths)), Some(expected));
        }
    }

    #[test]
    fn a_broken_file_drop_is_no_file_list() {
        let good = file_drop(&["C:\\a"]);
        let mut ansi = good.clone();
        ansi[16] = 0;
        let mut offset_past_the_end = good.clone();
        offset_past_the_end[0] = 200;
        for broken in [&[][..], &good[..19], &ansi, &offset_past_the_end] {
            assert_eq!(dropped_files(broken), None);
        }
        let mut lone_surrogate = file_drop(&["C:\\a", "C:\\b"]);
        lone_surrogate[26..28].copy_from_slice(&[0x00, 0xd8]);
        assert_eq!(
            dropped_files(&lone_surrogate),
            Some(vec![PathBuf::from("C:\\b")])
        );
    }

    fn dib(header: &[u32], rest: &[u8]) -> Vec<u8> {
        let words = header.iter().flat_map(|word| word.to_le_bytes());
        words.chain(rest.iter().copied()).collect()
    }

    const RGB_32: [u32; 10] = [40, 2, 1, 1 | (32 << 16), 0, 0, 0, 0, 0, 0];
    const RGB_24: [u32; 10] = [40, 1, 2, 1 | (24 << 16), 0, 0, 0, 0, 0, 0];

    #[test]
    fn a_dib_becomes_rgba_rows_from_top_to_bottom() {
        let undefined_alpha = [3, 2, 1, 0, 6, 5, 4, 0];
        assert_eq!(
            dib_pixels(&dib(&RGB_32, &undefined_alpha)),
            Some((vec![1, 2, 3, 255, 4, 5, 6, 255], 2, 1))
        );
        let padded_rows = [6, 5, 4, 0, 3, 2, 1, 0];
        assert_eq!(
            dib_pixels(&dib(&RGB_24, &padded_rows)),
            Some((vec![1, 2, 3, 255, 4, 5, 6, 255], 1, 2))
        );
        let mut top_down = RGB_24;
        top_down[2] = (-2_i32).cast_unsigned();
        assert_eq!(
            dib_pixels(&dib(&top_down, &padded_rows)),
            Some((vec![4, 5, 6, 255, 1, 2, 3, 255], 1, 2))
        );
        let mut masks = RGB_32.to_vec();
        masks[4] = 3;
        masks.extend([0xff, 0xff00, 0x00ff_0000]);
        assert_eq!(
            dib_pixels(&dib(&masks, &[1, 2, 3, 0, 4, 5, 6, 0])),
            Some((vec![1, 2, 3, 255, 4, 5, 6, 255], 2, 1))
        );
    }

    #[test]
    fn a_dib_with_an_alpha_mask_keeps_its_alpha_unless_all_of_it_is_zero() {
        let half = [1, 2, 3, 128, 4, 5, 6, 0];
        assert_eq!(
            dib_pixels(&dib_v5(&half, 2, 1).unwrap()),
            Some((half.to_vec(), 2, 1))
        );
        let none = [1, 2, 3, 0, 4, 5, 6, 0];
        assert_eq!(
            dib_pixels(&dib_v5(&none, 2, 1).unwrap()),
            Some((vec![1, 2, 3, 255, 4, 5, 6, 255], 2, 1))
        );
    }

    #[test]
    fn a_broken_or_palette_dib_is_no_image() {
        let pixels = [0_u8; 8];
        let with = |index: usize, word: u32| {
            let mut header = RGB_32;
            header[index] = word;
            dib(&header, &pixels)
        };
        for broken in [
            Vec::new(),
            dib(&RGB_32, &pixels[..7]),
            with(0, 12),
            with(0, u32::MAX),
            with(1, 0),
            with(1, u32::MAX),
            with(1, i32::MAX as u32),
            with(2, 0),
            with(2, i32::MIN.cast_unsigned()),
            with(3, 1 | (8 << 16)),
            with(4, 1),
            with(4, 3),
            with(8, u32::MAX),
        ] {
            assert_eq!(dib_pixels(&broken), None);
        }
    }

    #[test]
    fn an_image_is_read_from_its_png_before_its_dib() {
        let rgba = [1, 2, 3, 255, 4, 5, 6, 100];
        let dib = dib_v5(&rgba, 2, 1).unwrap();
        let both = source(vec![
            (DIB_V5_FORMAT, "", dib.clone()),
            (50_003, "PNG", b"png".to_vec()),
        ]);
        assert_eq!(
            read(&both, &ClipboardFormat::Png, LIMIT),
            Ok(Some((b"png".to_vec(), 3)))
        );
        assert_eq!(
            read(&both, &ClipboardFormat::Png, 2),
            Ok(Some((Vec::new(), 3)))
        );

        let only_dib = source(vec![(DIB_V5_FORMAT, "", dib.clone())]);
        let (png, full_len) = read(&only_dib, &ClipboardFormat::Png, LIMIT)
            .unwrap()
            .unwrap();
        assert_eq!(full_len, png.len());
        assert_eq!(decode_png(&png).unwrap(), (rgba.to_vec(), 2, 1));
        assert_eq!(
            read(&only_dib, &ClipboardFormat::Png, dib.len() - 1),
            Ok(Some((Vec::new(), dib.len())))
        );
    }

    #[test]
    fn rich_text_stops_at_its_zero_and_markers_are_read_as_they_are() {
        let marker = "CanIncludeInClipboardHistory";
        let source = source(vec![
            (50_002, "Rich Text Format", b"{\\rtf1}\0\0".to_vec()),
            (50_004, marker, vec![0, 0, 0, 0]),
            (50_005, "short", vec![0]),
        ]);
        assert_eq!(
            read(&source, &ClipboardFormat::Rtf, LIMIT),
            Ok(Some((b"{\\rtf1}".to_vec(), 7)))
        );
        assert_eq!(
            read(&source, &custom(&marker.to_lowercase()), 4),
            Ok(Some((vec![0; 4], 4)))
        );
        assert_eq!(read(&source, &custom("short"), 4), Ok(Some((vec![0], 1))));
        assert_eq!(read(&source, &custom("other"), 4), Ok(None));
    }

    #[test]
    fn text_html_and_files_go_through_their_conversions() {
        let html = b"StartFragment:37\r\nEndFragment:38\r\n<b>a</b>".to_vec();
        let source = source(vec![
            (UNICODE_TEXT_FORMAT, "", wide("abc\0")),
            (50_001, "HTML Format", html),
            (FILE_DROP_FORMAT, "", file_drop(&[])),
        ]);
        assert_eq!(
            read(&source, &ClipboardFormat::PlainText, 2),
            Ok(Some((b"ab".to_vec(), 3)))
        );
        assert_eq!(
            read(&source, &ClipboardFormat::Html, LIMIT),
            Ok(Some((b"a".to_vec(), 1)))
        );
        assert_eq!(read(&source, &ClipboardFormat::FileUrls, LIMIT), Ok(None));
    }

    #[test]
    fn a_busy_clipboard_is_opened_five_times() {
        let sleeps = RefCell::new(Vec::new());
        let source = source(vec![(UNICODE_TEXT_FORMAT, "", wide("a"))]);
        let attempt = |busy| {
            source.busy_opens.set(busy);
            let sleep = |ms| sleeps.borrow_mut().push(ms);
            read_format(&source, &sleep, &ClipboardFormat::PlainText, 9)
                .map(|read| read.map(|read| read.bytes))
        };
        assert_eq!(attempt(4), Ok(Some(b"a".to_vec())));
        assert_eq!(sleeps.take(), [10, 20, 40, 80]);
        assert_eq!(attempt(5), Err(ClipboardError::Busy));
        assert_eq!(sleeps.take(), [10, 20, 40, 80]);
        assert_eq!((source.opens.get(), source.closes.get()), (1, 1));
    }

    #[test]
    fn data_that_fails_or_panics_leaves_the_clipboard_closed() {
        let mut source = source(vec![(UNICODE_TEXT_FORMAT, "", wide("a"))]);
        source.unreadable = true;
        assert_eq!(
            read(&source, &ClipboardFormat::PlainText, 9),
            Err(ClipboardError::Unavailable)
        );
        source.panic_in_data = true;
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            read(&source, &ClipboardFormat::PlainText, 9)
        }));
        assert!(outcome.is_err());
        assert_eq!((source.opens.get(), source.closes.get()), (2, 2));
    }

    #[test]
    fn a_sample_names_the_front_app_and_the_owner_once() {
        let app = |pid| AppIdentity {
            pid,
            name: String::new(),
            app_id: None,
        };
        assert_eq!(sample_apps(Some(app(1)), Some(app(2))), [app(1), app(2)]);
        assert_eq!(sample_apps(Some(app(1)), Some(app(1))), [app(1)]);
        assert_eq!(sample_apps(None, Some(app(2))), [app(2)]);
        assert_eq!(sample_apps(None, None), []);
    }
}
