use std::path::{Path, PathBuf};

#[cfg(any(test, feature = "mock"))]
pub mod mock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FsError {
    #[error("path not found")]
    NotFound,
    #[error("path already exists")]
    AlreadyExists,
    #[error("permission denied")]
    PermissionDenied,
    #[error("no space left on device")]
    NoSpace,
    #[error("path is not a directory")]
    NotADirectory,
    #[error("file is larger than allowed")]
    TooLarge,
    #[error("filesystem error {kind:?}")]
    Other { kind: std::io::ErrorKind },
}

impl From<std::io::Error> for FsError {
    fn from(error: std::io::Error) -> Self {
        use std::io::ErrorKind;
        match error.kind() {
            ErrorKind::NotFound => Self::NotFound,
            ErrorKind::AlreadyExists => Self::AlreadyExists,
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Self::PermissionDenied,
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Self::NoSpace,
            ErrorKind::NotADirectory => Self::NotADirectory,
            ErrorKind::FileTooLarge => Self::TooLarge,
            kind => Self::Other { kind },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub len: u64,
    pub modified_unix_ms: u64,
}

pub trait FsPort: Send + Sync {
    fn ensure_dir(&self, path: &Path, private: bool) -> Result<(), FsError>;
    fn require_unlinked_dir(&self, path: &Path) -> Result<(), FsError>;
    fn canonical_dir(&self, path: &Path) -> Result<PathBuf, FsError>;
    fn is_writable_dir(&self, path: &Path) -> Result<bool, FsError>;
    fn write_new(&self, path: &Path, bytes: &[u8], private: bool) -> Result<(), FsError>;
    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), FsError>;
    fn read(&self, path: &Path, max_len: u64) -> Result<Vec<u8>, FsError>;
    fn rename(&self, from: &Path, to: &Path) -> Result<(), FsError>;
    fn remove_file(&self, path: &Path) -> Result<(), FsError>;
    fn exists(&self, path: &Path) -> Result<bool, FsError>;
    fn stamp(&self, path: &Path) -> Result<FileStamp, FsError>;
    fn replace(&self, path: &Path, bytes: &[u8]) -> Result<(), FsError>;
    fn list_files(&self, dir: &Path, max: usize) -> Result<Vec<PathBuf>, FsError>;
}

#[cfg(test)]
mod tests {
    use super::mock::MockFs;
    use super::*;
    use std::io::{Error, ErrorKind};

    #[test]
    fn the_mock_creates_folders_under_the_temporary_folder_of_this_system() {
        let folder = std::env::temp_dir().join("glintshot/data");
        let fs = MockFs::new();
        assert_eq!(fs.ensure_dir(&folder, true), Ok(()));
        assert_eq!(
            fs.write_atomic(&folder.join("settings.json"), b"{}"),
            Ok(())
        );
        assert!(fs.is_dir(&folder));
    }

    #[test]
    fn io_error_kinds_map_to_typed_errors() {
        let cases = [
            (ErrorKind::NotFound, FsError::NotFound),
            (ErrorKind::AlreadyExists, FsError::AlreadyExists),
            (ErrorKind::PermissionDenied, FsError::PermissionDenied),
            (ErrorKind::ReadOnlyFilesystem, FsError::PermissionDenied),
            (ErrorKind::StorageFull, FsError::NoSpace),
            (ErrorKind::QuotaExceeded, FsError::NoSpace),
            (ErrorKind::NotADirectory, FsError::NotADirectory),
            (ErrorKind::FileTooLarge, FsError::TooLarge),
            (
                ErrorKind::Interrupted,
                FsError::Other {
                    kind: ErrorKind::Interrupted,
                },
            ),
        ];
        for (kind, expected) in cases {
            assert_eq!(
                FsError::from(Error::new(kind, "/secret/path")),
                expected,
                "{kind:?}"
            );
        }
    }
}
