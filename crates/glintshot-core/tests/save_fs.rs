#![cfg(unix)]

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use glintshot_core::clock::LocalDateTime;
use glintshot_core::filename::FilenameContext;
use glintshot_core::fs_port::{FileStamp, FsError, FsPort};
use glintshot_core::image_ops::ImageFormat;
use glintshot_core::save::{SaveRequest, SaveTarget, save_to};

struct TestFs;

impl FsPort for TestFs {
    fn ensure_dir(&self, path: &Path, _private: bool) -> Result<(), FsError> {
        Ok(fs::create_dir_all(path)?)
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
        if canonical.is_dir() {
            Ok(canonical)
        } else {
            Err(FsError::NotADirectory)
        }
    }

    fn is_writable_dir(&self, path: &Path) -> Result<bool, FsError> {
        Ok(!fs::metadata(path)?.permissions().readonly())
    }

    fn write_new(&self, path: &Path, bytes: &[u8], _private: bool) -> Result<(), FsError> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        Ok(file.write_all(bytes)?)
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), FsError> {
        Ok(fs::write(path, bytes)?)
    }

    fn read(&self, path: &Path, max_len: u64) -> Result<Vec<u8>, FsError> {
        let mut out = Vec::new();
        fs::File::open(path)?.take(max_len).read_to_end(&mut out)?;
        Ok(out)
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
        let modified = metadata.modified()?.duration_since(UNIX_EPOCH);
        Ok(FileStamp {
            len: metadata.len(),
            modified_unix_ms: modified.map_or(0, |age| age.as_millis() as u64),
        })
    }

    fn replace(&self, path: &Path, bytes: &[u8]) -> Result<(), FsError> {
        Ok(fs::write(path, bytes)?)
    }

    fn list_files(&self, dir: &Path, max: usize) -> Result<Vec<PathBuf>, FsError> {
        let entries: Result<Vec<_>, _> = fs::read_dir(dir)?.take(max).collect();
        Ok(entries?.iter().map(fs::DirEntry::path).collect())
    }
}

const PIXELS: [u8; 16] = [200; 16];

fn request<'a>(
    configured: &'a Path,
    default_folder: &'a Path,
    pattern: &'a str,
) -> SaveRequest<'a> {
    SaveRequest {
        rgba: &PIXELS,
        width: 2,
        height: 2,
        format: ImageFormat::Png,
        configured,
        default_folder,
        pattern,
        ctx: FilenameContext {
            now: LocalDateTime {
                year: 2026,
                month: 12,
                day: 10,
                hour: 9,
                minute: 0,
                second: 0,
            },
            counter: 1,
            app: Some("../../evil"),
        },
    }
}

#[cfg(test)]
fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn traversal_and_symlink_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap();
    let shots = root.join("shots");
    let outside = root.join("outside");
    let fallback = root.join("fallback");
    fs::create_dir(&shots).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("victim.png"), b"victim").unwrap();
    std::os::unix::fs::symlink(outside.join("victim.png"), shots.join("x.png")).unwrap();
    std::os::unix::fs::symlink(&shots, root.join("link")).unwrap();

    let save = |folder: &Path, pattern: &str| {
        let request = request(folder, &fallback, pattern);
        save_to(&TestFs, &request, &SaveTarget::Configured).unwrap()
    };
    let traversal = save(&tmp.path().join("shots/../shots"), "../outside/x");
    assert_eq!(traversal.path().parent(), Some(shots.as_path()));
    assert_eq!(traversal.file_name, "..outsidex.png");

    let app = save(&shots, "{app}");
    assert_eq!(app.path().parent(), Some(shots.as_path()));
    assert_eq!(app.file_name, "....evil.png");

    let symlinked = save(&root.join("link"), "x");
    assert_eq!(symlinked.path(), shots.join("x (2).png"));
    assert!(!symlinked.used_fallback);

    assert_eq!(fs::read(outside.join("victim.png")).unwrap(), b"victim");
    assert_eq!(entries(&outside), ["victim.png"]);
    assert_eq!(
        entries(&shots),
        ["....evil.png", "..outsidex.png", "x (2).png", "x.png"]
    );
    assert!(!fallback.exists());
}
