use std::fs::{self, Permissions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use glintshot_core::fs_port::{FileStamp, FsError, FsPort};

type Gate = Box<dyn Fn(&str, &Path) -> Result<(), FsError> + Send + Sync>;

#[derive(Default)]
pub struct TestFs {
    gate: Option<Gate>,
    listing_cap: Option<usize>,
}

impl TestFs {
    pub fn gated(
        gate: impl Fn(&str, &Path) -> Result<(), FsError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            gate: Some(Box::new(gate)),
            ..Self::default()
        }
    }

    pub fn listing_at_most(mut self, files: usize) -> Self {
        self.listing_cap = Some(files);
        self
    }

    fn pass(&self, op: &str, path: &Path) -> Result<(), FsError> {
        self.gate.as_ref().map_or(Ok(()), |gate| gate(op, path))
    }
}

impl FsPort for TestFs {
    fn ensure_dir(&self, path: &Path, private: bool) -> Result<(), FsError> {
        fs::create_dir_all(path)?;
        if private {
            fs::set_permissions(path, Permissions::from_mode(0o700))?;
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
        if canonical.is_dir() {
            Ok(canonical)
        } else {
            Err(FsError::NotADirectory)
        }
    }

    fn is_writable_dir(&self, path: &Path) -> Result<bool, FsError> {
        Ok(!fs::metadata(path)?.permissions().readonly())
    }

    fn write_new(&self, path: &Path, bytes: &[u8], private: bool) -> Result<(), FsError> {
        self.pass("write_new", path)?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(if private { 0o600 } else { 0o644 })
            .open(path)?;
        Ok(file.write_all(bytes)?)
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), FsError> {
        Ok(fs::write(path, bytes)?)
    }

    fn read(&self, path: &Path, max_len: u64) -> Result<Vec<u8>, FsError> {
        self.pass("read", path)?;
        let mut out = Vec::new();
        fs::File::open(path)?.take(max_len).read_to_end(&mut out)?;
        Ok(out)
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), FsError> {
        self.pass("rename", from)?;
        Ok(fs::rename(from, to)?)
    }

    fn remove_file(&self, path: &Path) -> Result<(), FsError> {
        self.pass("remove_file", path)?;
        Ok(fs::remove_file(path)?)
    }

    fn exists(&self, path: &Path) -> Result<bool, FsError> {
        Ok(fs::exists(path)?)
    }

    fn stamp(&self, path: &Path) -> Result<FileStamp, FsError> {
        self.pass("stamp", path)?;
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
        self.pass("list_files", dir)?;
        let max = self.listing_cap.map_or(max, |cap| cap.min(max));
        let entries: Result<Vec<_>, _> = fs::read_dir(dir)?.collect();
        let files = entries?.into_iter().map(|entry| entry.path());
        Ok(files.filter(|path| path.is_file()).take(max).collect())
    }
}
