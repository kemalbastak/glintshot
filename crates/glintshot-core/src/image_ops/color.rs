use std::num::NonZeroUsize;
use std::sync::OnceLock;

use super::{BYTES_PER_PIXEL, ImageOpsError, rows_of};

const ENCODE_STEPS: usize = 4_096;

const P3_TO_SRGB_LINEAR: [[f64; 3]; 3] = [
    [1.224_940_176_280_56, -0.224_940_176_280_56, 0.0],
    [-0.042_056_954_709_688, 1.042_056_954_709_688, 0.0],
    [
        -0.019_637_554_590_334,
        -0.078_636_045_550_632,
        1.098_273_600_140_966,
    ],
];

struct Luts {
    decode: [f32; 256],
    encode: Vec<u8>,
    matrix: [[f32; 3]; 3],
}

impl Luts {
    fn build() -> Self {
        let decode = std::array::from_fn(|i| srgb_decode(i as f64 / 255.0) as f32);
        let last = (ENCODE_STEPS - 1) as f64;
        let encode = (0..ENCODE_STEPS)
            .map(|i| (srgb_encode(i as f64 / last) * 255.0).round() as u8)
            .collect();
        let matrix = P3_TO_SRGB_LINEAR.map(|row| row.map(|v| v as f32));
        Self {
            decode,
            encode,
            matrix,
        }
    }

    fn convert(&self, rgb: [u8; 3]) -> [u8; 3] {
        let linear = rgb.map(|c| self.decode[usize::from(c)]);
        let last = (ENCODE_STEPS - 1) as f32;
        self.matrix.map(|row| {
            let v = row[0] * linear[0] + row[1] * linear[1] + row[2] * linear[2];
            let index = (v.clamp(0.0, 1.0) * last + 0.5) as usize;
            self.encode[index.min(ENCODE_STEPS - 1)]
        })
    }

    fn convert_rgba(&self, chunk: &mut [u8]) {
        for px in chunk.as_chunks_mut::<BYTES_PER_PIXEL>().0 {
            let [r, g, b] = self.convert([px[0], px[1], px[2]]);
            px[0] = r;
            px[1] = g;
            px[2] = b;
        }
    }
}

fn srgb_decode(c: f64) -> f64 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb_encode(l: f64) -> f64 {
    if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    }
}

fn luts() -> &'static Luts {
    static LUTS: OnceLock<Luts> = OnceLock::new();
    LUTS.get_or_init(Luts::build)
}

pub fn display_p3_to_srgb_pixel(rgb: [u8; 3]) -> [u8; 3] {
    luts().convert(rgb)
}

pub fn display_p3_to_srgb_in_place(
    rgba: &mut [u8],
    width: u32,
    workers: NonZeroUsize,
) -> Result<(), ImageOpsError> {
    let rows = rows_of(rgba, width)? as usize;
    let luts = luts();
    let workers = workers.get().min(rows);
    if workers <= 1 {
        luts.convert_rgba(rgba);
        return Ok(());
    }
    let chunk_bytes = rows.div_ceil(workers) * width as usize * BYTES_PER_PIXEL;
    std::thread::scope(|scope| {
        let mut chunks = rgba.chunks_mut(chunk_bytes);
        let first = chunks.next();
        for chunk in chunks {
            scope.spawn(move || luts.convert_rgba(chunk));
        }
        if let Some(chunk) = first {
            luts.convert_rgba(chunk);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Pairs {
        pairs: Vec<Pair>,
    }

    #[derive(Deserialize)]
    struct Pair {
        p3: [u8; 3],
        srgb: [u8; 3],
    }

    fn workers(n: usize) -> NonZeroUsize {
        NonZeroUsize::new(n).unwrap()
    }

    #[test]
    fn p3_known_triplets_within_1() {
        let fixture: Pairs = serde_json::from_str(include_str!(
            "../../tests/fixtures/color/p3_srgb_pairs.json"
        ))
        .unwrap();
        assert!(fixture.pairs.len() >= 10);
        for pair in fixture.pairs {
            let got = display_p3_to_srgb_pixel(pair.p3);
            for channel in 0..3 {
                let delta = i16::from(got[channel]) - i16::from(pair.srgb[channel]);
                assert!(
                    delta.abs() <= 1,
                    "{:?} -> {got:?}, expected {:?}",
                    pair.p3,
                    pair.srgb
                );
            }
        }
    }

    #[test]
    fn lut_path_within_1_of_exact_math() {
        let exact = |rgb: [u8; 3]| {
            let linear = rgb.map(|c| srgb_decode(f64::from(c) / 255.0));
            P3_TO_SRGB_LINEAR.map(|row| {
                let v = row[0] * linear[0] + row[1] * linear[1] + row[2] * linear[2];
                (srgb_encode(v.clamp(0.0, 1.0)) * 255.0).round() as i16
            })
        };
        for r in (0..=255u8).step_by(3) {
            for g in (0..=255u8).step_by(5) {
                for b in (0..=255u8).step_by(7) {
                    let want = exact([r, g, b]);
                    let got = display_p3_to_srgb_pixel([r, g, b]);
                    for c in 0..3 {
                        assert!(
                            (i16::from(got[c]) - want[c]).abs() <= 1,
                            "{:?} -> {got:?}, exact {want:?}",
                            [r, g, b]
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn srgb_input_unchanged() {
        let mut gray_ramp: Vec<u8> = (0..=255u8).flat_map(|v| [v, v, v, 255 - v]).collect();
        let original = gray_ramp.clone();
        display_p3_to_srgb_in_place(&mut gray_ramp, 16, workers(3)).unwrap();
        assert_eq!(gray_ramp, original);
    }

    #[test]
    fn in_place_matches_pixel_for_every_worker_count() {
        let width = 7u32;
        let height = 5u32;
        let original: Vec<u8> = (0..width * height)
            .flat_map(|i| {
                [
                    (i * 37) as u8,
                    (i * 91 + 13) as u8,
                    (i * 53 + 200) as u8,
                    i as u8,
                ]
            })
            .collect();
        let expected: Vec<u8> = original
            .chunks(4)
            .flat_map(|p| {
                let [r, g, b] = display_p3_to_srgb_pixel([p[0], p[1], p[2]]);
                [r, g, b, p[3]]
            })
            .collect();
        assert_ne!(expected, original);
        for n in [1, 2, 3, 8] {
            let mut buffer = original.clone();
            display_p3_to_srgb_in_place(&mut buffer, width, workers(n)).unwrap();
            assert_eq!(buffer, expected, "workers {n}");
        }
    }

    #[test]
    fn in_place_rejects_partial_rows_and_empty_input() {
        let mut partial = vec![0u8; 4 * 7 * 2 + 4];
        assert_eq!(
            display_p3_to_srgb_in_place(&mut partial, 7, workers(2)),
            Err(ImageOpsError::BadBuffer {
                expected: 84,
                actual: 60
            })
        );
        assert_eq!(
            display_p3_to_srgb_in_place(&mut [], 7, workers(2)),
            Err(ImageOpsError::ZeroSize)
        );
        assert_eq!(
            display_p3_to_srgb_in_place(&mut [0; 8], 0, workers(2)),
            Err(ImageOpsError::ZeroSize)
        );
    }
}
