use glintshot_core::clock::LocalDateTime;
use glintshot_core::errors::PlatformError;

pub(crate) fn local_now() -> Result<LocalDateTime, PlatformError> {
    Err(PlatformError::Unsupported {
        operation: "local_now",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_now_is_unsupported() {
        assert_eq!(
            local_now(),
            Err(PlatformError::Unsupported {
                operation: "local_now"
            })
        );
    }
}
