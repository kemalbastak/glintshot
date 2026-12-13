use glintshot_core::errors::PlatformError;

pub(crate) fn os_error(
    operation: &'static str,
) -> impl FnOnce(windows::core::Error) -> PlatformError {
    move |error| PlatformError::Os {
        operation,
        code: i64::from(error.code().0),
    }
}
