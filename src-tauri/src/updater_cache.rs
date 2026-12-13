use std::path::{Path, PathBuf};
use std::sync::Arc;

use glintshot_core::fs_port::{FsError, FsPort};

pub const MAX_ARCHIVE_BYTES: u64 = 100 << 20;
const MAX_SWEPT_FILES: usize = 10_000;

#[derive(Clone)]
pub struct UpdateCache {
    fs: Arc<dyn FsPort>,
    dir: PathBuf,
}

impl UpdateCache {
    pub fn new(fs: Arc<dyn FsPort>, dir: PathBuf) -> Self {
        Self { fs, dir }
    }

    pub fn sweep(&self) {
        let left = self
            .fs
            .require_unlinked_dir(&self.dir)
            .and_then(|()| self.fs.list_files(&self.dir, MAX_SWEPT_FILES));
        match left {
            Ok(files) => files.iter().for_each(|file| self.remove(file)),
            Err(FsError::NotFound) => {}
            Err(error) => tracing::warn!(code = "updater_cache_failed", error = %error),
        }
    }

    pub fn store(&self, transfer: u64, archive: &[u8]) -> Result<PathBuf, FsError> {
        match self.fs.require_unlinked_dir(&self.dir) {
            Ok(()) | Err(FsError::NotFound) => self.fs.ensure_dir(&self.dir, true)?,
            Err(error) => return Err(error),
        }
        let path = self.dir.join(format!("{transfer}.bin"));
        self.fs.write_new(&path, archive, true)?;
        Ok(path)
    }

    pub fn read(&self, path: &Path) -> Result<Vec<u8>, FsError> {
        self.fs.require_unlinked_dir(&self.dir)?;
        self.fs.read(path, MAX_ARCHIVE_BYTES)
    }

    pub fn remove(&self, path: &Path) {
        match self.fs.remove_file(path) {
            Ok(()) | Err(FsError::NotFound) => {}
            Err(error) => tracing::warn!(code = "updater_cache_failed", error = %error),
        }
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    use glintshot_platform::fs::StdFs;

    use super::*;

    struct Folder {
        data: tempfile::TempDir,
        cache: UpdateCache,
    }

    impl Folder {
        fn new() -> Self {
            let data = tempfile::tempdir().unwrap();
            let cache = UpdateCache::new(Arc::new(StdFs), data.path().join("updates"));
            Self { data, cache }
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(self.data.path().join("updates"))
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn an_archive_is_kept_for_its_owner_only() {
        let folder = Folder::new();
        let path = folder.cache.store(7, b"archive").unwrap();
        assert_eq!(path, folder.data.path().join("updates/7.bin"));
        assert_eq!((mode(&path), mode(path.parent().unwrap())), (0o600, 0o700));
        assert_eq!(folder.cache.read(&path), Ok(b"archive".to_vec()));
        folder.cache.remove(&path);
        assert_eq!(folder.names(), [""; 0]);
    }

    #[test]
    fn an_archive_over_the_limit_is_not_read() {
        let folder = Folder::new();
        let path = folder.cache.store(1, b"").unwrap();
        for (length, expected) in [
            (MAX_ARCHIVE_BYTES, None),
            (MAX_ARCHIVE_BYTES + 1, Some(FsError::TooLarge)),
        ] {
            let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
            file.set_len(length).unwrap();
            assert_eq!(folder.cache.read(&path).err(), expected, "{length}");
        }
    }

    #[test]
    fn a_sweep_empties_the_folder() {
        let folder = Folder::new();
        folder.cache.sweep();
        folder.cache.store(1, b"one").unwrap();
        folder.cache.store(2, b"two").unwrap();
        folder.cache.sweep();
        assert_eq!(folder.names(), [""; 0]);
    }

    #[test]
    fn links_lead_neither_a_sweep_nor_an_archive_out_of_the_folder() {
        let folder = Folder::new();
        let foreign = tempfile::tempdir().unwrap();
        let file = foreign.path().join("1.bin");
        fs::write(&file, b"foreign").unwrap();
        symlink(foreign.path(), folder.data.path().join("updates")).unwrap();
        folder.cache.sweep();
        assert_eq!(folder.cache.store(2, b"two"), Err(FsError::NotADirectory));
        assert_eq!(fs::read(&file).unwrap(), b"foreign");
        assert_eq!(fs::read_dir(foreign.path()).unwrap().count(), 1);

        fs::remove_file(folder.data.path().join("updates")).unwrap();
        folder.cache.store(2, b"two").unwrap();
        symlink(&file, folder.data.path().join("updates/3.bin")).unwrap();
        assert_eq!(folder.cache.store(3, b"three"), Err(FsError::AlreadyExists));
        folder.cache.sweep();
        assert_eq!(fs::read(&file).unwrap(), b"foreign");
    }
}
