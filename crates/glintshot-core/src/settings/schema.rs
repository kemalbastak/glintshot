use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::{Platform, SETTINGS_VERSION};
use crate::image_ops::ImageFormat;
use crate::shortcut::ShortcutId;
use crate::shortcut::rules::ToolKey;

pub(crate) const MAX_FOLDER_CHARS: usize = 1024;
pub(crate) const DEFAULT_COLOR: &str = "#F2B544";
const DEFAULT_PATTERN: &str = "Glintshot {date} {time}";
const DEFAULT_FOLDER_NAME: &str = "Glintshot";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Extras(BTreeMap<&'static str, Map<String, Value>>);

impl Extras {
    pub fn get(&self, path: &str) -> Option<&Map<String, Value>> {
        self.0.get(path)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn insert(&mut self, path: &'static str, map: Map<String, Value>) {
        if !map.is_empty() {
            self.0.insert(path, map);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AfterCapture {
    pub copy_to_clipboard: bool,
    pub show_quick_card: bool,
    pub play_sound: bool,
    pub shutter_effect: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LanguagePref {
    System,
    Tag(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveSettings {
    pub folder: PathBuf,
    pub format: ImageFormat,
    pub filename_pattern: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct General {
    pub language: LanguagePref,
    pub launch_at_login: bool,
    pub after_capture: AfterCapture,
    pub save: SaveSettings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutPair {
    pub mac: Option<String>,
    pub win: Option<String>,
}

impl ShortcutPair {
    fn new(mac: Option<&str>, win: Option<&str>) -> Self {
        Self {
            mac: mac.map(str::to_owned),
            win: win.map(str::to_owned),
        }
    }

    pub fn for_platform(&self, platform: Platform) -> Option<&str> {
        match platform {
            Platform::MacOs => self.mac.as_deref(),
            Platform::Windows => self.win.as_deref(),
        }
    }

    pub fn set(&mut self, platform: Platform, accelerator: Option<String>) {
        match platform {
            Platform::MacOs => self.mac = accelerator,
            Platform::Windows => self.win = accelerator,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolKeys {
    pub arrow: char,
    pub rect: char,
    pub ellipse: char,
    pub line: char,
    pub pen: char,
    pub text: char,
    pub mosaic: char,
    pub highlight: char,
    pub step: char,
    pub crop: char,
    pub select: char,
    pub image: char,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcuts {
    pub capture_area: ShortcutPair,
    pub capture_full: ShortcutPair,
    pub recapture_last: ShortcutPair,
    pub capture_text: ShortcutPair,
    pub clipboard_history: ShortcutPair,
    pub open_recent: ShortcutPair,
    pub paste_next_queued: ShortcutPair,
    pub tools: ToolKeys,
}

impl ToolKeys {
    pub fn get(&self, tool: ToolKey) -> char {
        match tool {
            ToolKey::Arrow => self.arrow,
            ToolKey::Rect => self.rect,
            ToolKey::Ellipse => self.ellipse,
            ToolKey::Line => self.line,
            ToolKey::Pen => self.pen,
            ToolKey::Text => self.text,
            ToolKey::Mosaic => self.mosaic,
            ToolKey::Highlight => self.highlight,
            ToolKey::Step => self.step,
            ToolKey::Crop => self.crop,
            ToolKey::Select => self.select,
            ToolKey::Image => self.image,
        }
    }

    pub fn set(&mut self, tool: ToolKey, key: char) {
        let field = match tool {
            ToolKey::Arrow => &mut self.arrow,
            ToolKey::Rect => &mut self.rect,
            ToolKey::Ellipse => &mut self.ellipse,
            ToolKey::Line => &mut self.line,
            ToolKey::Pen => &mut self.pen,
            ToolKey::Text => &mut self.text,
            ToolKey::Mosaic => &mut self.mosaic,
            ToolKey::Highlight => &mut self.highlight,
            ToolKey::Step => &mut self.step,
            ToolKey::Crop => &mut self.crop,
            ToolKey::Select => &mut self.select,
            ToolKey::Image => &mut self.image,
        };
        *field = key;
    }
}

impl Shortcuts {
    pub fn defaults() -> Self {
        Self {
            capture_area: ShortcutPair::new(Some("Cmd+Shift+D"), Some("Ctrl+Shift+D")),
            capture_full: ShortcutPair::new(Some("Alt+Shift+3"), None),
            recapture_last: ShortcutPair::new(None, None),
            capture_text: ShortcutPair::new(None, None),
            clipboard_history: ShortcutPair::new(Some("Cmd+Shift+V"), Some("Ctrl+Shift+V")),
            open_recent: ShortcutPair::new(None, None),
            paste_next_queued: ShortcutPair::new(None, None),
            tools: ToolKeys {
                arrow: 'A',
                rect: 'R',
                ellipse: 'E',
                line: 'L',
                pen: 'P',
                text: 'T',
                mosaic: 'M',
                highlight: 'H',
                step: 'N',
                crop: 'C',
                select: 'V',
                image: 'I',
            },
        }
    }

    pub fn pair(&self, id: ShortcutId) -> &ShortcutPair {
        match id {
            ShortcutId::CaptureArea => &self.capture_area,
            ShortcutId::CaptureFull => &self.capture_full,
            ShortcutId::RecaptureLast => &self.recapture_last,
            ShortcutId::CaptureText => &self.capture_text,
            ShortcutId::ClipboardHistory => &self.clipboard_history,
            ShortcutId::OpenRecent => &self.open_recent,
            ShortcutId::PasteNextQueued => &self.paste_next_queued,
        }
    }

    pub fn pair_mut(&mut self, id: ShortcutId) -> &mut ShortcutPair {
        match id {
            ShortcutId::CaptureArea => &mut self.capture_area,
            ShortcutId::CaptureFull => &mut self.capture_full,
            ShortcutId::RecaptureLast => &mut self.recapture_last,
            ShortcutId::CaptureText => &mut self.capture_text,
            ShortcutId::ClipboardHistory => &mut self.clipboard_history,
            ShortcutId::OpenRecent => &mut self.open_recent,
            ShortcutId::PasteNextQueued => &mut self.paste_next_queued,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrokePt(u8);

impl StrokePt {
    pub const MIN: u8 = 1;
    pub const MAX: u8 = 60;
    pub const DEFAULT: Self = Self(4);

    pub fn new(pt: u64) -> Option<Self> {
        u8::try_from(pt)
            .ok()
            .filter(|pt| (Self::MIN..=Self::MAX).contains(pt))
            .map(Self)
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

/// Files before settings version 2 and state version 4 store a name.
pub fn stroke_from_name(name: &str) -> Option<StrokePt> {
    match name {
        "thin" => Some(StrokePt(2)),
        "medium" => Some(StrokePt(4)),
        "thick" => Some(StrokePt(7)),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrowStyle {
    Straight,
    Curved,
    Double,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MosaicMode {
    Pixelate,
    Blur,
    Solid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HexColor(String);

impl HexColor {
    pub fn parse(s: &str) -> Option<Self> {
        match s.as_bytes() {
            [b'#', digits @ ..]
                if digits.len() == 6 && digits.iter().all(u8::is_ascii_hexdigit) =>
            {
                Some(Self(s.to_ascii_uppercase()))
            }
            _ => None,
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for HexColor {
    fn default() -> Self {
        Self(DEFAULT_COLOR.to_owned())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editor {
    pub default_color: HexColor,
    pub stroke_width: StrokePt,
    pub font_size_pt: u8,
    pub arrow_style: ArrowStyle,
    pub mosaic_mode: MosaicMode,
    pub mosaic_intensity: u8,
    pub remember_last_tool: bool,
    pub close_after_save: bool,
    pub save_retina_2x: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShelfPosition {
    Bottom,
    Top,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipboardTypes {
    pub text: bool,
    pub image: bool,
    pub link: bool,
    pub file: bool,
    pub color: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardTypeKey {
    Text,
    Image,
    Link,
    File,
    Color,
}

impl ClipboardTypes {
    pub(super) fn set(&mut self, kind: ClipboardTypeKey, on: bool) {
        *match kind {
            ClipboardTypeKey::Text => &mut self.text,
            ClipboardTypeKey::Image => &mut self.image,
            ClipboardTypeKey::Link => &mut self.link,
            ClipboardTypeKey::File => &mut self.file,
            ClipboardTypeKey::Color => &mut self.color,
        } = on;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExcludedApp {
    pub id: String,
    pub name: String,
    pub(super) extras: Map<String, Value>,
}

impl ExcludedApp {
    pub fn new(id: String, name: String) -> Self {
        Self {
            id,
            name,
            extras: Map::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClipboardSettings {
    pub enabled: bool,
    pub retention_days: Option<u32>,
    pub shelf_position: ShelfPosition,
    pub horizontal_height: u32,
    pub vertical_width: u32,
    pub types: ClipboardTypes,
    pub ocr_images: bool,
    pub copy_sound: bool,
    pub mask_sensitive: bool,
    pub skip_password_managers: bool,
    pub excluded_apps: Vec<ExcludedApp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Updates {
    pub auto_check: bool,
    pub auto_download: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub version: u32,
    pub general: General,
    pub shortcuts: Shortcuts,
    pub editor: Editor,
    pub clipboard: ClipboardSettings,
    pub updates: Updates,
    pub(super) extras: Extras,
}

impl Settings {
    pub fn defaults(_platform: Platform, pictures_dir: &Path) -> Self {
        Self {
            version: SETTINGS_VERSION,
            general: General {
                language: LanguagePref::System,
                launch_at_login: true,
                after_capture: AfterCapture {
                    copy_to_clipboard: true,
                    show_quick_card: true,
                    play_sound: false,
                    shutter_effect: true,
                },
                save: SaveSettings {
                    folder: pictures_dir.join(DEFAULT_FOLDER_NAME),
                    format: ImageFormat::Png,
                    filename_pattern: DEFAULT_PATTERN.to_owned(),
                },
            },
            shortcuts: Shortcuts::defaults(),
            editor: Editor {
                default_color: HexColor::default(),
                stroke_width: StrokePt::DEFAULT,
                font_size_pt: 18,
                arrow_style: ArrowStyle::Curved,
                mosaic_mode: MosaicMode::Pixelate,
                mosaic_intensity: 6,
                remember_last_tool: true,
                close_after_save: true,
                save_retina_2x: true,
            },
            clipboard: ClipboardSettings {
                enabled: true,
                retention_days: Some(30),
                shelf_position: ShelfPosition::Bottom,
                horizontal_height: 300,
                vertical_width: 380,
                types: ClipboardTypes {
                    text: true,
                    image: true,
                    link: true,
                    file: true,
                    color: true,
                },
                ocr_images: true,
                copy_sound: false,
                mask_sensitive: true,
                skip_password_managers: true,
                excluded_apps: Vec::new(),
            },
            updates: Updates {
                auto_check: true,
                auto_download: true,
            },
            extras: Extras::default(),
        }
    }

    pub fn extras(&self) -> &Extras {
        &self.extras
    }
}

macro_rules! named_enum {
    ($ty:ident { $($variant:ident => $name:literal),+ $(,)? }) => {
        impl $ty {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)+
                }
            }

            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }
    };
}
pub(crate) use named_enum;

named_enum!(ArrowStyle { Straight => "straight", Curved => "curved", Double => "double" });
named_enum!(MosaicMode { Pixelate => "pixelate", Blur => "blur", Solid => "solid" });
named_enum!(ShelfPosition { Bottom => "bottom", Top => "top", Left => "left", Right => "right" });
named_enum!(ClipboardTypeKey { Text => "text", Image => "image", Link => "link", File => "file", Color => "color" });

pub(crate) fn format_from_name(name: &str) -> Option<ImageFormat> {
    [ImageFormat::Png, ImageFormat::Jpg, ImageFormat::Webp]
        .into_iter()
        .find(|f| f.extension() == name)
}

pub(crate) fn is_language_tag(s: &str) -> bool {
    let mut parts = s.split('-');
    let primary_ok = parts
        .next()
        .is_some_and(|p| (2..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphabetic()));
    let mut subtags = 0;
    for part in parts {
        subtags += 1;
        if subtags > 3
            || !(2..=8).contains(&part.len())
            || !part.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return false;
        }
    }
    primary_ok
}

pub(crate) fn is_valid_folder(platform: Platform, s: &str) -> bool {
    let absolute = match platform {
        Platform::MacOs => s.starts_with('/'),
        Platform::Windows => {
            s.starts_with(r"\\")
                || matches!(s.as_bytes(), [d, b':', b'\\' | b'/', ..] if d.is_ascii_alphabetic())
        }
    };
    absolute && s.chars().count() <= MAX_FOLDER_CHARS && !s.chars().any(char::is_control)
}
