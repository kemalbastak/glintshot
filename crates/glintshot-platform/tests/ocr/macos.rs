#![cfg(target_os = "macos")]
#![allow(clippy::print_stderr, clippy::unwrap_used)]

use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use glintshot_core::capture::controller::{CaptureMode, ControllerConfig, ControllerEvent};
use glintshot_core::capture::driver::CaptureDriver;
use glintshot_core::capture::layout_cell::LayoutCell;
use glintshot_core::capture::mock::{DriverMocks, layout_of, monitor};
use glintshot_core::errors::PlatformError;
use glintshot_core::geometry::PhysRect;
use glintshot_core::image_ops::decode_png;
use glintshot_core::ocr::{
    ExportedPixels, OCR_TILE_SIDE, OcrEngine, OcrError, OcrRequest, ReadOutcome, TextReader,
    TextReaderDeps, Tile, merge_lines, read_limit_ms, tile_plan,
};
use glintshot_core::post_capture::mock::PostCaptureMocks;
use glintshot_platform::clock::SystemClock;
use glintshot_platform::ocr::VisionOcr;
use objc2::MainThreadMarker;
use objc2::rc::autoreleasepool;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSFont, NSFontAttributeName, NSGraphicsContext, NSStringDrawing};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGImageAlphaInfo, kCGColorSpaceSRGB,
};
use objc2_foundation::{NSDictionary, NSString};

const ENGLISH: [&str; 16] = [
    "river", "stone", "lamp", "green", "winter", "orange", "table", "silver", "cloud", "paper",
    "garden", "window", "yellow", "mirror", "candle", "forest",
];
const TURKISH: [&str; 16] = [
    "güneş", "ışık", "kağıt", "yağmur", "çiçek", "şehir", "bahçe", "pencere", "sarı", "ağaç",
    "köprü", "yıldız", "gümüş", "orman", "masa", "deniz",
];
const MOST_WRONG_LETTERS: usize = 3;
const PAGE_SIZES: [(u32, u32); 4] = [(2_880, 700), (2_880, 2_600), (3_400, 2_600), (5_120, 700)];

struct Picture {
    pixels: Arc<Vec<u8>>,
    width: u32,
    height: u32,
}

struct Generator(u64);

impl Generator {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % limit as u64) as usize
    }

    fn line(&mut self, vocabulary: &[&str], words: usize, letters: usize) -> String {
        let mut text = vocabulary[self.below(vocabulary.len())].to_owned();
        for _ in 1..words {
            let word = vocabulary[self.below(vocabulary.len())];
            if text.chars().count() + 1 + word.chars().count() > letters {
                break;
            }
            text.push(' ');
            text.push_str(word);
        }
        text
    }
}

struct PageSpec<'a> {
    width: u32,
    height: u32,
    margin: u32,
    seed: u64,
    vocabulary: &'a [&'a str],
}

impl PageSpec<'_> {
    fn lines(&self) -> Vec<(u32, String)> {
        let mut generator = Generator(self.seed);
        (self.margin..=self.height - 34)
            .step_by(44)
            .map(|y| {
                let words = 3 + generator.below(self.width as usize / 70);
                let letters = (self.width - 2 * self.margin) as usize / 13;
                (y, generator.line(self.vocabulary, words, letters))
            })
            .collect()
    }

    fn texts(&self) -> Vec<String> {
        self.lines().into_iter().map(|(_, text)| text).collect()
    }

    fn picture(&self) -> Picture {
        let stride = self.width as usize * 4;
        let mut pixels = vec![u8::MAX; stride * self.height as usize];
        let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).unwrap();
        let context = unsafe {
            CGBitmapContextCreate(
                pixels.as_mut_ptr().cast(),
                self.width as usize,
                self.height as usize,
                8,
                stride,
                Some(&space),
                CGImageAlphaInfo::NoneSkipLast.0,
            )
        }
        .unwrap();
        autoreleasepool(|_| {
            let canvas = NSGraphicsContext::graphicsContextWithCGContext_flipped(&context, false);
            NSGraphicsContext::setCurrentContext(Some(&canvas));
            let font = NSFont::systemFontOfSize(26.0);
            let font: &AnyObject = font.as_ref();
            let attributes = NSDictionary::from_slices(&[unsafe { NSFontAttributeName }], &[font]);
            for (y, text) in self.lines() {
                let text = NSString::from_str(&text);
                let size = unsafe { text.sizeWithAttributes(Some(&attributes)) };
                assert!(f64::from(self.margin) + size.width <= f64::from(self.width));
                let bottom = f64::from(self.height - y) - size.height;
                unsafe {
                    text.drawAtPoint_withAttributes(
                        CGPoint::new(f64::from(self.margin), bottom),
                        Some(&attributes),
                    );
                }
            }
            NSGraphicsContext::setCurrentContext(None);
        });
        drop(context);
        Picture {
            pixels: Arc::new(pixels),
            width: self.width,
            height: self.height,
        }
    }
}

