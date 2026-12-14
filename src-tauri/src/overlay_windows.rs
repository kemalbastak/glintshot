use glintshot_core::geometry::{LogicalRect, MonitorInfo};
use glintshot_core::ui_port::UiError;
use tauri::{Runtime, WebviewWindow};

use crate::platform;
use crate::window_manager::{OVERLAY_SHOW_STRATEGY, OverlayShowStrategy, destroy_and_wait};

pub trait OverlaySurface<R: Runtime>: Send + Sync {
    fn apply_policy(&self, window: &WebviewWindow<R>) -> Result<(), UiError>;
    fn present(
        &self,
        window: &WebviewWindow<R>,
        frame: LogicalRect,
        monitor: &MonitorInfo,
    ) -> Result<(), UiError>;
    fn set_frame(
        &self,
        window: &WebviewWindow<R>,
        frame: LogicalRect,
        monitor: &MonitorInfo,
    ) -> Result<(), UiError>;
    fn dismiss(&self, window: &WebviewWindow<R>) -> Result<(), UiError>;
    fn destroy(&self, window: &WebviewWindow<R>) -> Result<(), UiError>;
}

pub struct NativeOverlays;

impl<R: Runtime> OverlaySurface<R> for NativeOverlays {
    fn apply_policy(&self, window: &WebviewWindow<R>) -> Result<(), UiError> {
        platform::apply_overlay_policy(window)
    }

    fn present(
        &self,
        window: &WebviewWindow<R>,
        frame: LogicalRect,
        monitor: &MonitorInfo,
    ) -> Result<(), UiError> {
        platform::set_frame_exact(window, frame, monitor)?;
        match OVERLAY_SHOW_STRATEGY {
            OverlayShowStrategy::AlphaFade => {
                platform::set_alpha(window, 0.0)?;
                platform::order_front_regardless(window)
            }
            OverlayShowStrategy::ShowAfterPaint => Ok(()),
        }
    }

    fn set_frame(
        &self,
        window: &WebviewWindow<R>,
        frame: LogicalRect,
        monitor: &MonitorInfo,
    ) -> Result<(), UiError> {
        platform::set_frame_exact(window, frame, monitor)
    }

    fn dismiss(&self, window: &WebviewWindow<R>) -> Result<(), UiError> {
        platform::dismiss_overlay(window)?;
        platform::hide_window(window, "hide_overlay")
    }

    fn destroy(&self, window: &WebviewWindow<R>) -> Result<(), UiError> {
        destroy_and_wait(window)
    }
}
