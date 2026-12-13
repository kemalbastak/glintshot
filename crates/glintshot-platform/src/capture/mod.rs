use std::sync::{Mutex, PoisonError};

use glintshot_core::capture::ColorProfile;

#[cfg(target_os = "macos")]
mod macos;
pub mod win_layout;
#[cfg(any(target_os = "windows", test))]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::{MonitorCaptureStats, XcapCapturer, convert_display_pixels, display_color_space};
#[cfg(any(target_os = "windows", test))]
pub use windows::UnsupportedCapturer;

pub const CG_NAME_SRGB: &str = "kCGColorSpaceSRGB";
pub const CG_NAME_DISPLAY_P3: &str = "kCGColorSpaceDisplayP3";

const ICC_HEADER_LEN: usize = 128;
const ICC_TAG_ENTRY_LEN: usize = 12;
const MAX_DESCRIPTION_CHARS: usize = 256;
const MAX_LOGGED_SPACES: usize = 64;

pub fn classify_color_space(name: Option<&str>, wide_gamut: bool) -> ColorProfile {
    match name {
        Some(CG_NAME_SRGB) => ColorProfile::Srgb,
        Some(CG_NAME_DISPLAY_P3) => ColorProfile::DisplayP3,
        _ => ColorProfile::Unknown { wide_gamut },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorPath {
    Keep,
    P3FastPath,
    Generic,
}

pub fn color_path(profile: ColorProfile) -> ColorPath {
    match profile {
        ColorProfile::Srgb => ColorPath::Keep,
        ColorProfile::DisplayP3 => ColorPath::P3FastPath,
        ColorProfile::Unknown { .. } => ColorPath::Generic,
    }
}

pub fn fallback_after_generic_failure(profile: ColorProfile) -> ColorPath {
    match profile {
        ColorProfile::Unknown { wide_gamut: true } | ColorProfile::DisplayP3 => {
            ColorPath::P3FastPath
        }
        ColorProfile::Unknown { wide_gamut: false } | ColorProfile::Srgb => ColorPath::Keep,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DisplayColorSpace {
    pub name: Option<String>,
    pub icc_description: Option<String>,
    pub icc_len: usize,
    pub wide_gamut: bool,
}

impl DisplayColorSpace {
    pub fn profile(&self) -> ColorProfile {
        classify_color_space(self.name.as_deref(), self.wide_gamut)
    }
}

fn be_u32(bytes: &[u8], at: usize) -> Option<usize> {
    let raw: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
    usize::try_from(u32::from_be_bytes(raw)).ok()
}

fn slice_at(bytes: &[u8], offset: usize, len: usize) -> Option<&[u8]> {
    bytes.get(offset..offset.checked_add(len)?)
}

fn bounded(text: String) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_DESCRIPTION_CHARS)
        .collect()
}

fn text_description(tag: &[u8]) -> Option<String> {
    let count = be_u32(tag, 8)?;
    let ascii = slice_at(tag, 12, count)?;
    let end = ascii.iter().position(|&b| b == 0).unwrap_or(ascii.len());
    Some(bounded(String::from_utf8_lossy(&ascii[..end]).into_owned()))
}

fn multi_localized(tag: &[u8]) -> Option<String> {
    let records = be_u32(tag, 8)?;
    let record_len = be_u32(tag, 12)?;
    if record_len < 12 || records > tag.len() / record_len {
        return None;
    }
    let pick = (0..records)
        .map(|i| 16 + i * record_len)
        .find(|&at| tag.get(at..at + 2) == Some(b"en".as_slice()))
        .or_else(|| (records > 0).then_some(16))?;
    let len = be_u32(tag, pick + 4)?;
    let offset = be_u32(tag, pick + 8)?;
    let (pairs, _) = slice_at(tag, offset, len)?.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().map(|pair| u16::from_be_bytes(*pair)).collect();
    Some(bounded(String::from_utf16_lossy(&units)))
}

pub fn icc_description(icc: &[u8]) -> Option<String> {
    let count = be_u32(icc, ICC_HEADER_LEN)?;
    let table = ICC_HEADER_LEN + 4;
    if count > icc.len().saturating_sub(table) / ICC_TAG_ENTRY_LEN {
        return None;
    }
    let entry = (0..count)
        .map(|i| table + i * ICC_TAG_ENTRY_LEN)
        .find(|&at| icc.get(at..at + 4) == Some(b"desc".as_slice()))?;
    let tag = slice_at(icc, be_u32(icc, entry + 4)?, be_u32(icc, entry + 8)?)?;
    let description = match tag.get(..4)? {
        b"desc" => text_description(tag),
        b"mluc" => multi_localized(tag),
        _ => None,
    }?;
    (!description.is_empty()).then_some(description)
}

#[derive(Default)]
pub struct ColorSpaceLog {
    seen: Mutex<Vec<DisplayColorSpace>>,
}

impl ColorSpaceLog {
    pub const fn new() -> Self {
        Self {
            seen: Mutex::new(Vec::new()),
        }
    }

    pub fn first_sighting(&self, space: &DisplayColorSpace) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if seen.contains(space) {
            return false;
        }
        if seen.len() < MAX_LOGGED_SPACES {
            seen.push(space.clone());
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_color_space_table() {
        let cases = [
            (Some(CG_NAME_SRGB), false, ColorProfile::Srgb),
            (Some(CG_NAME_DISPLAY_P3), false, ColorProfile::DisplayP3),
            (None, true, ColorProfile::Unknown { wide_gamut: true }),
            (None, false, ColorProfile::Unknown { wide_gamut: false }),
            (
                Some("kCGColorSpaceAdobeRGB1998"),
                true,
                ColorProfile::Unknown { wide_gamut: true },
            ),
        ];
        for (name, wide, expected) in cases {
            assert_eq!(
                classify_color_space(name, wide),
                expected,
                "{name:?} {wide}"
            );
        }
    }

    #[test]
    fn color_rule_picks_the_conversion_per_profile() {
        assert_eq!(color_path(ColorProfile::Srgb), ColorPath::Keep);
        assert_eq!(color_path(ColorProfile::DisplayP3), ColorPath::P3FastPath);
        assert_eq!(
            color_path(ColorProfile::Unknown { wide_gamut: true }),
            ColorPath::Generic
        );
        assert_eq!(
            color_path(ColorProfile::Unknown { wide_gamut: false }),
            ColorPath::Generic
        );
    }

    #[test]
    fn generic_failure_falls_back_to_p3_only_on_wide_gamut() {
        assert_eq!(
            fallback_after_generic_failure(ColorProfile::Unknown { wide_gamut: true }),
            ColorPath::P3FastPath
        );
        assert_eq!(
            fallback_after_generic_failure(ColorProfile::Unknown { wide_gamut: false }),
            ColorPath::Keep
        );
    }

    fn icc_with_desc(tag: &[u8]) -> Vec<u8> {
        let mut icc = vec![0_u8; ICC_HEADER_LEN];
        icc.extend_from_slice(&2_u32.to_be_bytes());
        let table_end = ICC_HEADER_LEN + 4 + 2 * ICC_TAG_ENTRY_LEN;
        icc.extend_from_slice(b"wtpt");
        icc.extend_from_slice(&0_u32.to_be_bytes());
        icc.extend_from_slice(&0_u32.to_be_bytes());
        icc.extend_from_slice(b"desc");
        icc.extend_from_slice(&(table_end as u32).to_be_bytes());
        icc.extend_from_slice(&(tag.len() as u32).to_be_bytes());
        icc.extend_from_slice(tag);
        icc
    }

    fn v2_desc(text: &str) -> Vec<u8> {
        let mut tag = b"desc\0\0\0\0".to_vec();
        tag.extend_from_slice(&(text.len() as u32 + 1).to_be_bytes());
        tag.extend_from_slice(text.as_bytes());
        tag.push(0);
        tag
    }

    fn v4_mluc(records: &[(&[u8; 2], &str)]) -> Vec<u8> {
        let mut tag = b"mluc\0\0\0\0".to_vec();
        tag.extend_from_slice(&(records.len() as u32).to_be_bytes());
        tag.extend_from_slice(&12_u32.to_be_bytes());
        let mut strings = Vec::new();
        let base = 16 + 12 * records.len();
        for (lang, text) in records {
            let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
            tag.extend_from_slice(*lang);
            tag.extend_from_slice(b"US");
            tag.extend_from_slice(&(utf16.len() as u32).to_be_bytes());
            tag.extend_from_slice(&((base + strings.len()) as u32).to_be_bytes());
            strings.extend_from_slice(&utf16);
        }
        tag.extend_from_slice(&strings);
        tag
    }

    #[test]
    fn icc_description_reads_v2_text_description() {
        let icc = icc_with_desc(&v2_desc("Color LCD"));
        assert_eq!(icc_description(&icc).as_deref(), Some("Color LCD"));
    }

    #[test]
    fn icc_description_prefers_english_mluc_record() {
        let icc = icc_with_desc(&v4_mluc(&[(b"de", "Farb-LCD"), (b"en", "Color LCD")]));
        assert_eq!(icc_description(&icc).as_deref(), Some("Color LCD"));
        let only_de = icc_with_desc(&v4_mluc(&[(b"de", "Farb-LCD")]));
        assert_eq!(icc_description(&only_de).as_deref(), Some("Farb-LCD"));
    }

    #[test]
    fn icc_description_rejects_malformed_data() {
        assert_eq!(icc_description(&[]), None);
        assert_eq!(icc_description(&[0_u8; 140]), None);
        let mut lying_count = vec![0_u8; ICC_HEADER_LEN];
        lying_count.extend_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(icc_description(&lying_count), None);
        let mut truncated = icc_with_desc(&v2_desc("Color LCD"));
        truncated.truncate(truncated.len() - 4);
        assert_eq!(icc_description(&truncated), None);
        let mut bad_type = v2_desc("Color LCD");
        bad_type[..4].copy_from_slice(b"XYZ ");
        assert_eq!(icc_description(&icc_with_desc(&bad_type)), None);
    }

    #[test]
    fn icc_description_is_bounded() {
        let long = "x".repeat(10_000);
        let icc = icc_with_desc(&v2_desc(&long));
        assert_eq!(
            icc_description(&icc).map(|d| d.chars().count()),
            Some(MAX_DESCRIPTION_CHARS)
        );
    }

    fn space(name: Option<&str>, wide: bool) -> DisplayColorSpace {
        DisplayColorSpace {
            name: name.map(str::to_owned),
            icc_description: Some("Color LCD".to_owned()),
            icc_len: 4_000,
            wide_gamut: wide,
        }
    }

    #[test]
    fn display_color_space_profile_uses_the_classifier() {
        assert_eq!(
            space(None, true).profile(),
            ColorProfile::Unknown { wide_gamut: true }
        );
        assert_eq!(
            space(Some(CG_NAME_SRGB), false).profile(),
            ColorProfile::Srgb
        );
    }

    #[test]
    fn color_space_is_logged_once_per_distinct_triple() {
        let log = ColorSpaceLog::new();
        assert!(log.first_sighting(&space(None, true)));
        assert!(!log.first_sighting(&space(None, true)));
        assert!(log.first_sighting(&space(None, false)));
        assert!(log.first_sighting(&space(Some(CG_NAME_SRGB), false)));
        assert!(!log.first_sighting(&space(None, false)));
    }

    #[test]
    fn color_space_log_is_bounded() {
        let log = ColorSpaceLog::new();
        for i in 0..(MAX_LOGGED_SPACES + 10) {
            let name = format!("space-{i}");
            log.first_sighting(&space(Some(&name), false));
        }
        assert!(log.seen.lock().unwrap().len() <= MAX_LOGGED_SPACES);
    }
}
