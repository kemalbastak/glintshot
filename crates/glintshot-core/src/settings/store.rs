use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use super::schema::is_valid_folder;
use super::{
    LoadReport, Platform, Settings, SettingsError, SettingsPatch, Shortcuts, decode, encode,
};
use crate::clock::Clock;
use crate::fs_port::{FsError, FsPort};

const MAX_SETTINGS_BYTES: u64 = 1 << 20;

pub(crate) enum RawFile {
    Missing,
    Text(String),
    Unreadable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DefaultsCause {
    Missing,
    Unusable,
}

pub(crate) fn read_raw(fs: &dyn FsPort, path: &Path, max_len: u64) -> RawFile {
    match fs.read(path, max_len) {
        Ok(bytes) => String::from_utf8(bytes).map_or(RawFile::Unreadable, RawFile::Text),
        Err(FsError::NotFound) => RawFile::Missing,
        Err(error) => {
            tracing::warn!(code = "data_file_unreadable", error = %error);
            RawFile::Unreadable
        }
    }
}

pub(crate) fn write_defaults(
    fs: &dyn FsPort,
    path: &Path,
    clock: &dyn Clock,
    cause: DefaultsCause,
    defaults: &[u8],
) -> (LoadReport, Option<FsError>) {
    let backed_up = match cause {
        DefaultsCause::Missing => Ok(()),
        DefaultsCause::Unusable => backup_corrupt(fs, path, clock),
    };
    let persist_error = backed_up
        .and_then(|()| fs.write_atomic(path, defaults))
        .inspect_err(|error| tracing::error!(code = "defaults_not_persisted", error = %error))
        .err();
    let report = LoadReport {
        recovered_corrupt: cause == DefaultsCause::Unusable,
        created_default: cause == DefaultsCause::Missing,
        persist_failed: persist_error.is_some(),
        ..LoadReport::default()
    };
    (report, persist_error)
}

fn corrupt_backup_path(path: &Path, unix_ms: u64) -> PathBuf {
    let mut name = path.file_name().map(OsString::from).unwrap_or_default();
    name.push(format!(".corrupt-{unix_ms}"));
    path.with_file_name(name)
}

fn backup_corrupt(fs: &dyn FsPort, path: &Path, clock: &dyn Clock) -> Result<(), FsError> {
    fs.rename(path, &corrupt_backup_path(path, clock.unix_ms()))
}

pub struct SettingsStore {
    path: PathBuf,
    fs: Arc<dyn FsPort>,
    platform: Platform,
    current: RwLock<Settings>,
    replaced: Mutex<Option<Shortcuts>>,
    persist_error: Option<FsError>,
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
        let defaults_for = |cause: DefaultsCause| {
            let settings = Settings::defaults(platform, pictures_dir);
            let bytes = encode(&settings)?;
            let (report, persist_error) =
                write_defaults(fs.as_ref(), &path, clock.as_ref(), cause, &bytes);
            Ok::<_, SettingsError>((settings, report, persist_error))
        };
        let recover = || {
            tracing::warn!("settings_corrupt_reset");
            defaults_for(DefaultsCause::Unusable)
        };
        let raw = read_raw(fs.as_ref(), &path, MAX_SETTINGS_BYTES);
        let (settings, report, persist_error) = match raw {
            RawFile::Missing => defaults_for(DefaultsCause::Missing)?,
            RawFile::Unreadable => recover()?,
            RawFile::Text(text) => match decode(&text, platform, pictures_dir) {
                Ok((settings, report)) => {
                    if report.migrated_from.is_some() {
                        fs.write_atomic(&path, &encode(&settings)?)?;
                    }
                    (settings, report, None)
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
            replaced: Mutex::new(None),
            persist_error,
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
        let mut replaced = self.replaced.lock().unwrap_or_else(PoisonError::into_inner);
        let before_reset =
            matches!(patch, SettingsPatch::ResetShortcuts).then(|| self.get().shortcuts);
        let next = self.update(|s| match patch {
            SettingsPatch::RestoreShortcuts(undone) if replaced.as_ref() == Some(&*undone) => {
                s.shortcuts = *undone;
                Ok(())
            }
            patch => patch.apply_to(s, self.platform),
        })?;
        if let Some(before) = before_reset.filter(|set| *set != Shortcuts::defaults()) {
            *replaced = Some(before);
        }
        Ok(next)
    }

    pub fn preview(&self, patch: SettingsPatch) -> Result<Settings, SettingsError> {
        let mut next = self.get();
        patch.apply_to(&mut next, self.platform)?;
        Ok(next)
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

    #[cfg(any(test, feature = "mock"))]
    pub fn set_clipboard(&self, clipboard: super::ClipboardSettings) {
        self.current
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .clipboard = clipboard;
    }

    fn update(
        &self,
        change: impl FnOnce(&mut Settings) -> Result<(), SettingsError>,
    ) -> Result<Settings, SettingsError> {
        let mut current = self.current.write().unwrap_or_else(PoisonError::into_inner);
        let mut next = current.clone();
        change(&mut next)?;
        if let Some(error) = self.persist_error {
            return Err(error.into());
        }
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
    use crate::shortcut::ShortcutId;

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
            br#"{"version":2,"general":{"save":{"format":"webp"}}}"#,
        );
        let (store, report) = open(&fs).unwrap();
        assert_eq!(report, LoadReport::default());
        assert_eq!(store.get().general.save.format, ImageFormat::Webp);
        assert_eq!(fs.count(FsOp::WriteAtomic), 0);
    }

    #[test]
    fn migrated_file_is_written_back_once() {
        for (from, raw) in [
            (0, r#"{"general":{"save":{"format":"JPG"}}}"#),
            (1, r#"{"version":1,"general":{"save":{"format":"jpg"}}}"#),
        ] {
            let fs = Arc::new(MockFs::new());
            fs.add_dir(Path::new("/data"));
            fs.add_file(&path(), raw.as_bytes());
            let (store, report) = open(&fs).unwrap();
            assert_eq!(report.migrated_from, Some(from));
            assert_eq!(store.get().general.save.format, ImageFormat::Jpg);
            assert_eq!(on_disk(&fs).version, 2);
            assert_eq!(open(&fs).unwrap().1, LoadReport::default());
            assert_eq!(fs.count(FsOp::WriteAtomic), 1);
        }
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
    fn unreadable_settings_fall_back_to_defaults() {
        let fs = Arc::new(MockFs::new());
        fs.add_file(&path(), b"private");
        fs.fail(FsOp::Read, &path(), FsError::PermissionDenied);
        let (store, report) = open(&fs).unwrap();
        assert_eq!(
            report,
            LoadReport {
                recovered_corrupt: true,
                ..LoadReport::default()
            }
        );
        assert_eq!(store.get(), defaults());
        assert_eq!(on_disk(&fs), defaults());
        assert_eq!(
            fs.file(Path::new("/data/settings.json.corrupt-1800000000000")),
            Some(b"private".to_vec())
        );
    }

    #[test]
    fn a_failed_backup_leaves_the_file_alone_and_keeps_settings_in_memory() {
        let fs = Arc::new(MockFs::new());
        fs.add_file(&path(), b"private");
        fs.fail(FsOp::Read, &path(), FsError::PermissionDenied);
        fs.fail(FsOp::Rename, &path(), FsError::PermissionDenied);
        let (store, report) = open(&fs).unwrap();
        assert!(report.recovered_corrupt && report.persist_failed);
        assert_eq!(store.get(), defaults());
        assert_eq!(
            store.apply(SettingsPatch::SetPlaySound(true)),
            Err(SettingsError::Io(FsError::PermissionDenied))
        );
        assert_eq!(
            store.set_save_folder(PathBuf::from("/Users/t/Shots")),
            Err(SettingsError::Io(FsError::PermissionDenied))
        );
        assert_eq!(store.get(), defaults());
        assert_eq!(fs.count(FsOp::WriteAtomic), 0);
        assert_eq!(fs.file(&path()), Some(b"private".to_vec()));
    }

    #[test]
    fn a_failed_first_write_keeps_settings_in_memory() {
        for has_corrupt_file in [true, false] {
            let fs = Arc::new(MockFs::new());
            if has_corrupt_file {
                fs.add_file(&path(), b"{");
            }
            fs.fail(FsOp::WriteAtomic, &path(), FsError::NoSpace);
            let (store, report) = open(&fs).unwrap();
            assert!(report.persist_failed);
            assert_eq!(report.recovered_corrupt, has_corrupt_file);
            assert_eq!(report.created_default, !has_corrupt_file);
            assert_eq!(
                store.apply(SettingsPatch::SetPlaySound(true)),
                Err(SettingsError::Io(FsError::NoSpace))
            );
            assert_eq!(store.get(), defaults());
            assert_eq!(fs.count(FsOp::WriteAtomic), 1);
        }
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
    fn shortcut_and_editor_patches_persist_for_the_platform_of_the_store() {
        for platform in [Platform::MacOs, Platform::Windows] {
            let fs = Arc::new(MockFs::new());
            let (store, _) =
                SettingsStore::load(path(), fs.clone(), clock(), platform, Path::new(PICTURES))
                    .unwrap();
            let patch = SettingsPatch::SetShortcut {
                id: ShortcutId::CaptureArea,
                accelerator: Some("Ctrl+Alt+A".to_owned()),
                accept_reserved: false,
            };
            store.apply(patch).unwrap();
            store.apply(SettingsPatch::SetFontSize(32)).unwrap();
            let mut expected = defaults();
            expected
                .shortcuts
                .capture_area
                .set(platform, Some("Ctrl+Alt+A".to_owned()));
            expected.editor.font_size_pt = 32;
            assert_eq!(store.get(), expected);
            assert_eq!(on_disk(&fs), expected);
        }
    }

    #[test]
    fn a_preview_is_checked_but_neither_kept_nor_written() {
        let fs = Arc::new(MockFs::new());
        let (store, _) = open(&fs).unwrap();
        let writes = fs.count(FsOp::WriteAtomic);
        let preview = store.preview(SettingsPatch::SetMosaicIntensity(9)).unwrap();
        assert_eq!(preview.editor.mosaic_intensity, 9);
        assert_eq!(
            store.preview(SettingsPatch::SetMosaicIntensity(0)),
            Err(SettingsError::Invalid {
                field: "editor.mosaic.intensity",
                reason: "out of range",
            })
        );
        assert_eq!(store.get(), defaults());
        assert_eq!(fs.count(FsOp::WriteAtomic), writes);
    }

    fn with_duplicates() -> Shortcuts {
        let mut shortcuts = Shortcuts::defaults();
        shortcuts.recapture_last.mac = shortcuts.capture_area.mac.clone();
        shortcuts.open_recent.win = Some("Shift+D".to_owned());
        shortcuts.tools.rect = shortcuts.tools.arrow;
        shortcuts
    }

    fn open_with(shortcuts: &Shortcuts) -> (Arc<MockFs>, SettingsStore) {
        let fs = Arc::new(MockFs::new());
        let mut settings = defaults();
        settings.shortcuts = shortcuts.clone();
        fs.add_file(&path(), &encode(&settings).unwrap());
        let (store, report) = open(&fs).unwrap();
        assert_eq!(report.warnings, []);
        assert_eq!(&store.get().shortcuts, shortcuts);
        (fs, store)
    }

    fn restore(shortcuts: &Shortcuts) -> SettingsPatch {
        SettingsPatch::RestoreShortcuts(Box::new(shortcuts.clone()))
    }

    #[test]
    fn a_reset_can_be_undone_for_a_set_that_would_be_refused_as_new_input() {
        let before = with_duplicates();
        let (fs, store) = open_with(&before);
        for _ in 0..2 {
            store.apply(SettingsPatch::ResetShortcuts).unwrap();
            store.apply(SettingsPatch::ResetShortcuts).unwrap();
            assert_eq!(store.get().shortcuts, Shortcuts::defaults());
            store.apply(restore(&before)).unwrap();
            assert_eq!(store.get().shortcuts, before);
            assert_eq!(on_disk(&fs).shortcuts, before);
        }
    }

    #[test]
    fn duplicates_that_no_reset_took_away_are_refused() {
        let before = with_duplicates();
        let (fs, store) = open_with(&before);
        assert!(store.apply(restore(&before)).is_err());
        fs.fail(FsOp::WriteAtomic, &path(), FsError::NoSpace);
        assert!(store.apply(SettingsPatch::ResetShortcuts).is_err());
        fs.clear_faults();
        assert!(store.apply(restore(&before)).is_err());

        store.apply(SettingsPatch::ResetShortcuts).unwrap();
        let mut other = before.clone();
        other.tools.line = other.tools.arrow;
        assert!(store.apply(restore(&other)).is_err());
        assert_eq!(store.get().shortcuts, Shortcuts::defaults());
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
