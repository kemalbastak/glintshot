#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

use std::path::Path;

use glintshot_core::updater::PlacementFacts;

#[cfg(target_os = "macos")]
use macos as os;
#[cfg(target_os = "windows")]
use windows as os;

pub fn placement_facts() -> PlacementFacts {
    match std::env::current_exe() {
        Ok(executable) => facts_of(&executable),
        Err(error) => {
            tracing::warn!(code = "own_executable_unknown", kind = ?error.kind());
            PlacementFacts {
                bundle: None,
                parent_writable: None,
                bundle_writable: None,
                read_only_volume: None,
            }
        }
    }
}

fn facts_of(executable: &Path) -> PlacementFacts {
    os::facts_of(executable)
}
