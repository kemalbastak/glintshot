#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use glintshot_app::logging;

fn files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect()
}

fn make_public(file: &Path) {
    fs::set_permissions(file, Permissions::from_mode(0o644)).unwrap();
}

fn modes(dir: &Path) -> Vec<u32> {
    files(dir)
        .iter()
        .map(|file| fs::metadata(file).unwrap().permissions().mode() & 0o777)
        .collect()
}

#[test]
fn startup_and_the_first_line_make_every_log_file_owner_only() {
    let dir = tempfile::tempdir().unwrap();
    let earlier = dir.path().join("glintshot.2026-01-01.log");
    fs::write(&earlier, b"earlier").unwrap();
    make_public(&earlier);

    let guard = logging::init(dir.path()).unwrap();
    assert_eq!(modes(dir.path()), [0o600, 0o600]);

    for file in files(dir.path()) {
        make_public(&file);
    }
    tracing::info!("started");
    drop(guard);
    assert_eq!(modes(dir.path()), [0o600, 0o600]);
}
