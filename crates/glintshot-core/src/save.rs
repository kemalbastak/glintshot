use std::fmt;
use std::path::{Path, PathBuf};

use crate::filename::{FilenameContext, file_name, render_pattern, sanitize_stem};
use crate::fs_port::{FsError, FsPort};
use crate::image_ops::{ImageFormat, ImageOpsError, encode};

pub const MAX_COLLISION_SUFFIX: u32 = 9_999;
pub const CHOOSE_FOLDER_ACTION: &str = "chooseFolder";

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
    path: PathBuf,
}

impl SaveOutcome {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn folder_to_persist(&self) -> Option<&Path> {
        if self.used_fallback {
            None
        } else {
            self.path.parent()
        }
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

fn folder_display(folder: &Path) -> String {
    folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn save_image(fs: &dyn FsPort, req: &SaveRequest<'_>) -> Result<SaveOutcome, SaveError> {
    let span = tracing::info_span!(crate::spans::SPAN_SAVE);
    let _entered = span.enter();
    let (folder, used_fallback) = resolve_folder(fs, req.configured, req.default_folder)?;
    let bytes = encode(req.rgba, req.width, req.height, req.format).map_err(SaveError::Encode)?;
    let ext = req.format.extension();
    let reserve = format!(" ({MAX_COLLISION_SUFFIX}).{ext}").chars().count();
    let stem = sanitize_stem(&render_pattern(req.pattern, &req.ctx), reserve);
    for suffix in 1..=MAX_COLLISION_SUFFIX {
        let name = file_name(&stem, suffix, ext);
        let path = folder.join(&name);
        match fs.write_new(&path, &bytes, false) {
            Ok(()) => {
                tracing::info!(bytes = bytes.len(), suffix, used_fallback, "saved");
                return Ok(SaveOutcome {
                    file_name: name,
                    folder_display: folder_display(&folder),
                    used_fallback,
                    path,
                });
            }
            Err(FsError::AlreadyExists) => {}
            Err(error) => return Err(SaveError::Write(error)),
        }
    }
    Err(SaveError::CollisionLimit)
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
        let outcome = save_image(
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
        let outcome = save_image(&fs, &request(Path::new("/s"), "x")).unwrap();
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
        let last = save_image(&fs, &request(Path::new("/s"), "x")).unwrap();
        assert_eq!(last.file_name, "x (9999).png");
        assert_eq!(
            save_image(&fs, &request(Path::new("/s"), "x")).map(|o| o.file_name),
            Err(SaveError::CollisionLimit)
        );
    }

    #[test]
    fn missing_folder_fallback_notifies_once() {
        let fs = MockFs::new();
        let outcome = save_image(&fs, &request(Path::new("/Users/me/Gone"), "x")).unwrap();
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
        let outcome = save_image(&fs, &request(Path::new(DEFAULT), "x")).unwrap();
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
        let outcome = save_image(&fs, &request(Path::new("/Volumes/ro"), "x")).unwrap();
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
        let unavailable = save_image(&fs, &request(Path::new("/Users/me/Gone"), "x"))
            .map(|o| o.file_name)
            .unwrap_err();
        assert_eq!(unavailable, SaveError::FolderUnavailable);

        let full = MockFs::new();
        full.add_dir(Path::new("/s"));
        full.fail(FsOp::WriteNew, Path::new("/s/x.png"), FsError::NoSpace);
        let write = save_image(&full, &request(Path::new("/s"), "x"))
            .map(|o| o.file_name)
            .unwrap_err();
        assert_eq!(write, SaveError::Write(FsError::NoSpace));

        let mut bad = request(Path::new("/s"), "x");
        bad.width = 0;
        let encode = save_image(&full, &bad).map(|o| o.file_name).unwrap_err();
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
        let ok = save_image(&fs, &request(Path::new("/chosen"), "x")).unwrap();
        assert_eq!(ok.folder_to_persist(), Some(Path::new("/chosen")));

        fs.set_writable(Path::new("/chosen"), false);
        let fallback = save_image(&fs, &request(Path::new("/chosen"), "x")).unwrap();
        assert!(fallback.used_fallback);
        assert_eq!(fallback.folder_to_persist(), None);
    }

    #[test]
    fn toast_params_folder_name_only() {
        let fs = MockFs::new();
        fs.add_dir(Path::new("/Users/me/Secret Project/Shots"));
        let outcome = save_image(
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
