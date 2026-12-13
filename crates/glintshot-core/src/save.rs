use std::fmt;
use std::path::{Component, Path, PathBuf};

use crate::app_state::SavedFile;
use crate::filename::{FilenameContext, file_name, render_pattern, sanitize_stem};
use crate::fs_port::{FileStamp, FsError, FsPort};
use crate::image_ops::{ImageFormat, ImageOpsError, encode};

pub const MAX_COLLISION_SUFFIX: u32 = 9_999;
pub const CHOOSE_FOLDER_ACTION: &str = "chooseFolder";
const UNMATCHABLE_STAMP: FileStamp = FileStamp {
    len: u64::MAX,
    modified_unix_ms: 0,
};

pub struct SaveRequest<'a> {
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub format: ImageFormat,
    pub configured: &'a Path,
    pub default_folder: &'a Path,
    pub pattern: &'a str,
    pub ctx: FilenameContext<'a>,
}

impl fmt::Debug for SaveRequest<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SaveRequest")
            .field("rgba_len", &self.rgba.len())
            .field("width", &self.width)
            .field("height", &self.height)
            .field("format", &self.format)
            .field("pattern_len", &self.pattern.len())
            .field("ctx", &self.ctx)
            .finish()
    }
}

pub struct SaveOutcome {
    pub file_name: String,
    pub folder_display: String,
    pub used_fallback: bool,
    saved: SavedFile,
}

impl SaveOutcome {
    pub fn path(&self) -> &Path {
        &self.saved.path
    }

    pub fn saved_file(&self) -> &SavedFile {
        &self.saved
    }

    pub fn folder_to_persist(&self) -> Option<&Path> {
        if self.used_fallback {
            None
        } else {
            self.path().parent()
        }
    }
}

pub enum SaveTarget {
    Configured,
    Original(SavedFile),
    Chosen(PathBuf),
}

impl fmt::Debug for SaveTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Configured => "Configured",
            Self::Original(_) => "Original",
            Self::Chosen(_) => "Chosen",
        })
    }
}

impl fmt::Debug for SaveOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SaveOutcome")
            .field("file_name_len", &self.file_name.len())
            .field("folder_display_len", &self.folder_display.len())
            .field("used_fallback", &self.used_fallback)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SaveError {
    #[error("no writable save folder")]
    FolderUnavailable,
    #[error("encoding failed: {0}")]
    Encode(ImageOpsError),
    #[error("writing failed: {0}")]
    Write(FsError),
    #[error("too many files with the same name")]
    CollisionLimit,
    #[error("the chosen file cannot be saved to")]
    TargetInvalid,
}

impl SaveError {
    pub fn action_id(&self) -> &'static str {
        CHOOSE_FOLDER_ACTION
    }
}

fn writable_canonical(fs: &dyn FsPort, folder: &Path) -> Result<PathBuf, FsError> {
    let canonical = fs.canonical_dir(folder)?;
    if fs.is_writable_dir(&canonical)? {
        Ok(canonical)
    } else {
        Err(FsError::PermissionDenied)
    }
}

fn ensured_default(fs: &dyn FsPort, default_folder: &Path) -> Result<PathBuf, SaveError> {
    fs.ensure_dir(default_folder, false)
        .and_then(|()| writable_canonical(fs, default_folder))
        .map_err(|error| {
            tracing::warn!(code = "save_default_folder_unavailable", error = ?error);
            SaveError::FolderUnavailable
        })
}

pub fn resolve_folder(
    fs: &dyn FsPort,
    configured: &Path,
    default_folder: &Path,
) -> Result<(PathBuf, bool), SaveError> {
    if configured == default_folder {
        return ensured_default(fs, default_folder).map(|folder| (folder, false));
    }
    match writable_canonical(fs, configured) {
        Ok(folder) => Ok((folder, false)),
        Err(error) => {
            tracing::warn!(code = "save_folder_fallback", error = ?error);
            ensured_default(fs, default_folder).map(|folder| (folder, true))
        }
    }
}

