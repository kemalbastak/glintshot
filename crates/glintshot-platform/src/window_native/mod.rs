use std::sync::{Mutex, PoisonError};

use glintshot_core::geometry::LogicalRect;

#[cfg(target_os = "macos")]
mod macos;
pub mod win_policy;

#[cfg(target_os = "macos")]
pub use macos::NsWindowHandle;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowPolicy {
    pub level: isize,
    pub collection_behavior: u64,
    pub order_animation: bool,
    pub alpha_on_show: f64,
}

pub const NS_SCREEN_SAVER_WINDOW_LEVEL: isize = 1000;
pub const NS_POP_UP_MENU_WINDOW_LEVEL: isize = 101;
pub const NS_FLOATING_WINDOW_LEVEL: isize = 3;
pub const CAN_JOIN_ALL_SPACES: u64 = 1 << 0;
pub const STATIONARY: u64 = 1 << 4;
pub const IGNORES_CYCLE: u64 = 1 << 6;
pub const FULL_SCREEN_AUXILIARY: u64 = 1 << 8;

const FLOATING_BEHAVIOR: u64 =
    CAN_JOIN_ALL_SPACES | STATIONARY | IGNORES_CYCLE | FULL_SCREEN_AUXILIARY;

pub fn overlay_policy() -> WindowPolicy {
    WindowPolicy {
        level: NS_SCREEN_SAVER_WINDOW_LEVEL,
        collection_behavior: FLOATING_BEHAVIOR,
        order_animation: false,
        alpha_on_show: 0.0,
    }
}

pub fn quick_card_policy() -> WindowPolicy {
    WindowPolicy {
        level: NS_POP_UP_MENU_WINDOW_LEVEL,
        collection_behavior: FLOATING_BEHAVIOR,
        order_animation: true,
        alpha_on_show: 1.0,
    }
}

pub fn pin_policy() -> WindowPolicy {
    WindowPolicy {
        level: NS_FLOATING_WINDOW_LEVEL,
        collection_behavior: CAN_JOIN_ALL_SPACES | IGNORES_CYCLE | FULL_SCREEN_AUXILIARY,
        order_animation: false,
        alpha_on_show: 1.0,
    }
}

pub fn shelf_policy() -> WindowPolicy {
    WindowPolicy {
        order_animation: false,
        alpha_on_show: 0.0,
        ..quick_card_policy()
    }
}

pub trait NativeWindow {
    fn set_level(&self, level: isize);
    fn set_collection_behavior(&self, bits: u64);
    fn set_order_animation(&self, on: bool);
    fn set_alpha(&self, a: f64);
    fn order_front_regardless(&self);
    fn set_frame_exact(&self, r: LogicalRect);
    fn end_sheet(&self);
}

pub fn apply_policy(w: &dyn NativeWindow, p: &WindowPolicy) {
    w.set_level(p.level);
    w.set_collection_behavior(p.collection_behavior);
    w.set_order_animation(p.order_animation);
    w.set_alpha(p.alpha_on_show);
}

pub fn dismiss(w: &dyn NativeWindow) {
    w.end_sheet();
    w.set_alpha(0.0);
}