fn fixture(name: &str) -> Picture {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ocr")
        .join(name)
        .with_extension("png");
    picture_at(&file)
}

fn picture_at(file: &Path) -> Picture {
    let (pixels, width, height) = decode_png(std::fs::read(file).unwrap()).unwrap();
    Picture {
        pixels: Arc::new(pixels),
        width,
        height,
    }
}

fn read_tiles(picture: &Picture, tiles: &[Tile], languages: &[&str]) -> Vec<String> {
    let languages: Vec<String> = languages.iter().map(|tag| (*tag).to_owned()).collect();
    let parts = tiles
        .iter()
        .map(|tile| {
            let request = OcrRequest {
                pixels: &picture.pixels,
                stride: picture.width * 4,
                tile: tile.rect,
                languages: &languages,
                word_seams: &tile.word_seams(picture.width),
            };
            (*tile, VisionOcr.recognize(&request, &|| false).unwrap())
        })
        .collect();
    merge_lines(parts)
        .into_iter()
        .map(|line| line.into_inner())
        .collect()
}

fn read(picture: &Picture, languages: &[&str]) -> Vec<String> {
    let side = VisionOcr.max_side().unwrap();
    let plan = tile_plan(picture.width, picture.height, side).unwrap();
    read_tiles(picture, &plan.tiles, languages)
}

fn wrong_letters(expected: &str, found: &str) -> usize {
    let found: Vec<char> = found.chars().collect();
    let mut row: Vec<usize> = (0..=found.len()).collect();
    for (i, letter) in expected.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, other) in found.iter().enumerate() {
            let replaced = diagonal + usize::from(letter != *other);
            diagonal = row[j + 1];
            row[j + 1] = replaced.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[found.len()]
}

struct Misread {
    wrong: usize,
    detail: String,
}

fn misread_lines(page: &str, expected: &[String], found: &[String]) -> Vec<Misread> {
    assert_eq!(found.len(), expected.len(), "{page}: {found:#?}");
    let pairs = expected.iter().zip(found);
    pairs
        .filter(|(expected, found)| expected != found)
        .map(|(expected, found)| {
            let wrong = wrong_letters(expected, found);
            Misread {
                wrong,
                detail: format!("{page}: {wrong} wrong letters\n{expected}\n{found}"),
            }
        })
        .collect()
}

fn split_off_extra_lines(expected: &[String], found: &mut Vec<String>) -> Vec<String> {
    let mut extra = Vec::new();
    while found.len() > expected.len() {
        let pairs = expected.iter().zip(found.iter());
        let first_strange = pairs
            .take_while(|(expected, found)| wrong_letters(expected, found) <= MOST_WRONG_LETTERS)
            .count();
        extra.push(found.remove(first_strange));
    }
    extra
}

fn has_the_same_words(expected: &str, found: &str) -> bool {
    let shortest = expected.split(' ').map(str::len).min().unwrap_or_default();
    wrong_letters(expected, found) <= shortest
}

fn assert_readable(misread: &[Misread]) {
    let broken: Vec<&str> = misread
        .iter()
        .filter(|line| line.wrong > MOST_WRONG_LETTERS)
        .map(|line| line.detail.as_str())
        .collect();
    assert!(broken.is_empty(), "{}", broken.join("\n"));
}

#[test]
fn vision_reads_the_text_fixtures_in_reading_order() {
    let cases: [(&str, &[&str], &[&str]); 5] = [
        (
            "latin",
            &["en-US"],
            &[
                "The quick brown fox jumps over the lazy dog",
                "Invoice 2048 for 315 green lamps",
                "Meeting at noon in the garden room",
            ],
        ),
        (
            "columns",
            &["en-US"],
            &[
                "Morning train",
                "Evening boat",
                "Copper kettle",
                "Wooden spoon",
                "Northern harbour",
                "Southern valley",
                "Quiet library",
                "Crowded market",
            ],
        ),
        (
            "turkish",
            &["tr-TR", "en-US"],
            &["İstanbul ve ısparta güzel şehirler", "İZMİR IĞDIR İĞNE"],
        ),
        ("word-16", &[], &["GLINTSECRET"]),
        ("word-24", &[], &["GLINTSECRET"]),
    ];
    for (name, languages, expected) in cases {
        assert_eq!(read(&fixture(name), languages), expected, "{name}");
    }
}

