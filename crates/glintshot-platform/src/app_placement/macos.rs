use std::ffi::OsStr;
use std::path::Path;

use glintshot_core::updater::PlacementFacts;
use objc2::rc::Retained;
use objc2_foundation::{
    NSNumber, NSURL, NSURLIsWritableKey, NSURLResourceKey, NSURLVolumeIsReadOnlyKey,
};

fn bundle_of(executable: &Path) -> &Path {
    let mut folders = executable.ancestors().skip(1);
    let is_bundled = folders.next().and_then(Path::file_name) == Some(OsStr::new("MacOS"))
        && folders.next().and_then(Path::file_name) == Some(OsStr::new("Contents"));
    folders.next().filter(|_| is_bundled).unwrap_or(executable)
}

fn flag(path: &Path, key: &NSURLResourceKey) -> Option<bool> {
    let url = NSURL::from_file_path(path)?;
    let mut value = None;
    if let Err(error) = unsafe { url.getResourceValue_forKey_error(&mut value, key) } {
        tracing::warn!(code = "app_folder_unreadable", os_code = error.code());
        return None;
    }
    let number: Retained<NSNumber> = value?.downcast().ok()?;
    Some(number.as_bool())
}

pub(super) fn facts_of(executable: &Path) -> PlacementFacts {
    let bundle = bundle_of(executable);
    let (is_writable, is_read_only) = unsafe { (NSURLIsWritableKey, NSURLVolumeIsReadOnlyKey) };
    PlacementFacts {
        bundle: Some(bundle.to_path_buf()),
        parent_writable: bundle.parent().and_then(|parent| flag(parent, is_writable)),
        bundle_writable: flag(bundle, is_writable),
        read_only_volume: flag(bundle, is_read_only),
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::process::Command;

    use glintshot_core::settings::Platform;
    use glintshot_core::updater::{ManualReason, Placement, placement};

    use super::*;

    const EXECUTABLE: &str = "Contents/MacOS/glintshot-app";

    struct Installed {
        dir: tempfile::TempDir,
    }

    impl Installed {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir_all(dir.path().join("Glintshot.app/Contents/MacOS")).unwrap();
            Self { dir }
        }

        fn bundle(&self) -> PathBuf {
            self.dir.path().join("Glintshot.app")
        }

        fn facts(&self) -> PlacementFacts {
            facts_of(&self.bundle().join(EXECUTABLE))
        }
    }

    fn judged(facts: &PlacementFacts) -> Placement {
        placement(facts, Platform::MacOs)
    }

    fn with_mode<T>(folder: &Path, mode: u32, work: impl FnOnce() -> T) -> T {
        fs::set_permissions(folder, Permissions::from_mode(mode)).unwrap();
        let result = work();
        fs::set_permissions(folder, Permissions::from_mode(0o755)).unwrap();
        result
    }

    #[test]
    fn an_app_in_an_own_folder_is_writable_and_nothing_is_written_to_find_out() {
        let installed = Installed::new();
        let before = fs::metadata(installed.dir.path())
            .unwrap()
            .modified()
            .unwrap();
        let facts = installed.facts();
        assert_eq!(facts.bundle, Some(installed.bundle()));
        assert_eq!(judged(&facts), Placement::Writable);
        let after = fs::metadata(installed.dir.path())
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(after, before);
    }

    #[test]
    fn write_protection_of_the_folder_and_of_the_app_are_told_apart() {
        let installed = Installed::new();
        let folder = with_mode(installed.dir.path(), 0o555, || installed.facts());
        assert_eq!(
            (folder.parent_writable, folder.bundle_writable),
            (Some(false), Some(true))
        );
        let app = with_mode(&installed.bundle(), 0o555, || installed.facts());
        assert_eq!(
            (app.parent_writable, app.bundle_writable),
            (Some(true), Some(false))
        );
    }

    struct MountedImage {
        volume: PathBuf,
        _dir: tempfile::TempDir,
    }

    fn hdiutil(args: &[&OsStr]) {
        let status = Command::new("/usr/bin/hdiutil").args(args).status();
        assert!(status.unwrap().success());
    }

    impl MountedImage {
        fn of(folder: &Path) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let image = dir.path().join("app.dmg");
            let volume = dir.path().join("volume");
            fs::create_dir(&volume).unwrap();
            let quiet = OsStr::new("-quiet");
            hdiutil(&[
                OsStr::new("create"),
                quiet,
                OsStr::new("-srcfolder"),
                folder.as_os_str(),
                image.as_os_str(),
            ]);
            hdiutil(&[
                OsStr::new("attach"),
                quiet,
                OsStr::new("-nobrowse"),
                OsStr::new("-readonly"),
                OsStr::new("-mountpoint"),
                volume.as_os_str(),
                image.as_os_str(),
            ]);
            Self { volume, _dir: dir }
        }
    }

    impl Drop for MountedImage {
        fn drop(&mut self) {
            hdiutil(&[
                OsStr::new("detach"),
                OsStr::new("-force"),
                OsStr::new("-quiet"),
                self.volume.as_os_str(),
            ]);
        }
    }

    #[test]
    fn an_app_on_a_disk_image_lies_on_a_read_only_volume() {
        let installed = Installed::new();
        let image = MountedImage::of(installed.dir.path());
        let facts = facts_of(&image.volume.join("Glintshot.app").join(EXECUTABLE));
        assert_eq!(
            judged(&facts),
            Placement::ManualOnly(ManualReason::ReadOnlyVolume)
        );
    }

    #[test]
    fn a_program_outside_a_bundle_cannot_replace_itself() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("glintshot-app");
        fs::write(&program, b"").unwrap();
        assert_eq!(
            judged(&facts_of(&program)),
            Placement::ManualOnly(ManualReason::NoBundle)
        );
    }

    #[test]
    fn facts_of_a_missing_app_stay_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let facts = facts_of(&dir.path().join("gone/Glintshot.app").join(EXECUTABLE));
        assert_eq!(facts.parent_writable, None);
        assert_eq!(facts.bundle_writable, None);
        assert_eq!(judged(&facts), Placement::ManualOnly(ManualReason::Unknown));
    }
}
