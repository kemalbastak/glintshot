use std::sync::Arc;

use glintshot_core::errors::PlatformError;
use glintshot_core::system::{AppIdentity, AppInfoProvider};
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};

use super::own_pid;
use crate::main_thread::{MainThreadRunner, on_main};

pub struct WorkspaceAppInfo {
    runner: Arc<dyn MainThreadRunner>,
}

impl WorkspaceAppInfo {
    pub fn new(runner: Arc<dyn MainThreadRunner>) -> Self {
        Self { runner }
    }
}

pub(crate) fn identity(app: &NSRunningApplication) -> Option<AppIdentity> {
    let pid = app.processIdentifier();
    (pid > 0).then(|| AppIdentity {
        pid,
        name: app
            .localizedName()
            .map(|name| name.to_string())
            .unwrap_or_default(),
        app_id: app.bundleIdentifier().map(|id| id.to_string()),
    })
}

impl AppInfoProvider for WorkspaceAppInfo {
    fn frontmost_app(&self) -> Result<Option<AppIdentity>, PlatformError> {
        on_main(self.runner.as_ref(), "frontmost_app", || {
            NSWorkspace::sharedWorkspace()
                .frontmostApplication()
                .and_then(|app| identity(&app))
        })
    }

    fn reactivate(&self, app: &AppIdentity) -> Result<(), PlatformError> {
        let pid = app.pid;
        on_main(self.runner.as_ref(), "reactivate", move || {
            let gone = PlatformError::Unavailable {
                operation: "reactivate",
            };
            let running =
                NSRunningApplication::runningApplicationWithProcessIdentifier(pid).ok_or(gone)?;
            if running.activateWithOptions(NSApplicationActivationOptions(0)) {
                Ok(())
            } else {
                Err(gone)
            }
        })?
    }

    fn own_pid(&self) -> i32 {
        own_pid()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::main_thread::{MainJob, QueuedRunner};

    fn inline() -> Arc<dyn MainThreadRunner> {
        Arc::new(QueuedRunner::new(
            Arc::new(|job: MainJob| {
                job();
                Ok(())
            }),
            Arc::new(|| true),
        ))
    }

    #[test]
    fn own_pid_is_the_process_id() {
        assert_eq!(
            WorkspaceAppInfo::new(inline()).own_pid(),
            i32::try_from(std::process::id()).unwrap()
        );
    }

    #[test]
    fn reactivating_a_missing_pid_is_unavailable() {
        let ghost = AppIdentity {
            pid: i32::MAX,
            name: String::new(),
            app_id: None,
        };
        assert_eq!(
            WorkspaceAppInfo::new(inline()).reactivate(&ghost),
            Err(PlatformError::Unavailable {
                operation: "reactivate"
            })
        );
    }
}
