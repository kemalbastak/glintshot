use std::fmt;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::limits::{MAX_FILES_PER_ITEM, TEXT_MAX_BYTES};

#[derive(Clone, PartialEq, Eq)]
pub struct ClipText {
    pub text: String,
    pub full_len: usize,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ClipImage {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub png: Option<Vec<u8>>,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub text: Option<ClipText>,
    pub html: Option<Vec<u8>>,
    pub rtf: Option<Vec<u8>>,
    pub image: Option<ClipImage>,
    pub files: Vec<PathBuf>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Body {
    Text(ClipText),
    Image(ClipImage),
    Files(Vec<PathBuf>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Primary<'a> {
    Text {
        text: &'a str,
        full_len: usize,
    },
    Image {
        rgba: &'a [u8],
        width: u32,
        height: u32,
    },
    Files(&'a [PathBuf]),
}

impl fmt::Debug for ClipText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClipText")
            .field("text_len", &self.text.len())
            .field("full_len", &self.full_len)
            .finish()
    }
}

impl fmt::Debug for ClipImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClipImage")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("rgba_len", &self.rgba.len())
            .field("png_len", &self.png.as_ref().map(Vec::len))
            .finish()
    }
}

impl fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Snapshot")
            .field("text", &self.text)
            .field("html_len", &self.html.as_ref().map(Vec::len))
            .field("rtf_len", &self.rtf.as_ref().map(Vec::len))
            .field("image", &self.image)
            .field("file_count", &self.files.len())
            .finish()
    }
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.primary(), f)
    }
}

impl fmt::Debug for Primary<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text { text, full_len } => f
                .debug_struct("Text")
                .field("text_len", &text.len())
                .field("full_len", full_len)
                .finish(),
            Self::Image {
                rgba,
                width,
                height,
            } => f
                .debug_struct("Image")
                .field("width", width)
                .field("height", height)
                .field("rgba_len", &rgba.len())
                .finish(),
            Self::Files(files) => f
                .debug_struct("Files")
                .field("count", &files.len())
                .finish(),
        }
    }
}

impl ClipText {
    pub fn limited(mut text: String, full_len: usize) -> Self {
        let full_len = full_len.max(text.len());
        text.truncate(text.floor_char_boundary(TEXT_MAX_BYTES));
        Self { text, full_len }
    }
}

impl Body {
    pub fn primary(&self) -> Primary<'_> {
        match self {
            Self::Text(text) => Primary::Text {
                text: &text.text,
                full_len: text.full_len,
            },
            Self::Image(image) => Primary::Image {
                rgba: &image.rgba,
                width: image.width,
                height: image.height,
            },
            Self::Files(files) => Primary::Files(files),
        }
    }
}

pub fn content_hash(primary: &Primary<'_>) -> String {
    let mut hasher = Sha256::new();
    match primary {
        Primary::Text { text, full_len } => {
            if *full_len > text.len() {
                hasher.update(b"text-cut\0");
                hasher.update((*full_len as u64).to_le_bytes());
            } else {
                hasher.update(b"text\0");
            }
            hasher.update(with_lf_line_ends(text));
        }
        Primary::Image {
            rgba,
            width,
            height,
        } => {
            hasher.update(b"image\0");
            hasher.update(width.to_le_bytes());
            hasher.update(height.to_le_bytes());
            hasher.update(rgba);
        }
        Primary::Files(files) => {
            hasher.update(b"files\0");
            hasher.update(encode_files(files));
        }
    }
    to_hex(&hasher.finalize())
}

fn with_lf_line_ends(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    bytes
        .iter()
        .enumerate()
        .filter(|(index, byte)| **byte != b'\r' || bytes.get(index + 1) != Some(&b'\n'))
        .map(|(_, byte)| *byte)
        .collect()
}

fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    bytes
        .iter()
        .flat_map(|byte| [byte >> 4, byte & 0x0f])
        .map(|nibble| char::from(DIGITS[usize::from(nibble)]))
        .collect()
}

pub fn encode_files(files: &[PathBuf]) -> String {
    storable(files).join("\n")
}

pub fn decode_files(list: &str) -> Vec<PathBuf> {
    list.split('\n')
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .collect()
}

pub(super) fn storable_files(files: &[PathBuf]) -> Vec<PathBuf> {
    storable(files).into_iter().map(PathBuf::from).collect()
}

fn storable(files: &[PathBuf]) -> Vec<&str> {
    let kept: Vec<&str> = files
        .iter()
        .filter_map(|path| storable_path(path))
        .take(MAX_FILES_PER_ITEM)
        .collect();
    let dropped = files.len() - kept.len();
    if dropped > 0 {
        tracing::debug!(dropped, kept = kept.len(), "clipboard_files_dropped");
    }
    kept
}

