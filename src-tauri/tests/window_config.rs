use glintshot_app::pin_windows::{PinWindowConfig, pin_window_config};
use glintshot_app::shelf_window::{ShelfWindowConfig, shelf_window_config};
use glintshot_app::window_manager::{CardWindowConfig, card_window_config};

#[test]
fn quick_card_window_config_non_activating() {
    assert_eq!(
        card_window_config(),
        CardWindowConfig {
            focusable: false,
            focused: false,
            accept_first_mouse: true,
            visible: false,
            always_on_top: true,
            content_protected: true,
            decorations: false,
            skip_taskbar: true,
        }
    );
}

#[test]
fn pin_window_config_is_a_bare_protected_window_that_takes_no_focus() {
    assert_eq!(
        pin_window_config(),
        PinWindowConfig {
            decorations: false,
            transparent: true,
            shadow: false,
            resizable: false,
            maximizable: false,
            skip_taskbar: true,
            always_on_top: true,
            content_protected: true,
            focused: false,
            visible: false,
        }
    );
}

#[test]
fn shelf_window_config_is_a_bare_protected_window_that_can_take_the_focus() {
    assert_eq!(
        shelf_window_config(),
        ShelfWindowConfig {
            decorations: false,
            transparent: true,
            shadow: true,
            resizable: false,
            maximizable: false,
            skip_taskbar: true,
            always_on_top: true,
            content_protected: true,
            focusable: true,
            focused: false,
            visible: false,
        }
    );
}
