use std::sync::{Arc, PoisonError};

use glintshot_core::system::license_id;
use glintshot_platform::current_platform;
use tauri::{Manager, Runtime, WebviewWindow};

use super::{Arg, CommandResult, WindowKind, app_state, blocking, caller, require};
use crate::dto::{AppInfoView, FrontendContext, platform_name};
use crate::error::CommandError;
use crate::links::{self, LinkId, REPOSITORY, link_url};

pub const MAX_FRONTEND_CODE: usize = 64;

pub fn valid_frontend_code(code: &str) -> bool {
    (1..=MAX_FRONTEND_CODE).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
}

#[tauri::command]
pub async fn app_info<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<AppInfoView> {
    caller(&window)?;
    let app = window.app_handle();
    let locale = app_state(app)?
        .translator
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .locale();
    Ok(AppInfoView {
        version: app.package_info().version.to_string(),
        platform: platform_name(current_platform()),
        locale: locale.tag(),
        window_label: window.label().to_owned(),
        license: license_id(option_env!("CARGO_PKG_LICENSE")),
        links: link_url(REPOSITORY, LinkId::Source).is_some(),
    })
}

#[tauri::command]
pub async fn open_link<R: Runtime>(window: WebviewWindow<R>, id: Arg<LinkId>) -> CommandResult<()> {
    require(&window, &[WindowKind::Settings])?;
    let id = id.get()?;
    let opener = Arc::clone(&app_state(window.app_handle())?.platform.opener);
    blocking("open_link", move || {
        links::open(REPOSITORY, id, opener.as_ref())
    })
    .await?
}

#[tauri::command]
pub async fn report_frontend_error<R: Runtime>(
    window: WebviewWindow<R>,
    code: Arg<String>,
    r#where: Arg<FrontendContext>,
) -> CommandResult<()> {
    caller(&window)?;
    let code = code.get()?;
    let context = r#where.get()?;
    if !valid_frontend_code(&code) {
        return Err(CommandError::invalid_input());
    }
    tracing::warn!(code = "frontend_error", frontend_code = %code, context = ?context);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontend_codes_match_the_pattern() {
        for ok in ["internal", "error.capture-failed", "a", "x9.y-z"] {
            assert!(valid_frontend_code(ok), "{ok}");
        }
        let long = "a".repeat(65);
        for bad in ["", "Bad", "with space", "a/b", "ä", "a_b", long.as_str()] {
            assert!(!valid_frontend_code(bad), "{bad}");
        }
        assert!(valid_frontend_code(&"a".repeat(64)));
    }
}
