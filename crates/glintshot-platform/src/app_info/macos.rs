use std::path::Path;
use std::sync::Arc;

use glintshot_core::errors::PlatformError;
use glintshot_core::system::{AppIdentity, AppInfoProvider, AppRef};
use objc2::rc::autoreleasepool;
use objc2_app_kit::{
    NSApplicationActivationOptions, NSApplicationActivationPolicy, NSRunningApplication,
    NSWorkspace,
};
use objc2_foundation::{NSBundle, NSString, ns_string};

use super::own_pid;
use super::picker::{Candidate, app_ref, pickable};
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

fn candidate(app: &NSRunningApplication) -> Candidate {
    Candidate {
        pid: app.processIdentifier(),
        regular: app.activationPolicy() == NSApplicationActivationPolicy::Regular,
        id: app.bundleIdentifier().map(|id| id.to_string()),
        name: app.localizedName().map(|name| name.to_string()),
    }
}

fn bundle_ref(path: &Path) -> Option<AppRef> {
    let is_app = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("app"));
    if !is_app || !path.is_dir() {
        return None;
    }
    let bundle = NSBundle::bundleWithPath(&NSString::from_str(path.to_str()?))?;
    let text = |key: &NSString| {
        bundle
            .objectForInfoDictionaryKey(key)
            .and_then(|value| value.downcast::<NSString>().ok())
            .map(|value| value.to_string())
            .filter(|value| !value.trim().is_empty())
    };
    let name = text(ns_string!("CFBundleDisplayName")).or_else(|| text(ns_string!("CFBundleName")));
    app_ref(bundle.bundleIdentifier().map(|id| id.to_string()), name)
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

    fn running_apps(&self) -> Result<Vec<AppRef>, PlatformError> {
        let apps = on_main(self.runner.as_ref(), "running_apps", || {
            NSWorkspace::sharedWorkspace()
                .runningApplications()
                .iter()
                .map(|app| candidate(&app))
                .collect::<Vec<_>>()
        })?;
        Ok(pickable(apps, own_pid()))
    }

    fn identify(&self, path: &Path) -> Result<Option<AppRef>, PlatformError> {
        Ok(autoreleasepool(|_| bundle_ref(path)))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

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

    fn app_folder(root: &Path, name: &str, info: Option<&str>) -> PathBuf {
        let folder = root.join(name);
        fs::create_dir_all(folder.join("Contents")).unwrap();
        if let Some(entries) = info {
            let plist = format!(
                r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>{entries}</dict></plist>"#
            );
            fs::write(folder.join("Contents/Info.plist"), plist).unwrap();
        }
        folder
    }

    #[test]
    fn only_an_app_folder_with_a_bundle_id_is_identified() {
        const ID: &str = "<key>CFBundleIdentifier</key><string>com.example.notes</string>";
        const NAME: &str = "<key>CFBundleName</key><string>Notes</string>";
        const SHOWN: &str = "<key>CFBundleDisplayName</key><string>My Notes</string>";
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let text = root.join("text.app");
        fs::write(&text, "text").unwrap();
        for (path, expected) in [
            (
                app_folder(root, "Shown.app", Some(&[ID, NAME, SHOWN].concat())),
                Some("My Notes"),
            ),
            (
                app_folder(root, "Named.APP", Some(&[ID, NAME].concat())),
                Some("Notes"),
            ),
            (app_folder(root, "Bare.app", Some(ID)), Some("notes")),
            (app_folder(root, "NoId.app", Some(NAME)), None),
            (app_folder(root, "NoInfo.app", None), None),
            (app_folder(root, "Folder", Some(ID)), None),
            (text, None),
            (root.join("Missing.app"), None),
        ] {
            let found = WorkspaceAppInfo::new(inline()).identify(&path).unwrap();
            let expected = expected.map(|name| AppRef {
                id: "com.example.notes".to_owned(),
                name: name.to_owned(),
            });
            assert_eq!(found, expected, "{path:?}");
        }
    }

    #[test]
    fn the_running_apps_are_read_in_one_main_thread_job() {
        let jobs = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&jobs);
        let runner = QueuedRunner::new(
            Arc::new(move |job: MainJob| {
                counted.fetch_add(1, Ordering::Relaxed);
                job();
                Ok(())
            }),
            Arc::new(|| false),
        );
        let provider = WorkspaceAppInfo::new(Arc::new(runner));
        assert!(provider.running_apps().is_ok());
        assert_eq!(jobs.load(Ordering::Relaxed), 1);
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
