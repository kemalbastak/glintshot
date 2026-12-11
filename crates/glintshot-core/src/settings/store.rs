use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use super::schema::is_valid_folder;
use super::{LoadReport, Platform, Settings, SettingsError, SettingsPatch, decode, encode};
use crate::clock::Clock;
use crate::fs_port::{FsError, FsPort};

const MAX_SETTINGS_BYTES: u64 = 1 << 20;

pub(crate) enum RawFile {
    Missing,
    Text(String),
    Unreadable,
}

pub(crate) fn read_raw(fs: &dyn FsPort, path: &Path, max_len: u64) -> Result<RawFile, FsError> {
    match fs.read(path, max_len) {
        Ok(bytes) => Ok(String::from_utf8(bytes).map_or(RawFile::Unreadable, RawFile::Text)),
        Err(FsError::NotFound) => Ok(RawFile::Missing),
        Err(FsError::TooLarge) => Ok(RawFile::Unreadable),
        Err(error) => Err(error),
    }
}

fn corrupt_backup_path(path: &Path, unix_ms: u64) -> PathBuf {
    let mut name = path.file_name().map(OsString::from).unwrap_or_default();
    name.push(format!(".corrupt-{unix_ms}"));
    path.with_file_name(name)
}

pub(crate) fn backup_corrupt(
    fs: &dyn FsPort,
    path: &Path,
    clock: &dyn Clock,
) -> Result<(), FsError> {
    fs.rename(path, &corrupt_backup_path(path, clock.unix_ms()))
}

pub struct SettingsStore {
    path: PathBuf,
    fs: Arc<dyn FsPort>,
    platform: Platform,
    current: RwLock<Settings>,
}

impl SettingsStore {
    pub fn load(
        path: PathBuf,
        fs: Arc<dyn FsPort>,
        clock: Arc<dyn Clock>,
        platform: Platform,
        pictures_dir: &Path,
    ) -> Result<(Self, LoadReport), SettingsError> {
        if let Some(dir) = path.parent() {
            fs.ensure_dir(dir, true)?;
        }
        let write = |s: &Settings| {
            fs.write_atomic(&path, &encode(s)?)
                .map_err(SettingsError::Io)
        };
        let recover = || -> Result<(Settings, LoadReport), SettingsError> {
            backup_corrupt(fs.as_ref(), &path, clock.as_ref())?;
            tracing::warn!("settings_corrupt_reset");
            let settings = Settings::defaults(platform, pictures_dir);
            write(&settings)?;
            let report = LoadReport {
                recovered_corrupt: true,
                ..LoadReport::default()
            };
            Ok((settings, report))
        };
        let (settings, report) = match read_raw(fs.as_ref(), &path, MAX_SETTINGS_BYTES)? {
            RawFile::Missing => {
                let settings = Settings::defaults(platform, pictures_dir);
                write(&settings)?;
                let report = LoadReport {
                    created_default: true,
                    ..LoadReport::default()
                };
                (settings, report)
            }
            RawFile::Unreadable => recover()?,
            RawFile::Text(text) => match decode(&text, platform, pictures_dir) {
                Ok((settings, report)) => {
                    if report.migrated_from.is_some() {
                        write(&settings)?;
                    }
                    (settings, report)
                }
                Err(SettingsError::Corrupt) => recover()?,
                Err(error) => return Err(error),
            },
        };
        let store = Self {
            path,
            fs,
            platform,
            current: RwLock::new(settings),
        };
        Ok((store, report))
    }