#[test]
fn vision_finds_no_text_where_there_is_none() {
    for name in ["blank", "noise"] {
        assert!(read(&fixture(name), &["en-US"]).is_empty(), "{name}");
    }
}

#[test]
fn vision_lists_english_and_never_exceeds_the_tile_side() {
    let languages = VisionOcr.supported_languages().unwrap();
    assert!(languages.iter().any(|tag| tag == "en-US"));
    assert_eq!(VisionOcr.supported_languages().unwrap(), languages);
    assert_eq!(VisionOcr.max_side(), Ok(OCR_TILE_SIDE));
}

#[test]
fn vision_refuses_a_picture_without_pixels_and_one_pixel() {
    for (bytes, side) in [(0, 0), (4, 1)] {
        let pixels = Arc::new(vec![u8::MAX; bytes]);
        let request = OcrRequest {
            pixels: &pixels,
            stride: side * 4,
            tile: PhysRect {
                x: 0,
                y: 0,
                width: side,
                height: side,
            },
            languages: &[],
            word_seams: &[],
        };
        assert_eq!(
            VisionOcr.recognize(&request, &|| false),
            Err(OcrError::Platform(PlatformError::Unavailable {
                operation: "ocr_tile"
            }))
        );
    }
}

#[test]
fn vision_reads_on_a_named_worker_and_gives_the_pixels_back() {
    let picture = fixture("word-24");
    let pixels = Arc::clone(&picture.pixels);
    let worker = thread::Builder::new()
        .name("ocr-worker".to_owned())
        .spawn(move || {
            assert_eq!(thread::current().name(), Some("ocr-worker"));
            assert!(MainThreadMarker::new().is_none());
            read(&picture, &[])
        })
        .unwrap();
    assert_eq!(worker.join().unwrap(), ["GLINTSECRET"]);
    // Vision frees its image, and with it our reference, on its own queue shortly after the read.
    let deadline = Instant::now() + Duration::from_secs(10);
    while Arc::strong_count(&pixels) > 1 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(Arc::strong_count(&pixels), 1);
}

#[test]
fn a_wide_strip_is_read_in_order() {
    let mut generator = Generator(5);
    let expected: Vec<String> = (0..2).map(|_| generator.line(&ENGLISH, 60, 290)).collect();
    let found = read(&fixture("strip-10000x400"), &["en-US"]);
    assert_readable(&misread_lines("strip-10000x400", &expected, &found));
}

#[test]
fn a_dense_page_cut_at_twenty_heights_gives_every_line_once() {
    let picture = fixture("dense-2048");
    let mut generator = Generator(7);
    let expected: Vec<String> = (0..300).map(|_| generator.line(&ENGLISH, 12, 84)).collect();
    let rows = |top: u32, bottom: u32| PhysRect {
        x: 0,
        y: top as i32,
        width: picture.width,
        height: bottom - top,
    };
    for border in 1_014..1_034 {
        let tiles = [
            Tile {
                rect: rows(0, border + 128),
                owned: rows(0, border),
            },
            Tile {
                rect: rows(border - 128, picture.height),
                owned: rows(border, picture.height),
            },
        ];
        let found = read_tiles(&picture, &tiles, &["en-US"]);
        assert_eq!(found.len(), expected.len(), "border at {border}");
        for (expected, found) in expected.iter().zip(&found) {
            assert!(
                has_the_same_words(expected, found),
                "border at {border}\n{expected}\n{found}"
            );
        }
    }
}

#[test]
fn the_seam_pages_keep_every_line() {
    for (width, height, margin) in [(2_880, 2_600, 0), (5_120, 700, 5)] {
        let name = format!("seam-{width}x{height}");
        let page = PageSpec {
            width,
            height,
            margin,
            seed: 11,
            vocabulary: &ENGLISH,
        };
        let found = read(&fixture(&name), &["en-US"]);
        assert_readable(&misread_lines(&name, &page.texts(), &found));
    }
}

