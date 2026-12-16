use std::sync::Arc;

use glintshot_core::errors::PlatformError;
use glintshot_platform::main_thread::{IsMainThread, MainJob, PostToMain};
use glintshot_platform::{MainThreadRunner, QueuedRunner};
use tauri::{AppHandle, Runtime};

use crate::platform;

pub struct TauriMainThread {
    runner: QueuedRunner,
}

impl TauriMainThread {
    pub fn new<R: Runtime>(app: AppHandle<R>) -> Self {
        let post: PostToMain = Arc::new(move |job: MainJob| {
            app.run_on_main_thread(job).map_err(|error| {
                tracing::warn!(code = "run_on_main_thread_failed", error = %error);
                PlatformError::Unavailable {
                    operation: "run_on_main_thread",
                }
            })
        });
        let is_main: IsMainThread = Arc::new(platform::is_main_thread);
        Self {
            runner: QueuedRunner::new(post, is_main),
        }
    }
}

impl MainThreadRunner for TauriMainThread {
    fn is_main_thread(&self) -> bool {
        self.runner.is_main_thread()
    }

    fn run_sync(&self, job: MainJob) -> Result<(), PlatformError> {
        self.runner.run_sync(job)
    }

    fn post(&self, job: MainJob) -> Result<(), PlatformError> {
        self.runner.post(job)
    }
}
