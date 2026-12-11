#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PlatformError {
    #[error("{operation} is not supported on this platform")]
    Unsupported { operation: &'static str },
    #[error("{operation} is not implemented before {milestone}")]
    NotImplemented {
        operation: &'static str,
        milestone: &'static str,
    },
    #[error("{operation} must run on the main thread")]
    NotMainThread { operation: &'static str },
    #[error("{operation} failed with OS code {code}")]
    Os { operation: &'static str, code: i64 },
    #[error("{operation} is unavailable")]
    Unavailable { operation: &'static str },
}
