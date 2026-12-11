use glintshot_core::system::{Autostart, AutostartError};
use tauri::{AppHandle, Runtime};
use tauri_plugin_autostart::ManagerExt;

pub struct PluginAutostart<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> PluginAutostart<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        Self { app }
    }
}

fn failed(operation: &'static str) -> impl FnOnce(tauri_plugin_autostart::Error) -> AutostartError {
    move |error| {
        tracing::warn!(code = "autostart_failed", operation, error = %error);
        AutostartError::Failed { operation }
    }
}

impl<R: Runtime> Autostart for PluginAutostart<R> {
    fn is_enabled(&self) -> Result<bool, AutostartError> {
        self.app
            .autolaunch()
            .is_enabled()
            .map_err(failed("is_enabled"))
    }

    fn set_enabled(&self, on: bool) -> Result<(), AutostartError> {
        let manager = self.app.autolaunch();
        if on {
            manager.enable().map_err(failed("enable"))
        } else {
            manager.disable().map_err(failed("disable"))
        }
    }
}