fn last_component(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn pattern_stem(pattern: &str, ctx: &FilenameContext<'_>, ext: &str) -> String {
    let reserve = format!(" ({MAX_COLLISION_SUFFIX}).{ext}").chars().count();
    sanitize_stem(&render_pattern(pattern, ctx), reserve)
}

pub fn planned_file_name(pattern: &str, ctx: &FilenameContext<'_>, format: ImageFormat) -> String {
    let ext = format.extension();
    file_name(&pattern_stem(pattern, ctx, ext), 1, ext)
}

fn save_into(
    fs: &dyn FsPort,
    req: &SaveRequest<'_>,
    folder: &Path,
) -> Result<SaveOutcome, SaveError> {
    let (folder, used_fallback) = resolve_folder(fs, folder, req.default_folder)?;
    let bytes = encoded(req, req.format)?;
    let ext = req.format.extension();
    let stem = pattern_stem(req.pattern, &req.ctx, ext);
    let (file_name, path) = write_unique(fs, &folder, &stem, ext, &bytes, false)?;
    tracing::info!(bytes = bytes.len(), used_fallback, "saved");
    Ok(SaveOutcome {
        file_name,
        folder_display: last_component(&folder),
        used_fallback,
        saved: written_file(fs, path),
    })
}

pub fn write_unique(
    fs: &dyn FsPort,
    folder: &Path,
    stem: &str,
    ext: &str,
    bytes: &[u8],
    private: bool,
) -> Result<(String, PathBuf), SaveError> {
    for suffix in 1..=MAX_COLLISION_SUFFIX {
        let name = file_name(stem, suffix, ext);
        let path = folder.join(&name);
        match fs.write_new(&path, bytes, private) {
            Ok(()) => return Ok((name, path)),
            Err(FsError::AlreadyExists) => {}
            Err(error) => return Err(SaveError::Write(error)),
        }
    }
    Err(SaveError::CollisionLimit)
}

fn written_file(fs: &dyn FsPort, path: PathBuf) -> SavedFile {
    let stamp = fs.stamp(&path).unwrap_or_else(|error| {
        tracing::warn!(code = "saved_file_stamp_failed", error = %error);
        UNMATCHABLE_STAMP
    });
    SavedFile { path, stamp }
}

fn format_of(path: &Path) -> Option<ImageFormat> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpg),
        "webp" => Some(ImageFormat::Webp),
        _ => None,
    }
}

pub fn chosen_path(path: &Path, fs: &dyn FsPort) -> Result<(PathBuf, ImageFormat), SaveError> {
    if path.components().any(|part| part == Component::ParentDir) {
        return Err(SaveError::TargetInvalid);
    }
    let format = format_of(path).ok_or(SaveError::TargetInvalid)?;
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(SaveError::TargetInvalid);
    };
    let folder = fs.canonical_dir(parent).map_err(|error| match error {
        FsError::NotFound | FsError::NotADirectory => SaveError::TargetInvalid,
        error => SaveError::Write(error),
    })?;
    Ok((folder.join(name), format))
}

fn encoded(req: &SaveRequest<'_>, format: ImageFormat) -> Result<Vec<u8>, SaveError> {
    encode(req.rgba, req.width, req.height, format).map_err(SaveError::Encode)
}

fn replace_file(fs: &dyn FsPort, path: PathBuf, bytes: &[u8]) -> Result<SaveOutcome, SaveError> {
    fs.replace(&path, bytes).map_err(SaveError::Write)?;
    tracing::info!(bytes = bytes.len(), "saved_in_place");
    Ok(SaveOutcome {
        file_name: last_component(&path),
        folder_display: path.parent().map(last_component).unwrap_or_default(),
        used_fallback: false,
        saved: written_file(fs, path),
    })
}

fn save_original(
    fs: &dyn FsPort,
    req: &SaveRequest<'_>,
    original: &SavedFile,
) -> Result<SaveOutcome, SaveError> {
    if let Some(format) = format_of(&original.path) {
        let bytes = encoded(req, format)?;
        if fs.stamp(&original.path) == Ok(original.stamp) {
            return replace_file(fs, original.path.clone(), &bytes);
        }
    }
    tracing::info!(code = "save_original_changed");
    let folder = original.path.parent().unwrap_or(req.configured);
    save_into(fs, req, folder)
}

