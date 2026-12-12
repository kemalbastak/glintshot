use std::fs::{self, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

const PRIVATE_DIR_MODE: u32 = 0o700;
const PRIVATE_FILE_MODE: u32 = 0o600;

pub(super) fn make_dir_private(path: &Path) -> io::Result<()> {
    fs::set_permissions(path, Permissions::from_mode(PRIVATE_DIR_MODE))
}

pub(super) fn make_file_private(path: &Path) -> io::Result<()> {
    fs::set_permissions(path, Permissions::from_mode(PRIVATE_FILE_MODE))
}

pub(super) fn private_file(options: &mut OpenOptions) {
    options.mode(PRIVATE_FILE_MODE);
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use glintshot_core::fs_port::FsPort;

    use crate::fs::StdFs;

    fn mode(path: &std::path::Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn private_dir_is_0700_even_when_it_existed() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("app.glintshot.Glintshot");
        StdFs.ensure_dir(&data, true).unwrap();
        assert_eq!(mode(&data), 0o700);
        std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o755)).unwrap();
        StdFs.ensure_dir(&data, true).unwrap();
        assert_eq!(mode(&data), 0o700);
    }

    #[test]
    fn private_files_are_0600() {
        let dir = tempfile::tempdir().unwrap();
        let new_file = dir.path().join("new.bin");
        StdFs.write_new(&new_file, b"x", true).unwrap();
        assert_eq!(mode(&new_file), 0o600);
        let atomic = dir.path().join("settings.json");
        StdFs.write_atomic(&atomic, b"{}").unwrap();
        assert_eq!(mode(&atomic), 0o600);
    }

    #[test]
    fn public_files_keep_the_default_mode() {
        let dir = tempfile::tempdir().unwrap();
        let shot = dir.path().join("shot.png");
        StdFs.write_new(&shot, b"x", false).unwrap();
        assert_ne!(mode(&shot), 0o600);
    }
}