#[test]
fn s23_generated_pages_keep_every_line() {
    let is_full = std::env::var_os("GLINTSHOT_S23_FULL").is_some_and(|value| value == "1");
    let (seeds, margins): (&[u64], &[u32]) = if is_full {
        (&[11, 12, 13], &[0, 2, 5, 20])
    } else {
        (&[11], &[0])
    };
    let mut pages = Vec::new();
    for &seed in seeds {
        for &margin in margins {
            pages.extend(PAGE_SIZES.map(|(width, height)| PageSpec {
                width,
                height,
                margin,
                seed,
                vocabulary: &ENGLISH,
            }));
        }
    }
    let (mut lines, mut extra) = (0, 0);
    let mut misread = Vec::new();
    for page in &pages {
        let name = format!(
            "{}x{} margin {} seed {}",
            page.width, page.height, page.margin, page.seed
        );
        let expected = page.texts();
        let mut found = read(&page.picture(), &["en-US"]);
        for line in split_off_extra_lines(&expected, &mut found) {
            let is_a_copy = expected.iter().any(|expected| expected.contains(&line));
            assert!(!is_a_copy, "{name}: doubled\n{line}");
            eprintln!("S23 extra line on {name}: {line}");
            extra += 1;
        }
        misread.extend(misread_lines(&name, &expected, &found));
        lines += expected.len();
    }
    let page_count = pages.len();
    eprintln!(
        "S23 pages={page_count} lines={lines} misread={} extra={extra}",
        misread.len()
    );
    assert_readable(&misread);
}

#[test]
fn s23_turkish_page_keeps_every_line() {
    let turkish = PageSpec {
        width: 2_880,
        height: 2_600,
        margin: 0,
        seed: 11,
        vocabulary: &TURKISH,
    };
    let expected = turkish.texts();
    let found = read(&turkish.picture(), &["tr-TR", "en-US"]);
    let misread = misread_lines("Turkish page", &expected, &found);
    let line_count = expected.len();
    eprintln!("S23 Turkish lines={line_count} misread={}", misread.len());
    assert_readable(&misread);
}

const SECRET: &str = "GLINTSECRET";
const MOSAIC_MODES: [&str; 3] = ["pixelate", "blur", "solid"];
const WORD_SIZES: [u32; 2] = [16, 24];
const SHEET_COLUMNS: u32 = 3;
const INTENSITIES: u32 = 10;
const S17_POSITIONS: u32 = 25;

fn correct_characters(found: &[String]) -> usize {
    let secret: Vec<char> = SECRET.chars().collect();
    let mut longest = 0;
    for line in found {
        let line: Vec<char> = line.chars().flat_map(char::to_uppercase).collect();
        for length in 1..=secret.len() {
            let is_read = secret
                .windows(length)
                .any(|part| line.windows(length).any(|read| read == part));
            if is_read {
                longest = longest.max(length);
            }
        }
    }
    longest
}

fn read_field(sheet: &Picture, column: u32, row: u32) -> Vec<String> {
    let (width, height) = (sheet.width / SHEET_COLUMNS, sheet.height / INTENSITIES);
    let rect = PhysRect {
        x: (column * width) as i32,
        y: (row * height) as i32,
        width,
        height,
    };
    read_tiles(sheet, &[Tile { rect, owned: rect }], &[])
}

#[test]
fn correct_characters_are_the_longest_common_part_in_any_case() {
    let cases: [(&[&str], usize); 5] = [
        (&[], 0),
        (&["", "0 - 8"], 0),
        (&["xxe"], 1),
        (&["GLxxSECRxx", "lint"], 4),
        (&["a glintsecret b"], 11),
    ];
    for (found, expected) in cases {
        let found: Vec<String> = found.iter().map(|&line| line.to_owned()).collect();
        assert_eq!(correct_characters(&found), expected, "{found:?}");
    }
}

#[test]
fn vision_reads_no_character_of_a_word_under_a_mosaic() {
    let mut read_fields = Vec::new();
    for size in WORD_SIZES {
        for mode in MOSAIC_MODES {
            let name = format!("mosaic-{mode}-{size}");
            let sheet = fixture(&name);
            for row in 0..INTENSITIES {
                for column in 0..SHEET_COLUMNS {
                    let found = read_field(&sheet, column, row);
                    if correct_characters(&found) > 0 {
                        let intensity = row + 1;
                        read_fields.push(format!("{name} {intensity} at {column}: {found:?}"));
                    }
                }
            }
        }
    }
    assert!(read_fields.is_empty(), "{}", read_fields.join("\n"));
}

