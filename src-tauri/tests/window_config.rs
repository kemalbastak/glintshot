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
