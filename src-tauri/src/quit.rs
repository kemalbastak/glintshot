use glintshot_core::capture::controller::ControllerEvent;
use glintshot_core::editor::QuitDecision;
use tauri::{AppHandle, Runtime};

use crate::app_state::AppState;
use crate::dialogs::{self, Dialogs};
use crate::scheduler::run_blocking;
use crate::{managed_state, platform};

pub trait QuitShell {
    fn activate(&self);
    fn exit(&self);
}

struct AppShell<R: Runtime>(AppHandle<R>);

impl<R: Runtime> QuitShell for AppShell<R> {
    fn activate(&self) {
        if let Err(error) = platform::activate_app(&self.0) {
            tracing::warn!(code = "quit_activate_failed", error = %error);
        }
    }

    fn exit(&self) {
        self.0.exit(0);
    }
}

fn cancel_capture(state: &AppState) {
    let Some(capture) = state.driver.active_capture() else {
        return;
    };
    if let Err(error) = state.driver.dispatch(ControllerEvent::Cancel { capture }) {
        tracing::warn!(code = "quit_cancel_capture_failed", error = %error);
    }
}

pub fn quit_now(state: Option<&AppState>, dialogs: Option<&dyn Dialogs>, shell: &dyn QuitShell) {
    let Some(state) = state else {
        shell.exit();
        return;
    };
    cancel_capture(state);
    match state.editors.request_quit() {
        QuitDecision::Exit => shell.exit(),
        QuitDecision::Busy => {}
        QuitDecision::Prompt { dirty, guard } => {
            shell.activate();
            let confirmed = dialogs.is_some_and(|dialogs| dialogs.quit_unsaved(dirty));
            drop(guard);
            if confirmed {
                shell.exit();
            }
        }
    }
}

pub fn request_quit<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    run_blocking("request_quit", move || {
        let state = managed_state(&app);
        let dialogs = state.as_ref().and_then(|_| dialogs::managed(&app));
        quit_now(state.as_deref(), dialogs.as_deref(), &AppShell(app.clone()));
    });
}

pub fn may_terminate_with(state: Option<&AppState>) -> bool {
    state.is_none_or(|state| !state.editors.any_dirty())
}

pub fn may_terminate<R: Runtime>(app: &AppHandle<R>) -> bool {
    may_terminate_with(managed_state(app).as_deref())
}
