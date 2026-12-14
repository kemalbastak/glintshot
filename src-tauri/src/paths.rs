use std::path::{Path, PathBuf};

use glintshot_core::fs_port::{FsError, FsPort};
use glintshot_core::store::HistoryPaths;
use tauri::{AppHandle, Manager, Runtime};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub data: PathBuf,
    pub logs: PathBuf,
    pub recents: PathBuf,
    pub drag: PathBuf,
    pub updates: PathBuf,
    pub history: PathBuf,
    pub settings: PathBuf,
    pub state: PathBuf,
    pub pictures: PathBuf,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PathsError {
    #[error("no application data directory")]
    NoDataDir,
    #[error("no pictures directory")]
    NoPictureDir,
    #[error("creating an application directory failed: {0}")]
    Create(FsError),
}

pub fn in_dirs(data: &Path, pictures: &Path) -> AppPaths {
    AppPaths {
        data: data.to_path_buf(),
        logs: data.join("logs"),
        recents: data.join("recents"),
        drag: data.join("drag"),
        updates: data.join("updates"),
        history: data.join("history"),
        settings: data.join("settings.json"),
        state: data.join("state.json"),
        pictures: pictures.to_path_buf(),
    }
}

impl AppPaths {
    pub fn in_dirs(data: &Path, pictures: &Path) -> Self {
        in_dirs(data, pictures)
    }

    pub fn history_files(&self) -> HistoryPaths {
        HistoryPaths {
            dir: self.history.clone(),
            db: self.history.join("history.db"),
            images: self.history.join("images"),
            thumbs: self.history.join("thumbs"),
        }
    }
}

pub fn resolve<R: Runtime>(app: &AppHandle<R>, fs: &dyn FsPort) -> Result<AppPaths, PathsError> {
    let data = app
        .path()
        .app_data_dir()
        .map_err(|_| PathsError::NoDataDir)?;
    let pictures = app
        .path()
        .picture_dir()
        .map_err(|_| PathsError::NoPictureDir)?;
    let paths = in_dirs(&data, &pictures);
    for dir in [&paths.data, &paths.logs] {
        fs.ensure_dir(dir, true).map_err(PathsError::Create)?;
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_dirs_places_every_file_under_the_data_dir() {
        let paths = in_dirs(Path::new("/d"), Path::new("/p"));
        assert_eq!(
            paths,
            AppPaths {
                data: PathBuf::from("/d"),
                logs: PathBuf::from("/d/logs"),
                recents: PathBuf::from("/d/recents"),
                drag: PathBuf::from("/d/drag"),
                updates: PathBuf::from("/d/updates"),
                history: PathBuf::from("/d/history"),
                settings: PathBuf::from("/d/settings.json"),
                state: PathBuf::from("/d/state.json"),
                pictures: PathBuf::from("/p"),
            }
        );
    }
}
