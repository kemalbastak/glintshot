pub fn layered_alpha(alpha: f64) -> u8 {
    (alpha.clamp(0.0, 1.0) * f64::from(u8::MAX)).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layer_opacity_spans_the_whole_byte() {
        for (alpha, byte) in [(0.0, 0), (0.7, 179), (1.0, 255), (1.5, 255)] {
            assert_eq!(layered_alpha(alpha), byte, "{alpha}");
        }
    }
}
