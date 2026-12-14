#[cfg(target_os = "macos")]
mod macos;
mod menu_slot;
#[cfg(any(target_os = "windows", test))]
mod thread_name;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::{
    STARTUP_ACTIVATION_POLICY, activate_app, apply_card_policy, apply_overlay_policy,
    apply_pin_policy, apply_shelf_policy, dismiss_overlay, drag_source, end_sheet, focus_window,
    hide_window, install_should_terminate, is_main_thread, keep_out_of_captures,
    order_front_regardless, popup_menu, reopened, set_accessory, set_alpha, set_dock_visible,
    set_frame_exact,
};
#[cfg(target_os = "windows")]
pub use thread_name::is_main_thread;
#[cfg(target_os = "windows")]
pub use windows::{
    activate_app, apply_card_policy, apply_overlay_policy, apply_pin_policy, apply_shelf_policy,
    dismiss_overlay, drag_source, end_sheet, focus_window, hide_window, install_should_terminate,
    keep_out_of_captures, order_front_regardless, popup_menu, reopened, set_accessory, set_alpha,
    set_dock_visible, set_frame_exact,
};
