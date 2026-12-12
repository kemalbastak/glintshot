#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
pub mod windows;

#[cfg(target_os = "macos")]
pub use macos::{
    STARTUP_ACTIVATION_POLICY, activate_app, apply_card_policy, apply_overlay_policy,
    apply_pin_policy, dismiss_overlay, drag_source, end_sheet, install_should_terminate,
    is_main_thread, order_front_regardless, popup_menu, set_accessory, set_alpha, set_dock_visible,
    set_frame_exact,
};
#[cfg(target_os = "windows")]
pub use windows::{
    activate_app, apply_card_policy, apply_overlay_policy, apply_pin_policy, dismiss_overlay,
    drag_source, end_sheet, install_should_terminate, is_main_thread, order_front_regardless,
    popup_menu, set_accessory, set_alpha, set_dock_visible, set_frame_exact,
};