pub fn save_to(
    fs: &dyn FsPort,
    req: &SaveRequest<'_>,
    target: &SaveTarget,
) -> Result<SaveOutcome, SaveError> {
    let span = tracing::info_span!(crate::spans::SPAN_SAVE);
    let _entered = span.enter();
    match target {
        SaveTarget::Configured => save_into(fs, req, req.configured),
        SaveTarget::Original(original) => save_original(fs, req, original),
        SaveTarget::Chosen(path) => {
            let (path, format) = chosen_path(path, fs)?;
            replace_file(fs, path, &encoded(req, format)?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::LocalDateTime;
    use crate::fs_port::mock::{FsOp, MockFs};

    const DEFAULT: &str = "/Users/me/Pictures/Glintshot";
    const PIXELS: [u8; 16] = [9; 16];

    fn request<'a>(configured: &'a Path, pattern: &'a str) -> SaveRequest<'a> {
        SaveRequest {
            rgba: &PIXELS,
            width: 2,
            height: 2,
            format: ImageFormat::Png,
            configured,
            default_folder: Path::new(DEFAULT),
            pattern,
            ctx: FilenameContext {
                now: LocalDateTime {
                    year: 2026,
                    month: 12,
                    day: 10,
                    hour: 18,
                    minute: 30,
                    second: 0,
                },
                counter: 4,
                app: None,
            },
        }
    }

    fn save_configured(fs: &MockFs, req: &SaveRequest<'_>) -> Result<SaveOutcome, SaveError> {
        save_to(fs, req, &SaveTarget::Configured)
    }

    fn names(fs: &MockFs, dir: &str) -> Vec<String> {
        fs.files_in(Path::new(dir))
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn saves_rendered_name_into_configured_folder() {
        let fs = MockFs::new();
        fs.add_dir(Path::new("/Users/me/Shots"));
        let outcome = save_configured(
            &fs,
            &request(Path::new("/Users/me/Shots"), "Glintshot {date} {time}"),
        )
        .unwrap();
        assert_eq!(outcome.file_name, "Glintshot 2026-12-10 18.30.00.png");
        assert!(!outcome.used_fallback);
        assert_eq!(
            outcome.path(),
            Path::new("/Users/me/Shots/Glintshot 2026-12-10 18.30.00.png")
        );
        let bytes = fs.file(outcome.path()).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(fs.is_private(outcome.path()), Some(false));
    }

    #[test]
    fn collision_x3() {
        let fs = MockFs::new();
        fs.add_file(Path::new("/s/x.png"), b"old");
        fs.add_file(Path::new("/s/x (2).png"), b"old");
        let outcome = save_configured(&fs, &request(Path::new("/s"), "x")).unwrap();
        assert_eq!(outcome.file_name, "x (3).png");
        assert_eq!(fs.file(Path::new("/s/x.png")).unwrap(), b"old");
        assert_eq!(fs.file(Path::new("/s/x (2).png")).unwrap(), b"old");
    }

    #[test]
    fn collision_limit_after_max_suffix() {
        let fs = MockFs::new();
        fs.add_file(Path::new("/s/x.png"), b"old");
        for n in 2..MAX_COLLISION_SUFFIX {
            fs.add_file(&PathBuf::from(format!("/s/x ({n}).png")), b"old");
        }
        let last = save_configured(&fs, &request(Path::new("/s"), "x")).unwrap();
        assert_eq!(last.file_name, "x (9999).png");
        assert_eq!(
            save_configured(&fs, &request(Path::new("/s"), "x")).map(|o| o.file_name),
            Err(SaveError::CollisionLimit)
        );
    }

    #[test]
    fn missing_folder_fallback_notifies_once() {
        let fs = MockFs::new();
        let outcome = save_configured(&fs, &request(Path::new("/Users/me/Gone"), "x")).unwrap();
        assert!(outcome.used_fallback);
        assert_eq!(outcome.folder_display, "Glintshot");
        assert_eq!(names(&fs, DEFAULT), ["x.png"]);
        assert!(!fs.is_dir(Path::new("/Users/me/Gone")));
        assert_eq!(fs.count(FsOp::EnsureDir), 1);
        assert_eq!(fs.is_private(Path::new(DEFAULT)), Some(false));
    }

    #[test]
    fn default_folder_created_without_fallback() {
        let fs = MockFs::new();
        let outcome = save_configured(&fs, &request(Path::new(DEFAULT), "x")).unwrap();
        assert!(!outcome.used_fallback);
        assert_eq!(names(&fs, DEFAULT), ["x.png"]);
        assert_eq!(
            resolve_folder(&fs, Path::new(DEFAULT), Path::new(DEFAULT)),
            Ok((PathBuf::from(DEFAULT), false))
        );
    }

    #[test]
    fn readonly_folder_fallback() {
        let fs = MockFs::new();
        fs.add_dir(Path::new("/Volumes/ro"));
        fs.set_writable(Path::new("/Volumes/ro"), false);
        let outcome = save_configured(&fs, &request(Path::new("/Volumes/ro"), "x")).unwrap();
        assert!(outcome.used_fallback);
        assert!(names(&fs, "/Volumes/ro").is_empty());
        assert_eq!(names(&fs, DEFAULT), ["x.png"]);
    }

    #[test]
    fn both_fail_save_failed_choose_folder() {
        let fs = MockFs::new();
        fs.fail(
            FsOp::EnsureDir,
            Path::new(DEFAULT),
            FsError::PermissionDenied,
        );
        let unavailable = save_configured(&fs, &request(Path::new("/Users/me/Gone"), "x"))
            .map(|o| o.file_name)
            .unwrap_err();
        assert_eq!(unavailable, SaveError::FolderUnavailable);

        let full = MockFs::new();
        full.add_dir(Path::new("/s"));
        full.fail(FsOp::WriteNew, Path::new("/s/x.png"), FsError::NoSpace);
        let write = save_configured(&full, &request(Path::new("/s"), "x"))
            .map(|o| o.file_name)
            .unwrap_err();
        assert_eq!(write, SaveError::Write(FsError::NoSpace));

        let mut bad = request(Path::new("/s"), "x");
        bad.width = 0;
        let encode = save_configured(&full, &bad)
            .map(|o| o.file_name)
            .unwrap_err();
        assert_eq!(encode, SaveError::Encode(ImageOpsError::ZeroSize));
        assert!(names(&full, "/s").is_empty());

        for error in [unavailable, write, encode, SaveError::CollisionLimit] {
            assert_eq!(error.action_id(), CHOOSE_FOLDER_ACTION, "{error:?}");
        }
        assert_eq!(CHOOSE_FOLDER_ACTION, "chooseFolder");
    }

    #[test]
    fn folder_persisted_only_on_success() {
        let fs = MockFs::new();
        fs.add_dir(Path::new("/chosen"));
        let ok = save_configured(&fs, &request(Path::new("/chosen"), "x")).unwrap();
        assert_eq!(ok.folder_to_persist(), Some(Path::new("/chosen")));

        fs.set_writable(Path::new("/chosen"), false);
        let fallback = save_configured(&fs, &request(Path::new("/chosen"), "x")).unwrap();
        assert!(fallback.used_fallback);
        assert_eq!(fallback.folder_to_persist(), None);
    }

    fn writes(fs: &MockFs) -> usize {
        fs.count(FsOp::WriteNew) + fs.count(FsOp::Replace) + fs.count(FsOp::WriteAtomic)
    }

    fn original(fs: &MockFs, path: &str) -> SaveTarget {
        let path = PathBuf::from(path);
        let stamp = fs.stamp(&path).unwrap();
        SaveTarget::Original(SavedFile { path, stamp })
    }

    #[test]
    fn every_save_returns_the_stamp_of_the_written_file() {
        let fs = MockFs::new();
        fs.add_dir(Path::new("/s"));
        for target in [
            SaveTarget::Configured,
            SaveTarget::Chosen(PathBuf::from("/s/b.png")),
        ] {
            let saved = save_to(&fs, &request(Path::new("/s"), "a"), &target)
                .unwrap()
                .saved_file()
                .clone();
            assert_eq!(fs.stamp(&saved.path), Ok(saved.stamp), "{target:?}");
        }
    }

    #[test]
    fn a_failed_stamp_never_matches_a_file_later() {
        let fs = MockFs::new();
        fs.add_dir(Path::new("/s"));
        fs.fail(
            FsOp::Stamp,
            Path::new("/s/x.png"),
            FsError::PermissionDenied,
        );
        let outcome = save_configured(&fs, &request(Path::new("/s"), "x")).unwrap();
        assert_eq!(outcome.saved_file().stamp, UNMATCHABLE_STAMP);
    }

    #[test]
    fn an_unchanged_original_is_replaced_in_the_format_of_its_extension() {
        for (path, magic) in [
            ("/o/shot.png", &b"\x89PNG"[..]),
            ("/o/shot.JPG", b"\xff\xd8"),
            ("/o/shot.jpeg", b"\xff\xd8"),
            ("/o/shot.webp", b"RIFF"),
        ] {
            let fs = MockFs::new();
            fs.add_dir(Path::new("/s"));
            fs.add_file(Path::new(path), b"old");
            let target = original(&fs, path);
            let outcome = save_to(&fs, &request(Path::new("/s"), "x"), &target).unwrap();
            assert_eq!(outcome.path(), Path::new(path));
            assert_eq!(outcome.folder_display, "o");
            assert_eq!(
                outcome.file_name,
                Path::new(path).file_name().unwrap().to_string_lossy()
            );
            assert!(!outcome.used_fallback);
            assert!(fs.file(Path::new(path)).unwrap().starts_with(magic));
            assert_eq!(names(&fs, "/o").len(), 1, "{path}");
            assert_eq!(writes(&fs), 1, "{path}");
        }
    }

    #[test]
    fn a_changed_or_missing_original_is_saved_under_a_new_name_in_its_folder() {
        let fs = MockFs::new();
        fs.add_dir(Path::new("/s"));
        let path = Path::new("/o/x.png");
        fs.add_file(path, b"old");
        let target = original(&fs, "/o/x.png");
        fs.set_modified(path, 99);
        let req = request(Path::new("/s"), "x");
        let changed = save_to(&fs, &req, &target).unwrap();
        assert_eq!(changed.path(), Path::new("/o/x (2).png"));
        assert_eq!(fs.file(path).unwrap(), b"old");

        fs.remove_file(path).unwrap();
        let gone = save_to(&fs, &req, &target).unwrap();
        assert_eq!(gone.path(), path);
        assert_eq!(fs.count(FsOp::Replace), 0);
        assert!(names(&fs, "/s").is_empty());
    }

    #[test]
    fn an_original_with_another_extension_or_a_lost_folder_is_not_replaced() {
        let fs = MockFs::new();
        fs.add_file(Path::new("/o/shot.gif"), b"old");
        let req = request(Path::new("/s"), "x");
        let gif = save_to(&fs, &req, &original(&fs, "/o/shot.gif")).unwrap();
        assert_eq!(gif.path(), Path::new("/o/x.png"));
        assert_eq!(fs.file(Path::new("/o/shot.gif")).unwrap(), b"old");

        let lost = SaveTarget::Original(SavedFile {
            path: PathBuf::from("/gone/x.png"),
            stamp: UNMATCHABLE_STAMP,
        });
        let fallback = save_to(&fs, &req, &lost).unwrap();
        assert!(fallback.used_fallback);
        assert_eq!(names(&fs, DEFAULT), ["x.png"]);
    }

    #[test]
    fn a_chosen_file_is_written_in_the_format_of_its_extension() {
        let fs = MockFs::new();
        fs.add_file(Path::new("/c/mine.webp"), b"old");
        let target = SaveTarget::Chosen(PathBuf::from("/c/mine.webp"));
        let outcome = save_to(&fs, &request(Path::new("/s"), "x"), &target).unwrap();
        assert_eq!(outcome.path(), Path::new("/c/mine.webp"));
        assert_eq!(outcome.file_name, "mine.webp");
        assert_eq!(outcome.folder_display, "c");
        assert!(fs.file(outcome.path()).unwrap().starts_with(b"RIFF"));
        assert_eq!(names(&fs, "/c"), ["mine.webp"]);
    }

    #[test]
    fn invalid_chosen_paths_are_rejected_without_a_write() {
        let fs = MockFs::new();
        fs.add_dir(Path::new("/c/sub"));
        fs.add_file(Path::new("/c/file"), b"old");
        for path in [
            "/c/sub/../x.png",
            "/c/../../x.png",
            "/gone/x.png",
            "/c/file/x.png",
            "/c/x.gif",
            "/c/x",
            "/c/.png",
            "/",
        ] {
            let target = SaveTarget::Chosen(PathBuf::from(path));
            let error = save_to(&fs, &request(Path::new("/c"), "x"), &target)
                .map(|o| o.file_name)
                .unwrap_err();
            assert_eq!(error, SaveError::TargetInvalid, "{path}");
        }
        assert_eq!(writes(&fs), 0);
    }

    #[test]
    fn chosen_path_reads_the_format_and_keeps_other_folder_errors() {
        let fs = MockFs::new();
        fs.add_dir(Path::new("/c"));
        for (name, format) in [
            ("a.png", ImageFormat::Png),
            ("a.jpg", ImageFormat::Jpg),
            ("a.JPEG", ImageFormat::Jpg),
            ("a.WebP", ImageFormat::Webp),
        ] {
            let path = Path::new("/c").join(name);
            assert_eq!(chosen_path(&path, &fs), Ok((path.clone(), format)));
        }
        fs.fail(
            FsOp::CanonicalDir,
            Path::new("/c"),
            FsError::PermissionDenied,
        );
        assert_eq!(
            chosen_path(Path::new("/c/a.png"), &fs),
            Err(SaveError::Write(FsError::PermissionDenied))
        );
    }

    #[test]
    fn failed_replacements_keep_the_old_file() {
        let fs = MockFs::new();
        let path = Path::new("/o/x.png");
        fs.add_file(path, b"old");
        fs.fail(FsOp::Replace, path, FsError::NoSpace);
        for target in [
            original(&fs, "/o/x.png"),
            SaveTarget::Chosen(path.to_path_buf()),
        ] {
            let mut bad = request(Path::new("/o"), "x");
            bad.width = 0;
            let encode = save_to(&fs, &bad, &target).map(|o| o.file_name);
            assert_eq!(encode, Err(SaveError::Encode(ImageOpsError::ZeroSize)));
            assert_eq!(fs.count(FsOp::Replace), 0);
        }
        let target = original(&fs, "/o/x.png");
        let full = save_to(&fs, &request(Path::new("/o"), "x"), &target).map(|o| o.file_name);
        assert_eq!(full, Err(SaveError::Write(FsError::NoSpace)));
        assert_eq!(names(&fs, "/o"), ["x.png"]);
        assert_eq!(fs.file(path).unwrap(), b"old");
    }

    #[test]
    fn write_unique_passes_the_private_flag() {
        let fs = MockFs::new();
        fs.add_file(Path::new("/d/a.png"), b"old");
        let written = write_unique(&fs, Path::new("/d"), "a", "png", b"new", true).unwrap();
        assert_eq!(
            written,
            ("a (2).png".to_owned(), PathBuf::from("/d/a (2).png"))
        );
        assert_eq!(fs.is_private(&written.1), Some(true));
    }

    #[test]
    fn save_target_debug_hides_the_path() {
        let target = SaveTarget::Chosen(PathBuf::from("/Users/me/Secret/x.png"));
        assert_eq!(format!("{target:?}"), "Chosen");
    }

    #[test]
    fn toast_params_folder_name_only() {
        let fs = MockFs::new();
        fs.add_dir(Path::new("/Users/me/Secret Project/Shots"));
        let outcome = save_configured(
            &fs,
            &request(Path::new("/Users/me/Secret Project/Shots"), "x"),
        )
        .unwrap();
        assert_eq!(outcome.folder_display, "Shots");
        let debug = format!("{outcome:?}");
        assert!(
            !debug.contains("Secret") && !debug.contains("x.png"),
            "{debug}"
        );
        for error in [
            SaveError::FolderUnavailable,
            SaveError::Write(FsError::PermissionDenied),
            SaveError::Encode(ImageOpsError::ZeroSize),
            SaveError::CollisionLimit,
        ] {
            assert!(!error.to_string().contains('/'), "{error}");
        }
    }
}
