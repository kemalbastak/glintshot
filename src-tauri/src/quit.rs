use glintshot_core::capture::controller::ControllerEvent;
use glintshot_core::editor::{PromptGuard, QuitDecision};
use glintshot_core::updater::InstallEnd;
use tauri::{AppHandle, Runtime};

use crate::app_state::AppState;
use crate::dialogs::{self, Dialogs};
use crate::scheduler::run_blocking;
use crate::updater::{InstallOutcome, InstallRun, QuitStep};
use crate::{managed_state, platform};

pub trait QuitShell {
    fn activate(&self);
    fn exit(&self);
    fn restart(&self);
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

    fn restart(&self) {
        self.0.request_restart();
    }
}

fn cancel_capture(state: &AppState) -> bool {
    let Some(capture) = state.driver.active_capture() else {
        return false;
    };
    if let Err(error) = state.driver.dispatch(ControllerEvent::Cancel { capture }) {
        tracing::warn!(code = "quit_cancel_capture_failed", error = %error);
    }
    true
}

fn confirm_loss(
    state: &AppState,
    dialogs: Option<&dyn Dialogs>,
    shell: &dyn QuitShell,
) -> Result<Option<PromptGuard>, InstallEnd> {
    match state.editors.request_quit() {
        QuitDecision::Exit => Ok(None),
        QuitDecision::Busy => Err(InstallEnd::Busy),
        QuitDecision::Prompt { dirty, guard } => {
            shell.activate();
            if dialogs.is_some_and(|dialogs| dialogs.quit_unsaved(dirty)) {
                Ok(Some(guard))
            } else {
                Err(InstallEnd::Cancelled)
            }
        }
    }
}

pub fn quit_now(state: Option<&AppState>, dialogs: Option<&dyn Dialogs>, shell: &dyn QuitShell) {
    let Some(state) = state else {
        shell.exit();
        return;
    };
    if state.updater.is_installing() {
        return;
    }
    let capture_cancelled = cancel_capture(state);
    while let Ok(_prompt) = confirm_loss(state, dialogs, shell) {
        match state.updater.install_on_quit(capture_cancelled) {
            QuitStep::Exit => return shell.exit(),
            QuitStep::AlreadyInstalling => return,
            QuitStep::AskAgain => {}
        }
    }
}

pub fn restart_now(
    run: InstallRun,
    state: &AppState,
    dialogs: Option<&dyn Dialogs>,
    shell: &dyn QuitShell,
) {
    match confirm_loss(state, dialogs, shell) {
        Err(end) => run.give_up(end),
        Ok(_prompt) => match run.install() {
            InstallOutcome::Installed => shell.restart(),
            InstallOutcome::Ended(InstallEnd::FailedAfterExitWork) => shell.exit(),
            InstallOutcome::UnsavedChanges | InstallOutcome::Ended(_) => {}
        },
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

pub fn request_restart<R: Runtime>(app: &AppHandle<R>, run: InstallRun) {
    let app = app.clone();
    run_blocking("restart_to_update", move || {
        if let Some(state) = managed_state(&app) {
            let dialogs = dialogs::managed(&app);
            restart_now(run, &state, dialogs.as_deref(), &AppShell(app.clone()));
        }
    });
}

pub fn may_terminate_with(state: Option<&AppState>) -> bool {
    state.is_none_or(|state| !state.updater.is_installing() && !state.editors.any_dirty())
}

pub fn may_terminate<R: Runtime>(app: &AppHandle<R>) -> bool {
    may_terminate_with(managed_state(app).as_deref())
}