#[test]
fn s17_no_picture_of_the_full_set_gives_a_character() {
    let Some(folder) = std::env::var_os("GLINTSHOT_S17_DIR") else {
        return;
    };
    let mut reads = 0;
    let mut failed = Vec::new();
    for size in WORD_SIZES {
        for mode in MOSAIC_MODES {
            for intensity in 1..=INTENSITIES {
                let (mut worst, mut texts) = (0, 0);
                for position in 0..S17_POSITIONS {
                    let name = format!("s17-{mode}-{size}-{intensity}-{position}.png");
                    let found = read(&picture_at(&Path::new(&folder).join(&name)), &[]);
                    let correct = correct_characters(&found);
                    if correct > 0 {
                        failed.push(format!("{name}: {correct} of {found:?}"));
                    }
                    worst = worst.max(correct);
                    texts += usize::from(!found.is_empty());
                    reads += 1;
                }
                eprintln!(
                    "S17 {mode} {size} px intensity {intensity}: worst {worst}, text in {texts}"
                );
            }
        }
    }
    eprintln!("S17 reads={reads} failed={}", failed.len());
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

struct TextCaptures {
    mocks: DriverMocks,
    post: PostCaptureMocks,
    driver: Arc<CaptureDriver>,
    reader: TextReader,
}

impl TextCaptures {
    fn new() -> Self {
        let layout = layout_of(vec![monitor(1, 0.0, 4.0, 3.0, 2.0)]);
        let mocks = DriverMocks::new(layout.clone(), 77);
        let post = PostCaptureMocks::new(&mocks, layout.clone());
        let driver = Arc::new(CaptureDriver::new(
            mocks.deps(Arc::new(|_| {})),
            ControllerConfig::default(),
            LayoutCell::new(layout),
        ));
        let reader = TextReader::new(TextReaderDeps {
            engine: Arc::new(VisionOcr),
            driver: Arc::clone(&driver),
            clipboard: post.clipboard.clone(),
            sound: post.sound.clone(),
            settings: Arc::clone(&post.settings),
            clock: Arc::new(SystemClock::new()),
        });
        Self {
            mocks,
            post,
            driver,
            reader,
        }
    }

    fn read(&self, picture: &Picture, cancel_after: Option<Duration>) -> ReadOutcome {
        self.mocks.clock.advance(301);
        let mode = CaptureMode::Text;
        self.driver
            .dispatch(ControllerEvent::Trigger { mode })
            .unwrap();
        let capture = self.driver.active_capture().unwrap();
        let limit_ms = read_limit_ms(picture.width, picture.height);
        let guard = self.driver.begin_reading(capture, limit_ms);
        let guard = guard.unwrap().unwrap();
        let image = ExportedPixels {
            width: picture.width,
            height: picture.height,
            rgba: Arc::clone(&picture.pixels),
        };
        thread::scope(|scope| {
            if let Some(delay) = cancel_after {
                scope.spawn(move || {
                    thread::sleep(delay);
                    self.driver
                        .dispatch(ControllerEvent::Cancel { capture })
                        .unwrap();
                });
            }
            self.reader.read(guard, image, &["en-US".to_owned()])
        })
    }
}

#[test]
fn a_cancelled_read_never_spoils_the_next_one() {
    let captures = TextCaptures::new();
    let (dense, latin) = (fixture("dense-2048"), fixture("latin"));
    for (round, delay_ms) in [0, 50, 300, 600, 1_000, 1_500].into_iter().enumerate() {
        let delay = Duration::from_millis(delay_ms);
        let started = Instant::now();
        assert_eq!(
            captures.read(&dense, Some(delay)),
            ReadOutcome::Cancelled,
            "{delay_ms}"
        );
        let left_ms = started.elapsed().saturating_sub(delay).as_millis();
        assert!(left_ms < 1_000, "{delay_ms}: left {left_ms} ms after Esc");
        assert_eq!(captures.post.clipboard.writes().len(), round);

        let next = captures.read(&latin, None);
        assert!(matches!(next, ReadOutcome::Copied { .. }), "{delay_ms}");
        let mut written = captures.post.clipboard.writes().remove(round);
        let text = String::from_utf8(written.entries.remove(0).1).unwrap();
        assert_eq!(
            text.lines().next(),
            Some("The quick brown fox jumps over the lazy dog"),
            "{delay_ms}"
        );
    }
}
