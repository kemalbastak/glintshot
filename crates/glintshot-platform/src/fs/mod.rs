use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use glintshot_core::fs_port::{FileStamp, FsError, FsPort};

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

const REPLACE_TEMP_STEM: &str = "glintshot";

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

fn unix_ms(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |age| u64::try_from(age.as_millis()).unwrap_or(u64::MAX))
}

fn require_dir(path: &Path) -> Result<(), FsError> {
    if fs::metadata(path)?.is_dir() {
        Ok(())
    } else {
        Err(FsError::NotADirectory)
    }
}

fn require_file(metadata: &fs::Metadata) -> Result<(), FsError> {
    if metadata.is_file() {
        Ok(())
    } else {
        Err(FsError::Other {
            kind: ErrorKind::InvalidInput,
        })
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

    fn require_unlinked_dir(&self, path: &Path) -> Result<(), FsError> {
        if fs::symlink_metadata(path)?.is_dir() {
            Ok(())
        } else {
            Err(FsError::NotADirectory)
        }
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
        require_file(&fs::metadata(path)?)?;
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

    fn stamp(&self, path: &Path) -> Result<FileStamp, FsError> {
        let metadata = fs::symlink_metadata(path)?;
        require_file(&metadata)?;
        Ok(FileStamp {
            len: metadata.len(),
            modified_unix_ms: unix_ms(metadata.modified()?),
        })
    }

    fn replace(&self, path: &Path, bytes: &[u8]) -> Result<(), FsError> {
        let temp = sibling_temp(&path.with_file_name(REPLACE_TEMP_STEM), "tmp")?;
        let target_exists = fs::exists(path)?;
        write_and_sync(&temp, bytes, target_exists)?;
        let swapped = if target_exists {
            os::copy_file_mode(path, &temp).and_then(|()| fs::rename(&temp, path))
        } else {
            fs::rename(&temp, path)
        };
        if let Err(error) = swapped {
            discard(&temp);
            return Err(error.into());
        }
        Ok(())
    }

    fn list_files(&self, dir: &Path, max: usize) -> Result<Vec<PathBuf>, FsError> {
        let mut files = Vec::new();
        for entry in fs::read_dir(dir)? {
            if files.len() >= max {
                break;
            }
            let entry = entry?;
            if entry.file_type()?.is_file() {
                files.push(entry.path());
            }
        }
        Ok(files)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::time::Duration;

    use glintshot_core::fs_port::{FsError, FsPort};

    use super::*;

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn set_modified(path: &Path, time: SystemTime) {
        let file = OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(time).unwrap();
    }

    #[test]
    fn stamp_is_the_length_and_modification_time() {
        let dir = tmp();
        let file = dir.path().join("shot.png");
        fs::write(&file, b"12345").unwrap();
        set_modified(&file, UNIX_EPOCH + Duration::from_millis(1_765_500_001_234));
        let expected = FileStamp {
            len: 5,
            modified_unix_ms: 1_765_500_001_234,
        };
        assert_eq!(StdFs.stamp(&file), Ok(expected));
        set_modified(&file, UNIX_EPOCH - Duration::from_secs(1));
        assert_eq!(StdFs.stamp(&file).map(|s| s.modified_unix_ms), Ok(0));
        assert_eq!(
            StdFs.stamp(&dir.path().join("gone")),
            Err(FsError::NotFound)
        );
    }

    #[test]
    fn stamp_accepts_regular_files_only() {
        let dir = tmp();
        let file = dir.path().join("shot.png");
        fs::write(&file, b"x").unwrap();
        let not_a_file = Err(FsError::Other {
            kind: ErrorKind::InvalidInput,
        });
        assert_eq!(StdFs.stamp(dir.path()), not_a_file);
        #[cfg(unix)]
        {
            let link = dir.path().join("link.png");
            std::os::unix::fs::symlink(&file, &link).unwrap();
            assert_eq!(StdFs.stamp(&link), not_a_file);
        }
    }

    #[test]
    fn replace_swaps_the_content_without_leftovers() {
        let dir = tmp();
        let file = dir.path().join(format!("{}.png", "n".repeat(250)));
        for content in [b"first".as_slice(), b"second"] {
            StdFs.replace(&file, content).unwrap();
            assert_eq!(fs::read(&file).unwrap(), content);
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn a_failed_replace_leaves_the_target_and_no_temp_file() {
        let dir = tmp();
        let target = dir.path().join("folder.png");
        fs::create_dir(&target).unwrap();
        assert!(StdFs.replace(&target, b"x").is_err());
        assert!(target.is_dir());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        assert_eq!(
            StdFs.replace(&dir.path().join("missing/a.png"), b"x"),
            Err(FsError::NotFound)
        );
    }

    #[test]
    fn list_files_returns_regular_files_up_to_the_cap() {
        let dir = tmp();
        fs::create_dir(dir.path().join("sub.png")).unwrap();
        for name in ["1.png", "2.png", "3.png"] {
            fs::write(dir.path().join(name), b"x").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("1.png"), dir.path().join("4.png")).unwrap();
        let mut all = StdFs.list_files(dir.path(), 10).unwrap();
        all.sort();
        assert_eq!(
            all,
            ["1.png", "2.png", "3.png"].map(|name| dir.path().join(name))
        );
        assert_eq!(StdFs.list_files(dir.path(), 2).unwrap().len(), 2);
        assert_eq!(StdFs.list_files(dir.path(), 0), Ok(Vec::new()));
        assert_eq!(
            StdFs.list_files(&dir.path().join("gone"), 2),
            Err(FsError::NotFound)
        );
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
    fn an_unlinked_dir_is_a_real_directory() {
        let dir = tmp();
        let (folder, file) = (dir.path().join("folder"), dir.path().join("f"));
        fs::create_dir(&folder).unwrap();
        fs::write(&file, b"x").unwrap();
        assert_eq!(StdFs.require_unlinked_dir(&folder), Ok(()));
        let refused = Err(FsError::NotADirectory);
        assert_eq!(StdFs.require_unlinked_dir(&file), refused);
        let gone = dir.path().join("gone");
        assert_eq!(StdFs.require_unlinked_dir(&gone), Err(FsError::NotFound));
        #[cfg(unix)]
        for (name, target) in [("a", &folder), ("b", &file), ("c", &gone)] {
            let link = dir.path().join(name);
            std::os::unix::fs::symlink(target, &link).unwrap();
            assert_eq!(StdFs.require_unlinked_dir(&link), refused, "{target:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn ensure_dir_accepts_a_link_to_a_directory() {
        let dir = tmp();
        let (folder, link) = (dir.path().join("folder"), dir.path().join("link"));
        fs::create_dir(&folder).unwrap();
        std::os::unix::fs::symlink(&folder, &link).unwrap();
        for private in [false, true] {
            assert_eq!(StdFs.ensure_dir(&link, private), Ok(()));
        }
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

    #[cfg(unix)]
    #[test]
    fn read_refuses_a_pipe_without_waiting_for_a_writer() {
        use std::os::unix::fs::symlink;
        use std::sync::mpsc::channel;

        let dir = tmp();
        let pipe = dir.path().join("pipe.png");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        let link = dir.path().join("link.png");
        symlink(&pipe, &link).unwrap();
        for path in [&pipe, &link] {
            let (done, read) = channel();
            let target = path.clone();
            std::thread::spawn(move || done.send(StdFs.read(&target, 10)));
            let result = read.recv_timeout(Duration::from_secs(2));
            if result.is_err() {
                drop(OpenOptions::new().write(true).open(&pipe).unwrap());
            }
            assert_eq!(
                result,
                Ok(Err(FsError::Other {
                    kind: ErrorKind::InvalidInput
                })),
                "{path:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn read_follows_a_link_to_a_file_and_refuses_a_directory() {
        let dir = tmp();
        let file = dir.path().join("a.png");
        fs::write(&file, b"12345").unwrap();
        let link = dir.path().join("link.png");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert_eq!(StdFs.read(&link, 5).unwrap(), b"12345");
        assert_eq!(
            StdFs.read(dir.path(), 5),
            Err(FsError::Other {
                kind: ErrorKind::InvalidInput
            })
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