    pub fn get(&self) -> Settings {
        self.current
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn apply(&self, patch: SettingsPatch) -> Result<Settings, SettingsError> {
        self.update(|s| patch.apply_to(s))
    }

    pub fn set_save_folder(&self, folder: PathBuf) -> Result<Settings, SettingsError> {
        let platform = self.platform;
        self.update(|s| {
            if !folder
                .to_str()
                .is_some_and(|f| is_valid_folder(platform, f))
            {
                return Err(SettingsError::Invalid {
                    field: "general.save.folder",
                    reason: "not an absolute folder",
                });
            }
            s.general.save.folder = folder;
            Ok(())
        })
    }

    fn update(
        &self,
        change: impl FnOnce(&mut Settings) -> Result<(), SettingsError>,
    ) -> Result<Settings, SettingsError> {
        let mut current = self.current.write().unwrap_or_else(PoisonError::into_inner);
        let mut next = current.clone();
        change(&mut next)?;
        self.fs.write_atomic(&self.path, &encode(&next)?)?;
        *current = next.clone();
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use super::*;
    use crate::clock::{LocalDateTime, MockClock};
    use crate::fs_port::mock::{FsOp, MockFs};
    use crate::image_ops::ImageFormat;
    use crate::settings::{LanguagePref, decode};

    const NOW_MS: u64 = 1_800_000_000_000;
    const PICTURES: &str = "/Users/t/Pictures";

    fn path() -> PathBuf {
        PathBuf::from("/data/settings.json")
    }

    fn clock() -> Arc<MockClock> {
        let local = LocalDateTime {
            year: 2027,
            month: 1,
            day: 15,
            hour: 8,
            minute: 0,
            second: 0,
        };
        Arc::new(MockClock::new(0, NOW_MS, local))
    }

    fn open(fs: &Arc<MockFs>) -> Result<(SettingsStore, LoadReport), SettingsError> {
        SettingsStore::load(
            path(),
            fs.clone(),
            clock(),
            Platform::MacOs,
            Path::new(PICTURES),
        )
    }

    fn defaults() -> Settings {
        Settings::defaults(Platform::MacOs, Path::new(PICTURES))
    }

    fn on_disk(fs: &MockFs) -> Settings {
        let bytes = fs.file(&path()).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        decode(&text, Platform::MacOs, Path::new(PICTURES))
            .unwrap()
            .0
    }

    #[test]
    fn missing_file_writes_defaults() {
        let fs = Arc::new(MockFs::new());
        let (store, report) = open(&fs).unwrap();
        assert!(report.created_default);
        assert!(!report.recovered_corrupt);
        assert_eq!(store.get(), defaults());
        assert_eq!(on_disk(&fs), defaults());
        assert_eq!(fs.is_private(Path::new("/data")), Some(true));
        assert_eq!(fs.count(FsOp::WriteAtomic), 1);
    }

    #[test]
    fn existing_file_loads_without_write() {
        let fs = Arc::new(MockFs::new());
        fs.add_dir(Path::new("/data"));
        fs.add_file(
            &path(),
            br#"{"version":1,"general":{"save":{"format":"webp"}}}"#,
        );
        let (store, report) = open(&fs).unwrap();
        assert_eq!(report, LoadReport::default());
        assert_eq!(store.get().general.save.format, ImageFormat::Webp);
        assert_eq!(fs.count(FsOp::WriteAtomic), 0);
    }

    #[test]
    fn migrated_file_is_written_back() {
        let fs = Arc::new(MockFs::new());
        fs.add_dir(Path::new("/data"));
        fs.add_file(&path(), br#"{"general":{"save":{"format":"JPG"}}}"#);
        let (store, report) = open(&fs).unwrap();
        assert_eq!(report.migrated_from, Some(0));
        assert_eq!(store.get().general.save.format, ImageFormat::Jpg);
        assert_eq!(on_disk(&fs).version, 1);
        assert_eq!(fs.count(FsOp::WriteAtomic), 1);
    }

    #[test]
    fn oversized_or_non_utf8_file_is_recovered_as_corrupt() {
        for bytes in [vec![b' '; 2 << 20], vec![0xff, 0xfe, b'{']] {
            let fs = Arc::new(MockFs::new());
            fs.add_dir(Path::new("/data"));
            fs.add_file(&path(), &bytes);
            let (store, report) = open(&fs).unwrap();
            assert!(report.recovered_corrupt);
            assert_eq!(store.get(), defaults());
            assert_eq!(
                fs.file(Path::new("/data/settings.json.corrupt-1800000000000")),
                Some(bytes)
            );
        }
    }

    #[test]
    fn read_error_is_returned() {
        let fs = Arc::new(MockFs::new());
        fs.add_dir(Path::new("/data"));
        fs.fail(FsOp::Read, &path(), FsError::PermissionDenied);
        assert!(matches!(
            open(&fs),
            Err(SettingsError::Io(FsError::PermissionDenied))
        ));
    }

    #[test]
    fn patch_pattern_empty_rejected() {
        let fs = Arc::new(MockFs::new());
        let (store, _) = open(&fs).unwrap();
        let writes = fs.count(FsOp::WriteAtomic);
        assert_eq!(
            store.apply(SettingsPatch::SetFilenamePattern(String::new())),
            Err(SettingsError::Invalid {
                field: "general.save.filenamePattern",
                reason: "invalid pattern",
            })
        );
        assert_eq!(store.get(), defaults());
        assert_eq!(fs.count(FsOp::WriteAtomic), writes);
    }

    #[test]
    fn invalid_language_tag_rejected() {
        let fs = Arc::new(MockFs::new());
        let (store, _) = open(&fs).unwrap();
        assert_eq!(
            store.apply(SettingsPatch::SetLanguage(LanguagePref::Tag(
                "x y".to_owned()
            ))),
            Err(SettingsError::Invalid {
                field: "general.language",
                reason: "invalid language tag",
            })
        );
        assert_eq!(store.get(), defaults());
    }

    #[test]
    fn every_patch_applies_and_persists() {
        let fs = Arc::new(MockFs::new());
        let (store, _) = open(&fs).unwrap();
        let patches = [
            SettingsPatch::SetCopyToClipboard(false),
            SettingsPatch::SetShowQuickCard(false),
            SettingsPatch::SetPlaySound(true),
            SettingsPatch::SetFormat(ImageFormat::Webp),
            SettingsPatch::SetFilenamePattern("Shot {n}".to_owned()),
            SettingsPatch::SetLanguage(LanguagePref::Tag("tr".to_owned())),
            SettingsPatch::SetLaunchAtLogin(false),
        ];
        let mut last = defaults();
        for patch in patches {
            last = store.apply(patch).unwrap();
        }
        let mut expected = defaults();
        expected.general.after_capture.copy_to_clipboard = false;
        expected.general.after_capture.show_quick_card = false;
        expected.general.after_capture.play_sound = true;
        expected.general.save.format = ImageFormat::Webp;
        expected.general.save.filename_pattern = "Shot {n}".to_owned();
        expected.general.language = LanguagePref::Tag("tr".to_owned());
        expected.general.launch_at_login = false;
        assert_eq!(last, expected);
        assert_eq!(store.get(), expected);
        assert_eq!(on_disk(&fs), expected);
        assert_eq!(fs.count(FsOp::WriteAtomic), 8);
    }

    #[test]
    fn write_failure_leaves_memory_unchanged() {
        let fs = Arc::new(MockFs::new());
        let (store, _) = open(&fs).unwrap();
        fs.fail(FsOp::WriteAtomic, &path(), FsError::NoSpace);
        assert_eq!(
            store.apply(SettingsPatch::SetPlaySound(true)),
            Err(SettingsError::Io(FsError::NoSpace))
        );
        assert_eq!(store.get(), defaults());
        assert_eq!(
            store.set_save_folder(PathBuf::from("/Users/t/Shots")),
            Err(SettingsError::Io(FsError::NoSpace))
        );
        assert_eq!(store.get(), defaults());
    }

    #[test]
    fn set_save_folder_validates_and_persists() {
        let fs = Arc::new(MockFs::new());
        let (store, _) = open(&fs).unwrap();
        assert_eq!(
            store.set_save_folder(PathBuf::from("relative")),
            Err(SettingsError::Invalid {
                field: "general.save.folder",
                reason: "not an absolute folder",
            })
        );
        let saved = store
            .set_save_folder(PathBuf::from("/Users/t/Shots"))
            .unwrap();
        assert_eq!(saved.general.save.folder, PathBuf::from("/Users/t/Shots"));
        assert_eq!(
            on_disk(&fs).general.save.folder,
            PathBuf::from("/Users/t/Shots")
        );
    }

    #[test]
    fn newer_file_keeps_its_version_on_write() {
        let fs = Arc::new(MockFs::new());
        fs.add_dir(Path::new("/data"));
        fs.add_file(&path(), br#"{"version":3,"later":{"k":1}}"#);
        let (store, _) = open(&fs).unwrap();
        store.apply(SettingsPatch::SetPlaySound(true)).unwrap();
        let text = String::from_utf8(fs.file(&path()).unwrap()).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["version"], serde_json::json!(3));
        assert_eq!(value["later"]["k"], serde_json::json!(1));
    }
}
