use glintshot_core::errors::PlatformError;
use glintshot_core::system::{AppIdentity, AppInfoProvider};

#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedAppInfo;

impl AppInfoProvider for UnsupportedAppInfo {
    fn frontmost_app(&self) -> Result<Option<AppIdentity>, PlatformError> {
        Err(PlatformError::Unsupported {
            operation: "frontmost_app",
        })
    }

    fn reactivate(&self, _app: &AppIdentity) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported {
            operation: "reactivate",
        })
    }

    fn own_pid(&self) -> i32 {
        super::own_pid()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_fallible_app_info_method_is_unsupported() {
        let app = AppIdentity {
            pid: 42,
            name: "Preview".to_owned(),
            bundle_id: None,
        };
        assert_eq!(
            UnsupportedAppInfo.frontmost_app(),
            Err(PlatformError::Unsupported {
                operation: "frontmost_app"
            })
        );
        assert_eq!(
            UnsupportedAppInfo.reactivate(&app),
            Err(PlatformError::Unsupported {
                operation: "reactivate"
            })
        );
    }

    #[test]
    fn own_pid_is_the_process_id() {
        assert_eq!(
            UnsupportedAppInfo.own_pid(),
            i32::try_from(std::process::id()).unwrap()
        );
    }
}
