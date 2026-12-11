use std::hint::black_box;
use std::num::NonZeroUsize;

use criterion::{Criterion, criterion_group, criterion_main};
use glintshot_core::geometry::{PhysRect, PhysSize};
use glintshot_core::image_ops::{
    PngSpeed, crop, display_p3_to_srgb_in_place, encode_png, thumbnail,
};

const SIZE_4K: (u32, u32) = (3840, 2160);
const SIZE_5K: (u32, u32) = (5120, 2880);
const THUMBNAIL_BOX: PhysSize = PhysSize {
    width: 712,
    height: 340,
};

fn synthetic_frame((width, height): (u32, u32)) -> Vec<u8> {
    let mut frame = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let band = ((x / 64) + (y / 48)) % 4;
            let r = (x * 255 / width) as u8;
            let g = (y * 255 / height) as u8;
            let b = if band == 0 { 240 } else { (x ^ y) as u8 };
            frame.extend_from_slice(&[r, g, b, 255]);
        }
    }
    frame
}

fn full(width: u32, height: u32) -> PhysRect {
    PhysRect {
        x: 0,
        y: 0,
        width,
        height,
    }
}

fn crop_encode(c: &mut Criterion, name: &str, size: (u32, u32)) {
    let frame = synthetic_frame(size);
    let (width, height) = size;
    let run = || {
        crop(black_box(&frame), width, full(width, height))
            .and_then(|pixels| encode_png(&pixels, width, height, PngSpeed::Fast))
    };
    assert!(run().is_ok(), "{name} setup failed");
    c.bench_function(name, |b| b.iter(run));
}

fn crop_encode_png_4k(c: &mut Criterion) {
    crop_encode(c, "crop_encode_png_4k", SIZE_4K);
}

fn crop_encode_png_5k(c: &mut Criterion) {
    crop_encode(c, "crop_encode_png_5k", SIZE_5K);
}

fn thumbnail_5k(c: &mut Criterion) {
    let frame = synthetic_frame(SIZE_5K);
    let (width, height) = SIZE_5K;
    let run = || thumbnail(black_box(&frame), width, height, THUMBNAIL_BOX);
    assert!(run().is_ok(), "thumbnail_5k setup failed");
    c.bench_function("thumbnail_5k", |b| b.iter(run));
}

fn p3_to_srgb_5k(c: &mut Criterion) {
    let mut frame = synthetic_frame(SIZE_5K);
    let workers = std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN);
    assert!(
        display_p3_to_srgb_in_place(&mut frame, SIZE_5K.0, workers).is_ok(),
        "p3_to_srgb_5k setup failed"
    );
    c.bench_function("p3_to_srgb_5k", |b| {
        b.iter(|| display_p3_to_srgb_in_place(black_box(&mut frame), SIZE_5K.0, workers));
    });
}

criterion_group! {
    name = benches;
    config = Criterion::default().sample_size(10);
    targets = crop_encode_png_4k, crop_encode_png_5k, thumbnail_5k, p3_to_srgb_5k
}
criterion_main!(benches);
