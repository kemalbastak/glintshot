use std::fs::OpenOptions;
use std::io::{self, ErrorKind};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

use glintshot_core::updater::PlacementFacts;
use windows::Win32::Storage::FileSystem::{FILE_ADD_FILE, FILE_FLAG_BACKUP_SEMANTICS};

fn may_add_files(folder: &Path) -> io::Result<bool> {
    let opened = OpenOptions::new()
        .access_mode(FILE_ADD_FILE.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(folder);
    match opened {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::PermissionDenied => Ok(false),
        Err(error) => Err(error),
    }
}

pub(super) fn facts_of(executable: &Path) -> PlacementFacts {
    let folder = executable.parent();
    let parent_writable = folder.and_then(|folder| {
        may_add_files(folder)
            .inspect_err(
                |error| tracing::warn!(code = "app_folder_unreadable", kind = ?error.kind()),
            )
            .ok()
    });
    PlacementFacts {
        bundle: folder.map(Path::to_path_buf),
        parent_writable,
        bundle_writable: parent_writable,
        read_only_volume: None,
    }
}
