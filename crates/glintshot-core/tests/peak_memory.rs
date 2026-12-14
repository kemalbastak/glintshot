#![cfg(unix)]

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use glintshot_core::clipboard::ClipboardKind;
use glintshot_core::clock::{EPOCH, MockClock};
use glintshot_core::history::{Body, Classified, ClipImage, ClipText};
use glintshot_core::image_ops::{decode_tiff, encode_tiff};
use glintshot_core::store::{HistoryPaths, HistoryStore, ItemQuery, NewItem, Recorded, Section};
use image::codecs::tiff::TiffEncoder;
use image::{ExtendedColorType, ImageEncoder};

use common::test_fs::TestFs;

const WIDTH: u32 = 8_500;
const HEIGHT: u32 = 6_000;
const PIXELS: usize = WIDTH as usize * HEIGHT as usize;
const RGBA_BYTES: usize = PIXELS * 4;
const NOW: u64 = 1_800_000_000_000;
const MIB: i64 = 1_048_576;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Counting;

fn took(bytes: usize) {
    let live = LIVE.fetch_add(bytes, Ordering::SeqCst) + bytes;
    PEAK.fetch_max(live, Ordering::SeqCst);
}

fn gave_back(bytes: usize) {
    LIVE.fetch_sub(bytes, Ordering::SeqCst);
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        took(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        took(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        gave_back(layout.size());
        unsafe { System.dealloc(block, layout) }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        took(size);
        gave_back(layout.size());
        unsafe { System.realloc(block, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn peak_growth<T>(run: impl FnOnce() -> T) -> (T, usize) {
    let before = LIVE.load(Ordering::SeqCst);
    PEAK.store(before, Ordering::SeqCst);
    let result = run();
    (result, PEAK.load(Ordering::SeqCst) - before)
}

#[cfg(test)]
fn store() -> (tempfile::TempDir, HistoryStore) {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("history");
    let paths = HistoryPaths {
        db: dir.join("history.db"),
        images: dir.join("images"),
        thumbs: dir.join("thumbs"),
        dir,
    };
    let clock = Arc::new(MockClock::new(0, NOW, EPOCH));
    let store = HistoryStore::new(paths, Arc::new(TestFs::default()), clock);
    (root, store)
}

fn item(kind: ClipboardKind, body: Body) -> NewItem {
    NewItem {
        item: Classified {
            kind,
            body,
            html: None,
            rtf: None,
            title: None,
        },
        source: None,
        sensitive: None,
    }
}

fn noise(bytes: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut noise = Vec::with_capacity(bytes + 8);
    while noise.len() < bytes {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        noise.extend_from_slice(&state.to_le_bytes());
    }
    noise.truncate(bytes);
    noise
}

#[test]
fn a_tiff_is_decoded_with_one_buffer_besides_its_source() {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let rgba = encode_tiff(&vec![7; RGBA_BYTES], WIDTH, HEIGHT).unwrap();
    let mut rgb = Vec::new();
    TiffEncoder::new(Cursor::new(&mut rgb))
        .write_image(&vec![7; PIXELS * 3], WIDTH, HEIGHT, ExtendedColorType::Rgb8)
        .unwrap();
    for (case, tiff) in [("rgba", rgba), ("rgb", rgb)] {
        let (decoded, growth) = peak_growth(|| decode_tiff(tiff));
        let (pixels, width, height) = decoded.unwrap();
        assert_eq!(
            (pixels.len(), width, height),
            (RGBA_BYTES, WIDTH, HEIGHT),
            "{case}"
        );
        assert!(growth <= RGBA_BYTES / 10 * 11, "{case}: {growth}");
    }
}

#[test]
fn the_pixels_of_a_reduced_image_are_gone_before_it_is_encoded() {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let (_root, store) = store();
    store.counts().unwrap();
    let mut rgba = noise(RGBA_BYTES / 10 * 6);
    rgba.resize(RGBA_BYTES, 7);
    let image = ClipImage {
        rgba,
        width: WIDTH,
        height: HEIGHT,
        png: None,
    };
    let picture = item(ClipboardKind::Image, Body::Image(image));
    let (recorded, growth) = peak_growth(|| store.record(picture));
    assert!(matches!(recorded, Ok(Recorded::Inserted(_))));
    let resize_alone = RGBA_BYTES * 3;
    assert!(growth <= resize_alone + RGBA_BYTES / 3, "{growth}");
}

#[test]
fn a_scrub_gives_the_page_caches_back() {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let used = || unsafe { rusqlite::ffi::sqlite3_memory_used() };
    let (_root, store) = store();
    store.counts().unwrap();
    let opened = used();
    for n in 0..1_500 {
        let text = format!("{n} {}", "word ".repeat(400));
        let text = ClipText {
            full_len: text.len(),
            text,
        };
        store
            .record(item(ClipboardKind::Text, Body::Text(text)))
            .unwrap();
    }
    let all = ItemQuery {
        section: Section::All,
        text: "word".to_owned(),
        after: None,
        limit: 100,
    };
    store.page(&all).unwrap();
    let filled = used() - opened;
    assert!(filled > 2 * MIB, "{filled}");
    assert_eq!(store.scrub(), Ok(true));
    let left = used() - opened;
    assert!(left < MIB / 2, "{left}");
}
