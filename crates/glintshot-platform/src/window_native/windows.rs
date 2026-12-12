use glintshot_core::geometry::LogicalRect;

use super::NativeWindow;

#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedWindow;

impl NativeWindow for UnsupportedWindow {
    fn set_level(&self, _level: isize) {}

    fn set_collection_behavior(&self, _bits: u64) {}

    fn set_order_animation(&self, _on: bool) {}

    fn set_alpha(&self, _a: f64) {}

    fn order_front_regardless(&self) {}

    fn set_frame_exact(&self, _r: LogicalRect) {}

    fn end_sheet(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window_native::{apply_policy, overlay_policy};

    #[test]
    fn native_window_calls_are_no_ops() {
        let window = UnsupportedWindow;
        apply_policy(&window, &overlay_policy());
        window.order_front_regardless();
        window.set_frame_exact(LogicalRect {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        });
    }
}