pub fn appkit_frame(r: LogicalRect, primary_height: f64) -> LogicalRect {
    LogicalRect {
        y: primary_height - (r.y + r.height),
        ..r
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WindowCall {
    Level(isize),
    CollectionBehavior(u64),
    OrderAnimation(bool),
    Alpha(f64),
    OrderFrontRegardless,
    FrameExact(LogicalRect),
    EndSheet,
}

#[derive(Debug, Default)]
pub struct RecordingWindow {
    calls: Mutex<Vec<WindowCall>>,
}

impl RecordingWindow {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn calls(&self) -> Vec<WindowCall> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn record(&self, call: WindowCall) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }
}

impl NativeWindow for RecordingWindow {
    fn set_level(&self, level: isize) {
        self.record(WindowCall::Level(level));
    }

    fn set_collection_behavior(&self, bits: u64) {
        self.record(WindowCall::CollectionBehavior(bits));
    }

    fn set_order_animation(&self, on: bool) {
        self.record(WindowCall::OrderAnimation(on));
    }

    fn set_alpha(&self, a: f64) {
        self.record(WindowCall::Alpha(a));
    }

    fn order_front_regardless(&self) {
        self.record(WindowCall::OrderFrontRegardless);
    }

    fn set_frame_exact(&self, r: LogicalRect) {
        self.record(WindowCall::FrameExact(r));
    }

    fn end_sheet(&self) {
        self.record(WindowCall::EndSheet);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_SPACES_FULLSCREEN: u64 =
        CAN_JOIN_ALL_SPACES | STATIONARY | IGNORES_CYCLE | FULL_SCREEN_AUXILIARY;

    #[test]
    fn overlay_policy_sits_above_fullscreen_apps_on_every_space() {
        let policy = overlay_policy();
        assert_eq!(policy.level, NS_SCREEN_SAVER_WINDOW_LEVEL);
        assert_eq!(policy.collection_behavior, ALL_SPACES_FULLSCREEN);
        assert_eq!(
            policy.collection_behavior & CAN_JOIN_ALL_SPACES,
            CAN_JOIN_ALL_SPACES
        );
        assert_eq!(
            policy.collection_behavior & FULL_SCREEN_AUXILIARY,
            FULL_SCREEN_AUXILIARY
        );
        assert_eq!(policy.collection_behavior & STATIONARY, STATIONARY);
        assert_eq!(policy.alpha_on_show, 0.0);
    }

    #[test]
    fn quick_card_policy_floats_like_a_popup() {
        let policy = quick_card_policy();
        assert_eq!(policy.level, NS_POP_UP_MENU_WINDOW_LEVEL);
        assert_eq!(policy.collection_behavior, ALL_SPACES_FULLSCREEN);
        assert_eq!(policy.alpha_on_show, 1.0);
    }

    #[test]
    fn pin_policy_floats_above_windows_on_every_space_and_moves_with_them() {
        assert_eq!(
            pin_policy(),
            WindowPolicy {
                level: 3,
                collection_behavior: 1 | 64 | 256,
                order_animation: false,
                alpha_on_show: 1.0,
            }
        );
        assert_eq!(pin_policy().collection_behavior & STATIONARY, 0);
        assert!(pin_policy().level < quick_card_policy().level);
    }

    #[test]
    fn shelf_policy_floats_like_the_card_but_appears_transparent_and_without_animation() {
        assert_eq!(
            shelf_policy(),
            WindowPolicy {
                level: 101,
                collection_behavior: 1 | 16 | 64 | 256,
                order_animation: false,
                alpha_on_show: 0.0,
            }
        );
    }

    #[test]
    fn appkit_bit_values_match_the_sdk() {
        assert_eq!(CAN_JOIN_ALL_SPACES, 1);
        assert_eq!(STATIONARY, 16);
        assert_eq!(IGNORES_CYCLE, 64);
        assert_eq!(FULL_SCREEN_AUXILIARY, 256);
    }

    #[test]
    fn apply_policy_sets_level_behaviour_and_alpha_on_the_handle() {
        let window = RecordingWindow::new();
        apply_policy(&window, &overlay_policy());
        assert_eq!(
            window.calls(),
            vec![
                WindowCall::Level(NS_SCREEN_SAVER_WINDOW_LEVEL),
                WindowCall::CollectionBehavior(ALL_SPACES_FULLSCREEN),
                WindowCall::OrderAnimation(false),
                WindowCall::Alpha(0.0),
            ]
        );
    }

    #[test]
    fn a_dismissed_window_first_ends_the_dialog_attached_to_it() {
        let window = RecordingWindow::new();
        dismiss(&window);
        assert_eq!(
            window.calls(),
            vec![WindowCall::EndSheet, WindowCall::Alpha(0.0)]
        );
    }

    #[test]
    fn only_the_card_keeps_the_system_order_animation() {
        assert!(!overlay_policy().order_animation);
        assert!(quick_card_policy().order_animation);
    }

    #[test]
    fn appkit_frame_flips_y_against_the_primary_display() {
        let primary_height = 1117.0;
        let top_left = LogicalRect {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 100.0,
        };
        assert_eq!(
            appkit_frame(top_left, primary_height),
            LogicalRect {
                y: 1017.0,
                ..top_left
            }
        );
        let below_primary = LogicalRect {
            x: -1920.0,
            y: 1117.0,
            width: 1920.0,
            height: 1080.0,
        };
        assert_eq!(
            appkit_frame(below_primary, primary_height),
            LogicalRect {
                y: -1080.0,
                ..below_primary
            }
        );
    }

    #[test]
    fn recording_window_records_front_and_frame_calls() {
        let window = RecordingWindow::new();
        let rect = LogicalRect {
            x: 0.0,
            y: 0.0,
            width: 1728.0,
            height: 1117.0,
        };
        window.set_frame_exact(rect);
        window.order_front_regardless();
        assert_eq!(
            window.calls(),
            vec![
                WindowCall::FrameExact(rect),
                WindowCall::OrderFrontRegardless
            ]
        );
    }
}
