use std::ffi::{OsStr, c_void};
use std::path::Path;
use std::ptr;

use glintshot_core::updater::PlacementFacts;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{
    NSDictionary, NSNumber, NSString, NSURL, NSURLIsWritableKey, NSURLResourceKey,
    NSURLVolumeIsReadOnlyKey,
};

const NO_FLAGS: u32 = 0;
const SIGNING_INFORMATION: u32 = 1 << 1;
const SUCCESS: i32 = 0;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecCodeInfoTeamIdentifier: *const NSString;

    fn SecStaticCodeCreateWithPath(
        path: *const c_void,
        flags: u32,
        code: *mut *mut AnyObject,
    ) -> i32;

    fn SecCodeCopySigningInformation(
        code: *const AnyObject,
        flags: u32,
        information: *mut *mut c_void,
    ) -> i32;
}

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

fn read_signature(bundle: &NSURL) -> Result<Retained<NSDictionary<NSString, AnyObject>>, i32> {
    let mut code = ptr::null_mut();
    let path = ptr::from_ref(bundle).cast();
    let status = unsafe { SecStaticCodeCreateWithPath(path, NO_FLAGS, &mut code) };
    let code = unsafe { Retained::from_raw(code) }
        .filter(|_| status == SUCCESS)
        .ok_or(status)?;
    let mut information = ptr::null_mut();
    let status =
        unsafe { SecCodeCopySigningInformation(&*code, SIGNING_INFORMATION, &mut information) };
    unsafe { Retained::from_raw(information.cast()) }
        .filter(|_| status == SUCCESS)
        .ok_or(status)
}

fn names_a_team(bundle: &Path) -> bool {
    let Some(url) = NSURL::from_file_path(bundle) else {
        return false;
    };
    match read_signature(&url) {
        Ok(signature) => {
            let key = unsafe { &*kSecCodeInfoTeamIdentifier };
            signature
                .objectForKey(key)
                .and_then(|team| team.downcast::<NSString>().ok())
                .is_some_and(|team| !team.is_empty())
        }
        Err(os_code) => {
            tracing::warn!(code = "app_signature_unreadable", os_code);
            false
        }
    }
}

pub(super) fn facts_of(executable: &Path) -> PlacementFacts {
    let facts = folder_facts(executable);
    PlacementFacts {
        bundle_writable: facts
            .bundle_writable
            .filter(|_| names_a_team(bundle_of(executable))),
        ..facts
    }
}

fn folder_facts(executable: &Path) -> PlacementFacts {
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
            folder_facts(&self.bundle().join(EXECUTABLE))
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
    fn only_an_app_whose_signature_names_a_team_replaces_itself() {
        let installed = Installed::new();
        let bundle = installed.bundle();
        let executable = bundle.join(EXECUTABLE);
        fs::copy("/usr/bin/true", &executable).unwrap();
        let info = "<plist version=\"1.0\"><dict><key>CFBundleExecutable</key>\
                    <string>glintshot-app</string></dict></plist>";
        fs::write(bundle.join("Contents/Info.plist"), info).unwrap();
        let codesign = |args: &[&str]| {
            let status = Command::new("/usr/bin/codesign")
                .args(args)
                .arg(&bundle)
                .status();
            assert!(status.unwrap().success());
        };
        let ad_hoc = ["--force", "--sign", "-"];
        let of_a_team = [ad_hoc.as_slice(), &["--team-identifier", "ABCDE12345"]].concat();
        let unknown = Placement::ManualOnly(ManualReason::Unknown);
        for (args, bundle_writable, expected) in [
            (["--remove-signature"].as_slice(), None, unknown),
            (&ad_hoc, None, unknown),
            (&of_a_team, Some(true), Placement::Writable),
        ] {
            codesign(args);
            let facts = facts_of(&executable);
            assert_eq!(
                (facts.parent_writable, facts.bundle_writable),
                (Some(true), bundle_writable),
                "{args:?}"
            );
            assert_eq!(judged(&facts), expected, "{args:?}");
        }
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
        let facts = folder_facts(&image.volume.join("Glintshot.app").join(EXECUTABLE));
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
            judged(&folder_facts(&program)),
            Placement::ManualOnly(ManualReason::NoBundle)
        );
    }

    #[test]
    fn facts_of_a_missing_app_stay_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let facts = folder_facts(&dir.path().join("gone/Glintshot.app").join(EXECUTABLE));
        assert_eq!(facts.parent_writable, None);
        assert_eq!(facts.bundle_writable, None);
        assert_eq!(judged(&facts), Placement::ManualOnly(ManualReason::Unknown));
    }
}
