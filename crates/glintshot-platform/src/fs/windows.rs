use std::fs::OpenOptions;
use std::io;
use std::path::Path;

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn make_dir_private(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn make_file_private(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn private_file(_options: &mut OpenOptions) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_permissions_are_a_no_op() {
        let dir = tempfile::tempdir().unwrap();
        assert!(make_dir_private(dir.path()).is_ok());
        assert!(make_file_private(&dir.path().join("missing")).is_ok());
        let mut options = OpenOptions::new();
        private_file(&mut options);
    }
}
