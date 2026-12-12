#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;

use glintshot_app::logging;

#[test]
fn startup_makes_new_and_existing_log_files_owner_only() {
    let dir = tempfile::tempdir().unwrap();
    let earlier = dir.path().join("glintshot.2026-01-01.log");
    fs::write(&earlier, b"earlier").unwrap();
    fs::set_permissions(&earlier, Permissions::from_mode(0o644)).unwrap();

    let guard = logging::init(dir.path()).unwrap();
    tracing::info!("started");
    drop(guard);

    let modes: Vec<u32> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().metadata().unwrap().permissions().mode() & 0o777)
        .collect();
    assert_eq!(modes, [0o600, 0o600]);
}
