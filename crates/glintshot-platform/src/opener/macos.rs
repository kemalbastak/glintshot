use std::sync::Arc;

use glintshot_core::errors::PlatformError;
use glintshot_core::system::UrlOpener;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};

use super::OPEN_URL;
use crate::main_thread::{MainThreadRunner, on_main};

pub struct WorkspaceOpener {
    runner: Arc<dyn MainThreadRunner>,
}

impl WorkspaceOpener {
    pub fn new(runner: Arc<dyn MainThreadRunner>) -> Self {
        Self { runner }
    }
}

impl UrlOpener for WorkspaceOpener {
    fn open(&self, url: &str) -> Result<(), PlatformError> {
        let address = url.to_owned();
        let was_opened = on_main(self.runner.as_ref(), OPEN_URL, move || {
            NSURL::URLWithString(&NSString::from_str(&address))
                .is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url))
        })?;
        if was_opened {
            Ok(())
        } else {
            Err(PlatformError::Unavailable {
                operation: OPEN_URL,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::main_thread::{MainJob, QueuedRunner};

    #[test]
    fn nothing_is_opened_without_the_main_thread() {
        let gone = PlatformError::Unavailable {
            operation: "main_thread",
        };
        let runner = QueuedRunner::new(Arc::new(move |_: MainJob| Err(gone)), Arc::new(|| false));
        let opener = WorkspaceOpener::new(Arc::new(runner));
        assert_eq!(opener.open("https://localhost/"), Err(gone));
    }
}