fn storable_path(path: &Path) -> Option<&str> {
    path.to_str()
        .filter(|text| path.is_absolute() && !text.contains('\n'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::limits::{MAX_FILES_PER_ITEM, TEXT_MAX_BYTES};
    use crate::history::{Classified, classify};
    use crate::spans::trace_capture::capture_trace;

    const ROOT: &str = if cfg!(windows) { "C:/" } else { "/" };
    const SENTINEL: &str = "SENTINEL-7f3a";

    fn file(name: &str) -> PathBuf {
        PathBuf::from(format!("{ROOT}{name}"))
    }

    fn text_hash(text: &str, full_len: usize) -> String {
        content_hash(&Primary::Text { text, full_len })
    }

    fn image(width: u32, height: u32, png: Option<Vec<u8>>) -> Body {
        Body::Image(ClipImage {
            rgba: (0..16).collect(),
            width,
            height,
            png,
        })
    }

    #[test]
    fn hash_reads_the_primary_content_only() {
        assert_eq!(text_hash("a\r\nb\r\n", 6), text_hash("a\nb\n", 4));
        assert_ne!(text_hash("a\nb", 3), text_hash("a b", 3));
        assert_ne!(text_hash("same", 10), text_hash("same", 11));
        assert_ne!(text_hash("same", 4), text_hash("same", 11));
        assert_eq!(
            content_hash(&image(2, 2, None).primary()),
            content_hash(&image(2, 2, Some(vec![1])).primary())
        );
        assert_ne!(
            content_hash(&image(4, 1, None).primary()),
            content_hash(&image(1, 4, None).primary())
        );
        let path = file("a");
        assert_ne!(
            content_hash(&Primary::Files(std::slice::from_ref(&path))),
            text_hash(path.to_str().unwrap(), path.as_os_str().len())
        );
    }

    #[test]
    fn stored_hashes_stay_the_same_between_versions() {
        assert_eq!(
            text_hash("a\nb", 3),
            "4930252210319b32b80fc460afbf2d8bd33efa58de16f861fc6cff5a4f402c20"
        );
        assert_eq!(
            text_hash("a\nb", 9),
            "76a5f0b186a87498bc8e3035c92b1f2c86fe325135af34dbd6a60674b49f7e67"
        );
        assert_eq!(
            content_hash(&Primary::Image {
                rgba: &[1, 2, 3, 4],
                width: 1,
                height: 1
            }),
            "9877bdac475c8d466f2b982a5938537c0611540450cd02b65f6a2bf4bacad314"
        );
    }

    #[test]
    fn text_limit() {
        let at_limit = ClipText::limited("a".repeat(TEXT_MAX_BYTES), TEXT_MAX_BYTES);
        assert_eq!(
            (at_limit.text.len(), at_limit.full_len),
            (TEXT_MAX_BYTES, TEXT_MAX_BYTES)
        );

        let over = ClipText::limited("a".repeat(TEXT_MAX_BYTES + 1), TEXT_MAX_BYTES + 1);
        assert_eq!(
            (over.text.len(), over.full_len),
            (TEXT_MAX_BYTES, TEXT_MAX_BYTES + 1)
        );

        let split_char = format!("{}é", "a".repeat(TEXT_MAX_BYTES - 1));
        let snapshot = Snapshot {
            text: Some(ClipText {
                text: split_char,
                full_len: 0,
            }),
            ..Snapshot::default()
        };
        let Some(Classified {
            body: Body::Text(cut),
            ..
        }) = classify(snapshot, None)
        else {
            panic!("text is kept");
        };
        assert_eq!(
            (cut.text.len(), cut.full_len),
            (TEXT_MAX_BYTES - 1, TEXT_MAX_BYTES + 1)
        );
    }

    #[test]
    fn file_list() {
        let three = [file("a.txt"), file("b c.txt"), file("ç.txt\r")];
        assert_eq!(decode_files(&encode_files(&three)), three);
        assert_eq!(decode_files(""), Vec::<PathBuf>::new());

        let broken = [
            file("a"),
            file(&format!("{SENTINEL}\nb")),
            PathBuf::from("relative"),
            file("c"),
        ];
        let (encoded, trace) = capture_trace(|| encode_files(&broken));
        assert_eq!(encoded, format!("{ROOT}a\n{ROOT}c"));
        assert!(trace.contains("dropped=2"), "{trace}");
        assert!(!trace.contains(SENTINEL), "{trace}");

        let many: Vec<PathBuf> = (0..=MAX_FILES_PER_ITEM)
            .map(|n| file(&n.to_string()))
            .collect();
        assert_eq!(decode_files(&encode_files(&many)), many[..1_000]);
    }

    #[test]
    fn content_debug() {
        let text = ClipText {
            text: SENTINEL.to_owned(),
            full_len: 99,
        };
        let picture = ClipImage {
            rgba: SENTINEL.as_bytes().to_vec(),
            width: 3,
            height: 1,
            png: Some(SENTINEL.as_bytes().to_vec()),
        };
        let files = vec![file(SENTINEL)];
        let bodies = [
            Body::Text(text.clone()),
            Body::Image(picture.clone()),
            Body::Files(files.clone()),
        ];
        let classified = Classified {
            kind: crate::clipboard::ClipboardKind::Link,
            body: bodies[0].clone(),
            html: Some(SENTINEL.as_bytes().to_vec()),
            rtf: Some(SENTINEL.as_bytes().to_vec()),
            title: Some(SENTINEL.to_owned()),
        };
        let snapshot = Snapshot {
            text: Some(text),
            html: classified.html.clone(),
            rtf: classified.rtf.clone(),
            image: Some(picture),
            files,
        };
        let primaries: Vec<Primary<'_>> = bodies.iter().map(Body::primary).collect();
        let printed = format!("{snapshot:?} {bodies:?} {primaries:?} {classified:?}");
        let sentinel_bytes = format!("{:?}", SENTINEL.as_bytes());
        assert!(!printed.contains(SENTINEL), "{printed}");
        assert!(
            !printed.contains(sentinel_bytes.trim_matches(['[', ']'])),
            "{printed}"
        );
        assert!(printed.contains("full_len: 99"), "{printed}");
    }
}
