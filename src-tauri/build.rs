use std::io::Write;

const COMMANDS: &[&str] = &[
    "overlay_ready",
    "overlay_painted",
    "overlay_cancel",
    "overlay_claim_selection",
    "overlay_finish",
    "insert_image_pick",
    "remember_tool_state",
    "quick_card_ready",
    "quick_card_action",
    "quick_card_hover",
    "quick_card_layout",
    "quick_card_hide",
    "quick_card_drag",
    "toast_action",
    "toast_dismiss",
    "settings_get",
    "settings_update",
    "pick_save_folder",
    "permission_status",
    "request_screen_recording",
    "open_screen_recording_settings",
    "onboarding_close",
    "onboarding_restart",
    "app_info",
    "report_frontend_error",
    "editor_open",
    "editor_painted",
    "editor_dirty",
    "editor_export",
    "editor_close",
    "pin_open",
    "pin_drag_start",
    "pin_zoom",
    "pin_menu",
    "pin_action",
    "shortcut_recording",
];

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    writeln!(
        std::io::stdout(),
        "cargo:rerun-if-changed=windows-app-manifest.xml"
    )?;
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS))
            .windows_attributes(
                tauri_build::WindowsAttributes::new()
                    .app_manifest(include_str!("windows-app-manifest.xml")),
            ),
    )?;
    Ok(())
}
