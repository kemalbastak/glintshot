use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use glintshot_core::fs_port::{FsError, FsPort};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod windows;

#[cfg(target_os = "macos")]
use macos as os;
#[cfg(target_os = "windows")]
use windows as os;

#[derive(Debug, Default, Clone, Copy)]
pub struct StdFs;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn make_file_private(path: &Path) -> io::Result<()> {
    os::make_file_private(path)
}

fn sibling_temp(path: &Path, tag: &str) -> Result<PathBuf, FsError> {
    let name = path.file_name().ok_or(FsError::Other {
        kind: ErrorKind::InvalidInput,
    })?;
    let mut temp = OsString::from(".");
    temp.push(name);
    temp.push(format!(
        ".{tag}-{}-{}",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    Ok(path.with_file_name(temp))
}

fn create_new(path: &Path, private: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    if private {
        os::private_file(&mut options);
    }
    options.open(path)
}

fn discard(path: &Path) {
    if let Err(error) = fs::remove_file(path) {
        tracing::warn!(kind = ?error.kind(), "fs_cleanup_failed");
    }
}

fn write_and_sync(path: &Path, bytes: &[u8], private: bool) -> Result<(), FsError> {
    let mut file = create_new(path, private)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    if let Err(error) = written {
        drop(file);
        discard(path);
        return Err(error.into());
    }
    Ok(())
}

fn require_dir(path: &Path) -> Result<(), FsError> {
    if fs::metadata(path)?.is_dir() {
        Ok(())
    } else {
        Err(FsError::NotADirectory)
    }
}

impl FsPort for StdFs {
    fn ensure_dir(&self, path: &Path, private: bool) -> Result<(), FsError> {
        match fs::create_dir_all(path) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
        require_dir(path)?;
        if private {
            os::make_dir_private(path)?;
        }
        Ok(())
    }

    fn canonical_dir(&self, path: &Path) -> Result<PathBuf, FsError> {
        let canonical = fs::canonicalize(path)?;
        require_dir(&canonical)?;
        Ok(canonical)
    }

    fn is_writable_dir(&self, path: &Path) -> Result<bool, FsError> {
        require_dir(path)?;
        let probe = sibling_temp(&path.join("probe"), "write-probe")?;
        match create_new(&probe, true) {
            Ok(file) => {
                drop(file);
                fs::remove_file(&probe)?;
                Ok(true)
            }
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem
                ) =>
            {
                Ok(false)
            }
            Err(error) => Err(error.into()),
        }
    }

    fn write_new(&self, path: &Path, bytes: &[u8], private: bool) -> Result<(), FsError> {
        write_and_sync(path, bytes, private)
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), FsError> {
        let temp = sibling_temp(path, "tmp")?;
        write_and_sync(&temp, bytes, true)?;
        if let Err(error) = fs::rename(&temp, path) {
            discard(&temp);
            return Err(error.into());
        }
        Ok(())
    }

    fn read(&self, path: &Path, max_len: u64) -> Result<Vec<u8>, FsError> {
        let file = File::open(path)?;
        if file.metadata()?.len() > max_len {
            return Err(FsError::TooLarge);
        }
        let mut bytes = Vec::new();
        file.take(max_len.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_len {
            return Err(FsError::TooLarge);
        }
        Ok(bytes)
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), FsError> {
        Ok(fs::rename(from, to)?)
    }

    fn remove_file(&self, path: &Path) -> Result<(), FsError> {
        Ok(fs::remove_file(path)?)
    }

    fn exists(&self, path: &Path) -> Result<bool, FsError> {
        Ok(fs::exists(path)?)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use glintshot_core::fs_port::{FsError, FsPort};

    use super::*;

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn ensure_dir_creates_nested_directories() {
        let dir = tmp();
        let nested = dir.path().join("a/b/c");
        StdFs.ensure_dir(&nested, false).unwrap();
        assert!(nested.is_dir());
        StdFs.ensure_dir(&nested, false).unwrap();
    }

    #[test]
    fn ensure_dir_on_a_file_is_not_a_directory() {
        let dir = tmp();
        let file = dir.path().join("f");
        fs::write(&file, b"x").unwrap();
        assert_eq!(StdFs.ensure_dir(&file, true), Err(FsError::NotADirectory));
    }

    #[test]
    fn write_new_refuses_to_overwrite() {
        let dir = tmp();
        let file = dir.path().join("shot.png");
        StdFs.write_new(&file, b"one", false).unwrap();
        assert_eq!(
            StdFs.write_new(&file, b"two", false),
            Err(FsError::AlreadyExists)
        );
        assert_eq!(fs::read(&file).unwrap(), b"one");
    }

    #[test]
    fn write_atomic_replaces_content_without_leftovers() {
        let dir = tmp();
        let file = dir.path().join("settings.json");
        StdFs.write_atomic(&file, b"old").unwrap();
        StdFs.write_atomic(&file, b"new").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("settings.json")]);
    }

    #[test]
    fn write_atomic_into_missing_dir_is_not_found() {
        let dir = tmp();
        assert_eq!(
            StdFs.write_atomic(&dir.path().join("missing/settings.json"), b"x"),
            Err(FsError::NotFound)
        );
    }

    #[test]
    fn read_enforces_max_len() {
        let dir = tmp();
        let file = dir.path().join("recents.json");
        fs::write(&file, b"12345").unwrap();
        assert_eq!(StdFs.read(&file, 5).unwrap(), b"12345");
        assert_eq!(StdFs.read(&file, 4), Err(FsError::TooLarge));
        assert_eq!(
            StdFs.read(&dir.path().join("nope"), 4),
            Err(FsError::NotFound)
        );
    }

    #[test]
    fn canonical_dir_resolves_and_rejects_files() {
        let dir = tmp();
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).unwrap();
        let canonical = StdFs.canonical_dir(&sub.join("../sub")).unwrap();
        assert_eq!(canonical, fs::canonicalize(&sub).unwrap());
        let file = dir.path().join("f");
        fs::write(&file, b"x").unwrap();
        assert_eq!(StdFs.canonical_dir(&file), Err(FsError::NotADirectory));
    }

    #[test]
    fn is_writable_dir_probes_without_leftovers() {
        let dir = tmp();
        assert_eq!(StdFs.is_writable_dir(dir.path()), Ok(true));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        let file = dir.path().join("f");
        fs::write(&file, b"x").unwrap();
        assert_eq!(StdFs.is_writable_dir(&file), Err(FsError::NotADirectory));
    }

    #[test]
    fn rename_remove_and_exists() {
        let dir = tmp();
        let from = dir.path().join("a");
        let to = dir.path().join("b");
        fs::write(&from, b"x").unwrap();
        StdFs.rename(&from, &to).unwrap();
        assert_eq!(StdFs.exists(&from), Ok(false));
        assert_eq!(StdFs.exists(&to), Ok(true));
        StdFs.remove_file(&to).unwrap();
        assert_eq!(StdFs.exists(&to), Ok(false));
        assert_eq!(StdFs.remove_file(&to), Err(FsError::NotFound));
    }

    #[test]
    fn errors_never_carry_the_path() {
        let missing = Path::new("/tmp/glintshot-secret-sentinel/none.png");
        let error = StdFs.read(missing, 10).unwrap_err();
        assert!(!format!("{error:?} {error}").contains("sentinel"));
    }
}
